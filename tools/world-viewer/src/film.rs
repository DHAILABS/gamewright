//! Frame-addressable offline recording.
use std::{ops::Range, path::Path};
/// Sample absolute seconds at frame/fps, including when resuming a partial take.
/// Existing frames in this range are replaced.
pub fn record(
    dir: &Path,
    fps: u32,
    frames: Range<u32>,
    mut render: impl FnMut(u32, f64) -> anyhow::Result<image::RgbaImage>,
) -> anyhow::Result<()> {
    anyhow::ensure!(fps > 0, "frame rate must be positive");
    std::fs::create_dir_all(dir)?;
    for frame in frames {
        render(frame, f64::from(frame) / f64::from(fps))?
            .save(dir.join(format!("frame-{frame:06}.png")))?;
    }
    Ok(())
}

/// Non-overlapping shots. The first shot starts at frame zero. Every shot
/// advances a local animation clock from its in point, at the selected rate.
#[derive(Clone, Debug)]
pub struct Shot<K> {
    pub camera: K,
    pub frame: u32,
    pub start_seconds: f64,
    pub rate: f64,
}
pub struct Sequence<K> {
    fps: u32,
    frames: u32,
    shots: Vec<Shot<K>>,
}
#[derive(Clone, Debug)]
pub struct Sample<K> {
    pub camera: K,
    pub cut: bool,
    pub seconds: f64,
    pub audio: std::ops::Range<usize>,
}
impl<K: Copy> Sequence<K> {
    pub fn new(fps: u32, frames: u32, shots: Vec<Shot<K>>) -> anyhow::Result<Self> {
        anyhow::ensure!(
            (1..=1000).contains(&fps)
                && frames > 0
                && shots.first().is_some_and(|s| s.frame == 0)
                && shots.windows(2).all(|w| w[0].frame < w[1].frame)
                && shots.iter().all(|s| s.frame < frames
                    && s.rate.is_finite()
                    && s.start_seconds.is_finite()
                    && s.rate.abs() <= 128.),
            "invalid shot list"
        );
        let s = Self { fps, frames, shots };
        anyhow::ensure!(s.audio_index(frames) <= usize::MAX as u64);
        Ok(s)
    }
    fn audio_index(&self, frame: u32) -> u64 {
        u64::from(frame) * u64::from(gw_audio::RATE) / u64::from(self.fps)
    }
    pub fn sample(&self, frame: u32) -> Option<Sample<K>> {
        if frame >= self.frames {
            return None;
        }
        let shot = &self.shots[self.shots.partition_point(|s| s.frame <= frame) - 1];
        let seconds =
            shot.start_seconds + shot.rate * f64::from(frame - shot.frame) / f64::from(self.fps);
        Some(Sample {
            camera: shot.camera,
            cut: frame == shot.frame,
            seconds,
            audio: self.audio_index(frame) as usize..self.audio_index(frame + 1) as usize,
        })
    }
    pub fn soundtrack<T>(
        &self,
        mixer: &mut gw_audio::Mixer,
        out: impl std::io::Write,
        events: &[(u32, T)],
        mut play: impl FnMut(&mut gw_audio::Mixer, &T),
    ) -> anyhow::Result<()> {
        anyhow::ensure!(events.iter().all(|(frame, _)| *frame < self.frames));
        let cues = events
            .iter()
            .map(|(f, event)| (self.audio_index(*f) as usize, event))
            .collect::<Vec<_>>();
        mixer.write_wav_events(
            out,
            self.audio_index(self.frames) as usize,
            &cues,
            |m, e| play(m, e),
        )?;
        Ok(())
    }
}
#[test]
fn cuts_and_non_integer_samples_per_frame() {
    let s = Sequence::new(
        29,
        58,
        vec![
            Shot {
                camera: 0,
                frame: 0,
                start_seconds: 0.,
                rate: 1.,
            },
            Shot {
                camera: 1,
                frame: 29,
                start_seconds: 2.,
                rate: 0.5,
            },
        ],
    )
    .unwrap();
    assert!(s.sample(29).unwrap().cut);
    assert_eq!(s.sample(30).unwrap().camera, 1);
    assert_eq!(s.sample(28).unwrap().audio.end, 48000);
    assert_eq!(s.sample(57).unwrap().audio.end, 96000);
    let clip = gw_audio::Clip::pcm(vec![1, 0, 1, 0]).unwrap();
    let mut out = vec![];
    s.soundtrack(
        &mut gw_audio::Mixer::default(),
        &mut out,
        &[(29, clip)],
        |m, c| m.play(gw_audio::Bus::Music, c, 1.),
    )
    .unwrap();
    assert_eq!(&out[44 + 48000 * 4..48 + 48000 * 4], &[1, 0, 1, 0]);
}
