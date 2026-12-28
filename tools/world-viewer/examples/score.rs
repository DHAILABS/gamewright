//! Original plucked and bowed textures for the three sample films.
use gw_audio::{Bus, Clip, Mixer, RATE};
use std::f32::consts::TAU;
use world_viewer::film::{Sequence, Shot};
fn note(hz: f32, seconds: f32, pluck: f32, pan: f32) -> std::io::Result<Clip> {
    let n = (RATE as f32 * seconds) as usize;
    let mut pcm = Vec::with_capacity(n * 4);
    for i in 0..n {
        let t = i as f32 / RATE as f32;
        let u = t / seconds;
        let attack = (t * (3. + 120. * pluck)).min(1.);
        let envelope = attack * (1. - u).powf(1.3 + 2. * pluck);
        for side in [-1., 1.] {
            let angle = TAU * hz * t * (1. + side * 0.0008) + 0.1 * (t * 17.).sin();
            let v = angle.sin()
                + 0.24 * (angle * 2.001).sin()
                + 0.1 * (angle * 3.004).sin()
                + 0.18 * pluck * (angle * 5.01).sin();
            pcm.extend_from_slice(
                &((v * envelope * (1. + side * pan) * 5400.) as i16).to_le_bytes(),
            );
        }
    }
    Clip::pcm(pcm)
}
fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let title = args.next().unwrap_or("wilderness".into());
    let path = args.next().unwrap_or(format!("{title}.wav"));
    let (base, chords) = match title.as_str() {
        "wilderness" => (146.83, [[0, 7, 14], [5, 12, 16], [-2, 5, 14]]),
        "city" => (164.81, [[0, 4, 11], [5, 9, 12], [7, 11, 14]]),
        "observatory" => (110., [[0, 7, 15], [-4, 3, 12], [-2, 5, 10]]),
        _ => anyhow::bail!("unknown film"),
    };
    let seq = Sequence::new(
        24,
        288,
        (0..3)
            .map(|i| Shot {
                camera: i,
                frame: i * 96,
                start_seconds: 0.,
                rate: 1.,
            })
            .collect(),
    )?;
    let mut events = vec![];
    for frame in 0..288 {
        let stamp = seq.sample(frame).unwrap();
        let chord = chords[stamp.camera as usize];
        let frequency = |key: i32| base * 2f32.powf(key as f32 / 12.);
        if stamp.cut {
            for key in chord {
                events.push((frame, note(frequency(key - 12), 4., 0.01, 0.)?));
            }
        }
        let k = (frame % 96) / 12;
        if frame % 12 == 0 && k != 6 {
            let key = chord[[0, 1, 2, 1, 0, 2, 1, 1][k as usize]] + if k == 4 { 12 } else { 0 };
            events.push((
                frame,
                note(
                    frequency(key),
                    1.7f32.min((288 - frame) as f32 / 24.),
                    0.8,
                    if k % 2 == 0 { 0.37 } else { -0.37 },
                )?,
            ));
        }
    }
    seq.soundtrack(
        &mut Mixer::default(),
        std::fs::File::create(path)?,
        &events,
        |m, c| m.play(Bus::Music, c, 0.8),
    )
}
