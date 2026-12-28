//! Bounded local previews and deterministic PCM exports. Keep decoding on
//! a loading thread and use streaming playback for long media.
use super::*;
use std::{
    io::{self, Write},
    path::Path,
    process::Command,
};

impl Clip {
    pub fn frames(&self) -> usize {
        self.0.len() / 4
    }
    /// Decode up to the requested duration of the first audio track.
    pub fn preview(path: impl AsRef<Path>, length: Duration) -> io::Result<Self> {
        if length.is_zero() || length > Duration::from_secs(60) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let output = Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-i"])
            .arg(path.as_ref().canonicalize()?)
            .args([
                "-map",
                "0:a:0",
                "-vn",
                "-t",
                &length.as_secs_f64().to_string(),
                "-ac",
                "2",
                "-ar",
                &RATE.to_string(),
                "-f",
                "s16le",
                "pipe:1",
            ])
            .output()?;
        if !output.status.success() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                String::from_utf8_lossy(&output.stderr),
            ));
        }
        Self::pcm(output.stdout)
    }
}
/// What stands before the samples of a WAV file.
#[cfg(feature = "tap")]
pub(super) const HEADER: u64 = 44;
/// The head of a 16-bit stereo WAV with `size` bytes of samples.
pub(super) fn header(out: &mut impl Write, size: u32) -> io::Result<()> {
    out.write_all(b"RIFF")?;
    out.write_all(&(size + 36).to_le_bytes())?;
    out.write_all(b"WAVEfmt ")?;
    out.write_all(&16u32.to_le_bytes())?;
    out.write_all(&1u16.to_le_bytes())?;
    out.write_all(&2u16.to_le_bytes())?;
    out.write_all(&RATE.to_le_bytes())?;
    out.write_all(&(RATE * 4).to_le_bytes())?;
    out.write_all(&4u16.to_le_bytes())?;
    out.write_all(&16u16.to_le_bytes())?;
    out.write_all(b"data")?;
    out.write_all(&size.to_le_bytes())
}
impl Mixer {
    /// Render a standalone 16-bit stereo WAV, advancing this mixer's clock.
    pub fn write_wav(&mut self, out: impl Write, frames: usize) -> io::Result<()> {
        self.write_wav_events(out, frames, &[], |_, _: &()| {})
    }

    /// Apply simulation events immediately before their zero-based sample frame.
    /// Ties preserve input order. Validate the timeline before writing a header.
    pub fn write_wav_events<T>(
        &mut self,
        mut out: impl Write,
        frames: usize,
        events: &[(usize, T)],
        mut apply: impl FnMut(&mut Self, &T),
    ) -> io::Result<()> {
        if !events.is_sorted_by_key(|e| e.0) || events.last().is_some_and(|e| e.0 >= frames) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut pending = events;
        let size = u32::try_from(frames)
            .ok()
            .and_then(|n| n.checked_mul(4))
            .filter(|n| *n <= u32::MAX - 36)
            .ok_or(io::ErrorKind::InvalidInput)?;
        header(&mut out, size)?;
        let mut block = [[0; 2]; 480];
        let mut bytes = [0u8; 480 * 4];
        let mut left = frames;
        while left > 0 {
            let sample = frames - left;
            while let Some(((at, event), rest)) = pending.split_first()
                && *at == sample
            {
                apply(self, event);
                pending = rest;
            }
            let end = pending.first().map_or(frames, |e| e.0);
            let n = (end - sample).min(block.len());
            self.render(&mut block[..n]);
            for (dst, s) in bytes
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(block.as_flattened())
            {
                dst.copy_from_slice(&s.to_le_bytes())
            }
            out.write_all(&bytes[..4 * n])?;
            left -= n;
        }
        Ok(())
    }
}
#[test]
fn wave_header_and_partial_last_block() {
    let mut m = Mixer::default();
    let mut data = vec![];
    assert!(m.write_wav(&mut data, usize::MAX).is_err());
    assert!(data.is_empty());
    let clip = Clip::pcm(vec![1, 2, 3, 4]).unwrap();
    m.crossfade(Bus::Music, Some(&clip), 1., Duration::ZERO);
    m.write_wav(&mut data, 481).unwrap();
    assert_eq!(&data[..4], b"RIFF");
    assert_eq!(data.len(), 44 + 481 * 4);
    assert_eq!(&data[40..44], &(481u32 * 4).to_le_bytes());
    assert_eq!(&data[data.len() - 4..], &[1, 2, 3, 4]);
}

#[test]
fn simulation_sounds_land_on_sample_boundaries() {
    let pulse = Clip::pcm(vec![5, 0, 5, 0]).unwrap();
    let mut mix = Mixer::default();
    let mut bytes = vec![];
    let mut render = |times: &[(usize, u8)]| {
        mix.write_wav_events(&mut bytes, 1001, times, |mix, _| {
            mix.play(Bus::Effects, &pulse, 1.)
        })
    };
    assert!(render(&[(2, 0), (1, 0)]).is_err());
    assert!(render(&[(1001, 0)]).is_err());
    render(&[(0, 0), (481, 0), (481, 0), (1000, 0)]).unwrap();
    assert_eq!(bytes.len(), 44 + 4 * 1001);
    for (i, sample) in bytes[44..].as_chunks::<4>().0.iter().enumerate() {
        let v = match i {
            0 | 1000 => 5,
            481 => 10,
            _ => 0,
        };
        assert_eq!(*sample, [v, 0, v, 0]);
    }
}
