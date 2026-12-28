//! A pentatonic travelling theme. Gameplay and exports use the same events.
use crate::game::{Journey, Run, district};
use anyhow::Result;
use gw_audio::{Bus, Clip, Mixer, Output, RATE};
use std::{f32::consts::TAU, path::Path};
pub struct Score {
    samples: Vec<Clip>,
    output: Option<Output>,
}
fn clip(seconds: f32, mut sample: impl FnMut(f32, f32) -> f32) -> Result<Clip> {
    let mut pcm = Vec::new();
    for n in 0..(seconds * RATE as f32) as usize {
        let t = n as f32 / RATE as f32;
        for side in [-1., 1.] {
            let f = sample(t, side) * (t * 180.).min(1.) * ((seconds - t) * 16.).min(1.);
            pcm.extend(((f.clamp(-1., 1.) * 32766.) as i16).to_le_bytes());
        }
    }
    Ok(Clip::pcm(pcm)?)
}
impl Score {
    pub fn build(live: bool) -> Result<Self> {
        let mut samples = vec![];
        for note in [0., 2., 4., 7., 9., 12., 14., 16., -12., -17., -15., -8.] {
            let f = 220. * 2f32.powf(note / 12.);
            samples.push(clip(2.3, |t, d| {
                let phase = TAU * t * (f + d * 0.32);
                (0.56 * phase.sin() + 0.22 * (2.002 * phase).sin() + 0.11 * (3.01 * phase).sin())
                    * (-t * if note < 0. { 1.6 } else { 2.5 }).exp()
            })?);
        }
        let mut seed = 8101u32;
        for (time, hz) in [(0.13, 90.), (0.8, 180.), (1.4, 53.)] {
            samples.push(clip(time, |t, _| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = (seed >> 8) as f32 / 8388608. - 1.;
                (0.25 * noise + 0.48 * (t * TAU * (hz + 50. * (-t * 6.).exp())).sin())
                    * (-t * 5. / time).exp()
            })?)
        }
        Ok(Self {
            samples,
            output: if live {
                Output::open("The Long Road").ok()
            } else {
                None
            },
        })
    }
    fn cues(j: &Journey, event: bool, pickup: bool, step: bool, mut push: impl FnMut(usize, f32)) {
        let n = j.tick - 1;
        if n % 32 == 0 {
            let beat = (n / 32) as usize;
            let offset = district(j.m());
            if beat % 4 == 0 {
                push(8 + (beat / 4 + offset) % 4, 0.22)
            }
            let mel = [0, 2, 3, 5, 4, 3, 2, 1, 4, 6, 3, 5, 2, 1, 0, 3];
            if beat % 32 < 18 || beat % 4 == 2 {
                push(mel[(beat + offset) % 16], 0.14)
            }
        }
        if step {
            push(if j.swimming() { 13 } else { 12 }, 0.17)
        }
        if event {
            push(14, 0.47);
            push(5, 0.33);
            push(7, 0.22)
        }
        if pickup {
            push(6, 0.34);
            push(4, 0.27)
        }
    }
    pub fn tick(&self, j: &Journey, event: bool, pickup: bool, step: bool) {
        if let Some(output) = &self.output {
            Self::cues(j, event, pickup, step, |i, v| {
                output.mixer().play(
                    if i < 12 { Bus::Music } else { Bus::Effects },
                    &self.samples[i],
                    v,
                )
            });
        }
    }
    pub fn export(path: &Path, seconds: usize) -> Result<()> {
        anyhow::ensure!((1..=640).contains(&seconds), "duration out of bounds");
        let mut game = Run::default();
        let score = Self::build(false)?;
        let mut events = vec![];
        for n in 0..seconds * 60 {
            let old = game.j.flecks;
            let foot = game.j.stride / 1060;
            let done = game.step(game.j.pilot())?.is_some();
            Self::cues(
                &game.j,
                done,
                game.j.flecks != old,
                foot != game.j.stride / 1060,
                |i, v| events.push((n * (RATE / 60) as usize, (i, v))),
            );
        }
        Mixer::default().write_wav_events(
            std::fs::File::create(path)?,
            seconds * RATE as usize,
            &events,
            |m, &(i, v)| m.play(Bus::Effects, &score.samples[i], v),
        )?;
        Ok(())
    }
}
