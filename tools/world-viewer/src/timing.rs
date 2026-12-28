mod card;
mod offscreen;
pub use offscreen::GpuSample;
pub(crate) use offscreen::{CaptureTimer, GpuPass};
use crate::upload::Visible;
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::{Arc, OnceLock, atomic::{AtomicUsize, Ordering}, mpsc};
use wgpu as w;

#[derive(Serialize)]
pub struct Frame {
    pub loading: bool,
    pub route_s: f64,
    pub wall_ms: f64,
    pub cpu_submit_ms: f64,
    pub acquire_ms: f64,
    pub gpu_ms: Option<f64>,
    pub loaded_instances: usize,
    pub visible: Visible,
}

fn distribution(values: impl Iterator<Item = f64>) -> Value {
    let mut v: Vec<_> = values.collect();
    if v.is_empty() {
        return Value::Null;
    }
    v.sort_unstable_by(f64::total_cmp);
    let at = |p: usize| v[(v.len() * p).div_ceil(100) - 1];
    json!({"samples": v.len(), "p50": at(50), "p95": at(95), "p99": at(99), "max": at(100)})
}

pub fn summary(frames: &[Frame], loading: bool) -> Value {
    let phase = frames.iter().filter(|f| f.loading == loading);
    let n = phase.clone().count();
    let ms = phase.clone().map(|f| f.wall_ms).sum::<f64>();
    json!({
        "frames": n, "duration_ms": ms,
        "fps": (ms > 0.).then(|| n as f64 * 1000. / ms),
        "wall_ms": distribution(phase.clone().map(|f| f.wall_ms)),
        "cpu_submit_ms": distribution(phase.clone().map(|f| f.cpu_submit_ms)),
        "acquire_ms": distribution(phase.clone().map(|f| f.acquire_ms)),
        "gpu_ms": distribution(phase.clone().filter_map(|f| f.gpu_ms)),
        "above_50_ms": phase.clone().filter(|f| f.wall_ms > 50.).count(),
        "above_100_ms": phase.clone().filter(|f| f.wall_ms > 100.).count(),
    })
}

