//! Optional rendering budget. Simulation and scripted runs don't use wall time here.
use super::Renderer;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FrameKind {
    #[default]
    Headless,
    Live,
    Smoke,
    Benchmark,
    Record,
    Check,
    Trace,
    Exercise,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum PlanarResolution {
    #[default]
    Full,
    Half,
    Disabled,
}

#[derive(Default)]
pub(super) struct Budget {
    kind: FrameKind,
    planar: PlanarResolution,
    controller: Option<Controller>,
    last: Option<crate::timing::GpuTimes>,
    owns_timer: bool,
}

#[derive(Default)]
struct Controller {
    fps: u32,
    base: [u32; 2],
    tier: usize,
    elapsed: f32,
    interval: f32,
    frames: u32,
    headroom: f32,
    skip: u32,
}

impl Controller {
    const PERCENT: [u32; 6] = [100, 100, 85, 70, 60, 50];

    fn extent(&self) -> [u32; 2] {
        self.base
            .map(|v| ((v * Self::PERCENT[self.tier] + 50) / 100).max(1))
    }
    // Ignore startup, allocations after a step and pauses. Decide on windows
    // of frames so occasional missed vsyncs don't ratchet the budget down.
    fn sample_gpu(&mut self, wall: f32, gpu: Option<f32>) -> bool {
        // At vsync, a GPU with ample headroom can recover even though frame
        // intervals are pinned to exactly one refresh. A CPU stall with a
        // cheap GPU should not repeatedly reduce render resolution.
        if !wall.is_finite() || wall <= 0. || wall > 0.5 {
            return false;
        }
        let seconds = match gpu {
            Some(s) if s.is_finite() && s > 0. => {
                let target = 1. / self.fps as f32;
                if wall > target * 1.1 && s >= target * 0.92 {
                    wall.min(target * 1.5).max(s)
                } else {
                    s
                }
            }
            _ => wall,
        };
        self.window(seconds, wall)
    }
    #[cfg(test)]
    fn sample(&mut self, seconds: f32) -> bool {
        self.sample_gpu(seconds, None)
    }
    fn window(&mut self, seconds: f32, wall: f32) -> bool {
        if !seconds.is_finite() || seconds <= 0. || seconds > 0.5 {
            return false;
        }
        if self.skip > 0 {
            self.skip -= 1;
            return false;
        }
        self.frames += 1;
        self.elapsed += seconds;
        self.interval += wall;
        if self.frames < 12 {
            return false;
        }
        let ratio = self.elapsed * self.fps as f32 / self.frames as f32;
        self.headroom = if ratio < 0.80 {
            self.headroom + self.interval
        } else {
            0.
        };
        self.interval = 0.;
        self.elapsed = 0.;
        self.frames = 0;
        if ratio > 1.10 && self.tier + 1 < Self::PERCENT.len() {
            self.tier += 1;
        } else if self.headroom >= 4. && self.tier > 0 {
            self.tier -= 1;
        } else {
            return false;
        }
        self.headroom = 0.;
        self.skip = 6;
        true
    }
}

impl Renderer {
    pub fn frame_kind(&self) -> FrameKind {
        self.budget.kind
    }
    pub fn is_live(&self) -> bool {
        self.frame_kind() == FrameKind::Live
    }
    /// For custom hosts. Desktop sets this before loading a game.
    pub fn set_frame_kind(&mut self, kind: FrameKind) {
        self.budget.kind = kind;
        if !self.is_live() {
            self.set_target_fps(None);
        }
    }
    /// Opt in after setting the base resolution. Only affects live play.
    /// None restores the original size and all authored effects.
    pub fn set_target_fps(&mut self, fps: Option<u32>) {
        let fps = fps.filter(|_| self.is_live()).map(|v| v.clamp(15, 240));
        if self.budget.controller.as_ref().map(|c| c.fps) == fps {
            return;
        }
        if let Some(c) = self.budget.controller.take() {
            self.resize_frame(c.base[0], c.base[1]);
            self.reset_history();
        }
        self.budget.last = None;
        if fps.is_some() && self.live.is_none() {
            self.budget.owns_timer = self.enable_live_timing();
        } else if fps.is_none() && self.budget.owns_timer {
            self.live = None;
            self.budget.owns_timer = false;
        }
        self.budget.controller = fps.map(|fps| Controller {
            base: [self.extent().width, self.extent().height],
            fps,
            skip: 6,
            ..Default::default()
        });
    }
    /// Custom hosts call once per presented frame. Desktop does this automatically.
    pub fn adapt_frame_time(&mut self, seconds: f32) {
        if self.budget.controller.is_none() {
            return;
        }
        self.budget.last = self.live.as_ref().and_then(|live| {
            self.device.poll(wgpu::Maintain::Poll);
            let mut slot = live.borrow_mut();
            let draw = slot.0;
            slot.1.pressure(draw)
        });
        if let Some(c) = &mut self.budget.controller
            && c.sample_gpu(seconds, self.budget.last.and_then(|t| t.cost()))
        {
            let [w, h] = c.extent();
            self.resize_frame(w, h);
            self.reset_history();
        }
    }
    /// Nonblocking. Missing or stale GPU results use presentation intervals.
    pub fn budget_report(&self) -> serde_json::Value {
        serde_json::json!({"target_fps":self.budget.controller.as_ref().map(|c|c.fps),
            "tier":self.quality_tier(),"extent":[self.extent().width,self.extent().height],
            "gpu":self.budget.last,"gpu_ms":self.budget.last.and_then(|t|t.cost()).map(|s|s*1000.),
            "landscape_cache":self.landscape_cache_stats()})
    }
    /// 0 is the authored quality. 5 is the lowest live setting.
    pub fn quality_tier(&self) -> usize {
        self.budget.controller.as_ref().map_or(0, |c| c.tier)
    }
    pub fn set_planar_resolution(&mut self, resolution: PlanarResolution) {
        if self.budget.planar != resolution {
            self.budget.planar = resolution;
            self.reset_history();
        }
    }
    pub fn planar_resolution(&self) -> PlanarResolution {
        self.budget.planar.max(match self.quality_tier() {
            0 => PlanarResolution::Full,
            1..=2 => PlanarResolution::Half,
            _ => PlanarResolution::Disabled,
        })
    }
}

#[test]
fn sustained_pressure_and_recovery() {
    let mut c = Controller {
        base: [1280, 800],
        fps: 30,
        ..Default::default()
    };
    for _ in 0..240 {
        assert!(!c.sample(0.035));
    }
    for dt in [f32::NAN, 10., 0., -1.] {
        assert!(!c.sample(dt));
    }
    assert!(!c.sample(0.06));
    assert_eq!(c.tier, 0);
    for _ in 0..11 {
        c.sample(0.04);
    }
    assert_eq!(c.tier, 1);
    for _ in 0..18 {
        c.sample(0.04);
    }
    assert_eq!(c.extent(), [1088, 680]);
    for _ in 0..300 {
        c.sample(0.05);
    }
    assert_eq!(c.extent(), [640, 400]);
    for _ in 0..230 {
        assert!(!c.sample(1. / 60.));
    }
    for _ in 0..30 {
        c.sample(1. / 60.);
    }
    assert_eq!(c.tier, 4);
    for _ in 0..1200 {
        c.sample(1. / 60.);
    }
    assert_eq!(c.extent(), c.base);
}

#[test]
fn gpu_pressure_separates_cpu_stalls_and_recovers_under_vsync() {
    let mut c = Controller {
        base: [1280, 800],
        fps: 60,
        ..Default::default()
    };
    for _ in 0..120 {
        c.sample_gpu(0.045, Some(0.006));
    }
    assert_eq!(c.tier, 0);
    for _ in 0..36 {
        c.sample_gpu(0.032, Some(0.024));
    }
    assert_eq!(c.tier, 2);
    for _ in 0..550 {
        c.sample_gpu(1. / 60., Some(0.009));
    }
    assert_eq!(c.tier, 0);
    for _ in 0..30 {
        c.sample_gpu(0.032, None);
    }
    assert!(c.tier > 0);
}
