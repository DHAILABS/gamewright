//! Music that is streamed and goes on where it stopped. A track is one or more layers, each read a
//! little ahead by a thread of its own, and the layers are played in step, sample for sample. A
//! track that has faded out takes nothing more from its threads: it waits where it is, and holds no
//! more than what it has read ahead.
use super::{stream::{Packet, pump}, *};
use std::{
    collections::VecDeque,
    io::{self, Read},
    sync::mpsc::{Receiver, TryRecvError, sync_channel},
};

/// Blocks of 10 ms read ahead of a layer.
const AHEAD: usize = 50;

/// One layer on its way from its thread.
pub struct Feed(Receiver<Packet>);
impl Feed {
    /// `source` gives interleaved signed little-endian stereo PCM at RATE. It is read on a thread
    /// of its own, never on the caller's and never on the mixer's.
    pub fn new(source: impl Read + Send + 'static) -> Self {
        let (tx, rx) = sync_channel(AHEAD);
        std::thread::spawn(move || {
            if let Err(e) = pump(source, tx) {
                eprintln!("Music stopped {e}");
            }
        });
        Self(rx)
    }
    /// An Ogg Vorbis piece held in memory, played round and round. With an `overlap` its end fades
    /// into its own beginning over that time; without one it was made as a loop.
    #[cfg(feature = "vorbis")]
    pub fn vorbis(data: std::sync::Arc<[u8]>, overlap: Duration) -> Self {
        let open = move || crate::vorbis::Reader::memory(data.clone());
        Self::new(Looped::new(open, overlap))
    }
}