pub fn peak_rss_kib() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find_map(|s| s.strip_prefix("VmHWM:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

#[derive(Clone, Copy, Default, Serialize)]
pub(crate) struct GpuTimes {
    gpu_main_ms: Option<f64>,
    gpu_scene_ms: Option<f64>,
    gpu_water_ms: Option<f64>,
    gpu_models_ms: Option<f64>,
    gpu_terrain_ms: Option<f64>,
    gpu_visibility_ms: Option<f64>,
    gpu_scale_ms: Option<f64>,
    gpu_shadow_passes_skipped: Option<usize>,
    gpu_shadow_ms: Option<f64>,
    gpu_cascades_ms: Option<f64>,
    gpu_local_shadows_ms: Option<f64>,
    gpu_reflection_ms: Option<f64>,
    gpu_post_ms: Option<f64>,
    gpu_hud_ms: Option<f64>,
    gpu_skin_ms: Option<f64>,
    gpu_copy_ms: Option<f64>,
}
impl GpuTimes {
    /// Main spans scene through upscale. Shadows and reflection precede it.
    pub(crate) fn cost(self) -> Option<f32> {
        let total = self.gpu_main_ms?
            + self.gpu_shadow_ms.unwrap_or_default()
            + self.gpu_cascades_ms.unwrap_or_default()
            + self.gpu_local_shadows_ms.unwrap_or_default()
            + self.gpu_reflection_ms.unwrap_or_default();
        (total.is_finite() && total > 0.).then_some((total / 1000.) as f32)
    }
    fn decode(ticks: &[u64], passes: &[GpuPass], period: f64) -> Self {
        let sample = GpuSample::decode(ticks, period, passes);
        let sum = |kind| {
            let mut total = None;
            for (i,&p) in passes.iter().enumerate() {
                if p == kind {
                    let delta=ticks.get(i*2+1)?.checked_sub(*ticks.get(i*2)?)?;
                    total=Some(total.unwrap_or(0.)+delta as f64*period);
                }
            }
            total
        };
        let scale = passes.iter().position(|p| *p == GpuPass::Scale);
        let through_scale = |first: Option<usize>| {
            let end = *ticks.get(2 * scale? + 1)?;
            end.checked_sub(*ticks.get(2 * first?)?)
                .filter(|d| *d > 0)
                .map(|d| d as f64 * period)
        };
        Self {
            // Preserve the existing interval from main scene start through
            // scale, excluding shadow maps and the planar reflection.
            gpu_main_ms: through_scale(GpuPass::scene_index(passes)),
            gpu_scene_ms: sample.scene_ms,
            gpu_water_ms: sample.water_ms,
            gpu_models_ms: sample.models_ms,
            gpu_terrain_ms: sample.terrain_ms,
            gpu_visibility_ms: sample.visibility_ms,
            gpu_scale_ms: through_scale(scale),
            gpu_shadow_passes_skipped: Some(sample.shadow_passes_skipped),
            gpu_shadow_ms: sample.shadow_ms,
            gpu_cascades_ms: sample.cascades_ms,
            gpu_local_shadows_ms: sample.local_shadows_ms,
            gpu_reflection_ms: sample.reflection_ms,
            gpu_post_ms: sample.post_ms,
            gpu_hud_ms: sample.hud_ms,
            gpu_skin_ms: sum(GpuPass::Skin),
            gpu_copy_ms: sum(GpuPass::Copy),
        }
    }
}

const LIVE_PASSES: usize = offscreen::PASSES + 33;
const LIVE_QUERIES: usize = 2 * LIVE_PASSES;
type Readback = (usize, w::Buffer, bool, Vec<GpuPass>);

// Each pending map owns its buffer and the matching list of passes. Recycle
// both after the asynchronous read completes. Skip draws when all are busy.
pub struct Timer {
    latest: Option<(usize, GpuTimes)>,
    deferred: std::collections::VecDeque<(usize, GpuTimes)>,
    query: w::QuerySet,
    resolve: w::Buffer,
    free: Vec<(w::Buffer, std::cell::RefCell<Vec<GpuPass>>)>,
    tx: mpsc::Sender<Readback>,
    rx: mpsc::Receiver<Readback>,
    ms_per_tick: f64,
}

impl Timer {
    pub fn new(device: &w::Device, queue: &w::Queue) -> Self {
        let query = device.create_query_set(&w::QuerySetDescriptor {
            label: None,
            ty: w::QueryType::Timestamp,
            count: LIVE_QUERIES as u32,
        });
        let make = |usage| {
            device.create_buffer(&w::BufferDescriptor {
                label: None,
                size: (LIVE_QUERIES * 8) as u64,
                usage,
                mapped_at_creation: false,
            })
        };
        let resolve = make(w::BufferUsages::QUERY_RESOLVE | w::BufferUsages::COPY_SRC);
        let free = (0..8)
            .map(|_| {
                let b = make(w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ);
                (b, std::cell::RefCell::new(Vec::with_capacity(LIVE_PASSES)))
            })
            .collect();
        let (tx, rx) = mpsc::channel();
        Self {
            query,
            resolve,
            free,
            tx,
            rx,
            latest: None,
            deferred: Default::default(),
            ms_per_tick: queue.get_timestamp_period() as f64 / 1e6,
        }
    }

    pub fn writes(&self, first: bool) -> Option<w::RenderPassTimestampWrites<'_>> {
        self.pass(if first { GpuPass::Scene } else { GpuPass::Scale })
    }

    pub(crate) fn pass(&self, kind: GpuPass) -> Option<w::RenderPassTimestampWrites<'_>> {
        let (_, passes) = self.free.last()?;
        let mut passes = passes.borrow_mut();
        if passes.len() >= LIVE_PASSES {
            return None;
        }
        Some(offscreen::pass_writes(&self.query, &mut passes, kind))
    }

    pub fn resolve(&self, encoder: &mut w::CommandEncoder) {
        if let Some((b, passes)) = self.free.last() {
            let count = 2 * passes.borrow().len() as u32;
            if count == 0 {
                return;
            }
            encoder.resolve_query_set(&self.query, 0..count, &self.resolve, 0);
            encoder.copy_buffer_to_buffer(&self.resolve, 0, b, 0, u64::from(count) * 8);
        }
    }

    pub fn submitted(&mut self, frame: usize) {
        if let Some((b, passes)) = self.free.pop() {
            let passes = passes.into_inner();
            let tx = self.tx.clone();
            b.clone()
                .slice(..)
                .map_async(w::MapMode::Read, move |result| {
                    let _ = tx.send((frame, b, result.is_ok(), passes));
                });
        }
    }

    pub fn collect(&mut self, frames: &mut [Frame]) {
        self.drain(|i, ms| frames[i].gpu_ms = ms.gpu_main_ms)
    }
    pub(crate) fn pressure(&mut self, draw: usize) -> Option<GpuTimes> {
        // Preserve results for an optional trace reader on the same device.
        let mut pending = std::mem::take(&mut self.deferred);
        self.drain(|i, t| {
            if pending.len() == 8 {
                pending.pop_front();
            }
            pending.push_back((i, t));
        });
        self.deferred = pending;
        self.latest
            .filter(|(id, _)| draw.wrapping_sub(*id) <= 6)
            .map(|(_, v)| v)
    }
    fn drain(&mut self, mut receive: impl FnMut(usize, GpuTimes)) {
        for (i, b, ok, mut passes) in self.rx.try_iter() {
            if ok {
                let ticks: [u64; LIVE_QUERIES] =
                    bytemuck::pod_read_unaligned(&b.slice(..).get_mapped_range());
                b.unmap();
                let v = GpuTimes::decode(&ticks, &passes, self.ms_per_tick);
                if self.latest.is_none_or(|(id, _)| i > id) {
                    self.latest = Some((i, v));
                }
                receive(i, v);
            }
            passes.clear();
            self.free.push((b, std::cell::RefCell::new(passes)));
        }
    }
}

