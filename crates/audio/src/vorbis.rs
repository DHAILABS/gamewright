//! In-process Vorbis reader for game cues, dialogue and the audio track of
//! Ogg movies. Only a packet at a time is decoded on the streaming worker.
use crate::{Clip, RATE};
use lewton::{
    audio::{PreviousWindowRight, read_audio_packet},
    header::*,
};
use ogg::{Packet, reading::PacketReader};
use std::{
    fs::File,
    io::{self, BufReader, Cursor, Read, Seek},
    path::Path,
};

fn invalid(e: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}
/// How long an Ogg Vorbis file plays, read from its first and last page without decoding it.
pub fn length(path: &Path) -> io::Result<std::time::Duration> {
    length_of(&std::fs::read(path)?)
}
fn length_of(data: &[u8]) -> io::Result<std::time::Duration> {
    let find = |what: &[u8]| data.windows(what.len()).position(|w| w == what);
    let head = find(b"\x01vorbis").ok_or_else(|| invalid("No Vorbis stream"))?;
    let rate = data.get(head + 12..head + 16).ok_or_else(|| invalid("A cut-off Vorbis head"))?;
    let rate = u32::from_le_bytes(rate.try_into().unwrap());
    let last = data.windows(4).rposition(|w| w == b"OggS").ok_or_else(|| invalid("No Ogg page"))?;
    let frames = data.get(last + 6..last + 14).ok_or_else(|| invalid("A cut-off Ogg page"))?;
    let frames = u64::from_le_bytes(frames.try_into().unwrap());
    // All ones: no packet ends on the last page.
    if rate == 0 || frames == u64::MAX {
        return Err(invalid("The stream doesn't say how long it is"));
    }
    Ok(std::time::Duration::from_secs_f64(frames as f64 / f64::from(rate)))
}
/// A file or a clip held in memory.
trait Source: Read + Seek + Send {}
impl<T: Read + Seek + Send> Source for T {}
type Pages = PacketReader<Box<dyn Source>>;
fn next(pages: &mut Pages, serial: u32) -> io::Result<Option<Packet>> {
    while let Some(packet) = pages.read_packet().map_err(invalid)? {
        if packet.stream_serial() == serial {
            return Ok(Some(packet));
        }
    }
    Ok(None)
}

pub(crate) struct Reader {
    pages: Pages,
    serial: u32,
    ident: IdentHeader,
    setup: SetupHeader,
    window: PreviousWindowRight,
    frames: u64,
    previous: Option<[i16; 2]>,
    phase: u32,
    bytes: Vec<u8>,
    cursor: usize,
    ended: bool,
}
impl Reader {
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        Self::read_from(Box::new(BufReader::new(File::open(path)?)))
    }
    /// A piece already in memory.
    pub(crate) fn memory(data: std::sync::Arc<[u8]>) -> io::Result<Self> {
        Self::read_from(Box::new(Cursor::new(data)))
    }
    fn read_from(source: Box<dyn Source>) -> io::Result<Self> {
        let mut pages = Pages::new(source);
        let first = loop {
            let p = pages.read_packet_expected().map_err(invalid)?;
            if p.data.starts_with(b"\x01vorbis") {
                break p;
            }
            if !p.first_in_stream() {
                return Err(invalid("No Vorbis stream"));
            }
        };
        let serial = first.stream_serial();
        let ident = read_header_ident(&first.data).map_err(invalid)?;
        if !(1..=2).contains(&ident.audio_channels)
            || !(8000..=192000).contains(&ident.audio_sample_rate)
        {
            return Err(invalid(
                "Expected mono or stereo Vorbis at a supported rate",
            ));
        }
        let mut header =
            || next(&mut pages, serial)?.ok_or_else(|| invalid("Incomplete Vorbis headers"));
        read_header_comment(&header()?.data).map_err(invalid)?;
        let setup = read_header_setup(
            &header()?.data,
            ident.audio_channels,
            (ident.blocksize_0, ident.blocksize_1),
        )
        .map_err(invalid)?;
        Ok(Self {
            pages,
            serial,
            ident,
            setup,
            window: PreviousWindowRight::new(),
            frames: 0,
            previous: None,
            phase: 0,
            bytes: Vec::new(),
            cursor: 0,
            ended: false,
        })
    }
    fn fill(&mut self) -> io::Result<()> {
        self.bytes.clear();
        self.cursor = 0;
        while self.bytes.is_empty() && !self.ended {
            let Some(p) = next(&mut self.pages, self.serial)? else {
                // Some game loops (field, town, moor air) finish on a complete
                // Ogg page without setting the end flag. Keep their audio.
                if self.frames == 0 {
                    return Err(invalid("No Vorbis audio packets"));
                }
                self.ended = true;
                break;
            };
            let samples = read_audio_packet(&self.ident, &self.setup, &p.data, &mut self.window)
                .map_err(invalid)?;
            let left = &samples[0];
            let right = samples.get(1).unwrap_or(left);
            self.ended = p.last_in_stream();
            let mut count = left.len();
            if self.ended {
                count = count.min(p.absgp_page().saturating_sub(self.frames) as usize);
            }
            self.frames += count as u64;
            // Keep the fractional position across packet boundaries. The game
            // uses 24 kHz mono voices, 44.1 kHz cues and a 48 kHz movie track.
            for i in 0..count {
                let frame = [left[i], right[i]];
                let old = self.previous.replace(frame).unwrap_or(frame);
                if self.ident.audio_sample_rate == RATE {
                    for sample in frame {
                        self.bytes.extend_from_slice(&sample.to_le_bytes());
                    }
                    continue;
                }
                while self.phase < RATE {
                    let t = self.phase as f32 / RATE as f32;
                    for (a, b) in old.into_iter().zip(frame) {
                        let out = (a as f32 + (b as f32 - a as f32) * t) as i16;
                        self.bytes.extend_from_slice(&out.to_le_bytes());
                    }
                    self.phase += self.ident.audio_sample_rate;
                }
                self.phase -= RATE;
            }
        }
        Ok(())
    }
}
impl Read for Reader {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        if dst.is_empty() {
            return Ok(0);
        }
        if self.cursor == self.bytes.len() {
            self.fill()?;
        }
        let n = dst.len().min(self.bytes.len() - self.cursor);
        dst[..n].copy_from_slice(&self.bytes[self.cursor..self.cursor + n]);
        self.cursor += n;
        Ok(n)
    }
}

impl Clip {
    /// Decode a short local cue. Use Output::play_file for streaming media.
    pub fn vorbis(path: impl AsRef<Path>) -> io::Result<Self> {
        let mut data = Vec::new();
        Reader::open(path.as_ref())?.read_to_end(&mut data)?;
        Self::pcm(data)
    }
    /// The same of a cue already in memory, as one read from a pack is.
    pub fn vorbis_data(cue: Vec<u8>) -> io::Result<Self> {
        let mut data = Vec::new();
        Reader::read_from(Box::new(Cursor::new(cue)))?.read_to_end(&mut data)?;
        Self::pcm(data)
    }
}
