//! Device-owned, bounded reuse across scene loads and material reloads.
//! Only landscape.rs constructs these descriptors. Each fixed explicit layout
//! has one ABI per pass and vertex/fragment pair, independent of scene assets.
use super::{
    Renderer,
    making::{HANDS, Queue, Soon},
    trim::Items,
    w,
};
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::VecDeque,
    sync::{Arc, LazyLock, Mutex, atomic::{AtomicU64, Ordering::Relaxed}},
    time::Instant,
};

/// GW_PIPELINE_TRACE=1 writes one line to stderr per landscape module and
/// pipeline created. Reused ones are silent.
fn trace() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("GW_PIPELINE_TRACE").is_ok_and(|v| v == "1"))
}

/// GW_WHOLE_SHADERS=1 gives every program the whole text, to compare the times.
fn whole() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("GW_WHOLE_SHADERS").is_ok_and(|v| v == "1"))
}
type Line = Queue<(u64, Key)>;
static MAKING: LazyLock<Line> = LazyLock::new(|| Queue::new(*HANDS));
/// For programs made while the game runs: one thread, one program at a time.
static BEHIND: Line = Queue::new(2);

#[derive(Clone, Copy, Default, Debug, serde::Serialize)]
pub struct LandscapeCacheStats {
    pub modules: usize,
    pub pipelines: usize,
    pub source_bytes: usize,
    pub module_hits: u64,
    pub pipeline_hits: u64,
    pub evictions: u64,
}
/// Only wgpu backends with an exportable driver cache use this. One cache
/// belongs to the device and is shared by every landscape on that device.
struct Driver {
    file: std::path::PathBuf,
    cache: w::PipelineCache,
}
impl Driver {
    fn stamp(data: &[u8]) -> String {
        let mut recipe = gw_assets::fingerprint::Recipe::new("gamewright.pipeline-cache.wgpu24");
        recipe.add("data", data).unwrap();
        recipe.id()
    }

    fn save(&self) {
        let Some(mut bytes) = self.cache.get_data() else { return };
        let stamp = Self::stamp(&bytes);
        bytes.extend_from_slice(stamp.as_bytes());
        if let Some(dir) = self.file.parent() && std::fs::create_dir_all(dir).is_ok() {
            let _ = gw_assets::cache::publish(&self.file, &bytes);
        }
    }
}
impl Drop for Driver {
    fn drop(&mut self) { self.save(); }
}

#[derive(Default)]
pub(crate) struct Cache {
    driver: Option<Arc<Driver>>,
    entries: VecDeque<Arc<Program>>,
    stats: LandscapeCacheStats,
    counts: Arc<Counts>,
}
/// Counted by the threads that make programs.
#[derive(Default)]
struct Counts {
    hits: AtomicU64,
    evictions: AtomicU64,
}
pub(crate) struct Program {
    driver: Option<Arc<Driver>>,
    source: Cow<'static, str>,
    items: Items,
    /// The whole text, checked when the landscape is made. A program is made from its own part.
    pub module: w::ShaderModule,
    counts: Arc<Counts>,
    variants: Mutex<Vec<(Key, w::RenderPipeline)>>,
}
#[derive(Clone, PartialEq)]
pub(crate) struct Key {
    pass: Option<String>,
    explicit: bool,
    vs: String,
    fs: Option<String>,
    vertex: Vec<(u64, w::VertexStepMode, Vec<w::VertexAttribute>)>,
    targets: Vec<Option<w::ColorTargetState>>,
    depth: Option<w::DepthStencilState>,
    msaa: w::MultisampleState,
    primitive: w::PrimitiveState,
}
impl Renderer {
    /// # Safety
    /// The directory must be a trusted, local, per-user cache. Driver blobs
    /// must never come from the release, a mod, or a downloaded asset.
    pub unsafe fn keep_landscape_programs(&self, dir: &std::path::Path) {
        if !self.device().features().contains(w::Features::PIPELINE_CACHE) { return; }
        let Some(key) = w::util::pipeline_cache_key(&self.info) else { return };
        let mut shared = self.landscape_cache.lock().unwrap_or_else(|e| e.into_inner());
        if shared.driver.is_some() { return; }
        let file = dir.join(format!("landscape-{key}.bin"));
        let bytes = std::fs::read(&file).ok();
        let data = bytes.as_deref().and_then(|bytes| {
            let (body, stamp) = bytes.split_at(bytes.len().checked_sub(64)?);
            (stamp == Driver::stamp(body).as_bytes()).then_some(body)
        });
        // SAFETY: local get_data output only. Reject corrupted files here.
        // wgpu validates the backend, device and driver and can start empty.
        let cache = unsafe { self.device().create_pipeline_cache(&w::PipelineCacheDescriptor {
            label: Some("Gamewright landscape"), data, fallback: true,
        }) };
        shared.driver = Some(Arc::new(Driver { file, cache }));
    }