/// Opt-in presentation intervals. Batch disk writes and avoid GPU synchronization.
#[derive(Default, Serialize)]
struct Detail {
    #[serde(skip_serializing_if = "Option::is_none")]
    stages_ms: Option<Vec<(&'static str, f64)>>,
    draw_id: Option<usize>,
    #[serde(flatten)]
    gpu: GpuTimes,
    counters: std::collections::BTreeMap<&'static str, usize>,
}
#[derive(Default)]
struct Stages {
    graphics: Option<Value>,
    adapter: Option<card::Adapter>,
    first: Option<InitialDraw>,
    current_draw: Option<usize>,
    current_gpu: GpuTimes,
    details: Vec<Detail>,
    mark: Option<std::time::Instant>,
    current: Vec<(&'static str, f64)>,
    worst: Vec<(&'static str, f64)>,
    worst_index: usize,
    /// Every stage of every frame of the group.
    spent: std::collections::BTreeMap<&'static str, Vec<f64>>,
    counters: std::collections::BTreeMap<&'static str, usize>,
    peaks: std::collections::BTreeMap<&'static str, usize>,
    totals: std::collections::BTreeMap<&'static str, usize>,
}
#[derive(Serialize)]
struct InitialDraw {
    mode: String,
    width: u32,
    height: u32,
    update_ms: f64,
    acquire_ms: f64,
    draw_ms: f64,
    present_ms: f64,
    total_ms: f64,
    detail: Detail,
}
pub struct FrameTrace {
    timeline: bool,
    stages: Stages,
    output: TraceWriter,
    previous: Option<std::time::Instant>,
    group: Option<(w::Extent3d, String)>,
    samples: Vec<[f64; 5]>,
    latest_input: Option<std::time::Instant>,
    input_ms: Vec<f64>,
}
impl FrameTrace {
    pub(crate) fn needs_graphics(&self)->bool {self.stages.graphics.is_none()}
    pub(crate) fn graphics(&mut self,value:Value) {self.stages.graphics=Some(value);}
    /// Whose clock, load and heat the rows carry.
    pub(crate) fn adapter(&mut self, adapter: card::Adapter) { self.stages.adapter = Some(adapter); }
    pub fn from_env() -> std::io::Result<Option<Self>> {
        let Some(path) = std::env::var_os("GW_FRAME_TRACE") else {
            return Ok(None);
        };
        let timeline = std::env::var("GW_FRAME_TIMELINE").as_deref() == Ok("1");
        match LIVE_TRACE.get() {
            Some(sink) => Ok(Some(Self::with_writer(TraceWriter::attached(sink.clone()), timeline))),
            None => Self::open(path, timeline).map(Some),
        }
    }
    /// Append live JSONL groups to a file. Enable timeline to retain each
    /// interval, including those that fall outside the hitch windows.
    pub fn open(path: impl AsRef<std::path::Path>, timeline: bool) -> std::io::Result<Self> {
        Ok(Self::with_writer(TraceWriter::file(path)?, timeline))
    }

    fn with_writer(output: TraceWriter, timeline: bool) -> Self {
        Self {
            stages: Stages::default(),
            timeline,
            output,
            latest_input: None,
            input_ms: vec![],
            previous: None,
            group: None,
            samples: Vec::with_capacity(120),
        }
    }
    /// Call once before a measured update. Discard unfinished stages from
    /// dropped frames so they never leak into the next frame.
    pub fn begin(&mut self, start: std::time::Instant) {
        self.stages.current_draw = None;
        self.stages.current_gpu = GpuTimes::default();
        self.stages.counters.clear();
        self.stages.mark = Some(start);
        self.stages.current.clear();
    }
    /// Associate nonblocking GPU results with the draw that issued them.
    /// A late callback from an already published group is ignored.
    pub(crate) fn gpu(&mut self, id: usize, timer: &mut Timer) {
        self.stages.current_draw = Some(id);
        for (draw, ms) in timer.deferred.drain(..) {
            self.receive_gpu(draw, ms);
        }
        timer.drain(|draw, ms| self.receive_gpu(draw, ms));
    }
    fn receive_gpu(&mut self, id: usize, ms: GpuTimes) {
        if self.stages.current_draw == Some(id) {
            self.stages.current_gpu = ms;
        } else if let Some(initial) = &mut self.stages.first
            && initial.detail.draw_id == Some(id)
        {
            initial.detail.gpu = ms;
        } else if let Some(row) = self
            .stages
            .details
            .iter_mut()
            .rev()
            .find(|r| r.draw_id == Some(id))
        {
            row.gpu = ms;
        }
    }
    /// Record the current frame value. Each group reports totals and peaks.
    pub fn counter(&mut self, name: &'static str, value: usize) {
        self.stages.counters.insert(name, value);
    }
    /// Record CPU time since the previous stage. Static names keep user data out.
    pub fn stage(&mut self, name: &'static str) {
        let now = std::time::Instant::now();
        if let Some(start) = self.stages.mark.replace(now) {
            self.stages.current.push((
                name,
                now.saturating_duration_since(start).as_secs_f64() * 1000.,
            ));
        }
    }
    pub fn current_stages(&self) -> &[(&'static str, f64)] {
        &self.stages.current
    }

    /// Latest input incorporated into this frame. Measures CPU latency to
    /// the present call, excluding OS input delivery, GPU queuing and scanout.
    pub fn input(&mut self) {
        self.latest_input = Some(std::time::Instant::now());
    }
    /// Times are frame start, start of acquisition, start of drawing, and start of presentation.
    pub fn presented(&mut self, marks: [std::time::Instant; 4], extent: w::Extent3d, mode: &str) {
        let [start, acquire, draw, present] = marks;
        let now = std::time::Instant::now();
        if self
            .group
            .as_ref()
            .is_none_or(|(size, name)| *size != extent || name != mode)
        {
            self.flush();
            self.group = Some((extent, mode.into()));
        }
        let input = self.latest_input.take();
        let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.;
        let Some(last) = self.previous.replace(now) else {
            // No preceding present exists. Keep startup costs separate from
            // steady presentation intervals and accept the delayed GPU result.
            self.stages.first = Some(InitialDraw {
                mode: mode.into(),
                width: extent.width,
                height: extent.height,
                update_ms: ms(acquire - start),
                acquire_ms: ms(draw - acquire),
                draw_ms: ms(present - draw),
                present_ms: ms(now - present),
                total_ms: ms(now - start),
                detail: Detail {
                    stages_ms: self.timeline.then(|| self.stages.current.clone()),
                    draw_id: self.stages.current_draw,
                    gpu: self.stages.current_gpu,
                    counters: self.stages.counters.clone(),
                },
            });
            return;
        };
        if let Some(input) = input {
            self.input_ms
                .push(ms(present.saturating_duration_since(input)));
        }
        for (&name, &value) in &self.stages.counters {
            let peak = self.stages.peaks.entry(name).or_default();
            *peak = (*peak).max(value);
            *self.stages.totals.entry(name).or_default() += value;
        }
        let frame_ms = ms(now - last);
        if self.samples.is_empty() || frame_ms > self.samples[self.stages.worst_index][0] {
            self.stages.worst_index = self.samples.len();
            self.stages.worst.clone_from(&self.stages.current);
        }
        let stages_ms = self.timeline.then(|| self.stages.current.clone());
        for (name, ms) in self.stages.current.drain(..) {
            self.stages.spent.entry(name).or_default().push(ms);
        }
        self.stages.mark = None;
        self.stages.details.push(Detail {
            stages_ms,
            draw_id: self.stages.current_draw,
            gpu: self.stages.current_gpu,
            counters: self.stages.counters.clone(),
        });
        self.samples.push([
            frame_ms,
            ms(acquire - start),
            ms(draw - acquire),
            ms(present - draw),
            ms(now - present),
        ]);
        if self.samples.len() >= 120 {
            self.flush();
        }
    }
    /// Finish a span before suspending the window. Exclude unfocused time
    /// from the next interval, without resetting the GPU draw counter.
    pub fn suspend(&mut self) {
        self.flush();
        self.previous = None;
        self.latest_input = None;
        self.stages.first = None;
    }
    fn flush(&mut self) {
        let Some((extent, mode)) = &self.group else {
            return;
        };
        if self.samples.is_empty() {
            return;
        }
        // On a resize or mode change, the next draw's marks are already
        // live. Transfer only completed intervals to the writer.
        let stages = &mut self.stages;
        let batch = TraceBatch {
            timeline: self.timeline,
            extent: *extent,
            mode: mode.clone(),
            samples: std::mem::replace(&mut self.samples, Vec::with_capacity(120)),
            input_ms: std::mem::take(&mut self.input_ms),
            stages: Stages {
                graphics: stages.graphics.take(),
                adapter: stages.adapter,
                first: stages.first.take(),
                details: std::mem::take(&mut stages.details),
                worst: std::mem::take(&mut stages.worst),
                spent: std::mem::take(&mut stages.spent),
                worst_index: stages.worst_index,
                peaks: std::mem::take(&mut stages.peaks),
                totals: std::mem::take(&mut stages.totals),
                ..Default::default()
            },
        };
        self.output.enqueue(batch);
    }
}

struct TraceBatch {
    timeline: bool,
    extent: w::Extent3d,
    mode: String,
    samples: Vec<[f64; 5]>,
    input_ms: Vec<f64>,
    stages: Stages,
}
impl TraceBatch {
    fn report(mut self) -> Value {
        let extent = self.extent;
        let mode = &self.mode;
        let measure = |i: usize| distribution(self.samples.iter().map(|x| x[i]));
        let [frame, update, acquire, draw, present] = self.samples[self.stages.worst_index];
        // Include three preceding intervals to show work queued ahead of a
        // presentation stall. Overlapping windows share a single row.
        let interval = |(i, [frame, update, acquire, draw, present]): (usize, &[f64; 5])| {
            json!({
                "index":i,"frame_ms":frame,"update_ms":update,"acquire_ms":acquire,
                "draw_ms":draw,"present_ms":present,"detail":self.stages.details[i]
            })
        };
        let hitches: Vec<_> = self
            .samples
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                let lo = i.saturating_sub(1);
                let end = (*i + 4).min(self.samples.len());
                self.samples[lo..end].iter().any(|sample| sample[0] > 20.)
            })
            .map(interval)
            .collect();
        let timeline = self.timeline.then(|| {
            self.samples
                .iter()
                .enumerate()
                .map(interval)
                .collect::<Vec<_>>()
        });
        json!({
            "timeline":timeline,
            "cpu_stages_ms":self.stages.spent.iter().map(|(name,ms)|(name.to_string(),distribution(ms.iter().copied()))).collect::<serde_json::Map<_,_>>(),
            "graphics":self.stages.graphics,
            "gpu_skin_ms":distribution(self.stages.details.iter().filter_map(|r|r.gpu.gpu_skin_ms)),
            "gpu_copy_ms":distribution(self.stages.details.iter().filter_map(|r|r.gpu.gpu_copy_ms)),
            "first_draw":self.stages.first.take(),
            "hitch_context":hitches,
            "gpu_main_ms":distribution(self.stages.details.iter().filter_map(|r|r.gpu.gpu_main_ms)),
            "gpu_scene_ms":distribution(self.stages.details.iter().filter_map(|r|r.gpu.gpu_scene_ms)),
            "gpu_water_ms":distribution(self.stages.details.iter().filter_map(|r|r.gpu.gpu_water_ms)),
            "gpu_models_ms":distribution(self.stages.details.iter().filter_map(|r|r.gpu.gpu_models_ms)),
            "gpu_terrain_ms":distribution(self.stages.details.iter().filter_map(|r|r.gpu.gpu_terrain_ms)),
            "gpu_visibility_ms":distribution(self.stages.details.iter().filter_map(|r|r.gpu.gpu_visibility_ms)),
            "gpu_scale_ms":distribution(self.stages.details.iter().filter_map(|r|r.gpu.gpu_scale_ms)),
            "gpu_shadow_ms":distribution(self.stages.details.iter().filter_map(|r|r.gpu.gpu_shadow_ms)),
            "gpu_cascades_ms":distribution(self.stages.details.iter().filter_map(|r|r.gpu.gpu_cascades_ms)),
            "gpu_local_shadows_ms":distribution(self.stages.details.iter().filter_map(|r|r.gpu.gpu_local_shadows_ms)),
            "gpu_reflection_ms":distribution(self.stages.details.iter().filter_map(|r|r.gpu.gpu_reflection_ms)),
            "gpu_post_ms":distribution(self.stages.details.iter().filter_map(|r|r.gpu.gpu_post_ms)),
            "gpu_hud_ms":distribution(self.stages.details.iter().filter_map(|r|r.gpu.gpu_hud_ms)),
            "peaks":self.stages.peaks, "totals":self.stages.totals,
            "slowest":{"detail":self.stages.details[self.stages.worst_index],"index":self.stages.worst_index,"frame_ms":frame,"update_ms":update,
                "acquire_ms":acquire,"draw_ms":draw,"present_ms":present,
                "between_ms":(frame-update-acquire-draw-present).max(0.),
                "stages_ms":self.stages.worst},
            "mode":mode,"width":extent.width,"height":extent.height,
            "peak_rss_kib": peak_rss_kib(),
            "frame_ms":measure(0),"update_ms":measure(1),"acquire_ms":measure(2),
            "input_to_present_call_ms":distribution(self.input_ms.iter().copied()),
            "draw_ms":measure(3),"present_ms":measure(4),
            "over_20ms":self.samples.iter().filter(|s|s[0]>20.).count(),
            "fps":1000.*self.samples.len() as f64/self.samples.iter().map(|s|s[0]).sum::<f64>()
        })
    }
}

// Backpressure must never stall presentation. If the queue fills, retain the
// newest overflow and account for any displaced intervals in the next row.
enum TraceRow {
    Frames(usize, Box<TraceBatch>),
    Event(Value),
    Finish,
}

#[derive(Clone)]
struct TraceSink {
    sender: mpsc::Sender<TraceRow>,
    queued_frames: Arc<AtomicUsize>,
}

static LIVE_TRACE: OnceLock<TraceSink> = OnceLock::new();

/// Keep the live frame writer open across screens and renderer lifetimes.
pub struct LiveTrace {
    _writer: TraceWriter,
}
impl LiveTrace {
    pub fn from_env() -> std::io::Result<Option<Self>> {
        let Some(path) = std::env::var_os("GW_FRAME_TRACE") else { return Ok(None) };
        let writer = TraceWriter::file(path)?;
        let _ = LIVE_TRACE.set(writer.sink.clone());
        Ok(Some(Self { _writer: writer }))
    }

