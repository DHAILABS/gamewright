//! Original stereo score and game cues. The same events feed live and offline mixing.
use super::{Game, Scenario, scripted};
use anyhow::Result;
use gw_audio::{Bus, Clip, Mixer, Output, RATE};
use std::{f32::consts::TAU, path::Path};

fn voice(seconds: f32, mut sample: impl FnMut(f32, f32) -> f32) -> Result<Clip> {
    let mut pcm = Vec::new();
    for i in 0..(seconds * RATE as f32) as usize {
        let t = i as f32 / RATE as f32;
        let envelope = (t * 200.).min(1.) * ((seconds - t) * 9.).min(1.);
        for side in [-1., 1.] {
            let v = sample(t, side) * envelope;
            pcm.extend(((v.clamp(-1., 1.) * 32767.) as i16).to_le_bytes());
        }
    }
    Ok(Clip::pcm(pcm)?)
}
fn chime(hz: f32, seconds: f32) -> Result<Clip> {
    voice(seconds, |t, side| {
        let phase = TAU * (hz + side * 0.23) * t;
        (phase.sin() * 0.48
            + (2.006 * phase).sin() * 0.23
            + (2.98 * phase).sin() * 0.14 * (-2. * t).exp())
            * (-3.4 * t / seconds).exp()
    })
}
pub struct Score {
    sounds: Vec<Clip>,
    output: Option<Output>,
}
impl Score {
    fn build() -> Result<Self> {
        let mut rng = 0xa3031eu32;
        let mut noise = || {
            rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
            ((rng >> 8) as f32 / 8388608.) - 1.
        };
        let mut sounds = vec![
            voice(0.75, |t, s| {
                ((TAU * t * (145. + 420. * t + s)).sin() * 0.32 + noise() * 0.1)
                    * (t * 4.18879).sin()
            })?,
            voice(1.2, |t, _| {
                ((TAU * t * (55. + 110. * (-12. * t).exp())).sin() * 0.72 + noise() * 0.21)
                    * (-5. * t).exp()
            })?,
            voice(1.7, |t, s| {
                [659., 984., 1568., 2035.]
                    .into_iter()
                    .enumerate()
                    .map(|(i, f)| {
                        let a = t - i as f32 * 0.071;
                        if a < 0. {
                            0.
                        } else {
                            (TAU * (f + s) * a).sin() * 0.28 * (-4. * a).exp()
                        }
                    })
                    .sum()
            })?,
            chime(146.83, 4.)?,
            voice(0.14, |t, _| {
                (noise() * 0.21 + (TAU * t * 96.).sin() * 0.53) * (-26. * t).exp()
            })?,
            voice(1.2, |t, s| {
                noise() * 0.043 + (TAU * t * (97.99 + s * 0.5)).sin() * 0.075
            })?,
        ];
        for hz in [293.66, 440., 587.33, 659.25, 392., 493.88] {
            sounds.push(chime(hz, 2.35)?);
        }
        Ok(Self {
            sounds,
            output: None,
        })
    }
    pub fn live() -> Result<Self> {
        let mut score = Self::build()?;
        score.output = Output::open("The Hollow Bell").ok();
        Ok(score)
    }
    fn cues(g: &Game, prev: Option<super::game::Cast>, mut emit: impl FnMut(usize, f32)) {
        let t = g.ticks.saturating_sub(1);
        if t % 30 == 0 {
            let phrase = [
                0, 1, 2, 1, 4, 5, 2, 3, 4, 0, 5, 1, 3, 2, 1, 4, 0, 1, 2, 3, 2, 1, 0, 1,
            ];
            emit(6 + phrase[(t / 30 % 24) as usize], 0.15);
        }
        if g.stage == 1 && t % 60 == 0 {
            emit(5, 0.55);
        }
        if g.velocity.length() > 1. && g.actor.grounded() && t % 17 == 0 {
            emit(4, 0.17);
        }
        if g.cast.is_some() && prev.is_none() {
            emit(0, 0.45);
        }
        if let Some(c) = prev
            && g.cast.is_none()
        {
            emit(usize::from(c.element), 0.66);
        }
    }
    pub fn tick(&self, g: &Game, prev: Option<super::game::Cast>) {
        if let Some(output) = &self.output {
            Self::cues(g, prev, |id, volume| {
                output.mixer().play(Bus::Effects, &self.sounds[id], volume)
            });
        }
    }
    pub fn export(route: &Scenario, path: &Path) -> Result<()> {
        let score = Self::build()?;
        let mut game = Game::new()?;
        let mut events = vec![];
        let samples = (RATE / 60) as usize;
        for tick in 0..720 {
            let prev = game.cast;
            game.step(scripted(route, tick))?;
            Self::cues(&game, prev, |id, volume| {
                events.push((tick as usize * samples, (id, volume)))
            });
        }
        Mixer::default().write_wav_events(
            std::fs::File::create(path)?,
            720 * samples,
            &events,
            |m, &(id, volume)| m.play(Bus::Effects, &score.sounds[id], volume),
        )?;
        Ok(())
    }
}
