//! Sample-accurate sidechain ducking and linked stereo peak protection.
use super::*;

#[derive(Clone, Copy)]
pub struct Duck {
    pub source: Bus,
    /// Linear trigger level after source bus volume, before any sidechains.
    pub threshold: f32,
    /// Remaining target gain when active.
    pub gain: f32,
    pub attack: Duration,
    pub hold: Duration,
    pub release: Duration,
}
#[derive(Clone, Copy)]
struct Sidechain {
    config: Duck,
    remaining: u64,
    hold: u64,
    ramp: Ramp,
}
impl Sidechain {
    fn tick(&mut self, peaks: &[f32; BUSES]) -> f32 {
        let c = self.config;
        let triggered = peaks[c.source as usize] > c.threshold;
        let active = triggered || self.remaining > 0;
        if triggered {
            self.remaining = self.hold
        } else {
            self.remaining = self.remaining.saturating_sub(1)
        }
        let next = if active { c.gain } else { 1. };
        if next != self.ramp.target {
            self.ramp
                .set(next, if active { c.attack } else { c.release })
        }
        self.ramp.tick()
    }
}
struct Limiter {
    ceiling: f32,
    recovery: f32,
    gain: f32,
}
#[derive(Default)]
pub(super) struct Dynamics {
    chains: [Option<Sidechain>; BUSES],
    limiter: Option<Limiter>,
    meters: Meters,
}
#[derive(Default, Debug, Clone, Copy)]
pub struct Meters {
    pub frames: u64,
    pub reduced_frames: u64,
    pub clipped_frames: u64,
    pub peak_before_limiter: f32,
    pub peak_output: f32,
    peaks: [f32; BUSES],
    reduction: [f32; BUSES],
}
impl Meters {
    pub fn duck_reduction(&self, bus: Bus) -> f32 {
        self.reduction[bus as usize]
    }
    /// Peak after bus volume and ducking, before the master fader.
    pub fn bus(&self, bus: Bus) -> f32 {
        self.peaks[bus as usize]
    }
}
impl Mixer {
    pub fn duck(&mut self, target: Bus, config: Option<Duck>) {
        self.dynamics.chains[target as usize] = config.map(|mut c| {
            c.gain = level(c.gain);
            c.threshold = level(c.threshold);
            Sidechain {
                config: c,
                hold: (c.hold.as_secs_f64() * RATE as f64).round() as u64,
                remaining: 0,
                ramp: Ramp {
                    target: 1.,
                    value: 1.,
                    left: 0,
                },
            }
        })
    }
    /// Optional sample peak ceiling. Instant attack, exponential recovery,
    /// shared gain for both channels. Adds no lookahead latency.
    pub fn limit(&mut self, ceiling: Option<f32>, release: Duration) {
        self.dynamics.limiter = ceiling.map(|v| Limiter {
            ceiling: level(v) * 32767.,
            recovery: if release.is_zero() {
                1.
            } else {
                -(-1. / (RATE as f64 * release.as_secs_f64())).exp_m1() as f32
            },
            gain: 1.,
        })
    }
    /// Clear the measurement interval without disturbing playback or fades.
    pub fn take_meters(&mut self) -> Meters {
        std::mem::take(&mut self.dynamics.meters)
    }
}
fn peak([a, b]: [f32; 2]) -> f32 {
    a.abs().max(b.abs())
}
impl Dynamics {
    pub(super) fn mix(&mut self, buses: [[f32; 2]; BUSES], master: f32) -> [i16; 2] {
        let peaks = buses.map(|s| peak(s) / 32768.);
        let m = &mut self.meters;
        let mut out = [0.; 2];
        for (i, pair) in buses.into_iter().enumerate() {
            let gain = self.chains[i].as_mut().map_or(1., |c| c.tick(&peaks));
            m.reduction[i] = m.reduction[i].max(1. - gain);
            m.peaks[i] = m.peaks[i].max(peaks[i] * gain);
            out[0] += pair[0] * gain;
            out[1] += pair[1] * gain;
        }
        out = out.map(|s| s * master);
        let input = peak(out);
        m.frames += 1;
        m.peak_before_limiter = m.peak_before_limiter.max(input / 32768.);
        if let Some(l) = &mut self.limiter {
            let cap = if input > l.ceiling {
                l.ceiling / input
            } else {
                1.
            };
            l.gain = (l.gain + (1. - l.gain) * l.recovery).min(cap);
            if input > 0. && l.gain < 0.99999 {
                m.reduced_frames += 1
            }
            out = out.map(|s| s * l.gain);
        }
        let rounded = out.map(f32::round);
        if rounded.iter().any(|s| !(-32768.0..=32767.0).contains(s)) {
            m.clipped_frames += 1
        }
        m.peak_output = m.peak_output.max(peak(rounded) / 32768.);
        rounded.map(|s| s as i16)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn clip(pair: [i16; 2]) -> Clip {
        Clip::pcm(pair.into_iter().flat_map(i16::to_le_bytes).collect()).unwrap()
    }
    #[test]
    fn speech_reduces_music_holds_and_restores_at_sample_boundaries() {
        let mut mix = Mixer::default();
        let frames = |n| Duration::from_secs_f64(n as f64 / RATE as f64);
        mix.duck(
            Bus::Music,
            Some(Duck {
                source: Bus::Voice,
                threshold: 0.05,
                gain: 0.25,
                attack: frames(2),
                hold: frames(2),
                release: frames(2),
            }),
        );
        mix.crossfade(Bus::Music, Some(&clip([8000, 0])), 1., Duration::ZERO);
        mix.play(Bus::Voice, &clip([0, 10000]), 1.);
        let mut out = [[0; 2]; 5];
        mix.render(&mut out[..2]);
        mix.render(&mut out[2..]);
        assert_eq!(
            out,
            [[5000, 10000], [2000, 0], [2000, 0], [5000, 0], [8000, 0]]
        );
        let m = mix.take_meters();
        assert_eq!(m.frames, 5);
        assert_eq!(m.bus(Bus::Music), 8000. / 32768.);
        assert_eq!(mix.take_meters().frames, 0);
        mix.volume(Bus::Voice, 0., Duration::ZERO);
        mix.play(Bus::Voice, &clip([0, 10000]), 1.);
        mix.render(&mut out);
        assert_eq!(out, [[8000, 0]; 5]);
    }
    #[test]
    fn stereo_link_preserves_balance_and_reports_overload() {
        for limited in [false, true] {
            let mut mix = Mixer::default();
            if limited {
                mix.limit(Some(0.9), Duration::from_millis(100));
            }
            for _ in 0..2 {
                mix.play(Bus::Effects, &clip([24000, -12000]), 1.)
            }
            let mut out = [[0; 2]; 1];
            mix.render(&mut out);
            let m = mix.take_meters();
            assert!(m.peak_before_limiter > 1.);
            assert_eq!(m.clipped_frames, u64::from(!limited));
            assert_eq!(m.reduced_frames, u64::from(limited));
            if limited {
                assert_eq!(out[0], [29490, -14745])
            }
        }
    }
}
