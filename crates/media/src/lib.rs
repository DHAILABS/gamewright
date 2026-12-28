//! Decode short sound effects in memory. Only use the returned clip on the mix thread.
use gw_audio::{Clip, RATE};
use std::io::{Cursor, Error, ErrorKind, Result};
use symphonia::core::{
    audio::SampleBuffer, codecs::DecoderOptions, errors::Error as DecodeError,
    formats::FormatOptions, io::MediaSourceStream, meta::MetadataOptions, probe::Hint,
};

pub struct Decoded {
    pub clip: Clip,
    pub sample_rate: u32,
    pub channels: usize,
    pub frames: usize,
}

/// Vorbis, MP3, FLAC and PCM. Downmix mono/stereo and linearly resample
/// to the engine clock, with a maximum output duration chosen by the caller.
pub fn decode(bytes: &[u8], limit_frames: usize) -> Result<Decoded> {
    fn bad() -> Error {
        Error::new(
            ErrorKind::InvalidData,
            "invalid or over-budget sound effect",
        )
    }
    if bytes.is_empty()
        || bytes.len() > 32 << 20
        || limit_frames == 0
        || limit_frames > RATE as usize * 600
    {
        return Err(bad());
    }
    let src = MediaSourceStream::new(Box::new(Cursor::new(bytes.to_vec())), Default::default());
    let options = FormatOptions {
        enable_gapless: true,
        ..Default::default()
    };
    let mut format = symphonia::default::get_probe()
        .format(&Hint::new(), src, &options, &MetadataOptions::default())
        .map_err(|_| bad())?
        .format;
    let track = format.default_track().ok_or_else(bad)?;
    let id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|_| bad())?;
    let mut spec = None;
    let mut data = Vec::new();
    let mut frames = 0u64;
    let mut previous = [0i16; 2];
    let mut interval = |index: u64, rate: u32, left: [i16; 2], right: [i16; 2]| -> Result<()> {
        let first = index * RATE as u64;
        let end = first + RATE as u64;
        while (data.len() / 4) as u64 * (rate as u64) < end {
            if data.len() / 4 >= limit_frames {
                return Err(bad());
            }
            let t = (((data.len() / 4) as u64 * rate as u64) - first) as f32 / RATE as f32;
            for i in 0..2 {
                let value = left[i] as f32 * (1. - t) + right[i] as f32 * t;
                data.extend((value.round() as i16).to_le_bytes());
            }
        }
        Ok(())
    };
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(DecodeError::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => break,
            Err(_) => return Err(bad()),
        };
        if packet.track_id() != id {
            continue;
        }
        let buf = decoder.decode(&packet).map_err(|_| bad())?;
        let format = *buf.spec();
        let channels = format.channels.count();
        if !(1..=2).contains(&channels)
            || !(8000..=192000).contains(&format.rate)
            || spec.is_some_and(|v| v != format)
            || buf.capacity() > 1 << 20
        {
            return Err(bad());
        }
        spec = Some(format);
        let mut samples = SampleBuffer::<i16>::new(buf.capacity() as u64, format);
        samples.copy_interleaved_ref(buf);
        for chunk in samples.samples().chunks_exact(channels) {
            let next = [chunk[0], chunk[channels - 1]];
            // Retain an endpoint across packet boundaries.
            if frames > 0 {
                interval(frames - 1, format.rate, previous, next)?;
            }
            frames += 1;
            previous = next;
        }
    }
    let f = spec.ok_or_else(bad)?;
    if frames == 0 {
        return Err(bad());
    }
    interval(frames - 1, f.rate, previous, previous)?;
    Ok(Decoded {
        sample_rate: f.rate,
        channels: f.channels.count(),
        frames: data.len() / 4,
        clip: Clip::pcm(data)?,
    })
}

#[test]
fn formats_and_limits() {
    for bytes in [
        include_bytes!("../tones/chord.ogg").as_slice(),
        include_bytes!("../tones/chord.flac").as_slice(),
        include_bytes!("../tones/chord.mp3").as_slice(),
    ] {
        let d = decode(bytes, 48000).unwrap();
        assert_eq!((d.sample_rate, d.channels), (44100, 1));
        assert!((22500..=27000).contains(&d.frames), "{}", d.frames);
        assert!(decode(bytes, 500).is_err());
    }
    assert!(decode(&[0; 124], 48000).is_err());
}
