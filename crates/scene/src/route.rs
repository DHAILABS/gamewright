//! Time-based playback of authoritative paths with optional equal work pauses.
//! Sample by absolute time, so joining late and skipping frames need no catch-up.
use glam::DVec3;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub point: DVec3,
    pub direction: DVec3,
    /// Model-independent world units per second.
    pub velocity: DVec3,
    pub stop: Option<usize>,
    pub arrived: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pause {
    pub index: usize,
    pub elapsed: f64,
    pub remaining: f64,
}
impl Pause {
    /// Symmetric smoothstep envelope for entering and leaving a timed pose.
    pub fn weight(self, fade_seconds: f64) -> f32 {
        if !fade_seconds.is_finite() || fade_seconds <= 0. {
            return 1.;
        }
        let t = (self.elapsed.min(self.remaining) / fade_seconds).clamp(0., 1.);
        (t * t * (3. - 2. * t)) as f32
    }
}
#[derive(Clone, Debug)]
struct Phase {
    start: f64,
    end: f64,
    a: DVec3,
    b: DVec3,
    stop: Option<usize>,
}
#[derive(Clone, Debug)]
pub struct Route {
    from: DVec3,
    to: DVec3,
    phases: Vec<Phase>,
}
impl Route {
    /// Without stops, any time left after travel is spent at the destination.
    /// A zero travel share moves directly to work at the start timestamp.
    /// Stops are point indices in traversal order. Returned stop IDs are
    /// indices into the stop list, allowing separate work or facing records.
    pub fn new(points: &[DVec3], travel_share: f64, stops: &[usize]) -> Result<Self, &'static str> {
        if points.is_empty()
            || !points.iter().all(|p| p.is_finite())
            || !(0.0..=1.).contains(&travel_share)
            || !stops.is_sorted()
            || stops.last().is_some_and(|&i| i >= points.len())
        {
            return Err("invalid route points, stops or travel share");
        }
        let length = points.windows(2).map(|p| p[0].distance(p[1])).sum::<f64>();
        if !length.is_finite() {
            return Err("route length overflow");
        }
        let travel = if length == 0. { 0. } else { travel_share };
        let pause = (1. - travel) / stops.len().max(1) as f64;
        let mut phases = vec![];
        let mut elapsed = 0.;
        let mut push = |a, b, stop, duration: f64| {
            if duration > 0. {
                phases.push(Phase {
                    start: elapsed,
                    end: elapsed + duration,
                    a,
                    b,
                    stop,
                });
                elapsed += duration;
            }
        };
        let mut next = 0;
        for (i, &p) in points.iter().enumerate() {
            if i > 0 && travel > 0. && length > 0. {
                let a = points[i - 1];
                push(a, p, None, travel * (p.distance(a) / length));
            }
            while stops.get(next) == Some(&i) {
                push(p, p, Some(next), pause);
                next += 1;
            }
        }
        Ok(Self {
            from: points[0],
            to: *points.last().unwrap(),
            phases,
        })
    }
    /// Each point with the part of the whole time, 0 to 1, at which it is reached. A point given twice
    /// is a stay there: a stop, when `stops` names the first of the two.
    pub fn timed(points: &[DVec3], times: &[f64], stops: &[usize]) -> Result<Self, &'static str> {
        if points.is_empty() || points.len() != times.len() || !points.iter().all(|p| p.is_finite())
            || !times.iter().all(|t| (0.0..=1.).contains(t)) || !times.is_sorted()
        {
            return Err("invalid timed route");
        }
        let phases = (1..points.len()).filter(|&i| times[i] > times[i - 1]).map(|i| Phase {
            start: times[i - 1],
            end: times[i],
            a: points[i - 1],
            b: points[i],
            stop: stops.iter().position(|&s| s == i - 1).filter(|_| points[i] == points[i - 1]),
        }).collect();
        Ok(Self { from: points[0], to: *points.last().unwrap(), phases })
    }
    /// Elapsed and remaining seconds at an authored stop, even for late observers.
    pub fn pause(&self, start: i64, end: i64, now: i64) -> Option<Pause> {
        if now < start || now >= end {
            return None;
        }
        let duration = end.abs_diff(start) as f64;
        let t = now.abs_diff(start) as f64 / duration;
        let phase = self
            .phases
            .get(self.phases.partition_point(|p| p.end <= t))?;
        Some(Pause {
            index: phase.stop?,
            elapsed: (t - phase.start) * duration * 0.001,
            remaining: (phase.end - t) * duration * 0.001,
        })
    }
    pub fn at(&self, start: i64, end: i64, now: i64) -> Sample {
        let wait = |point, arrived| Sample {
            point,
            direction: DVec3::ZERO,
            velocity: DVec3::ZERO,
            stop: None,
            arrived,
        };
        if now < start {
            return wait(self.from, false);
        }
        if now >= end {
            return wait(self.to, true);
        }
        let t = now.abs_diff(start) as f64 / end.abs_diff(start) as f64;
        let index = self.phases.partition_point(|phase| phase.end <= t);
        let Some(p) = self.phases.get(index) else {
            return wait(self.to, true);
        };
        let fraction = ((t - p.start) / (p.end - p.start)).clamp(0., 1.);
        Sample {
            point: p.a.lerp(p.b, fraction),
            direction: (p.b - p.a).normalize_or_zero(),
            velocity: (p.b - p.a) * (1000. / (end.abs_diff(start) as f64 * (p.end - p.start))),
            stop: p.stop,
            arrived: false,
        }
    }
}
#[test]
fn constant_speed_turn_and_frame_skip() {
    let path = Route::new(
        &[DVec3::ZERO, DVec3::X, DVec3::X, DVec3::X + DVec3::Y * 3.],
        1.,
        &[],
    )
    .unwrap();
    assert_eq!(path.at(50, 450, 40).point, DVec3::ZERO);
    assert_eq!(path.at(50, 450, 150).direction, DVec3::Y);
    assert_eq!(path.at(50, 450, 150).velocity, DVec3::Y * 10.);
    assert_eq!(path.at(50, 450, 450).velocity, DVec3::ZERO);
    assert_eq!(path.at(50, 450, 400).point, DVec3::new(1., 2.5, 0.));
    assert!(path.at(50, 450, 451).arrived);
    assert_eq!(path.at(50, 450, 100).point, DVec3::X * 0.5);
}
#[test]
fn equal_stops_and_bad_paths() {
    let p = [DVec3::ZERO, DVec3::X, DVec3::X * 4.];
    let path = Route::new(&p, 0.5, &[0, 1]).unwrap();
    assert_eq!(path.at(0, 800, 199).stop, Some(0));
    assert_eq!(path.at(0, 800, 250).point, DVec3::X * 0.5);
    assert_eq!(path.at(0, 800, 300).stop, Some(1));
    assert_eq!(path.at(0, 800, 600).point, DVec3::X * 2.);
    assert!(Route::new(&p, 1., &[2, 1]).is_err());
    assert!(Route::new(&p, 1., &[3]).is_err());
    assert!(Route::new(&[], 1., &[]).is_err());
    let stationary = Route::new(&[p[1], p[1]], 0.7, &[1]).unwrap();
    assert_eq!(stationary.at(i64::MIN, i64::MAX, 1).stop, Some(0));
    assert!(stationary.at(1, 1, 1).arrived);
}

#[test]
fn stationary_work_starts_at_destination() {
    let route = Route::new(&[DVec3::ZERO, DVec3::X], 0., &[]).unwrap();
    assert_eq!(route.at(10, 20, 9).point, DVec3::ZERO);
    assert!(route.at(10, 20, 10).arrived);
    assert_eq!(route.at(10, 20, 10).point, DVec3::X);
    assert_eq!(route.at(10, 20, 19).direction, DVec3::ZERO);
}

#[test]
fn timed_pose_matches_route_samples_and_fades_at_both_edges() {
    let path = Route::new(&[DVec3::ZERO, DVec3::X], 0.5, &[0, 1]).unwrap();
    for now in -1..=4001 {
        assert_eq!(
            path.pause(0, 4000, now).map(|p| p.index),
            path.at(0, 4000, now).stop
        );
    }
    for start in [0, 3000] {
        for (dt, weight) in [(0, 0.), (100, 0.5), (200, 1.), (850, 0.84375), (900, 0.5)] {
            let p = path.pause(0, 4000, start + dt).unwrap();
            assert!((p.weight(0.2) - weight).abs() < 0.00001);
        }
    }
}
