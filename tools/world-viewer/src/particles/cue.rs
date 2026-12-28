//! Versioned particle cues. Author once, inspect and play the same definition.
//! Advance the shared pool once per frame, then tick each playback.
use super::*;
use anyhow::{Context, Result, ensure};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    version: u32,
    layers: Vec<Layer>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Layer {
    #[serde(default)]
    delay: f64,
    #[serde(default)]
    burst: usize,
    #[serde(default)]
    rate: f64,
    duration: Option<f64>,
    #[serde(default)]
    offset: [f32; 3],
    #[serde(default)]
    spread: f32,
    velocity: [f32; 3],
    #[serde(default)]
    scatter: f32,
    #[serde(default)]
    acceleration: [f32; 3],
    life: f32,
    radius: [f32; 2],
    color: [f32; 4],
}
impl Layer {
    fn effect(&self) -> Effect {
        Effect {
            spread: self.spread,
            velocity: self.velocity.into(),
            scatter: self.scatter,
            acceleration: self.acceleration.into(),
            life: self.life,
            radius: self.radius,
            color: self.color.into(),
        }
    }
    fn peak(&self) -> usize {
        self.burst
            + (self.rate * self.duration.unwrap_or(f64::INFINITY).min(self.life as f64)).ceil()
                as usize
    }
}

#[derive(Clone)]
pub struct Cue(std::sync::Arc<[Layer]>);
impl Cue {
    pub fn parse(text: &str) -> Result<Self> {
        ensure!(text.len() <= 65536, "particle cue exceeds 64 KiB");
        let source: Source = serde_json::from_str(text).context("particle cue")?;
        ensure!(source.version == 1, "unsupported particle cue version");
        ensure!(
            (1..=32).contains(&source.layers.len()),
            "expected 1 to 32 layers"
        );
        for (i, l) in source.layers.iter().enumerate() {
            ensure!(
                (0.0..=86400.).contains(&l.delay)
                    && l.duration.is_none_or(|d| d > 0. && d <= 86400.),
                "layer {i}: invalid timing"
            );
            ensure!(
                (0.0..=100000.).contains(&l.rate)
                    && l.burst <= 100000
                    && (l.rate > 0. || l.burst > 0),
                "layer {i}: expected a burst or rate up to 100000"
            );
            ensure!(
                l.life > 0.
                    && l.life <= 3600.
                    && l.spread >= 0.
                    && l.scatter >= 0.
                    && l.radius.iter().all(|&x| x >= 0.)
                    && l.radius != [0.; 2],
                "layer {i}: invalid size or lifetime"
            );
            ensure!(
                l.color[3] > 0.
                    && l.color[3] <= 1.
                    && l.color.iter().all(|&x| x >= 0. && x.is_finite()),
                "layer {i}: invalid linear RGBA"
            );
            ensure!(
                l.offset
                    .iter()
                    .chain(&l.velocity)
                    .chain(&l.acceleration)
                    .chain(&l.radius)
                    .chain([&l.scatter, &l.spread])
                    .all(|v| v.abs() <= 1e6),
                "layer {i}: invalid motion or extent"
            );
        }
        Ok(Self(source.layers.into()))
    }
    /// Conservative upper bound before the shared particle budget.
    pub fn capacity(&self) -> u64 {
        self.0.iter().map(|l| l.peak() as u64).sum()
    }
    pub fn play(&self, at: Vec3, seed: u32) -> Playback {
        Playback {
            cue: self.clone(),
            from: at,
            seed,
            time: 0.,
            started: false,
        }
    }
}

