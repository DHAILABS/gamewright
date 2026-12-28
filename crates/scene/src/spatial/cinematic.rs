//! Deterministic camera tracks in world metres, Y up. Markers are evaluated
//! over half-open playback intervals so a hitch cannot drop or replay cues.
use glam::Vec3;
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub version: u32,
    pub keys: Vec<Key>,
    #[serde(default)]
    pub markers: Vec<Marker>,
}
#[derive(Clone, Copy, Default, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transition {
    Cut,
    Linear,
    #[default]
    Ease,
    Curve,
}
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub ms: u32,
    pub eye: Vec3,
    pub target: Vec3,
    /// Transition from this key to the next. Cut holds until the next key.
    #[serde(default)]
    pub transition: Transition,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Marker {
    pub ms: u32,
    pub cue: String,
}
#[derive(Debug, Serialize)]
pub struct Frame {
    pub ms: u32,
    pub key: usize,
    pub eye: Vec3,
    pub forward: Vec3,
}
#[derive(Debug)]
pub struct Sequence(Track);
impl Track {
    pub fn compile(self) -> Result<Sequence, String> {
        if self.version != 1 {
            return Err("unsupported camera track version".into());
        }
        if self.keys.len() < 2 || self.keys[0].ms != 0 {
            return Err("expected at least two keys starting at 0 ms".into());
        }
        for (i, k) in self.keys.iter().enumerate() {
            if i > 0 && self.keys[i - 1].ms >= k.ms {
                return Err(format!("key {i}: times must increase"));
            }
            let dir = (k.target - k.eye).normalize_or_zero();
            if !k.target.is_finite()
                || !k.eye.is_finite()
                || k.eye.abs().max_element() > 1e9
                || k.target.abs().max_element() > 1e9
                || dir == Vec3::ZERO
                || dir.y.abs() > 0.99999
            {
                return Err(format!("key {i}: expected a finite nonvertical view"));
            }
        }
        for (i, m) in self.markers.iter().enumerate() {
            if m.cue.trim().is_empty()
                || m.ms > self.keys.last().unwrap().ms
                || i > 0 && m.ms < self.markers[i - 1].ms
            {
                return Err(format!(
                    "marker {i}: empty cue, outside track or out of order"
                ));
            }
        }
        Ok(Sequence(self))
    }
}
impl Sequence {
    pub fn duration(&self) -> u32 {
        self.0.keys.last().unwrap().ms
    }
    pub fn markers(&self) -> &[Marker] {
        &self.0.markers
    }
    pub fn sample(&self, ms: u32) -> Frame {
        let ms = ms.min(self.duration());
        let keys = &self.0.keys;
        let key = keys.partition_point(|k| k.ms <= ms) - 1;
        let a = keys[key];
        let b = keys.get(key + 1).copied().unwrap_or(a);
        let dt = (b.ms - a.ms).max(1) as f32;
        let t = (ms - a.ms) as f32 / dt;
        let evaluate = |read: fn(Key) -> Vec3| {
            let (p, q) = (read(a), read(b));
            match a.transition {
                Transition::Cut => p,
                Transition::Linear => p.lerp(q, t),
                Transition::Ease => p.lerp(q, t * t * (3. - 2. * t)),
                Transition::Curve => {
                    // Time-weighted Hermite interpolation. Ends stop at cuts.
                    let u = key
                        .checked_sub(1)
                        .and_then(|i| keys.get(i))
                        .filter(|k| matches!(k.transition, Transition::Curve))
                        .map_or(Vec3::ZERO, |k| (q - read(*k)) * (dt / (b.ms - k.ms) as f32));
                    let v = keys
                        .get(key + 2)
                        .filter(|_| matches!(b.transition, Transition::Curve))
                        .map_or(Vec3::ZERO, |k| (read(*k) - p) * (dt / (k.ms - a.ms) as f32));
                    p.lerp(q, t * t * (3. - 2. * t)) + t * (1. - t) * ((1. - t) * u - t * v)
                }
            }
        };
        let eye = evaluate(|k| k.eye);
        let aim = evaluate(|k| k.target);
        let dir = (aim - eye).normalize_or_zero();
        // A target can cross through the camera between two valid endpoints.
        let forward = if dir == Vec3::ZERO || dir.y.abs() > 0.99999 {
            (a.target - a.eye).normalize()
        } else {
            dir
        };
        Frame {
            ms,
            key,
            eye,
            forward,
        }
    }
    pub fn playback(&self) -> Playback<'_> {
        Playback {
            sequence: self,
            ms: 0,
            next: 0,
        }
    }
}
pub struct Playback<'a> {
    sequence: &'a Sequence,
    ms: u32,
    next: usize,
}
impl<'a> Playback<'a> {
    pub fn frame(&self) -> Frame {
        self.sequence.sample(self.ms)
    }
    /// Seek without replaying events, even when scrubbing back and forth.
    pub fn seek(&mut self, ms: u32) {
        self.ms = ms.min(self.sequence.duration());
        self.next = self.sequence.markers().partition_point(|m| m.ms <= self.ms);
    }
    pub fn advance(&mut self, dt_ms: u32) -> &'a [Marker] {
        let first = self.next;
        self.seek(self.ms.saturating_add(dt_ms));
        &self.sequence.markers()[first..self.next]
    }
    pub fn finished(&self) -> bool {
        self.ms == self.sequence.duration()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn track() -> Track {
        let key = |ms, x, transition| Key {
            ms,
            eye: Vec3::X * x,
            target: Vec3::X * x - Vec3::Z,
            transition,
        };
        Track {
            version: 1,
            keys: vec![
                key(0, 0., Transition::Linear),
                key(100, 1., Transition::Cut),
                key(500, 10., Transition::Curve),
                key(800, 11., Transition::Curve),
                key(1200, 12., Transition::Ease),
            ],
            markers: [0, 100, 100, 500, 1200]
                .map(|ms| Marker {
                    ms,
                    cue: format!("cue-{ms}"),
                })
                .into(),
        }
    }
    #[test]
    fn cut_boundary_seek_and_hitches() {
        let seq = track().compile().unwrap();
        assert_eq!(seq.sample(50).eye, Vec3::X * 0.5);
        assert_eq!(seq.sample(499).eye, Vec3::X);
        assert_eq!(seq.sample(500).eye, Vec3::X * 10.);
        assert_eq!(seq.sample(u32::MAX).eye, Vec3::X * 12.);
        let mut p = seq.playback();
        assert_eq!(p.advance(0).len(), 1);
        assert!(p.advance(0).is_empty());
        assert_eq!(p.advance(650).len(), 3);
        p.seek(100);
        assert_eq!(p.advance(u32::MAX).len(), 2);
        assert!(p.finished() && p.advance(0).is_empty());
        assert_eq!(p.frame().ms, 1200);
        for t in 500..1201 {
            let f = seq.sample(t);
            assert!(f.eye.x >= 10. && f.eye.x <= 12. && f.forward.is_normalized());
        }
    }
    #[test]
    fn invalid_keys_and_crossing_aim() {
        let mut t = track();
        t.keys[1].ms = 0;
        assert!(t.compile().is_err());
        let mut t = track();
        t.keys[1].target = Vec3::X + Vec3::Y;
        assert!(t.compile().is_err());
        let mut t = track();
        t.keys[1].target = Vec3::X + Vec3::Z;
        assert_eq!(t.compile().unwrap().sample(50).forward, -Vec3::Z);
    }
}