    /// Unbatched markers use the same writer and never compete for the frame batch budget.
    pub fn event(row: Value) {
        if let Some(sink) = LIVE_TRACE.get() {
            let _ = sink.sender.send(TraceRow::Event(row));
        }
    }
}

struct TraceWriter {
    sink: TraceSink,
    thread: Option<std::thread::JoinHandle<()>>,
    pending: Option<(usize, Box<TraceBatch>)>,
}
impl TraceWriter {
    fn file(path: impl AsRef<std::path::Path>) -> std::io::Result<Self> {
        Self::new(std::fs::OpenOptions::new().create(true).append(true).open(path)?)
    }

    fn new(mut output: impl std::io::Write + Send + 'static) -> std::io::Result<Self> {
        let (sender, receiver) = mpsc::channel();
        let queued_frames = Arc::new(AtomicUsize::new(0));
        let frame_budget = queued_frames.clone();
        let thread = std::thread::Builder::new()
            .name("frame-trace".into())
            .spawn(move || {
                let mut card = card::Card::default();
                for row in receiver {
                    let report = match row {
                        TraceRow::Finish => break,
                        TraceRow::Event(row) => row,
                        TraceRow::Frames(lost, batch) => {
                            frame_budget.fetch_sub(1, Ordering::Relaxed);
                            let adapter = batch.stages.adapter;
                            let mut report = batch.report();
                            report["card"] = card.read(adapter);
                            if lost > 0 {
                                report["lost_intervals_before"] = json!(lost);
                            }
                            report
                        }
                    };
                    let mut line = report.to_string();
                    line.push('\n');
                    if let Err(e) = output.write_all(line.as_bytes()) {
                        eprintln!("Frame trace write failed {e}");
                        break;
                    }
                }
            })?;
        Ok(Self { sink: TraceSink { sender, queued_frames }, thread: Some(thread), pending: None })
    }

