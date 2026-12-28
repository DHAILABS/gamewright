//! Whole-route GPU budgets. Query readback blocks only when explicitly
//! requested by a profiling client, never from Scene::encode.
use super::*;
pub struct Profiler {
    query: w::QuerySet,
    result: w::Buffer,
    staging: w::Buffer,
    tick_ms: f64,
}
#[derive(Serialize, Clone, Debug)]
pub struct Timing {
    pub ms: [f64; PASSES.len()],
}
impl Timing {
    pub fn total(&self) -> f64 {
        self.ms.iter().sum()
    }
}
impl Profiler {
    pub fn new(d: &w::Device, q: &w::Queue) -> Option<Self> {
        if !d.features().contains(w::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let query = d.create_query_set(&w::QuerySetDescriptor {
            label: Some("cinema passes"),
            ty: w::QueryType::Timestamp,
            count: 2 * PASSES.len() as u32,
        });
        let alloc = |usage| {
            d.create_buffer(&w::BufferDescriptor {
                label: Some("cinema timestamps"),
                usage,
                size: (PASSES.len() * 16) as u64,
                mapped_at_creation: false,
            })
        };
        Some(Self {
            query,
            result: alloc(w::BufferUsages::QUERY_RESOLVE | w::BufferUsages::COPY_SRC),
            staging: alloc(w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ),
            tick_ms: q.get_timestamp_period() as f64 * 1e-6,
        })
    }
    pub fn query(&self) -> &w::QuerySet {
        &self.query
    }
    pub fn resolve(&self, enc: &mut w::CommandEncoder) {
        enc.resolve_query_set(&self.query, 0..(PASSES.len() as u32 * 2), &self.result, 0);
        enc.copy_buffer_to_buffer(&self.result, 0, &self.staging, 0, self.result.size());
    }
    /// Schedule a readback after the encoder containing resolve() was
    /// submitted. Keep this profiler out of the submission pool until ready.
    pub fn defer(self) -> PendingTiming {
        let (tx, rx) = std::sync::mpsc::channel();
        self.staging
            .slice(..)
            .map_async(w::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
        PendingTiming { profiler: self, rx }
    }
    pub fn finish(&mut self, d: &w::Device) -> Result<Timing> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.staging
            .slice(..)
            .map_async(w::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
        d.poll(w::Maintain::Wait);
        rx.recv()??;
        self.mapped()
    }
    fn mapped(&self) -> Result<Timing> {
        let bytes = self.staging.slice(..).get_mapped_range();
        let ticks = bytemuck::cast_slice::<u8, u64>(&bytes);
        let ms = std::array::from_fn(|i| {
            ticks[i * 2 + 1].saturating_sub(ticks[i * 2]) as f64 * self.tick_ms
        });
        drop(bytes);
        self.staging.unmap();
        Ok(Timing { ms })
    }
}
pub struct PendingTiming {
    profiler: Profiler,
    rx: std::sync::mpsc::Receiver<Result<(), w::BufferAsyncError>>,
}
impl PendingTiming {
    /// The host polls its device once per frame. Never wait on the queue here.
    pub fn poll(self) -> Result<std::result::Result<(Profiler, Timing), Self>> {
        use std::sync::mpsc::TryRecvError;
        match self.rx.try_recv() {
            Err(TryRecvError::Empty) => Ok(Err(self)),
            Err(TryRecvError::Disconnected) => anyhow::bail!("GPU timestamp mapping cancelled"),
            Ok(status) => {
                status?;
                let t = self.profiler.mapped()?;
                Ok(Ok((self.profiler, t)))
            }
        }
    }
}
#[derive(Debug, Serialize)]
pub struct Budget {
    pub frames: usize,
    pub target_ms: f64,
    pub over: usize,
    pub median: f64,
    pub p95: f64,
    pub p99: f64,
    pub pass_p95: BTreeMap<&'static str, f64>,
}
impl Budget {
    pub fn measure(samples: &[Timing], fps: f64) -> Result<Self> {
        ensure!(
            !samples.is_empty() && fps.is_finite() && fps > 0.,
            "empty timing window or invalid fps"
        );
        ensure!(
            samples
                .iter()
                .flat_map(|s| s.ms)
                .all(|v| v.is_finite() && v >= 0.),
            "invalid timing"
        );
        let target_ms = 1000. / fps;
        let frames = samples.len();
        let quantile = |p: usize| (frames * p).div_ceil(100) - 1;
        let mut totals = samples.iter().map(Timing::total).collect::<Vec<_>>();
        totals.sort_by(f64::total_cmp);
        let mut pass_p95 = BTreeMap::new();
        for (i, label) in PASSES.iter().enumerate() {
            let mut times = samples.iter().map(|s| s.ms[i]).collect::<Vec<_>>();
            times.sort_by(f64::total_cmp);
            pass_p95.insert(*label, times[quantile(95)]);
        }
        Ok(Self {
            frames,
            target_ms,
            over: totals.iter().filter(|&&v| v > target_ms).count(),
            median: totals[quantile(50)],
            p95: totals[quantile(95)],
            p99: totals[quantile(99)],
            pass_p95,
        })
    }
    /// Pick the highest tested tier with 15% headroom. Return None when even
    /// Economy misses the target, so the caller can reduce output resolution.
    pub fn select(full: &Self, economy: &Self) -> Option<Quality> {
        if full.p95 <= full.target_ms * 0.85 {
            Some(Quality::Full)
        } else if economy.p95 <= economy.target_ms * 0.85 {
            Some(Quality::Economy)
        } else {
            None
        }
    }
}

/// Replay recorded camera, pose and light uniforms with the exact geometry
/// and shaders used by the game. Timings exclude setup, upload, CPU and presentation.
pub fn benchmark(
    renderer: &crate::renderer::Renderer,
    cache: &mut PipelineCache,
    recipe: &Recipe,
    root: &Path,
    frames: &[f32],
    fps: f64,
) -> Result<serde_json::Value> {
    let (rows, trailing) = frames.as_chunks::<{ gw_spatial::cinema::FLOATS }>();
    ensure!(
        !rows.is_empty() && trailing.is_empty() && frames.iter().all(|v| v.is_finite()),
        "invalid frame stream, expected {} floats per frame",
        gw_spatial::cinema::FLOATS
    );
    ensure!(fps.is_finite() && fps > 0., "invalid frame target");
    let device = renderer.device();
    let queue = renderer.queue();
    let mut timer =
        Profiler::new(device, queue).context("GPU timestamps unavailable on this device")?;
    let mut run = |quality| -> Result<Budget> {
        let (plan, _) = recipe.compile(quality)?;
        let mut scene = Scene::new(renderer, cache, &plan, root)?;
        let mut samples = Vec::with_capacity(rows.len());
        // Warm up before timing. Replay files must start at a history reset.
        let mut first = rows[0];
        first[gw_spatial::cinema::HISTORY_VALID] = 0.;
        for row in std::iter::repeat_n(&first, 4).chain(rows).enumerate() {
            let mut enc = device.create_command_encoder(&Default::default());
            let data = if row.0 == 4 { &first } else { row.1 };
            scene.encode(
                queue,
                &mut enc,
                renderer.color_target(),
                data,
                Some(timer.query()),
            );
            timer.resolve(&mut enc);
            queue.submit([enc.finish()]);
            let timing = timer.finish(device)?;
            if row.0 >= 4 {
                samples.push(timing);
            }
        }
        Budget::measure(&samples, fps)
    };
    let full = run(Quality::Full)?;
    let economy = run(Quality::Economy)?;
    let tier = Budget::select(&full, &economy).map(|q| format!("{q:?}").to_lowercase());
    Ok(
        serde_json::json!({"adapter":renderer.info.name,"backend":format!("{:?}",renderer.info.backend),
        "width":renderer.extent().width,"height":renderer.extent().height,"full":full,"economy":economy,"recommended":tier}),
    )
}
