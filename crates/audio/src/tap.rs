//! Write what a game sends to its loudspeakers into a WAV file while it plays.
//! The thread of the sound device only hands its blocks on. A thread of the recording writes them.
use super::{Mixer, Output, RATE};
use std::{
    fs::File,
    io::{self, BufWriter, Error, Seek, SeekFrom, Write},
    sync::{
        Mutex, Weak,
        mpsc::{Receiver, Sender, SyncSender, channel, sync_channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

type Block = (Instant, Box<[[i16; 2]]>);
/// Some seconds of blocks, for a disk that is busy.
const WAITING: usize = 512;
/// The sound may lie so far behind the clock before silence takes the place of what is missing.
const GAP: Duration = Duration::from_millis(200);

/// Where a recording listens. It doesn't keep the output open.
#[derive(Clone)]
pub struct Ear(Weak<Mutex<Mixer>>);

impl Output {
    pub fn ear(&self) -> Ear { Ear(std::sync::Arc::downgrade(&self.0)) }
}

pub(super) struct Tap(SyncSender<Block>);

impl Mixer {
    pub(super) fn heard(&self, frames: &[[i16; 2]]) {
        if let Some(tap) = &self.tap {
            // A full line loses the block, and its time is written as silence.
            let _ = tap.0.try_send((Instant::now(), frames.into()));
        }
    }
}

/// A WAV file that is being written.
pub struct Recording {
    ear: Ear,
    length: Sender<Duration>,
    writer: JoinHandle<io::Result<()>>,
}

impl Ear {
    /// Record from now on. This moment is the first of the file. One recording at a time.
    pub fn record(&self, out: File) -> io::Result<Recording> {
        let output = self.0.upgrade().ok_or_else(|| Error::other("the sound output is closed"))?;
        let mut mixer = output.lock().map_err(|_| Error::other("the mixer has failed"))?;
        if mixer.tap.is_some() { return Err(Error::other("the sound is recorded already")); }
        let start = Instant::now();
        let (blocks, heard) = sync_channel(WAITING);
        let (length, asked) = channel();
        let writer = std::thread::Builder::new().name("gw-audio-tap".into())
            .spawn(move || write(out, start, heard, asked))?;
        mixer.tap = Some(Tap(blocks));
        Ok(Recording { ear: self.clone(), length, writer })
    }
}

impl Recording {
    /// Close the file with exactly this length. Waits for the disk.
    pub fn finish(self, length: Duration) -> io::Result<()> {
        let _ = self.length.send(length);
        if let Some(output) = self.ear.0.upgrade() {
            output.lock().map_err(|_| Error::other("the mixer has failed"))?.tap = None;
        }
        self.writer.join().map_err(|_| Error::other("the recording has failed"))?
    }
}

fn frames(time: Duration) -> u64 { (time.as_secs_f64() * f64::from(RATE)).round() as u64 }

fn silence(out: &mut impl Write, frames: u64) -> io::Result<()> {
    io::copy(&mut io::Read::take(io::repeat(0), frames * 4), out).map(drop)
}

fn write(file: File, start: Instant, heard: Receiver<Block>, length: Receiver<Duration>) -> io::Result<()> {
    let mut out = BufWriter::new(file);
    // Until the end is known the header says "to the end of the file".
    super::offline::header(&mut out, u32::MAX - 36)?;
    let mut at = 0;
    for (time, block) in heard {
        let due = frames(time.saturating_duration_since(start));
        if at == 0 || due > at + frames(GAP) {
            let missing = due.saturating_sub(at);
            silence(&mut out, missing)?;
            at += missing;
        }
        for sample in block.as_flattened() { out.write_all(&sample.to_le_bytes())?; }
        at += block.len() as u64;
    }
    // Dropped without `finish`: it ends where the sound ended.
    let whole = length.recv().map_or(at, frames);
    silence(&mut out, whole.saturating_sub(at))?;
    let size = u32::try_from(whole * 4).ok().filter(|n| *n <= u32::MAX - 36).ok_or(io::ErrorKind::FileTooLarge)?;
    let mut file = out.into_inner().map_err(|e| e.into_error())?;
    file.set_len(super::offline::HEADER + u64::from(size))?;
    file.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    super::offline::header(&mut bytes, size)?;
    file.write_all(&bytes)
}
