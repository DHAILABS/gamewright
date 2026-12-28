//! Native pipeline warm-up, driver cache and atomic scene replacement.
use super::*;
use std::{
    collections::VecDeque,
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
    thread::JoinHandle,
};

type Pipelines = Vec<w::RenderPipeline>;
#[derive(Default)]
struct State {
    device: Option<w::Device>,
    driver: Option<w::PipelineCache>,
    entries: VecDeque<(String, Pipelines)>,
    hits: u64,
    misses: u64,
}
/// Clone to share pipelines between loaders for a single device.
#[derive(Default, Clone)]
pub struct PipelineCache(Arc<Mutex<State>>);
impl PipelineCache {
    pub fn len(&self) -> usize {
        self.0.lock().unwrap().entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn hits_and_misses(&self) -> (u64, u64) {
        let s = self.0.lock().unwrap();
        (s.hits, s.misses)
    }
    /// Create an empty, exportable driver cache when supported.
    pub fn persistent(d: &w::Device) -> Self {
        // SAFETY: no external bytes are passed to the driver.
        unsafe { Self::restore(d, None) }
    }
    /// Restore bytes saved by this application. A driver mismatch falls back
    /// to a cold cache. Unsupported devices still use the in-memory LRU.
    ///
    /// # Safety
    /// Only pass unchanged output of `driver_data` from a trusted local store.
    /// Never use a game asset, network response or downloaded shader package.
    pub unsafe fn restore(d: &w::Device, data: Option<&[u8]>) -> Self {
        let driver = d.features().contains(w::Features::PIPELINE_CACHE).then(|| {
            // SAFETY: the caller guarantees provenance, wgpu verifies compatibility.
            unsafe {
                d.create_pipeline_cache(&w::PipelineCacheDescriptor {
                    label: Some("Gamewright cinema"),
                    data,
                    fallback: true,
                })
            }
        });
        Self(Arc::new(Mutex::new(State {
            driver,
            device: Some(d.clone()),
            ..Default::default()
        })))
    }
    pub fn driver_data(&self) -> Option<Vec<u8>> {
        self.0.lock().unwrap().driver.as_ref()?.get_data()
    }
    /// Write to a caller-owned cache directory using a device-specific key.
    pub fn save(&self, dir: &Path, info: &w::AdapterInfo) -> Result<Option<PathBuf>> {
        let Some(key) = w::util::pipeline_cache_key(info) else {
            return Ok(None);
        };
        let Some(bytes) = self.driver_data() else {
            return Ok(None);
        };
        fs::create_dir_all(dir)?;
        let dest = dir.join(format!("cinema-{key}.bin"));
        use std::io::Write;
        let tmp = dest.with_extension(format!("{}.tmp", std::process::id()));
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&tmp)?;
        let result = (|| -> std::io::Result<()> {
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp, &dest)
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result?;
        Ok(Some(dest))
    }
    pub fn prewarm(&self, d: &w::Device, plan: &Plan) -> Result<()> {
        self.warm(d, plan).map(drop)
    }
    pub(super) fn warm(&self, d: &w::Device, plan: &Plan) -> Result<Pipelines> {
        let mut s = self.0.lock().unwrap();
        ensure!(
            s.device.get_or_insert_with(|| d.clone()) == d,
            "cache belongs to another device"
        );
        if let Some(idx) = s.entries.iter().position(|e| e.0 == plan.code) {
            let item = s.entries.remove(idx).unwrap();
            let pipes = item.1.clone();
            s.entries.push_front(item);
            s.hits += 1;
            return Ok(pipes);
        }
        s.misses += 1;
        d.push_error_scope(w::ErrorFilter::Validation);
        let module = d.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("Cinema"),
            source: w::ShaderSource::Wgsl((&plan.code).into()),
        });
        let pipes: Vec<_> = plan
            .draws
            .iter()
            .map(|draw| pipeline(d, &module, draw, s.driver.as_ref()))
            .collect();
        if let Some(err) = pollster::block_on(d.pop_error_scope()) {
            anyhow::bail!("cinema pipeline validation failed: {err}");
        }
        s.entries.push_front((plan.code.clone(), pipes.clone()));
        s.entries.truncate(4);
        Ok(pipes)
    }
}

/// Drop a superseded request to discard its result. An error keeps the active scene intact.
pub struct Pending(Option<JoinHandle<Result<(Scene, SetReport)>>>, u64);
impl Pending {
    /// Call once per frame until this returns Some or an error.
    pub fn poll(&mut self, scene: &mut Scene, history: &mut History) -> Result<Option<SetReport>> {
        let task = self.0.as_ref().context("reload already consumed")?;
        if !task.is_finished() {
            return Ok(None);
        }
        let (new, report) = self
            .0
            .take()
            .unwrap()
            .join()
            .map_err(|_| anyhow::anyhow!("shader worker panicked"))??;
        ensure!(
            scene.revision.load(std::sync::atomic::Ordering::Acquire) == self.1,
            "superseded shader reload"
        );
        ensure!(
            new.geometry.vertex == scene.geometry.vertex
                && new.geometry.index == scene.geometry.index
                && new.extent == scene.extent,
            "reload superseded by different geometry or viewport"
        );
        *scene = new;
        history.reset();
        Ok(Some(report))
    }
}
impl Scene {
    /// Reuse the resident vertex/index buffers. File I/O, linking, pipeline
    /// compilation, texture uploads and bind group setup run on the worker.
    pub fn reload(
        &self,
        cache: &PipelineCache,
        file: PathBuf,
        quality: Quality,
    ) -> Result<Pending> {
        self.reload_with_effects(cache, file, quality, STANDARD_EFFECTS)
    }

    /// Reload the materials and a trusted game effect module together. Keep the
    /// current rendering intact if the new shader fails validation.
    pub fn reload_with_effects(
        &self,
        cache: &PipelineCache,
        file: PathBuf,
        quality: Quality,
        effects: &str,
    ) -> Result<Pending> {
        let effects = effects.to_owned();
        let generation = self
            .revision
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
            + 1;
        let revision = self.revision.clone();
        let d = self.device.clone();
        let q = self.queue.clone();
        let extent = self.extent;
        let geometry = self.geometry.clone();
        let cache = cache.clone();
        let task = std::thread::Builder::new()
            .name("cinema-reload".into())
            .spawn(move || {
                let recipe = Recipe::load(&file)?;
                let (plan, report) = recipe.compile_with_effects(quality, &effects)?;
                let root = file.parent().context("missing package root")?;
                let mut scene = Scene::bind(&d, &q, extent, geometry, &cache, &plan, root)?;
                scene.revision = revision;
                Ok((scene, report))
            })?;
        Ok(Pending(Some(task), generation))
    }
}