    /// Checkpoint before a launcher worker goes on to less urgent work.
    pub fn save_landscape_programs(&self) {
        let driver = self.landscape_cache.lock().unwrap_or_else(|e| e.into_inner()).driver.clone();
        if let Some(driver) = driver { driver.save(); }
    }

    pub fn landscape_cache_stats(&self) -> LandscapeCacheStats {
        let c = self.landscape_cache.lock().unwrap_or_else(|e| e.into_inner());
        LandscapeCacheStats {
            modules: c.entries.len(),
            pipelines: c
                .entries
                .iter()
                .map(|p| p.variants.lock().unwrap().len())
                .sum(),
            source_bytes: c.entries.iter().map(|p| p.source.len()).sum(),
            pipeline_hits: c.counts.hits.load(Relaxed),
            evictions: c.stats.evictions + c.counts.evictions.load(Relaxed),
            ..c.stats
        }
    }
    /// Evict reusable handles. Existing landscapes keep their own references.
    pub fn clear_landscape_cache(&self) {
        self.landscape_cache.lock().unwrap_or_else(|e| e.into_inner()).entries.clear();
    }
    pub(crate) fn landscape_program(
        &self,
        desc: w::ShaderModuleDescriptor<'static>,
    ) -> Result<Arc<Program>, String> {
        let w::ShaderSource::Wgsl(source) = desc.source else {
            unreachable!()
        };
        let mut cache = self.landscape_cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = cache.entries.iter().position(|p| p.source == source) {
            let saved = cache.entries.remove(i).unwrap();
            cache.entries.push_front(saved.clone());
            cache.stats.module_hits += 1;
            return Ok(saved);
        }
        let d = self.device();
        let start = Instant::now();
        d.push_error_scope(w::ErrorFilter::Validation);
        let module = d.create_shader_module(w::ShaderModuleDescriptor {
            label: desc.label,
            source: w::ShaderSource::Wgsl(Cow::Borrowed(&source)),
        });
        if let Some(e) = pollster::block_on(d.pop_error_scope()) {
            return Err(e.to_string());
        }
        if trace() {
            eprintln!(
                "GW_PIPELINE module ms={:.1} source_bytes={}",
                start.elapsed().as_secs_f64() * 1000.,
                source.len()
            );
        }
        let program = Arc::new(Program {
            driver: cache.driver.clone(),
            items: Items::of(&source),
            source,
            module,
            counts: cache.counts.clone(),
            variants: Default::default(),
        });
        const MAX_SOURCE: usize = 4 * 1024 * 1024;
        if program.source.len() <= MAX_SOURCE {
            while cache.entries.len() >= 6 // A zone brings two, and so does a level.
                || cache.entries.iter().map(|p| p.source.len()).sum::<usize>()
                    > MAX_SOURCE - program.source.len()
            {
                cache.entries.pop_back();
                cache.stats.evictions += 1;
            }
            cache.entries.push_front(program.clone());
        }
        Ok(program)
    }
}
/// A program that is there, or that other threads are making.
pub(crate) enum Made {
    There(w::RenderPipeline),
    Soon(Soon<(u64, Key), w::RenderPipeline>),
}
/// Waits for the program, or for all of them.
pub(crate) trait Wait {
    type Made;
    fn made(self) -> Self::Made;
}
impl Wait for Made {
    type Made = w::RenderPipeline;
    fn made(self) -> w::RenderPipeline {
        match self {
            Self::There(p) => p,
            Self::Soon(p) => p.made(),
        }
    }
}
impl<T: Wait> Wait for Option<T> {
    type Made = Option<T::Made>;
    fn made(self) -> Self::Made {
        self.map(T::made)
    }
}
impl<T: Wait, const N: usize> Wait for [T; N] {
    type Made = [T::Made; N];
    fn made(self) -> Self::Made {
        self.map(T::made)
    }
}
/// A program that only saves time. The picture is the same without it, so nobody waits: another
/// thread makes it while the game already runs, and until then the caller draws without it.
pub(crate) struct Later(RefCell<Stage>);
enum Stage {
    /// Frames that asked for it so far.
    Asked(u32, Box<dyn FnOnce(&'static Line) -> Made + Send>),
    Making(Soon<(u64, Key), w::RenderPipeline>),
    There(w::RenderPipeline),
    /// The game goes on without it.
    Broken,
}
/// Frames drawn before the first is begun, so that it does not meet what the first frames load.
const SETTLED: u32 = 30;
impl From<Made> for Stage {
    fn from(made: Made) -> Self {
        match made {
            Made::There(p) => Self::There(p),
            Made::Soon(p) => Self::Making(p),
        }
    }
}
impl From<Made> for Later {
    /// One that is made while the game loads, like all others.
    fn from(made: Made) -> Self { Self(RefCell::new(made.into())) }
}
impl Wait for Later {
    type Made = Self;
    /// Waits only for one that is being made while the game loads.
    fn made(self) -> Self {
        Self(RefCell::new(match self.0.into_inner() {
            Stage::Making(p) => Stage::There(p.made()),
            other => other,
        }))
    }
}
impl Later {
    /// A required variant held until a draw actually uses it. Join the
    /// foreground queue, where identical descriptors are already serialised.
    pub(crate) fn required(&self) -> w::RenderPipeline {
        let mut stage = self.0.borrow_mut();
        if let Stage::There(p) = &*stage { return p.clone(); }
        let pipeline = match std::mem::replace(&mut *stage, Stage::Broken) {
            Stage::Asked(_, ask) => ask(&MAKING).made(),
            Stage::Making(p) => p.made(),
            _ => unreachable!("a required variant is never polled or discarded"),
        };
        *stage = Stage::There(pipeline.clone());
        pipeline
    }

    /// Ask once a frame. It never waits.
    pub(crate) fn get(&self) -> Option<w::RenderPipeline> {
        let mut stage = self.0.borrow_mut();
        match &mut *stage {
            Stage::Asked(frames, _) if *frames < SETTLED => *frames += 1,
            Stage::Asked(..) => Self::begin(&mut stage),
            Stage::Making(soon) => match soon.poll() {
                Some(Ok(p)) => *stage = Stage::There(p),
                Some(Err(_)) => {
                    eprintln!("A program that saves time could not be made. The game goes on without it.");
                    *stage = Stage::Broken;
                }
                None => {}
            },
            Stage::There(_) | Stage::Broken => {}
        }
        if let Stage::There(p) = &*stage { Some(p.clone()) } else { None }
    }
    /// Whether it may still come.
    pub(crate) fn pending(&self) -> bool {
        matches!(&*self.0.borrow(), Stage::Asked(..) | Stage::Making(_))
    }
    /// Whether any frame has asked for it.
    pub(crate) fn asked(&self) -> bool {
        !matches!(&*self.0.borrow(), Stage::Asked(0, _))
    }
    /// Make it now, or wait until it is made.
    pub(crate) fn finish(&self) {
        let mut stage = self.0.borrow_mut();
        Self::begin(&mut stage);
        *stage = match std::mem::replace(&mut *stage, Stage::Broken) {
            Stage::Making(p) => Stage::There(p.made()),
            other => other,
        };
    }
    fn begin(stage: &mut Stage) {
        *stage = match std::mem::replace(stage, Stage::Broken) {
            Stage::Asked(_, ask) => ask(&BEHIND).into(),
            other => other,
        };
    }
}
impl Key {
    fn of(d: &w::RenderPipelineDescriptor) -> Self {
        Self {
            pass: d.label.map(str::to_owned),
            explicit: d.layout.is_some(),
            vs: d.vertex.entry_point.unwrap().into(),
            fs: d
                .fragment
                .as_ref()
                .and_then(|f| f.entry_point)
                .map(str::to_owned),
            vertex: d
                .vertex
                .buffers
                .iter()
                .map(|b| (b.array_stride, b.step_mode, b.attributes.to_vec()))
                .collect(),
            targets: d
                .fragment
                .as_ref()
                .map_or_else(Vec::new, |f| f.targets.to_vec()),
            depth: d.depth_stencil.clone(),
            msaa: d.multisample,
            primitive: d.primitive,
        }
    }
}
impl Program {
    pub(crate) fn pipeline(self: &Arc<Self>, r: &Renderer, d: &w::RenderPipelineDescriptor) -> w::RenderPipeline {
        self.begin(r, d).made()
    }
    /// Have a program made while the caller goes on.
    pub(crate) fn begin(self: &Arc<Self>, r: &Renderer, d: &w::RenderPipelineDescriptor) -> Made {
        let key = Key::of(d);
        if let Some(there) = self.there(&key) {
            return Made::There(there);
        }
        // OpenGL has one context for all threads, and wgpu gives up on it after a second.
        if r.info.backend == w::Backend::Gl {
            let text = self.text(&key);
            return Made::There(self.make(r.device(), key, d.layout, text, Instant::now()));
        }
        self.ask(r, d, key)(&MAKING)
    }
    /// One that nobody waits for. Not for OpenGL, which cannot make it on another thread.
    pub(crate) fn later(self: &Arc<Self>, r: &Renderer, d: &w::RenderPipelineDescriptor) -> Later {
        let key = Key::of(d);
        Later(RefCell::new(match self.there(&key) {
            Some(there) => Stage::There(there),
            None => Stage::Asked(0, Box::new(self.ask(r, d, key))),
        }))
    }
    /// The part of the source this program needs. None for the whole of it.
    fn text(&self, key: &Key) -> Option<String> {
        let entries: Vec<&str> = [Some(key.vs.as_str()), key.fs.as_deref()].into_iter().flatten().collect();
        (!whole()).then(|| self.items.trim(&self.source, &entries)).flatten()
    }
    /// All it takes to have the program made, by the threads of either line.
    fn ask(
        self: &Arc<Self>, r: &Renderer, d: &w::RenderPipelineDescriptor, key: Key,
    ) -> impl FnOnce(&'static Line) -> Made + Send + use<> {
        let text = self.text(&key);
        let (device, layout) = (r.device().clone(), d.layout.cloned());
        let read = text.as_deref().unwrap_or(&self.source);
        // The text in short, to know the same program on another device.
        let id = {
            use std::hash::{DefaultHasher, Hash, Hasher};
            let mut h = DefaultHasher::new();
            read.hash(&mut h);
            h.finish()
        };
        let (program, size) = (self.clone(), read.len());
        move |line| {
            // Another landscape may have had it made since.
            if let Some(there) = program.there(&key) {
                return Made::There(there);
            }
            let asked = Instant::now();
            Made::Soon(line.add((id, key.clone()), size, move || {
                program.make(&device, key, layout.as_ref(), text, asked)
            }))
        }
    }
    fn there(&self, key: &Key) -> Option<w::RenderPipeline> {
        let variants = self.variants.lock().unwrap();
        let (_, pipeline) = variants.iter().find(|(k, _)| k == key)?;
        self.counts.hits.fetch_add(1, Relaxed);
        Some(pipeline.clone())
    }
    fn make(
        &self, device: &w::Device, key: Key, layout: Option<&w::PipelineLayout>, text: Option<String>, asked: Instant,
    ) -> w::RenderPipeline {
        // Asked for twice before it was there.
        if let Some(there) = self.there(&key) {
            return there;
        }
        let start = Instant::now();
        let read = text.as_ref().map_or(self.source.len(), String::len);
        let own = text.map(|text| {
            device.create_shader_module(w::ShaderModuleDescriptor {
                label: key.pass.as_deref(),
                source: w::ShaderSource::Wgsl(text.into()),
            })
        });
        let module = own.as_ref().unwrap_or(&self.module);
        let buffers: Vec<_> = key
            .vertex
            .iter()
            .map(|(array_stride, step_mode, attributes)| w::VertexBufferLayout {
                array_stride: *array_stride,
                step_mode: *step_mode,
                attributes,
            })
            .collect();
        let pipeline = device.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: key.pass.as_deref(),
            layout,
            vertex: w::VertexState {
                module,
                entry_point: Some(&key.vs),
                compilation_options: Default::default(),
                buffers: &buffers,
            },
            fragment: key.fs.as_deref().map(|fs| w::FragmentState {
                module,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets: &key.targets,
            }),
            primitive: key.primitive,
            depth_stencil: key.depth.clone(),
            multisample: key.msaa,
            multiview: None,
            cache: self.driver.as_ref().map(|driver| &driver.cache),
        });
        if trace() {
            eprintln!(
                "GW_PIPELINE pipeline ms={:.1} waited={:.1} vs={} fs={} pass={} msaa={} source_bytes={} thread={:?}",
                start.elapsed().as_secs_f64() * 1000.,
                (start - asked).as_secs_f64() * 1000.,
                key.vs,
                key.fs.as_deref().unwrap_or("-"),
                key.pass.as_deref().unwrap_or("-"),
                key.msaa.count,
                read,
                std::thread::current().name().unwrap_or("-"),
            );
        }
        let mut variants = self.variants.lock().unwrap();
        if variants.len() == 192 {
            variants.remove(0);
            self.counts.evictions.fetch_add(1, Relaxed);
        }
        variants.push((key, pipeline.clone()));
        pipeline
    }
}