    fn attached(sink: TraceSink) -> Self {
        Self { sink, thread: None, pending: None }
    }

    fn offer(&self, row: (usize, Box<TraceBatch>)) -> Option<(usize, Box<TraceBatch>)> {
        let budget = &self.sink.queued_frames;
        #[allow(deprecated)] // Newer Rust calls it try_update.
        let full = budget.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < 4).then(|| n + 1)).is_err();
        if full {
            return Some(row);
        }
        if self.sink.sender.send(TraceRow::Frames(row.0, row.1)).is_err() {
            budget.fetch_sub(1, Ordering::Relaxed);
        }
        None
    }

    fn enqueue(&mut self, batch: TraceBatch) {
        if let Some(pending) = self.pending.take()
            && let Some((lost, old)) = self.offer(pending)
        {
            self.pending = Some((lost + old.samples.len(), Box::new(batch)));
            return;
        }
        self.pending = self.offer((0, Box::new(batch)));
    }
}
impl Drop for TraceWriter {
    fn drop(&mut self) {
        if let Some((lost, last)) = self.pending.take() {
            self.sink.queued_frames.fetch_add(1, Ordering::Relaxed);
            let _ = self.sink.sender.send(TraceRow::Frames(lost, last));
        }
        if let Some(thread) = self.thread.take() {
            let _ = self.sink.sender.send(TraceRow::Finish);
            if thread.join().is_err() {
                eprintln!("Frame trace writer panicked");
            }
        }
    }
}
impl Drop for FrameTrace {
    fn drop(&mut self) {
        self.flush()
    }
}
#[test]
fn trace_separates_resizes_and_modes() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let mut trace = FrameTrace {
        stages: Stages::default(),
        timeline: true,
        output: TraceWriter::new(file.reopen().unwrap()).unwrap(),
        latest_input: None,
        input_ms: vec![],
        previous: None,
        group: None,
        samples: vec![],
    };
    for (index, mode) in ["walk", "walk", "build", "build"].into_iter().enumerate() {
        trace.begin(std::time::Instant::now());
        trace.stages.current_draw = Some(9 + index);
        trace.counter("uploads", if mode == "walk" { 3 } else { 1 });
        trace.stage(if mode == "walk" { "motion" } else { "grid" });
        if mode == "build" {
            trace.previous = Some(std::time::Instant::now() - std::time::Duration::from_millis(22));
        }
        trace.presented([std::time::Instant::now(); 4], crate::renderer::SIZE, mode);
        use GpuPass::*;
        trace.receive_gpu(11, GpuTimes::decode(
            &[0, 2, 3, 9, 10, 12, 13, 15, 15, 19, 20, 26, 27, 27, 27, 29],
            &[Mirror, Shadow, Cascade, Cascade, Local, Scene, Hud, Scale],
            0.5,
        ));
        trace.receive_gpu(9, GpuTimes::decode(&[1, 90, 92, 100], &[Scene, Scale], 1.));
    }
    drop(trace);
    let reports: Vec<Value> = std::fs::read_to_string(file.path())
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(reports[1]["timeline"].as_array().unwrap().len(), 2);
    assert_eq!(reports[1]["timeline"][0]["detail"]["gpu_main_ms"], 4.5);
    assert_eq!(
        reports[1]["timeline"][1]["detail"]["stages_ms"][0][0],
        "grid"
    );
    assert_eq!(reports[0]["first_draw"]["detail"]["gpu_main_ms"], 99.);
    assert_eq!(reports[0]["first_draw"]["detail"]["counters"]["uploads"], 3);
    assert!(reports[1]["first_draw"].is_null());
    assert_eq!(reports[0]["totals"]["uploads"], 3);
    assert_eq!(reports[1]["peaks"]["uploads"], 1);
    assert_eq!(reports[1]["totals"]["uploads"], 2);
    assert_eq!(reports[0]["mode"], "walk");
    assert_eq!(reports[0]["frame_ms"]["samples"], 1);
    assert_eq!(reports[0]["slowest"]["stages_ms"][0][0], "motion");
    assert_eq!(reports[1]["slowest"]["stages_ms"][0][0], "grid");
    assert_eq!(reports[1]["mode"], "build");
    assert_eq!(reports[1]["hitch_context"].as_array().unwrap().len(), 2);
    assert_eq!(reports[1]["hitch_context"][0]["detail"]["gpu_main_ms"], 4.5);
    assert_eq!(reports[1]["gpu_main_ms"]["samples"], 1);
    assert_eq!(reports[1]["gpu_scene_ms"]["p95"], 3.);
    assert_eq!(reports[1]["gpu_scale_ms"]["p95"], 1.);
    assert_eq!(reports[1]["gpu_shadow_ms"]["p95"], 3.);
    assert_eq!(reports[1]["gpu_cascades_ms"]["p95"], 2.);
    assert_eq!(reports[1]["gpu_local_shadows_ms"]["p95"], 2.);
    assert_eq!(reports[1]["gpu_reflection_ms"]["p95"], 1.);
    assert_eq!(reports[1]["gpu_post_ms"]["p95"], 0.5);
    assert_eq!(reports[1]["gpu_hud_ms"]["p95"], 0.);
    assert!(reports[0]["first_draw"]["detail"]["gpu_post_ms"].is_null());
    assert!(reports[0]["first_draw"]["detail"]["gpu_shadow_ms"].is_null());
    assert_eq!(reports[1]["frame_ms"]["samples"], 2);
}

