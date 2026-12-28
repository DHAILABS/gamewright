//! All sources are generated at load. Simulation ticks are exactly 400 stereo frames.
use super::{battle::*, pose::Pose, shots::shot};
use glam::Vec3;
use gw_audio::{Bus, Clip, Emitter, Listener, Mixer, Output, RATE, Zone};
use std::{f32::consts::TAU, time::Duration};

fn sine(cycles: f32) -> f32 {
    (cycles * TAU).sin()
}
fn note(key: i32) -> f32 {
    440. * 2f32.powf((key - 69) as f32 / 12.)
}
fn pcm(data: Vec<[f32; 2]>) -> Clip {
    Clip::pcm(
        data.into_iter()
            .flatten()
            .flat_map(|v| ((v.clamp(-1., 1.) * 32767.) as i16).to_le_bytes())
            .collect(),
    )
    .unwrap()
}
fn instrument(seconds: f32, mut f: impl FnMut(f32, f32, f32) -> f32) -> Clip {
    let mut seed = 91u32;
    let mut low = 0.;
    pcm((0..(seconds * RATE as f32) as u32)
        .map(|n| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let white = (seed >> 8) as f32 / 8388608. - 1.;
            low += 0.09 * (white - low);
            let t = n as f32 / RATE as f32;
            let gate = smooth(t * 460.) * smooth((seconds - t) * 25.);
            [f(t, white, low) * gate; 2]
        })
        .collect())
}
// Fourteen bars. Detuned low strings, answered by struck glass and skin drums.
fn score() -> Clip {
    let mut track = vec![[0f32; 2]; (RATE * SECONDS) as usize];
    let mut add = |start: f32, dur: f32, pan: f32, sound: &dyn Fn(f32) -> f32| {
        for (j, pair) in track
            .iter_mut()
            .skip((start * RATE as f32) as usize)
            .take((dur * RATE as f32) as usize)
            .enumerate()
        {
            let t = j as f32 / RATE as f32;
            let s = sound(t) * smooth(t * 250.) * smooth((dur - t) * 15.);
            pair[0] += s * (1. - pan);
            pair[1] += s * (1. + pan);
        }
    };
    let roots = [38, 38, 34, 36, 38, 38, 34, 41, 36, 34, 33, 33, 38, 38];
    for (i, key) in roots.into_iter().enumerate() {
        let start = i as f32 * 2.;
        let base = note(key);
        let third = if matches!(key, 38 | 33) { 3 } else { 4 };
        let weight = if i == 6 || i == 13 { 0.46 } else { 1. };
        for (j, offset) in [0, 7, 12, 12 + third, 19, 24, 31].into_iter().enumerate() {
            let f = note(key + offset);
            let pan = if j % 2 == 0 { 0.31 } else { -0.31 };
            add(start, 2.92, pan, &|t| {
                let a = t * f + 0.033 * sine(t * 4.3);
                let env = smooth(t * 1.65) * smooth((2.92 - t) * 0.96);
                weight
                    * env
                    * (0.043 / (1. + 0.33 * j as f32))
                    * (sine(a) + sine(a * 1.005) + 0.41 * sine(a * 1.996) + 0.21 * sine(a * 3.))
            });
        }
        if i < 13 {
            add(start, 1.91, 0., &|t| {
                0.105 * weight * sine(base * t * 0.5) * smooth((1.9 - t) * 1.1)
            });
            for offset in [0., 0.75, 1., 1.5, 1.75] {
                if i % 2 == 0 && offset > 1. || i == 6 && offset != 0. || i == 11 && offset >= 0.75
                {
                    continue;
                }
                let gain = if offset == 0. { 0.26 } else { 0.13 };
                add(start + offset, 1.2, 0., &|t| {
                    let a = 52. * t + 3.9 * (1. - (-23. * t).exp());
                    gain * weight
                        * ((sine(a) + 0.57 * sine(a * 1.52)) * (-5. * t).exp()
                            + 0.32 * sine(239. * t + 0.6 * sine(481. * t)) * (-27. * t).exp())
                });
            }
        }
        for (j, k) in [0, 7, 12, 7, 0, 7, 12 + third, 12].into_iter().enumerate() {
            if !(2..=11).contains(&i) || i == 6 || i == 11 && j > 2 {
                continue;
            }
            let f = note(key + k);
            add(
                start + j as f32 * 0.25,
                0.48,
                0.15 * sine(j as f32 / 8.),
                &|t| {
                    let a = f * t;
                    0.078
                        * smooth(t * 31.)
                        * (-8.4 * t).exp()
                        * (sine(a)
                            + 0.48 * sine(2. * a)
                            + 0.33 * sine(3. * a)
                            + 0.19 * sine(4.02 * a))
                },
            );
        }
    }
    for (start, k) in [
        (0., 74),
        (1.5, 69),
        (3., 72),
        (4., 74),
        (6., 76),
        (8., 77),
        (10., 76),
        (12., 72),
        (13., 74),
        (13.75, 77),
        (14.5, 81),
        (16., 79),
        (18., 77),
        (19., 76),
        (20., 73),
        (23., 74),
        (24.5, 69),
        (25.5, 74),
    ] {
        let f = note(k);
        for echo in 0..3 {
            let pan = if echo == 1 { 0.48 } else { -0.22 };
            add(start + echo as f32 * 0.369, 3.35, pan, &|t| {
                0.061
                    * 0.36f32.powi(echo)
                    * (-1.42 * t).exp()
                    * (sine(f * t)
                        + 0.59 * sine(f * 1.002 * t)
                        + 0.25 * sine(f * 2.005 * t)
                        + 0.18 * sine(f * 3.07 * t) * (-4. * t).exp())
            });
        }
    }
    pcm(track)
}
#[derive(Clone, Copy)]
enum Cue {
    Ear(Listener),
    Play(usize, Vec3, f32),
}
fn listen(t: u32, reduced: bool) -> Cue {
    let sight = shot(t as f32 / HZ as f32, reduced).0;
    Cue::Ear(Listener {
        position: sight.eye.to_array(),
        right: sight.forward.cross(Vec3::Y).normalize().to_array(),
    })
}
fn cues(b: &Battle, reduced: bool, mut send: impl FnMut(Cue)) {
    send(listen(b.tick, reduced));
    for &e in &b.events {
        let (id, pos, gain) = match e {
            Event::Wind(o) => (
                0,
                Pose::sample(b, o.who).source(o.spell),
                if o.who % 16 == 0 { 0.44 } else { 0.055 },
            ),
            Event::Step(i) => (
                1,
                Pose::sample(b, i).soles[((b.tick - (i * 7 % 28) as u32) / 52 - 1) as usize % 2]
                    .translation
                    .into(),
                0.125,
            ),
            Event::Release(o) => {
                let (index, gain) = match o.spell {
                    Spell::Shot => (2, 0.34),
                    Spell::Beam => (3, 0.31),
                    Spell::Ward => (4, 0.39),
                    Spell::Mend => (5, 0.41),
                    Spell::Wave => (6, 0.96),
                };
                (
                    index,
                    Pose::sample(b, o.who).source(o.spell),
                    if o.who % 16 == 0 { gain } else { gain * 0.51 },
                )
            }
            Event::Hit(o, blocked) => (
                if blocked { 7 } else { 8 },
                contact_point(b, o),
                if o.to == 0 && blocked {
                    0.13
                } else if o.to % 16 == 0 {
                    0.63
                } else {
                    0.37
                },
            ),
            Event::Pulse(i) => (6, home(i), 0.22),
            Event::Break(o) => (7, home(o.who), 0.43),
        };
        send(Cue::Play(id, pos, gain));
    }
}
struct Bank {
    music: Clip,
    sounds: [Clip; 9],
}
impl Bank {
    fn new() -> Self {
        Self {
            music: score(),
            sounds: [
                instrument(0.92, |t, _, n| {
                    t * t
                        * (n * 0.66
                            + 0.27 * sine(138. * t + 270. * t * t)
                            + 0.22 * sine(206. * t + 138. * t * t))
                }),
                instrument(0.29, |t, w, n| {
                    (-26. * t).exp()
                        * (0.68 * sine(95. * t + 2. * (1. - (-21. * t).exp()))
                            + 0.35 * w
                            + 0.55 * n)
                }),
                instrument(0.93, |t, _, n| {
                    (-4. * t).exp()
                        * (n * 1.9 + 0.54 * sine(79. * t + 13. * (1. - (-19. * t).exp())))
                }),
                instrument(1.23, |t, w, n| {
                    0.23 * sine(77. * t + 0.37 * sine(t * 37.))
                        + n * 0.54
                        + 0.14 * w * sine(t * 11.).powi(18)
                }),
                instrument(1.95, |t, _, n| {
                    (-2.7 * t).exp()
                        * (0.35 * sine(294. * t)
                            + 0.24 * sine(441. * t)
                            + 0.31 * sine(588.8 * t)
                            + n)
                }),
                instrument(2.21, |t, _, _| {
                    [587.33, 880., 1174.66]
                        .iter()
                        .enumerate()
                        .map(|(j, f)| {
                            let d = (t - j as f32 * 0.135).max(0.);
                            0.31 * sine(f * d) * (-2.7 * d).exp()
                        })
                        .sum()
                }),
                instrument(3.31, |t, w, n| {
                    0.64 * sine(42. * t + 3.4 * (1. - (-32. * t).exp())) * (-2.9 * t).exp()
                        + 0.26 * w * (-24. * t).exp()
                        + 1.21 * n * (-1.67 * t).exp()
                        + 0.21 * sine(62. * t + 1.8 * sine(2.6 * t)) * (-1.6 * t).exp()
                }),
                instrument(0.84, |t, w, _| {
                    (-7. * t).exp() * (0.38 * sine(965. * t) + 0.2 * sine(1453. * t) + 0.31 * w)
                }),
                instrument(1.22, |t, w, n| {
                    0.48 * w * (-34. * t).exp()
                        + n * 1.38 * (-4.7 * t).exp()
                        + 0.63 * sine(58. * t + 2.8 * (1. - (-30. * t).exp())) * (-7. * t).exp()
                }),
            ],
        }
    }
    fn begin(&self, m: &mut Mixer) {
        m.limit(Some(0.78), Duration::from_millis(95));
        m.zones(
            &[Zone {
                center: [0.; 3],
                radius: 30.,
                blend: 4.,
                send: 0.54,
                decay: 0.71,
            }],
            Duration::ZERO,
        );
        m.crossfade(
            Bus::Music,
            Some(&self.music),
            0.91,
            Duration::from_millis(85),
        );
    }
    fn play(&self, m: &mut Mixer, c: Cue) {
        match c {
            Cue::Ear(ear) => m.listen(ear, Duration::from_millis(8)),
            Cue::Play(i, p, gain) => {
                m.play_at(
                    Bus::Effects,
                    &self.sounds[i],
                    gain,
                    Emitter {
                        position: p.to_array(),
                        near: 3.9,
                        far: 29.,
                    },
                );
            }
        }
    }
}
pub fn export(path: &std::path::Path, reduced: bool) -> anyhow::Result<()> {
    let bank = Bank::new();
    let mut mix = Mixer::default();
    bank.begin(&mut mix);
    let mut score = vec![(0, listen(0, reduced))];
    let mut game = Battle::new();
    for tick in 1..SECONDS * HZ {
        game.step();
        cues(&game, reduced, |c| {
            score.push(((tick * RATE / HZ) as usize, c))
        });
    }
    mix.write_wav_events(
        std::io::BufWriter::new(std::fs::File::create(path)?),
        (RATE * SECONDS) as usize,
        &score,
        |m, &c| bank.play(m, c),
    )?;
    let meters = mix.take_meters();
    eprintln!("{meters:?}");
    anyhow::ensure!(meters.clipped_frames == 0 && meters.peak_output > 0.1);
    Ok(())
}
pub struct Live(Output, Bank);
impl Live {
    pub fn open() -> Option<Self> {
        let out = Output::open("The Last Ward").ok()?;
        let bank = Bank::new();
        bank.begin(&mut out.mixer());
        Some(Self(out, bank))
    }
    pub fn tick(&self, game: &Battle, reduced: bool) {
        let mut m = self.0.mixer();
        cues(game, reduced, |c| self.1.play(&mut m, c));
    }
}
