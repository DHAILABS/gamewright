//! Sample-locked looping music stems. Silent layers continue to advance.
use super::*;
#[derive(Default)]
pub(super) struct Stems {
    tracks: Vec<(Clip, Ramp)>,
    cursor: usize,
    stopping: bool,
}
impl Stems {
    pub(super) fn render(&mut self, out: &mut [f32; 2], bus: f32) {
        if self.tracks.is_empty() {
            return;
        }
        for (clip, power) in &mut self.tracks {
            let b = &clip.0[self.cursor..];
            let scale = power.tick().sqrt() * bus;
            for (s, pair) in out.iter_mut().zip(b.chunks_exact(2)) {
                *s += i16::from_le_bytes([pair[0], pair[1]]) as f32 * scale;
            }
        }
        self.cursor = (self.cursor + 4) % (self.tracks[0].0.frames()*4);
    }
    pub(super) fn stop(&mut self, fade: Duration) {
        for (_, gain) in &mut self.tracks {
            gain.set(0., fade);
        }
        self.stopping = true;
    }
    pub(super) fn release(&mut self) {
        if self.stopping && self.tracks.iter().all(|(_, r)| r.left == 0) {
            self.tracks.clear();
        }
    }
}
impl Mixer {
    /// Replace the stem group. Use stem_mix for uninterrupted transitions.
    pub fn stems(&mut self, clips: &[Clip], gains: &[f32]) -> Result<(), &'static str> {
        if !(1..=16).contains(&clips.len())
            || clips.len() != gains.len()
            || clips.iter().any(|c| c.frames() != clips[0].frames())
            || gains.iter().any(|v| !(0.0..=1.).contains(v))
        {
            return Err("expected equal-length music stems and one gain per stem");
        }
        self.stems = Stems {
            tracks: clips
                .iter()
                .cloned()
                .map(|c| (c, Ramp::default()))
                .collect(),
            ..Default::default()
        };
        self.stem_mix(gains, Duration::ZERO)
    }
    pub fn stem_mix(&mut self, gains: &[f32], fade: Duration) -> Result<(), &'static str> {
        if gains.len() != self.stems.tracks.len() || gains.iter().any(|v| !(0.0..=1.).contains(v)) {
            return Err("invalid stem gains");
        }
        self.stems.stopping = false;
        for ((_, power), gain) in self.stems.tracks.iter_mut().zip(gains) {
            if power.target != gain * gain || fade.is_zero() {
                power.set(gain * gain, fade);
            }
        }
        Ok(())
    }
}
#[test]
fn silent_stems_keep_phase_and_bad_changes_are_atomic() {
    let music = |base: i16| {
        Clip::pcm(
            (1..=4)
                .flat_map(|i| [base * i; 2])
                .flat_map(i16::to_le_bytes)
                .collect(),
        )
        .unwrap()
    };
    let mut mix = Mixer::default();
    mix.stems(&[music(10), music(100)], &[1., 0.]).unwrap();
    mix.render(&mut [[0; 2]; 3]);
    mix.stem_mix(&[0., 1.], Duration::ZERO).unwrap();
    assert!(mix.stem_mix(&[0., f32::NAN], Duration::ZERO).is_err());
    let mut out = [[0; 2]; 2];
    mix.render(&mut out);
    assert_eq!(out, [[400; 2], [100; 2]]);
    mix.stop(Bus::Music, Duration::ZERO);
    mix.render(&mut out);
    assert_eq!(out, [[0; 2]; 2]);
}
