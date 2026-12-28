use crate::{country::point, game::*};
use anyhow::{Error, Result};
use gw_audio::{Bus, Clip, Emitter, Listener, Mixer, Output, RATE, VoiceId, Zone};
use std::{f32::consts::TAU, path::Path, time::Duration};
pub struct Sound {
    bell: Clip,
    notes: Vec<Clip>,
    foot: Clip,
    output: Option<Output>,
    looping: Option<VoiceId>,
}
fn voice(hz: f32, length: f32, tone: f32) -> Result<Clip> {
    let mut pcm = vec![];
    for n in 0..(RATE as f32 * length) as usize {
        let t = n as f32 / RATE as f32;
        let a = TAU * hz * t;
        let sample = ((a.sin() * 0.56 + (a * 1.995).sin() * 0.16 + (a * 3.).sin() * tone)
            * (-5.7 * t / length).exp()
            * (t * 340.).min(1.)
            * 28000.) as i16;
        let [lo, hi] = sample.to_le_bytes();
        pcm.extend([lo, hi, lo, hi]);
    }
    Ok(Clip::pcm(pcm)?)
}
impl Sound {
    pub fn new(live: bool) -> Result<Self> {
        let bell = if crate::SIEGE {
            gw_media::decode(
                include_bytes!("../../../crates/media/tones/chord.ogg"),
                48000,
            )?
            .clip
        } else {
            Clip::ima_wave(include_bytes!("../bell.wav")).map_err(Error::msg)?
        };
        let notes: Vec<Clip> = [0, 3, 5, 7, 10, 12, 15, 17, -12, -7]
            .into_iter()
            .map(|n| voice(196. * 2f32.powf(n as f32 / 12.), 1.66, 0.06))
            .collect::<Result<_>>()?;
        let foot = voice(106., 0.18, 0.23)?;
        let output = if live {
            Output::open(if crate::SIEGE {
                "The Shattered Kingdom"
            } else {
                "The Living Kingdom"
            })
            .ok()
        } else {
            None
        };
        let looping = output.as_ref().and_then(|o| {
            o.mixer().loop_at(
                Bus::Ambience,
                &notes[8],
                0.14,
                Emitter {
                    position: [1., 2., -14.],
                    near: 3.,
                    far: 42.,
                },
                Duration::from_millis(330),
            )
        });
        Ok(Self {
            bell,
            notes,
            foot,
            output,
            looping,
        })
    }
    pub fn tick(&self, g: &Game, ring: bool, step: bool) {
        let Some(o) = &self.output else { return };
        let mut mix = o.mixer();
        self.events(g, ring, step, |c, b, v| mix.play(b, c, v));
        if let Some(id) = self.looping {
            let t = g.tick as f32 / HZ;
            let point = point(g.pos);
            let fade = Duration::from_millis(48);
            mix.listen(
                Listener {
                    position: [point.x, point.y + 1.61, point.z],
                    right: [g.facing.y, 0., g.facing.x],
                },
                fade,
            );
            mix.move_emitter(id, [14. * t.sin(), 1.22, 1.], fade);
            mix.doppler(id, [14. * t.cos(), 0., 0.], [0.; 3]);
            mix.barriers(
                id,
                &[
                    ([-6., 0., -18.], [6., 6., -17.], 0.76),
                    ([-6., 0., 17.], [6., 6., 18.], 0.76),
                ],
                fade,
            );
            mix.zones(
                &HALLS.map(|z| Zone {
                    center: [0., 1., -z],
                    radius: 6.,
                    blend: 1.7,
                    send: 0.5,
                    decay: 0.64,
                }),
                fade,
            );
        }
    }
    fn events<'a>(
        &'a self,
        g: &Game,
        ring: bool,
        step: bool,
        mut play: impl FnMut(&'a Clip, Bus, f32),
    ) {
        let n = g.tick - 1;
        if n % 15 == 0 {
            let b = (n / 15) as usize;
            let verse = b / 32;
            if b % 4 == 0 {
                play(&self.notes[8 + (b / 8) % 2], Bus::Music, 0.19)
            }
            if b % 16 < 12 || b % 2 == 0 {
                play(
                    &self.notes[[0, 2, 3, 5, 6, 3, 2, 1, 0, 3, 4, 3, 2, 1, 0, 2][(b + verse) % 16]],
                    Bus::Music,
                    0.18,
                )
            }
        }
        if ring {
            play(&self.bell, Bus::Effects, 0.65)
        }
        if step {
            play(
                &self.foot,
                Bus::Effects,
                if g.mounted() { 0.27 } else { 0.11 },
            )
        }
    }
    pub fn export(path: &Path, start: u32, ticks: u32) -> Result<()> {
        let sound = Self::new(false)?;
        let mut events = vec![];
        let p = rules()?;
        let mut g = Game::default();
        anyhow::ensure!(
            start <= TICKS && ticks > 0 && ticks <= TICKS + 120,
            "bad interval"
        );
        let unit = RATE as usize / HZ as usize;
        for n in 0..start + ticks {
            let before = foot(&g);
            let resolved = g.step(g.pilot(), &p)?;
            if n >= start {
                sound.events(&g, resolved.is_some(), foot(&g) != before, |c, b, v| {
                    events.push(((n - start) as usize * unit, (c, b, v)))
                })
            }
        }
        Mixer::default().write_wav_events(
            std::fs::File::create(path)?,
            ticks as usize * unit,
            &events,
            |m, &(clip, bus, v)| m.play(bus, clip, v),
        )?;
        Ok(())
    }
}
pub fn foot(g: &Game) -> u32 {
    (g.distance / 0.96) as u32
}
#[test]
fn chime() {
    let frames = Sound::new(false).unwrap().bell.frames();
    if crate::SIEGE {
        assert!((23_000..=25_000).contains(&frames), "{frames}");
    } else {
        assert!(frames >= 57_000);
    }
}
