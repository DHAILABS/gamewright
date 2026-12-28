//! Startup checks and asynchronous worker/queue accounting. No blocking polls.
use super::*;
use serde_json::{json, Value};
use std::{
    cell::Cell,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, serde::Serialize)]
pub struct RenderPlan {
    pub backend: String,
    pub adapter: String,
    pub driver: String,
    pub max_side: u32,
    pub bc: bool,
    pub timestamps: bool,
    pub copy_timestamps: bool,
    pub compact: bool,
    pub lightweight: bool,
    pub extent: [u32; 2],
    pub target_floor_bytes: u64,
    pub reason: Option<String>,
}
impl RenderPlan {
    /// Minimum for simultaneous world colour/depth and directional/local maps.
    /// Caller-supplied cap excludes staging, game assets, HUD, MSAA and post.
    pub fn probe(
        a: &w::Adapter,
        requested: [u32; 2],
        compact: bool,
        cap: Option<u64>,
    ) -> Result<Self> {
        Self::for_tier(
            a,
            requested,
            if compact { Tier::Compact } else { Tier::Full },
            cap,
        )
    }
    pub fn for_tier(
        a: &w::Adapter,
        requested: [u32; 2],
        tier: Tier,
        cap: Option<u64>,
    ) -> Result<Self> {
        let info = a.get_info();
        let f = a.features();
        let max_side = a.limits().max_texture_dimension_2d.min(8192);
        for fmt in [COLOR, DEPTH] {
            anyhow::ensure!(
                a.get_texture_format_features(fmt).allowed_usages.contains(
                    w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING
                ),
                "missing world attachment {fmt:?}"
            );
        }
        let mut p = Self {
            backend: format!("{:?}", info.backend),
            adapter: info.name,
            driver: format!("{} {}", info.driver, info.driver_info),
            max_side,
            bc: f.contains(w::Features::TEXTURE_COMPRESSION_BC),
            timestamps: f.contains(w::Features::TIMESTAMP_QUERY),
            copy_timestamps: f.contains(w::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS),
            compact: tier == Tier::Compact,
            lightweight: tier == Tier::Lightweight,
            extent: requested,
            target_floor_bytes: 0,
            reason: None,
        };
        p.fit(cap)?;
        Ok(p)
    }
    fn fit(&mut self, cap: Option<u64>) -> Result<()> {
        let cap = cap.unwrap_or(u64::MAX);
        anyhow::ensure!(
            self.max_side > 0 && self.extent.iter().all(|&v| v > 0),
            "invalid render size"
        );
        while self.extent.iter().any(|&v| v > self.max_side) {
            self.extent = self.extent.map(|n| (n / 2).max(1));
            self.reason = Some("adapter texture limit".into());
        }
        if !self.compact && !self.lightweight && (self.max_side < 2048 || self.floor() > cap) {
            self.compact = true;
            self.reason = Some("full target floor exceeds limit".into());
        }
        while self.floor() > cap {
            anyhow::ensure!(self.extent != [1, 1], "no room for colour and depth");
            self.extent = self.extent.map(|v| (v / 2).max(1));
            self.reason = Some("world size reduced for target cap".into());
        }
        self.target_floor_bytes = self.floor();
        Ok(())
    }
    fn floor(&self) -> u64 {
        self.extent[0] as u64 * self.extent[1] as u64 * 8
            + if self.compact || self.lightweight {
                0
            } else {
                shadow_bytes()
            }
    }
    pub(super) fn retry(&mut self) {
        self.compact = true;
        self.lightweight = false;
        self.extent = self.extent.map(|n| (n / 2).max(1));
        self.reason = Some("retry after first allocation failure".into());
        self.target_floor_bytes = self.floor();
    }
}
pub(crate) fn shadow_bytes() -> u64 {
    4 * (3 * 2048 * 2048 + 6 * crate::lights::SHADOWED as u64 * 512 * 512)
}
#[derive(Default)]
pub(super) struct Completed {
    id: AtomicUsize,
    lag: AtomicUsize,
}
#[derive(Default)]
pub(crate) struct Metrics {
    pub(super) submitted: Cell<usize>,
    pub(super) done: Arc<Completed>,
    pub(super) submit_us: Cell<usize>,
    pub(super) upload_us: Cell<usize>,
    pub(super) upload_bytes: Cell<usize>,
    pub(super) calls: Cell<usize>,
    pub(crate) samples: Cell<usize>,
    pub(crate) skin_vertices: Cell<usize>,
    pub(crate) skin_skipped: Cell<usize>,
    pub(crate) display: Cell<[u32; 2]>,
    pub(crate) ui: Cell<[u32; 2]>,
    pub(crate) terrain: Cell<usize>,
    pub(crate) stream: Cell<usize>,
    pub(crate) shadows: Cell<usize>,
    /// Bytes of a place's models on the card, and of all of them.
    pub(crate) models: Cell<[u64; 2]>,
    pub(crate) explicit: bool,
    pub(crate) staged: Arc<AtomicUsize>,
    pub(crate) retired: Arc<AtomicUsize>,
}
fn micros(t: Instant) -> usize {
    t.elapsed().as_micros() as usize
}
/// The bytes of everything on the card, by the words its label begins with.
fn by_kind<'a>(all: impl Iterator<Item = (&'a str, u64)>) -> std::collections::BTreeMap<String, u64> {
    let mut sums = std::collections::BTreeMap::new();
    for (label, bytes) in all {
        let kind: Vec<_> = label.split_whitespace().take(3).take_while(|w| !w.contains(|c: char| c.is_ascii_digit())).collect();
        *sums.entry(kind.join(" ")).or_default() += bytes;
    }
    sums
}
impl Renderer {
    pub fn plan(&self) -> &RenderPlan {
        &self.plan
    }
    /// Explicit snapshot intended for loading screens and benchmarks. Allocator
    /// usage is reported separately from residency and includes internal buffers.
    pub fn memory_report(&self) -> Value {
        let allocator=self.device.generate_allocator_report().map(|a|json!({
            "live_bytes":a.total_allocated_bytes,"reserved_bytes":a.total_reserved_bytes,"allocations":a.allocations.len(),
            "by_kind":by_kind(a.allocations.iter().map(|a| (a.name.as_str(), a.size)))
        }));
        let m = &self.metrics;
        let size = self.extent();
        let p = crate::paint::tile_stats(self);
        json!({"unix_ms":SystemTime::now().duration_since(UNIX_EPOCH).ok().map(|d|d.as_millis()),
            "pid":std::process::id(),"plan":self.plan,"wgpu_allocator":allocator,
            "memory":platform_memory(&self.info),"card":super::card_room(&self.info).map(|r|json!({"budget_bytes":r.budget,"used_bytes":r.used})),
            "model_bytes":m.models.get()[0],"model_bytes_of":m.models.get()[1],"world":[size.width,size.height],"display":m.display.get(),"ui":m.ui.get(),
            "active_samples":m.samples.get(),"model_textures":p.resident,"texture_bytes":crate::paint::resident_tile_bytes(self),
            "peak_model_texture_bytes":crate::paint::peak_tile_bytes(self),
            "terrain_bytes":m.terrain.get(),"dynamic_buffer_bytes":m.stream.get(),"shadow_bytes":m.shadows.get(),
            "world_target_bytes":size.width as u64*size.height as u64*8,
            "queued_bytes":m.staged.load(Relaxed),"pending_free_bytes":m.retired.load(Relaxed)})
    }
    pub(crate) fn submit(&self, cmd: w::CommandBuffer) {
        let ahead = self.skinning.ahead.take();
        let send = || self.queue.submit(ahead.into_iter().chain([cmd]));
        if self.live.is_none() {
            crate::standing::driver("the drawing sent to the card", send);
            return;
        }
        let m = &self.metrics;
        let t = Instant::now();
        crate::standing::driver("the drawing sent to the card", send);
        m.submit_us.set(m.submit_us.get() + micros(t));
        let id = m.submitted.get() + 1;
        m.submitted.set(id);
        let done = m.done.clone();
        self.queue.on_submitted_work_done(move || {
            done.lag.store(micros(t), Relaxed);
            done.id.store(id, std::sync::atomic::Ordering::Release);
        });
    }
    pub(crate) fn upload(&self, n: usize, write: impl FnOnce()) {
        let m = &self.metrics;
        let t = self.live.is_some().then(Instant::now);
        write();
        if let Some(t) = t {
            m.upload_us.set(m.upload_us.get() + micros(t));
            m.upload_bytes.set(m.upload_bytes.get() + n);
            m.calls.set(m.calls.get() + 1);
        }
    }
    pub(crate) fn upload_buffer(&self, b: &w::Buffer, bytes: &[u8]) {
        self.upload_buffer_at(b, 0, bytes);
    }
    pub(crate) fn upload_buffer_at(&self, b: &w::Buffer, offset: u64, bytes: &[u8]) {
        if !self.metrics.explicit || bytes.len() < 65536 || self.live.is_none() {
            return self.upload(bytes.len(), || self.queue.write_buffer(b, offset, bytes));
        }
        use w::util::DeviceExt;
        let n = bytes.len();
        let mut staging = None;
        self.upload(n, || {
            staging = Some(
                self.device
                    .create_buffer_init(&w::util::BufferInitDescriptor {
                        label: Some("measured transfer"),
                        contents: bytes,
                        usage: w::BufferUsages::COPY_SRC,
                    }),
            )
        });
        let mut cmd = self.device.create_command_encoder(&Default::default());
        let timed = self.live.as_ref().unwrap().borrow();
        let pair = self
            .plan
            .copy_timestamps
            .then(|| timed.1.pass(GpuPass::Copy))
            .flatten();
        if let Some(t) = &pair {
            cmd.write_timestamp(t.query_set, t.beginning_of_pass_write_index.unwrap());
        }
        cmd.copy_buffer_to_buffer(&staging.unwrap(), 0, b, offset, n as u64);
        if let Some(t) = pair {
            cmd.write_timestamp(t.query_set, t.end_of_pass_write_index.unwrap());
        }
        let outstanding = self.metrics.staged.clone();
        outstanding.fetch_add(n, Relaxed);
        self.submit(cmd.finish());
        self.queue.on_submitted_work_done(move || {
            outstanding.fetch_sub(n, Relaxed);
        });
    }
    pub(crate) fn trace_metrics(&self, trace: &mut crate::timing::FrameTrace) {
        let m = &self.metrics;
        let e = self.extent();
        let [w, h] = m.ui.get();
        let done = m.done.id.load(std::sync::atomic::Ordering::Acquire);
        let [shadow, depth, colour] = crate::landscape::take_traced_work();
        for (k, v) in [
            ("model_shadow_draws", shadow[0] as usize),
            ("model_shadow_triangles", shadow[1] as usize),
            ("model_depth_draws", depth[0] as usize),
            ("model_depth_triangles", depth[1] as usize),
            ("model_colour_draws", colour[0] as usize),
            ("model_colour_triangles", colour[1] as usize),
            ("world_w", e.width as usize),
            ("world_h", e.height as usize),
            ("ui_w", w as usize),
            ("ui_h", h as usize),
            ("display_w", m.display.get()[0] as usize),
            ("display_h", m.display.get()[1] as usize),
            ("samples", m.samples.get()),
            ("compact", self.is_compact() as usize),
            ("lightweight", self.is_lightweight() as usize),
            ("terrain_bytes", m.terrain.get()),
            ("shadow_bytes", m.shadows.get()),
            ("dynamic_bytes", m.stream.get()),
            ("deformed_vertices", m.skin_vertices.take()),
            ("skip_skin", m.skin_skipped.take()),
            (
                "mask_fallbacks",
                crate::paint::mask_fallbacks(self) as usize,
            ),
            ("staged_bytes", m.staged.load(Relaxed)),
            ("retiring_bytes", m.retired.load(Relaxed)),
        ] {
            trace.counter(k, v)
        }
        if self.live.is_some() {
            trace.counter("submission_id", m.submitted.get());
            trace.counter("submit_us", m.submit_us.take());
            trace.counter("upload_us", m.upload_us.take());
            trace.counter("upload_bytes", m.upload_bytes.take());
            trace.counter("upload_calls", m.calls.take());
            if done != 0 {
                trace.counter("completed_id", done);
                trace.counter("completion_callback_us", m.done.lag.load(Relaxed));
            }
        }
        trace.adapter([self.info.vendor, self.info.device]);
        if trace.needs_graphics() {
            trace.graphics(self.memory_report());
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn platform_memory(_: &w::AdapterInfo) -> Value {
    Value::Null
}

// AMD exports adapter-wide capacity/usage and, on newer kernels, per-client
// resident pages. A capacity is not a current process budget. Never sum heaps.
#[cfg(target_os = "linux")]
fn platform_memory(info: &w::AdapterInfo) -> Value {
    use std::fs;
    let paths = fs::read_dir("/sys/class/drm")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("renderD"))
        .map(|e| e.path().join("device"))
        .filter(|p| {
            [("vendor", info.vendor), ("device", info.device)]
                .iter()
                .all(|(k, v)| {
                    fs::read_to_string(p.join(k)).ok().and_then(|s| {
                        u32::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok()
                    }) == Some(*v)
                })
        })
        .collect::<Vec<_>>();
    let [p] = paths.as_slice() else {
        return Value::Null;
    };
    let read = |name: &str| {
        fs::read_to_string(p.join(name))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
    };
    let pci = p
        .canonicalize()
        .ok()
        .and_then(|v| v.file_name().map(|n| n.to_string_lossy().into_owned()));
    let mut clients = std::collections::BTreeMap::new();
    for f in fs::read_dir("/proc/self/fdinfo")
        .into_iter()
        .flatten()
        .flatten()
    {
        let Ok(txt) = fs::read_to_string(f.path()) else {
            continue;
        };
        let get = |key: &str| {
            txt.lines()
                .filter_map(|s| s.split_once(':'))
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v.trim())
        };
        if pci.is_none() || get("drm-pdev") != pci.as_deref() {
            continue;
        }
        let Some(id) = get("drm-client-id") else {
            continue;
        };
        let bytes = |key: &str| {
            get(key)?
                .strip_suffix(" KiB")?
                .trim()
                .parse::<u64>()
                .ok()?
                .checked_mul(1024)
        };
        clients.insert(id.to_owned(),json!({"resident_vram":bytes("drm-resident-vram"),"resident_gtt":bytes("drm-resident-gtt"),
            "allocated_vram":bytes("drm-memory-vram"),"allocated_gtt":bytes("drm-memory-gtt")}));
    }
    json!({"source":"linux-drm","pci":pci,"adapter":{"vram_capacity":read("mem_info_vram_total"),"vram_used":read("mem_info_vram_used"),
        "gtt_capacity":read("mem_info_gtt_total"),"gtt_used":read("mem_info_gtt_used"),"local_budget":null,"shared_budget":null},
        "process_clients":clients})
}

#[test]
fn target_retry_is_bounded() {
    let r = Renderer::headless_compact().unwrap();
    let mut plan = r.plan().clone();
    plan.compact = false;
    plan.fit(Some(2_000_000)).unwrap();
    assert!(plan.compact && plan.target_floor_bytes <= 2_000_000);
    assert!(plan.fit(Some(7)).is_err());
    plan.retry();
    assert_eq!(plan.extent, [1, 1]);
    println!("{}", r.memory_report());
}

#[test]
fn explicit_copy_and_skin_queries_report_after_submission() {
    let mut r = Renderer::headless_compact().unwrap();
    if !r.enable_live_timing() || !r.plan().copy_timestamps {
        return;
    }
    r.metrics.explicit = true;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("live.jsonl");
    let mut trace = crate::timing::FrameTrace::open(&path, true).unwrap();
    let b = r.device.create_buffer(&w::BufferDescriptor {
        label: None,
        size: 65536,
        usage: w::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let target = r.device.create_texture(&w::TextureDescriptor {
        label: None,
        size: SIZE,
        mip_level_count: 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        format: COLOR,
        usage: w::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let msaa = Multisample::configured(r.device(), SIZE, false);
    for _ in 0..4 {
        let start = Instant::now();
        trace.begin(start);
        r.upload_buffer(&b, &[1u8; 65536]);
        let mut e = r.device.create_command_encoder(&Default::default());
        r.skin_pass(&mut e, |_| {});
        r.submit(e.finish());
        r.paint(Some(&target), &msaa, |_| {});
        // Drain deterministically only in this test. Live sampling always polls.
        r.device.poll(w::Maintain::Wait);
        r.trace_gpu(&mut trace);
        trace.presented([start, start, start, Instant::now()], SIZE, "test");
    }
    drop(trace);
    let report: Value = serde_json::from_str(
        std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .next()
            .unwrap(),
    )
    .unwrap();
    for key in ["gpu_copy_ms", "gpu_skin_ms"] {
        assert!(report[key]["samples"].as_u64().unwrap_or(0) > 0, "{report}");
    }
    assert_eq!(r.metrics.staged.load(Relaxed), 0);
}