#[test]
fn trace_writer_counts_displaced_intervals_and_drains_on_exit() {
    struct Blocked {
        ready: mpsc::Sender<()>,
        release: mpsc::Receiver<()>,
        rows: mpsc::Sender<Value>,
        first: bool,
    }
    impl std::io::Write for Blocked {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if self.first {
                self.first = false;
                self.ready.send(()).unwrap();
                self.release
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap();
            }
            self.rows
                .send(serde_json::from_slice(bytes).unwrap())
                .unwrap();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let (ready, waiting) = mpsc::channel();
    let (go, release) = mpsc::channel();
    let (rows, read) = mpsc::channel();
    let mut writer = TraceWriter::new(Blocked {
        ready,
        release,
        rows,
        first: true,
    })
    .unwrap();
    let batch = |n: usize| TraceBatch {
        timeline: true,
        extent: crate::renderer::SIZE,
        mode: n.to_string(),
        samples: vec![[10., 1., 2., 3., 4.]; n],
        input_ms: vec![],
        stages: Stages {
            details: (0..n).map(|_| Detail::default()).collect(),
            ..Default::default()
        },
    };
    writer.enqueue(batch(1));
    waiting
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    for n in 2..=8 {
        writer.enqueue(batch(n));
    }
    writer.sink.sender.send(TraceRow::Event(json!({ "kind": "transition", "event": "present" }))).unwrap();
    go.send(()).unwrap();
    drop(writer);
    let rows: Vec<_> = read.into_iter().collect();
    assert_eq!(rows.len(), 7);
    assert_eq!(rows[4]["mode"], "5");
    assert_eq!(rows[5]["event"], "present");
    assert_eq!(rows[6]["mode"], "8");
    assert_eq!(rows[6]["lost_intervals_before"], 13);
}

#[test]
fn skin_and_copy_intervals_reject_partial_samples() {
    use GpuPass::*;
    let a=GpuTimes::decode(&[2,10,11,14,15,22],&[Skin,Copy,Skin],0.5);
    assert_eq!((a.gpu_skin_ms,a.gpu_copy_ms),(Some(7.5),Some(1.5)));
    let b=GpuTimes::decode(&[10,9,11],&[Skin,Copy],1.);
    assert_eq!((b.gpu_skin_ms,b.gpu_copy_ms),(None,None));
}

/// Nested intervals share the scene pass and do not cause attachment reloads.
#[derive(Default)]
pub(crate) struct Sections<'a>(pub Option<&'a Timer>, pub Option<&'a CaptureTimer>);
impl Sections<'_> {
    pub fn measure<T>(&self, pass: &mut w::RenderPass, kind: GpuPass,
                      draw: impl FnOnce(&mut w::RenderPass) -> T) -> T {
        let Some(pair) = self.0.and_then(|t| t.pass(kind)).or_else(|| self.1.map(|t| t.writes(kind)))
            else { return draw(pass); };
        pass.write_timestamp(pair.query_set, pair.beginning_of_pass_write_index.unwrap());
        let result = draw(pass);
        pass.write_timestamp(pair.query_set, pair.end_of_pass_write_index.unwrap());
        result
    }
}
