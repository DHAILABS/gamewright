//! Point emitters for effects and independent looping sources. Coordinate units are metres. Downmix
//! stereo clips to mono, then pan by the listener's right vector.
use super::*;
#[derive(Clone, Copy, Debug)]
pub struct Listener {
    pub position: [f32; 3],
    pub right: [f32; 3],
}
impl Default for Listener {
    fn default() -> Self {
        Self {
            position: [0.; 3],
            right: [1., 0., 0.],
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Emitter {
    pub position: [f32; 3],
    /// Full level within this distance, then inverse distance attenuation.
    pub near: f32,
    /// Fade to silence over the final quarter of this radius.
    pub far: f32,
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn finite(a: [f32; 3]) -> bool {
    a.iter().all(|v| v.is_finite())
}
impl Emitter {
    fn valid(self) -> bool {
        finite(self.position) && self.near > 0. && self.far.is_finite() && self.near < self.far
    }
    pub fn gains(self, listener: Listener) -> [f32; 2] {
        let len = dot(listener.right, listener.right).sqrt();
        if !self.valid() || !finite(listener.position) || !len.is_finite() || len <= 0. {
            return [0.; 2];
        }
        let d = std::array::from_fn(|i| self.position[i] - listener.position[i]);
        let distance = dot(d, d).sqrt();
        if distance >= self.far {
            return [0.; 2];
        }
        let pan = if distance > 0. {
            (dot(listener.right, d) / len / distance).clamp(-1., 1.)
        } else {
            0.
        };
        let edge = ((self.far - distance) / (self.far * 0.25).min(self.far - self.near)).min(1.);
        let gain = self.near / self.near.max(distance) * edge;
        [1. - pan, 1. + pan].map(|power| gain * (0.5 * power).sqrt())
    }
}
pub(super) const LOOPS: usize = 16;
pub(super) struct Spatial {
    pub(super) path: Option<crate::acoustics::Filter>,
    blocked: Ramp,
    low: f32,
    source: Emitter,
    pub channels: [Ramp; 2],
}
impl Spatial {
    /// None for a source that is nowhere.
    pub(super) fn new(source: Emitter, listener: Listener) -> Option<Self> {
        if !source.valid() {
            return None;
        }
        let mut spatial = Self {
            path: None,
            source,
            channels: [Ramp::default(); 2],
            blocked: Ramp::default(),
            low: 0.,
        };
        spatial.update(listener, Duration::ZERO);
        Some(spatial)
    }
    pub(super) fn distance(&self, listener: Listener) -> f32 {
        let d = std::array::from_fn(|i| self.source.position[i] - listener.position[i]);
        dot(d, d).sqrt()
    }
    pub(super) fn waiting(&mut self) -> bool {
        self.path.as_mut().is_some_and(|p| p.waiting())
    }
    pub(super) fn filter(&mut self, sample: f32) -> f32 {
        let sample = self.path.as_mut().map_or(sample, |p| p.process(sample));
        // Keep the one-pole low-pass state warm even with a clear path.
        // At 48 kHz this coefficient gives a cutoff of about 1.2 kHz.
        self.low += 0.145 * (sample - self.low);
        let amount = self.blocked.tick();
        sample + amount * (self.low * 0.35 - sample)
    }

    fn update(&mut self, listener: Listener, fade: Duration) {
        for (r, gain) in self.channels.iter_mut().zip(self.source.gains(listener)) {
            if r.target != gain || fade.is_zero() {
                r.set(gain, fade)
            }
        }
    }
}
impl Mixer {
    pub fn listen(&mut self, listener: Listener, fade: Duration) {
        self.listener = listener;
        for v in &mut self.voices {
            if v.done() {
                continue;
            }
            if let Some(s) = &mut v.spatial {
                s.update(listener, fade)
            }
        }
    }
    pub fn play_at(
        &mut self,
        bus: Bus,
        clip: &Clip,
        gain: f32,
        source: Emitter,
    ) -> Option<VoiceId> {
        self.shoot(bus, clip, Shot { gain, rank: Shot::RANK, pitch: 1., at: Some(source) })
    }
    /// An independent loop, unaffected by changes to the bus background
    /// layer. Returns None when all sixteen loop slots are occupied.
    pub fn loop_at(
        &mut self,
        bus: Bus,
        clip: &Clip,
        gain: f32,
        source: Emitter,
        fade: Duration,
    ) -> Option<VoiceId> {
        if self
            .voices
            .iter()
            .filter(|v| v.looping && v.spatial.is_some() && !v.done())
            .count()
            >= LOOPS
        {
            return None;
        }
        let spatial = Spatial::new(source, self.listener)?;
        self.push_loop(bus, clip, level(gain), fade, Some(spatial))
    }
    pub(super) fn voice(&mut self, id: VoiceId) -> Option<&mut Voice> {
        self.voices
            .iter_mut()
            .find(|v| v.id == id && !v.done())
    }
    /// Blend from direct sound (0) to muffled transmission (1). The game
    /// computes obstruction outside the sound thread.
    pub fn occlusion(&mut self, id: VoiceId, amount: f32, fade: Duration) -> bool {
        if !amount.is_finite() {
            return false;
        }
        let Some(s) = self.voice(id).and_then(|v| v.spatial.as_mut()) else {
            return false;
        };
        let amount = amount.clamp(0., 1.);
        if s.blocked.target != amount || fade.is_zero() {
            s.blocked.set(amount, fade);
        }
        true
    }
    pub fn stop_voice(&mut self, id: VoiceId, fade: Duration) -> bool {
        let Some(v) = self.voice(id) else {
            return false;
        };
        if v.power.target != 0. || fade.is_zero() {
            v.power.set(0., fade);
        }
        self.voices.retain(|v| !v.done());
        true
    }
    /// Move and resize a source without restarting its clip or changing playback phase.
    pub fn set_emitter(&mut self, id: VoiceId, source: Emitter, fade: Duration) -> bool {
        if !source.valid() {
            return false;
        }
        let listener = self.listener;
        let Some(s) = self.voice(id).and_then(|v| v.spatial.as_mut()) else {
            return false;
        };
        s.source = source;
        s.update(listener, fade);
        true
    }
    pub fn move_emitter(&mut self, id: VoiceId, point: [f32; 3], fade: Duration) -> bool {
        if !finite(point) {
            return false;
        }
        let listener = self.listener;
        let Some(s) = self.voice(id).and_then(|v| v.spatial.as_mut()) else {
            return false;
        };
        s.source.position = point;
        s.update(listener, fade);
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn emitter(x: f32) -> Emitter {
        Emitter {
            position: [x, 0., 0.],
            near: 1.,
            far: 10.,
        }
    }
    #[test]
    fn changing_range_preserves_playback_position() {
        let mut mixer = Mixer::default();
        let clip = Clip::pcm(vec![1; 4000]).unwrap();
        let id = mixer
            .loop_at(Bus::Ambience, &clip, 0.5, emitter(1.), Duration::ZERO)
            .unwrap();
        mixer.render(&mut [[0; 2]; 111]);
        let before = mixer.voice(id).unwrap().pos;
        assert!(before > 0);
        let mut source = emitter(3.);
        source.far = 20.;
        assert!(mixer.set_emitter(id, source, Duration::ZERO));
        assert_eq!(mixer.voice(id).unwrap().pos, before);
        source.near = 22.;
        assert!(!mixer.set_emitter(id, source, Duration::ZERO));
        assert_eq!(
            mixer
                .voice(id)
                .unwrap()
                .spatial
                .as_ref()
                .unwrap()
                .source
                .near,
            1.
        );
    }
    #[test]
    fn power_and_range() {
        let l = Listener::default();
        let center = emitter(0.).gains(l);
        assert!((center[0].powi(2) + center[1].powi(2) - 1.).abs() < 1e-5);
        assert_eq!(emitter(-2.).gains(l), [0.5, 0.]);
        assert_eq!(emitter(10.).gains(l), [0.; 2]);
        assert_eq!(emitter(f32::NAN).gains(l), [0.; 2]);
        assert_eq!(
            emitter(1.).gains(Listener {
                right: [-2., 0., 0.],
                ..l
            }),
            [1., 0.]
        );
    }
    #[test]
    fn movement_and_listener_rotation_do_not_pan_ui() {
        let mut m = Mixer::default();
        let clip = Clip::pcm(1000i16.to_le_bytes().repeat(16)).unwrap();
        let id = m.play_at(Bus::Effects, &clip, 1., emitter(-1.)).unwrap();
        m.play(Bus::Ui, &clip, 0.1);
        let mut frame = [[0; 2]];
        m.render(&mut frame);
        assert_eq!(frame[0], [1100, 100]);
        assert!(m.move_emitter(id, [1., 0., 0.], Duration::from_secs_f64(2. / RATE as f64)));
        m.render(&mut frame);
        assert_eq!(frame[0], [600, 600]);
        m.render(&mut frame);
        assert_eq!(frame[0], [100, 1100]);
        m.listen(
            Listener {
                right: [-1., 0., 0.],
                ..Default::default()
            },
            Duration::ZERO,
        );
        m.render(&mut frame);
        assert_eq!(frame[0], [1100, 100]);
        m.render(&mut [[0; 2]; 4]);
        assert!(!m.move_emitter(id, [0.; 3], Duration::ZERO));
    }
}

#[cfg(test)]
mod acoustics {
    use super::*;
    fn source(x: f32) -> Emitter {
        Emitter {
            position: [x, 0., 0.],
            near: 1.,
            far: 8.,
        }
    }
    fn flat(v: i16) -> Clip {
        Clip::pcm(v.to_le_bytes().repeat(4)).unwrap()
    }
    #[test]
    fn independent_layers_keep_phase_and_stop_separately() {
        let mut mix = Mixer::default();
        let clip = flat(1000);
        let a = mix
            .loop_at(Bus::Ambience, &clip, 1., source(-1.), Duration::ZERO)
            .unwrap();
        let b = mix
            .loop_at(Bus::Ambience, &clip, 0.5, source(1.), Duration::ZERO)
            .unwrap();
        let mut frames = [[0; 2]; 256];
        mix.crossfade(Bus::Ambience, Some(&clip), 0.1, Duration::ZERO);
        mix.render(&mut frames);
        assert!(frames.iter().all(|v| *v == [1100, 600]));
        mix.crossfade(Bus::Ambience, None, 0., Duration::ZERO);
        assert!(mix.stop_voice(a, Duration::from_secs_f64(2. / RATE as f64)));
        mix.render(&mut frames);
        assert_eq!(frames[0], [707, 500]);
        assert_eq!(frames[1], [0, 500]);
        assert!(!mix.stop_voice(a, Duration::ZERO));
        assert!(mix.move_emitter(b, [-1., 0., 0.], Duration::ZERO));
        mix.render(&mut frames);
        assert_eq!(frames[0], [500, 0]);
        mix.stop(Bus::Ambience, Duration::ZERO);
        assert!(mix.voices.is_empty());
    }
    #[test]
    fn muffling_reduces_high_frequencies_and_reopens_without_restarting() {
        let mut mix = Mixer::default();
        let clip = Clip::pcm(
            [10000i16, 10000, -10000, -10000]
                .into_iter()
                .flat_map(i16::to_le_bytes)
                .collect(),
        )
        .unwrap();
        let voice = mix
            .loop_at(Bus::Effects, &clip, 1., source(1.), Duration::ZERO)
            .unwrap();
        assert!(!mix.occlusion(voice, f32::NAN, Duration::ZERO));
        assert!(mix.occlusion(voice, 1., Duration::ZERO));
        let mut frames = [[0; 2]; 255];
        mix.render(&mut frames);
        assert!(frames[254][1].abs() < 300);
        assert!(mix.occlusion(voice, 0., Duration::from_secs_f64(2. / RATE as f64)));
        mix.render(&mut frames[..1]);
        assert!((-5300..-5000).contains(&frames[0][1]));
        mix.occlusion(voice, 0., Duration::from_secs(2));
        mix.render(&mut frames[..1]);
        assert_eq!(frames[0], [0, 10000]);
    }
    #[test]
    fn loop_capacity_is_independent_of_effects() {
        let mut mix = Mixer::default();
        let clip = flat(400);
        for _ in 0..LOOPS {
            assert!(
                mix.loop_at(Bus::Effects, &clip, 0.1, source(0.), Duration::ZERO)
                    .is_some()
            );
        }
        assert!(
            mix.loop_at(Bus::Effects, &clip, 0.1, source(0.), Duration::ZERO)
                .is_none()
        );
        for _ in 0..64 {
            mix.play(Bus::Effects, &clip, 0.1);
        }
        assert_eq!(mix.voices.len(), LOOPS + 32);
    }
}

impl Mixer {
    /// Velocities in metres per second. Clamp extreme shifts for stability.
    pub fn doppler(
        &mut self,
        id: VoiceId,
        source_velocity: [f32; 3],
        listener_velocity: [f32; 3],
    ) -> Option<f32> {
        if !finite(source_velocity) || !finite(listener_velocity) {
            return None;
        }
        let listener = self.listener.position;
        let v = self.voice(id)?;
        let p = v.spatial.as_ref()?.source.position;
        let delta = std::array::from_fn(|i| p[i] - listener[i]);
        let len = dot(delta, delta).sqrt();
        if !len.is_finite() {
            return None;
        }
        let speed = |vel| (dot(vel, delta) / len.max(0.001)).clamp(-170., 170.);
        let shift =
            ((343. + speed(listener_velocity)) / (343. + speed(source_velocity))).clamp(0.5, 2.);
        v.rate = v.pitch * shift;
        Some(shift)
    }
    /// Trace a segment against acoustic boxes and blend transmission losses.
    pub fn barriers(
        &mut self,
        id: VoiceId,
        boxes: &[([f32; 3], [f32; 3], f32)],
        fade: Duration,
    ) -> Option<f32> {
        let a = self.listener.position;
        let b = self.voice(id)?.spatial.as_ref()?.source.position;
        let mut trans = 1.;
        for (min, max, loss) in boxes {
            if !finite(*min) || !finite(*max) || !(0.0..=1.).contains(loss) {
                return None;
            }
            let (mut lo, mut hi) = (0f32, 1f32);
            for i in 0..3 {
                if min[i] >= max[i] {
                    return None;
                }
                let d = b[i] - a[i];
                if d.abs() < 1e-6 {
                    if a[i] < min[i] || a[i] > max[i] {
                        hi = -1.
                    }
                } else {
                    let (x, y) = ((min[i] - a[i]) / d, (max[i] - a[i]) / d);
                    lo = lo.max(x.min(y));
                    hi = hi.min(x.max(y));
                }
            }
            if lo < hi {
                trans *= 1. - loss
            }
        }
        self.occlusion(id, 1. - trans, fade).then_some(1. - trans)
    }
}
#[test]
fn passing_emitter_and_two_walls() {
    let mut m = Mixer::default();
    let c = Clip::pcm(vec![16; 32]).unwrap();
    let id = m
        .loop_at(
            Bus::Music,
            &c,
            0.5,
            Emitter {
                position: [10., 0., 0.],
                near: 1.,
                far: 20.,
            },
            Duration::ZERO,
        )
        .unwrap();
    assert!(m.doppler(id, [-30., 0., 0.], [0.; 3]).unwrap() > 1.);
    assert_eq!(
        m.barriers(
            id,
            &[([2., -1., -1.], [3., 1., 1.], 0.5); 2],
            Duration::ZERO
        ),
        Some(0.75)
    );
    m.render(&mut [[0; 2]; 8192]);
    assert!(m.doppler(id, [30., 0., 0.], [0.; 3]).unwrap() < 1.)
}