pub struct Playback {
    cue: Cue,
    from: Vec3,
    time: f64,
    seed: u32,
    started: bool,
}
impl Playback {
    /// False once no layer can produce more births. Existing particles live
    /// independently until their own lifetimes expire.
    pub fn emitting(&self) -> bool {
        self.cue.0.iter().any(|l| {
            !self.started
                || self.time < l.delay
                || (l.rate > 0. && l.duration.is_none_or(|d| self.time < l.delay + d))
        })
    }
    /// Follow a moving source. Interpolate between the last and current
    /// positions at each actual birth time, even after a long frame.
    pub fn tick(&mut self, pool: &mut Particles, to: Vec3, dt: f32) -> usize {
        if dt > 86400. || !to.is_finite() || !self.from.is_finite() || !dt.is_finite() || dt <= 0. {
            return 0;
        }
        let end = self.time + dt as f64;
        let initial = pool.alive();
        for (i, l) in self.cue.0.iter().enumerate() {
            if end < l.delay {
                continue;
            }
            let effect = l.effect();
            let offset = Vec3::from(l.offset);
            let seed = self.seed.wrapping_add((i as u32).wrapping_mul(0x9e3779b9));
            let mut spawn = |first: u64, count: u64, burst: bool| {
                let admitted = count.min((pool.limit - pool.alive()) as u64);
                pool.dropped = pool.dropped.saturating_add(count - admitted);
                for id in first..first.saturating_add(admitted) {
                    let birth = l.delay
                        + if burst {
                            0.
                        } else {
                            (id - l.burst as u64 + 1) as f64 / l.rate
                        };
                    let age = (end - birth).max(0.) as f32;
                    if age >= l.life {
                        continue;
                    }
                    let t = ((birth - self.time) / dt as f64).clamp(0., 1.) as f32;
                    let origin = self.from.lerp(to, t) + offset;
                    // Hash each birth independently. Culling or losing a frame
                    // cannot shift another layer's random stream.
                    let mut key = seed ^ (id as u32) ^ ((id >> 32) as u32).rotate_left(13);
                    key = (key ^ (key >> 16)).wrapping_mul(0x7feb352d);
                    key = (key ^ (key >> 15)).wrapping_mul(0x846ca68b);
                    let old = std::mem::replace(&mut pool.seed, key ^ (key >> 16));
                    if pool.burst(origin, effect, 1) == 1 {
                        pool.live.last_mut().unwrap().age = age;
                    }
                    pool.seed = old;
                }
            };
            if (!self.started || self.time < l.delay) && end - l.delay < l.life as f64 {
                spawn(0, l.burst as u64, true);
            }
            if l.rate > 0. {
                let count = |time: f64| {
                    ((time - l.delay)
                        .max(0.)
                        .min(l.duration.unwrap_or(f64::INFINITY))
                        * l.rate)
                        .floor() as u64
                };
                let first = count(self.time.max(end - l.life as f64));
                spawn(
                    first.saturating_add(l.burst as u64),
                    count(end) - first,
                    false,
                );
            }
        }
        self.started = true;
        self.time = end;
        self.from = to;
        pool.alive() - initial
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DATA: &str = r#"{"version":1,"layers":[
        {"burst":3,"delay":0.25,"velocity":[0,1,0],"life":2,"color":[1,1,1,1],"radius":[1,0]},
        {"rate":16,"duration":1,"spread":0.12,"scatter":0.5,"velocity":[0,1,0],"life":2,"color":[1,1,1,1],"radius":[1,0]}
    ]}"#;
    #[test]
    fn crossed_delays_and_moving_sources_are_independent_of_subdivision() {
        let cue = Cue::parse(DATA).unwrap();
        assert_eq!(cue.capacity(), 19);
        let simulate = |frames| {
            let mut pool = Particles::new(19, 123);
            let mut player = cue.play(Vec3::Z, 17);
            assert!(player.emitting());
            for i in 1..=frames {
                let dt = 1. / frames as f32;
                pool.advance(dt);
                player.tick(&mut pool, Vec3::Z + Vec3::X * i as f32 * dt, dt);
            }
            assert_eq!(pool.alive(), 19);
            assert_eq!(pool.seed, 123);
            assert!(!player.emitting());
            pool.instances(Vec3::ZERO, Vec3::Z)
        };
        assert_eq!(simulate(1), simulate(64));
        assert_eq!(simulate(1), simulate(8));
        assert_eq!(simulate(8), simulate(32));
    }
    #[test]
    fn overflow_is_bounded_and_skips_expired_work() {
        let cue = Cue::parse(
            &DATA
                .replace("16,", "100000,")
                .replace("\"duration\":1,", ""),
        )
        .unwrap();
        let mut p = cue.play(Vec3::ZERO, 71);
        let mut pool = Particles::new(8, 1);
        assert_eq!(p.tick(&mut pool, Vec3::NAN, 1.), 0);
        assert_eq!(p.tick(&mut pool, Vec3::Z, 3600.), 8);
        assert_eq!(pool.dropped(), 199992);
        assert!(p.emitting());
    }
    #[test]
    fn invalid_sources_never_start() {
        for (from, to) in [
            ("version", "revision"),
            ("version\":1", "version\":2"),
            ("16,", "-1,"),
            ("duration", "duration_ms"),
            ("0.12", "1e40"),
            ("life\":2", "life\":0"),
            ("burst\":3", "burst\":0"),
        ] {
            assert!(Cue::parse(&DATA.replace(from, to)).is_err(), "{from}");
        }
    }
}