/// A source without an end, from one that can be opened again and again.
pub struct Looped<R, F: FnMut() -> io::Result<R>> {
    open: F,
    now: Option<R>,
    /// Bytes of the end that are held back and laid over the beginning.
    overlap: usize,
    held: VecDeque<u8>,
    /// Whether the source open now has given anything.
    gave: bool,
}
impl<R: Read, F: FnMut() -> io::Result<R>> Looped<R, F> {
    pub fn new(open: F, overlap: Duration) -> Self {
        let overlap = (overlap.as_secs_f64() * f64::from(RATE)).round() as usize * 4;
        Self { open, now: None, overlap, held: VecDeque::new(), gave: false }
    }
    /// The held end goes out while the beginning comes in, with equal power.
    fn turn(&mut self) -> io::Result<()> {
        if self.held.len() < self.overlap {
            return Err(io::Error::other("a piece shorter than its overlap"));
        }
        let mut next = (self.open)()?;
        let tail = self.held.make_contiguous();
        let mut head = vec![0; tail.len()];
        let mut got = 0;
        while got < head.len() {
            match next.read(&mut head[got..])? {
                0 => break,
                n => got += n,
            }
        }
        let frames = tail.len() / 4;
        for (i, (out, in_)) in tail.chunks_exact_mut(4).zip(head.chunks_exact(4)).enumerate() {
            let (up, down) = ((i as f32 + 0.5) / frames as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
            for at in [0, 2] {
                let old = f32::from(i16::from_le_bytes([out[at], out[at + 1]]));
                let new = f32::from(i16::from_le_bytes([in_[at], in_[at + 1]]));
                out[at..at + 2].copy_from_slice(&((old * down + new * up).round() as i16).to_le_bytes());
            }
        }
        self.now = Some(next);
        self.gave = got > 0;
        Ok(())
    }
}
impl<R: Read, F: FnMut() -> io::Result<R>> Read for Looped<R, F> {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.held.len() > self.overlap {
                let n = dst.len().min(self.held.len() - self.overlap);
                for (d, byte) in dst[..n].iter_mut().zip(self.held.drain(..n)) {
                    *d = byte;
                }
                return Ok(n);
            }
            if self.now.is_none() {
                self.now = Some((self.open)()?);
                self.gave = false;
            }
            let mut block = [0; 4096];
            let n = match &mut self.now {
                Some(now) => now.read(&mut block)?,
                None => 0,
            };
            if n > 0 {
                self.gave = true;
                self.held.extend(&block[..n]);
            } else if !self.gave {
                return Err(io::ErrorKind::UnexpectedEof.into());
            } else if self.held.is_empty() {
                self.now = None;
            } else {
                // What is held is the end of the piece.
                self.turn()?;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackId(u64);

struct Layer {
    feed: Receiver<Packet>,
    /// What `track_waits` took in ahead of the mixer.
    queue: VecDeque<Packet>,
    packet: Packet,
    pos: usize,
    /// Its share of the track, as an amplitude: layers are the same music and add up.
    share: Ramp,
    over: bool,
}
impl Layer {
    /// Whether the next frame is there.
    fn ready(&mut self) -> bool {
        if self.pos < self.packet.len || self.over {
            return true;
        }
        let next = match self.queue.pop_front() {
            Some(packet) => Ok(packet),
            None => self.feed.try_recv(),
        };
        match next {
            Ok(packet) => {
                self.packet = packet;
                self.pos = 0;
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.over = true;
                true
            }
        }
    }
    fn frames(&self) -> usize {
        let queued: usize = self.queue.iter().map(|p| p.len).sum();
        (queued + self.packet.len.saturating_sub(self.pos)) / 4
    }
}

pub(super) struct Track {
    id: TrackId,
    bus: Bus,
    /// The whole track's, as power: two tracks cross with equal power.
    power: Ramp,
    layers: Vec<Layer>,
    played: u64,
}
impl Track {
    fn silent(&self) -> bool {
        self.power.target == 0. && self.power.left == 0
    }
    /// One frame onto `sums`. A silent track stands still, and so does one that waits for a layer:
    /// the layers never come apart.
    pub(super) fn sample(&mut self, gains: &[f32; BUSES], sums: &mut [[f32; 2]; BUSES]) {
        if self.silent() {
            return;
        }
        let mut ready = true;
        for layer in &mut self.layers {
            ready &= layer.ready();
        }
        if !ready {
            return;
        }
        let scale = self.power.tick().sqrt() * gains[self.bus as usize];
        let sum = &mut sums[self.bus as usize];
        for layer in &mut self.layers {
            let gain = layer.share.tick() * scale;
            if layer.over {
                continue;
            }
            for channel in sum.iter_mut() {
                let b = &layer.packet.bytes[layer.pos..];
                *channel += f32::from(i16::from_le_bytes([b[0], b[1]])) * gain;
                layer.pos += 2;
            }
        }
        self.played += 1;
    }
    pub(super) fn stop(&mut self, bus: Bus, fade: Duration) {
        if bus == self.bus {
            self.power.set(0., fade);
        }
    }
}

impl Mixer {
    /// A new track of layers that play in step. It is silent, and takes nothing from its feeds,
    /// until `track_fade` brings it in.
    pub fn add_track(&mut self, bus: Bus, feeds: Vec<Feed>) -> TrackId {
        self.next_voice = self.next_voice.wrapping_add(1);
        let id = TrackId(self.next_voice);
        let layers = feeds.into_iter().map(|Feed(feed)| Layer {
            feed,
            queue: VecDeque::new(),
            packet: Packet::default(),
            pos: 0,
            share: Ramp::default(),
            over: false,
        }).collect();
        self.tracks.push(Track { id, bus, power: Ramp::default(), layers, played: 0 });
        id
    }
    fn track(&mut self, id: TrackId) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }
    /// Bring a track to `gain` over `fade`. At zero it stops where it is, and goes on from there.
    pub fn track_fade(&mut self, id: TrackId, gain: f32, fade: Duration) {
        let power = level(gain) * level(gain);
        if let Some(track) = self.track(id)
            && (track.power.target != power || fade.is_zero())
        {
            track.power.set(power, fade);
        }
    }
    /// How much each layer of a track is heard. A silent track takes it at once.
    pub fn track_layers(&mut self, id: TrackId, shares: &[f32], fade: Duration) {
        let Some(track) = self.track(id) else { return };
        let fade = if track.power.value == 0. { Duration::ZERO } else { fade };
        for (layer, &share) in track.layers.iter_mut().zip(shares) {
            let share = level(share);
            if layer.share.target != share || fade.is_zero() {
                layer.share.set(share, fade);
            }
        }
    }
    /// Frames of a track that have been played.
    pub fn track_played(&self, id: TrackId) -> u64 {
        self.tracks.iter().find(|t| t.id == id).map_or(0, |t| t.played)
    }
    /// Whether a track that sounds has fewer than `frames` read ahead. A render without a device
    /// runs faster than the decoders and waits while this says so.
    pub fn track_waits(&mut self, frames: usize) -> bool {
        let mut waits = false;
        for track in self.tracks.iter_mut().filter(|t| !t.silent()) {
            for layer in &mut track.layers {
                while !layer.over && layer.frames() < frames {
                    match layer.feed.try_recv() {
                        Ok(packet) => layer.queue.push_back(packet),
                        Err(e) => {
                            waits |= e == TryRecvError::Empty;
                            break;
                        }
                    }
                }
            }
        }
        waits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// Frames that say which they are: `base` + their number, on both sides.
    fn counted(base: i16, frames: i16) -> Vec<u8> {
        (0..frames).flat_map(|i| [base + i; 2]).flat_map(i16::to_le_bytes).collect()
    }
    fn render(m: &mut Mixer, frames: usize) -> Vec<i16> {
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while m.track_waits(frames) {
            assert!(std::time::Instant::now() < until, "a feed gave nothing");
            std::thread::sleep(Duration::from_millis(1));
        }
        let mut out = vec![[0; 2]; frames];
        m.render(&mut out);
        out.into_iter().map(|f| f[0]).collect()
    }

    #[test]
    fn music_layers_stay_in_step_and_a_silent_track_stands_still() {
        let mut m = Mixer::default();
        let id = m.add_track(Bus::Music, vec![
            Feed::new(Cursor::new(counted(0, 8000))),
            Feed::new(Cursor::new(counted(10_000, 8000))),
        ]);
        m.track_layers(id, &[1., 0.], Duration::ZERO);
        assert_eq!(render(&mut m, 100), [0; 100], "not brought in yet");
        assert_eq!(m.track_played(id), 0);
        m.track_fade(id, 1., Duration::ZERO);
        assert_eq!(render(&mut m, 1000)[999], 999);
        m.track_layers(id, &[0., 1.], Duration::ZERO);
        assert_eq!(render(&mut m, 10)[0], 11_000, "the other layer at the same place");
        m.track_fade(id, 0., Duration::ZERO);
        render(&mut m, 500);
        m.track_fade(id, 1., Duration::ZERO);
        assert_eq!(render(&mut m, 10)[0], 11_010, "it went on where it stopped");
        m.volume(Bus::Music, 0., Duration::ZERO);
        assert_eq!(render(&mut m, 10), [0; 10], "the music slider");
        m.volume(Bus::Music, 1., Duration::ZERO);
        m.stop(Bus::Music, Duration::ZERO);
        assert_eq!(render(&mut m, 10), [0; 10]);
    }

    #[test]
    fn music_that_is_no_loop_fades_into_its_own_beginning() {
        let flat = |v: i16| [v; 2].into_iter().flat_map(i16::to_le_bytes).collect::<Vec<_>>();
        // A second of one level, its last tenth of another.
        let piece: Vec<u8> = (0..RATE).flat_map(|i| flat(if i < RATE - RATE / 10 { 1000 } else { 3000 })).collect();
        let open = move || Ok(Cursor::new(piece.clone()));
        let mut looped = Looped::new(open, Duration::from_millis(100));
        let mut out = vec![0; (RATE * 2) as usize * 4];
        looped.read_exact(&mut out).unwrap();
        let at = |frame: u32| i16::from_le_bytes([out[frame as usize * 4], out[frame as usize * 4 + 1]]);
        let turn = RATE - RATE / 10;
        assert_eq!(at(turn - 1), 1000);
        // The end goes out as the beginning comes in; half way both at 0.707.
        assert!((at(turn) - 3000).abs() < 20 && (at(turn + RATE / 20) - 2828).abs() < 20);
        assert!((at(RATE - 1) - 1000).abs() < 40);
        // The next round begins after what was laid over the end, and is as long as that leaves.
        assert_eq!((at(RATE), at(turn + turn - 1), at(turn + turn)), (1000, 1000, at(turn)));
    }

    #[test]
    fn music_made_as_a_loop_is_joined_as_it_is() {
        let piece = counted(0, 700);
        let open = move || Ok(Cursor::new(piece.clone()));
        let mut looped = Looped::new(open, Duration::ZERO);
        let mut out = vec![0; 1500 * 4];
        looped.read_exact(&mut out).unwrap();
        assert_eq!(out, [counted(0, 700), counted(0, 700), counted(0, 100)].concat());
    }
}
