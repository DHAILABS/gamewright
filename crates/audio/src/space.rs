//! Listener zones, diffuse stereo tails and state-driven music transitions.
use super::*;

#[derive(Clone, Copy, Debug)]
pub struct Zone {
    pub center: [f32; 3],
    pub radius: f32,
    pub blend: f32,
    pub send: f32,
    pub decay: f32,
}
pub(super) struct Reverb {
    lines: [Vec<f32>; 4],
    indices: [usize; 4],
    active: bool,
    wet: Ramp,
    feedback: Ramp,
}
impl Default for Reverb {
    fn default() -> Self {
        Self {
            lines: [1423, 1559, 1741, 1999].map(|n| vec![0.; n]),
            indices: [0; 4],
            active: false,
            wet: Default::default(),
            feedback: Default::default(),
        }
    }
}
impl Reverb {
    pub(super) fn process(&mut self, sums: &mut [[f32; 2]; BUSES]) {
        let gain = self.wet.tick();
        let decay = self.feedback.tick();
        if gain == 0. {
            if self.active {
                for line in &mut self.lines {
                    line.fill(0.);
                }
                self.active = false;
            }
            return;
        }
        self.active = true;
        let [a, b, c, d] = std::array::from_fn(|i| self.lines[i][self.indices[i]]);
        let sum = 0.5 * (a + b + c + d);
        let source = [Bus::Effects, Bus::Voice, Bus::Ambience]
            .iter()
            .map(|&bus| {
                let [l, r] = sums[bus as usize];
                (l + r) * 0.125
            })
            .sum::<f32>();
        for (i, v) in [a, b, c, d].into_iter().enumerate() {
            let line = &mut self.lines[i];
            line[self.indices[i]] = source + (sum - v) * decay;
            self.indices[i] = (self.indices[i] + 1) % line.len();
        }
        let ambient = &mut sums[Bus::Ambience as usize];
        ambient[0] += gain * (a + c);
        ambient[1] += gain * (b + d);
    }
}
impl Mixer {
    /// Pick the strongest audible zone. Equal weights prefer the first entry.
    pub fn zones(&mut self, zones: &[Zone], fade: Duration) {
        let mut wet = 0.;
        let mut decay = 0.;
        for z in zones {
            if !z.radius.is_finite() || z.radius <= 0. || !z.blend.is_finite() {
                continue;
            }
            let d = z
                .center
                .iter()
                .zip(self.listener.position)
                .map(|(x, y)| (x - y).powi(2))
                .sum::<f32>()
                .sqrt();
            let gain =
                level(z.send) * level((z.radius - d) / z.blend.clamp(0.001, z.radius.max(0.001)));
            if gain > wet {
                wet = gain;
                decay = level(z.decay) * 0.96;
            }
        }
        self.reverb.wet.set(wet, fade);
        self.reverb.feedback.set(decay, fade);
    }
}
#[derive(Default)]
pub struct Score {
    current: Option<String>,
}
impl Score {
    /// Evaluate every tick. Staying in a state never restarts its music.
    pub fn transition(
        &mut self,
        mixer: &mut Mixer,
        state: Option<(&str, &Clip)>,
        gain: f32,
        fade: Duration,
    ) -> bool {
        if state.map(|s| s.0) == self.current.as_deref() {
            return false;
        }
        mixer.crossfade(Bus::Music, state.map(|s| s.1), gain, fade);
        self.current = state.map(|s| s.0.into());
        true
    }
}
#[test]
fn zone_tail_is_stereo_and_does_not_affect_ui() {
    let impulse = Clip::pcm([10000i16.to_le_bytes(); 2].concat()).unwrap();
    for (bus, tail) in [(Bus::Effects, true), (Bus::Ui, false)] {
        let mut m = Mixer::default();
        m.zones(
            &[Zone {
                center: [0.; 3],
                radius: 5.,
                blend: 1.,
                send: 1.,
                decay: 0.6,
            }],
            Duration::ZERO,
        );
        m.play(bus, &impulse, 1.);
        let mut samples = vec![[0; 2]; 6000];
        m.render(&mut samples);
        assert_eq!(samples[1423][0] != 0, tail);
        assert_eq!(samples[1559][1] != 0, tail);
        assert_eq!(samples[1423][1], 0);
        m.zones(&[], Duration::ZERO);
        m.render(&mut samples);
        assert!(samples.iter().all(|s| *s == [0; 2]));
        let mut music = Score::default();
        assert!(music.transition(&mut m, Some(("town", &impulse)), 1., Duration::ZERO));
        assert!(!music.transition(&mut m, Some(("town", &impulse)), 1., Duration::ZERO));
    }
}
