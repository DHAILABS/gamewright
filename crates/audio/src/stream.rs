//! Buffered audio for video, long tracks and dialogue. The decoder can block on
//! backpressure. The mixer never waits for it, including during skips.
use super::*;
use std::{
    io::{self, Read},
    path::Path,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
        mpsc::{Receiver, TryRecvError, sync_channel},
    },
};
const BLOCK: usize = 480 * 4;
pub(super) struct Packet {
    pub(super) bytes: [u8; BLOCK],
    pub(super) len: usize,
}
impl Default for Packet {
    fn default() -> Self {
        Self { bytes: [0; BLOCK], len: 0 }
    }
}
/// One of the tracks of a stream. They begin on the same sample and stay together.
#[derive(Clone, Copy)]
pub struct Track<'a> {
    /// Whose volume it follows.
    pub level: Bus,
    /// The volume of that bus, over 0 and at most 1, at which it plays with its `gain`. It falls
    /// in proportion below that and grows no louder above it.
    pub full_at: f32,
    pub file: &'a Path,
    /// Repeated without end after `file`. At 48 kHz every join is exact to the sample.
    pub again: Option<&'a Path>,
    pub gain: f32,
}
/// What the owner of a stream asks of the mixer.
struct Asked {
    held: AtomicBool,
    /// The milliseconds it takes to end, or `OWNED`.
    ends_ms: AtomicU32,
}
const OWNED: u32 = u32::MAX;
impl Asked {
    fn new(held: bool) -> Arc<Self> {
        Arc::new(Self {
            held: AtomicBool::new(held),
            ends_ms: AtomicU32::new(OWNED),
        })
    }
}
/// Dropping a handle fades the stream over 10 ms and disconnects the producer.
#[must_use]
pub struct Playback(Arc<Asked>);
impl Default for Playback {
    fn default() -> Self {
        Self(Asked::new(false))
    }
}
impl Playback {
    /// Be silent and keep the place, or go on from it.
    pub fn hold(&self, held: bool) {
        self.0.held.store(held, Relaxed)
    }
    pub fn held(&self) -> bool {
        self.0.held.load(Relaxed)
    }
    /// End, growing quieter over this time. One that is held is silent already and ends at once.
    pub fn fade(self, over: Duration) {
        let ms = over.as_millis().min(u128::from(OWNED - 1)) as u32;
        self.0.ends_ms.store(ms, Relaxed)
    }
}
impl Drop for Playback {
    fn drop(&mut self) {
        // One that was given its time keeps it.
        let _ = self.0.ends_ms.compare_exchange(OWNED, 10, Relaxed, Relaxed);
    }
}
/// The decoded samples of one track.
struct Lane {
    level: Bus,
    full_at: f32,
    gain: f32,
    rx: Receiver<Packet>,
    packet: Packet,
    pos: usize,
    over: bool,
}
impl Lane {
    fn new(level: Bus, gain: f32, rx: Receiver<Packet>) -> Self {
        Self {
            level,
            full_at: 1.,
            gain: super::level(gain),
            rx,
            packet: Packet {
                bytes: [0; BLOCK],
                len: 0,
            },
            pos: 0,
            over: false,
        }
    }
    /// Whether its next sample is here, or it has none any more. False while the decoder is late.
    fn ready(&mut self) -> bool {
        if self.over || self.pos < self.packet.len {
            return true;
        }
        match self.rx.try_recv() {
            Ok(packet) => {
                self.packet = packet;
                self.pos = 0
            }
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => self.over = true,
        }
        true
    }
}
pub(super) struct Stream {
    pub(super) bus: Bus,
    asked: Arc<Asked>,
    held: bool,
    lanes: Vec<Lane>,
    gain: Ramp,
    starved: bool,
}
impl Stream {
    pub(super) fn prepare(&mut self) {
        self.starved = false;
        self.held = self.asked.held.load(Relaxed);
        let ends_ms = self.asked.ends_ms.load(Relaxed);
        if ends_ms != OWNED && (self.held || self.gain.target != 0.) {
            let ms = if self.held { 0 } else { ends_ms };
            self.gain.set(0., Duration::from_millis(ms.into()))
        }
    }
    pub(super) fn sample(&mut self, gains: &[f32; BUSES], sum: &mut [f32; 2]) {
        if self.held || self.done() {
            return;
        }
        // No track goes on without the others.
        self.starved = self.starved || !self.lanes.iter_mut().all(Lane::ready);
        if self.starved {
            // A fade ends in its time, also while the decoder is late.
            if self.gain.target == 0. {
                self.gain.tick();
            }
            return;
        }
        if self.lanes.iter().all(|lane| lane.over) {
            self.gain.set(0., Duration::ZERO);
            return;
        }
        let fade = self.gain.tick();
        for lane in self.lanes.iter_mut().filter(|lane| !lane.over) {
            let volume = (gains[lane.level as usize] / lane.full_at).min(1.);
            let scale = fade * lane.gain * volume;
            for channel in sum.iter_mut() {
                let b = &lane.packet.bytes[lane.pos..];
                *channel += i16::from_le_bytes([b[0], b[1]]) as f32 * scale;
                lane.pos += 2;
            }
        }
    }
    pub(super) fn done(&self) -> bool {
        self.gain.target == 0. && self.gain.left == 0
    }
    pub(super) fn stop(&mut self, bus: Bus, fade: Duration) {
        if bus == self.bus {
            self.gain.set(0., fade)
        }
    }
}
impl Mixer {
    fn stream(&mut self, bus: Bus, lanes: Vec<Lane>, held: bool) -> Playback {
        let asked = Asked::new(held);
        let mut ramp = Ramp::default();
        ramp.set(1., Duration::from_millis(5));
        if self.streams.len() >= 8 {
            self.streams.remove(0);
        }
        self.streams.push(Stream {
            bus,
            asked: asked.clone(),
            held,
            lanes,
            gain: ramp,
            starved: false,
        });
        Playback(asked)
    }
}
pub(super) fn pump(mut source: impl Read, tx: std::sync::mpsc::SyncSender<Packet>) -> io::Result<()> {
    loop {
        let mut packet = Packet::default();
        while packet.len < BLOCK {
            let n = source.read(&mut packet.bytes[packet.len..])?;
            if n == 0 {
                break;
            }
            packet.len += n;
        }
        packet.len -= packet.len % 4;
        let last = packet.len < BLOCK;
        if packet.len == 0 || tx.send(packet).is_err() || last {
            return Ok(());
        }
    }
}
/// One source and then another again and again, in one row of samples. The next one is always
/// open already.
#[cfg(any(feature = "vorbis", test))]
struct Endless<R, F> {
    now: R,
    next: R,
    again: F,
}
#[cfg(any(feature = "vorbis", test))]
impl<R: Read, F: FnMut() -> io::Result<R>> Endless<R, F> {
    fn new(first: R, mut again: F) -> io::Result<Self> {
        Ok(Self {
            now: first,
            next: again()?,
            again,
        })
    }
}
#[cfg(any(feature = "vorbis", test))]
impl<R: Read, F: FnMut() -> io::Result<R>> Read for Endless<R, F> {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        let n = self.now.read(dst)?;
        if n > 0 || dst.is_empty() {
            return Ok(n);
        }
        self.now = std::mem::replace(&mut self.next, (self.again)()?);
        // A loop without a sample ends here.
        self.now.read(dst)
    }
}
#[cfg(feature = "vorbis")]
fn spawn_pump(source: impl Read + Send + 'static) -> Receiver<Packet> {
    let (tx, rx) = sync_channel(8);
    std::thread::spawn(move || {
        if let Err(e) = pump(source, tx) {
            eprintln!("Vorbis playback stopped {e}");
        }
    });
    rx
}
/// The ffmpeg call that writes the samples to its output.
fn ffmpeg(file: &Path, again: Option<&Path>) -> Command {
    let mut call = Command::new("ffmpeg");
    call.args(["-nostdin", "-v", "error", "-i"]).arg(file);
    if let Some(again) = again {
        // The filter joins to the sample. ffmpeg's list of files (`-f concat`) adds samples.
        call.args(["-stream_loop", "-1", "-i"]).arg(again).args([
            "-filter_complex",
            "[0:a:0][1:a:0]concat=n=2:v=0:a=1[all]",
            "-map",
            "[all]",
        ]);
    } else {
        call.args(["-map", "0:a:0"]);
    }
    call.args(["-vn", "-ac", "2", "-ar", "48000", "-f", "s16le", "pipe:1"]);
    call
}
/// Decode one track on a thread of its own, at most eight 10 ms packets ahead. Local Ogg media is
/// decoded in process when enabled. Other formats use ffmpeg.
fn decode(track: &Track<'_>) -> io::Result<Receiver<Packet>> {
    let file = track.file.canonicalize()?;
    let again = track.again.map(Path::canonicalize).transpose()?;
    #[cfg(feature = "vorbis")]
    if [Some(&file), again.as_ref()]
        .into_iter()
        .flatten()
        .all(|path| {
            matches!(
                path.extension().and_then(|s| s.to_str()),
                Some("ogg" | "ogv")
            )
        })
    {
        use crate::vorbis::Reader;
        let first = Reader::open(&file)?;
        return Ok(match again {
            Some(again) => spawn_pump(Endless::new(first, move || Reader::open(&again))?),
            None => spawn_pump(first),
        });
    }
    let mut child = ffmpeg(&file, again.as_deref())
        .stdout(Stdio::piped())
        .spawn()?;
    let (tx, rx) = sync_channel(8);
    let pipe = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        let _ = pump(pipe, tx);
        let _ = child.kill();
        let _ = child.wait();
    });
    Ok(rx)
}
impl Output {
    /// Play one file from now on.
    pub fn play_file(&self, bus: Bus, path: &Path, gain: f32) -> io::Result<Playback> {
        let track = Track {
            level: bus,
            full_at: 1.,
            file: path,
            again: None,
            gain,
        };
        self.play_tracks(bus, &[track], false)
    }
    /// Play tracks together on one bus. They begin on the same sample, and when the decoder of one
    /// is late the others wait for it. Held, they are decoded and silent until
    /// `Playback::hold(false)`. A track that ends before the others is silent from there.
    pub fn play_tracks(&self, bus: Bus, tracks: &[Track<'_>], held: bool) -> io::Result<Playback> {
        let lanes = tracks
            .iter()
            .map(|t| {
                let full_at = level(t.full_at).max(f32::EPSILON);
                Ok(Lane {
                    full_at,
                    ..Lane::new(t.level, t.gain, decode(t)?)
                })
            })
            .collect::<io::Result<_>>()?;
        Ok(self.mixer().stream(bus, lanes, held))
    }
}
/// One track on the voices' bus.
#[cfg(test)]
fn voice(rx: Receiver<Packet>) -> Vec<Lane> {
    vec![Lane::new(Bus::Voice, 1., rx)]
}
#[test]
fn stream_survives_underrun_and_cancels_on_drop() {
    let mut m = Mixer::default();
    let (tx, rx) = sync_channel(8);
    let handle = m.stream(Bus::Voice, voice(rx), false);
    let mut frames = [[0; 2]; 480];
    m.render(&mut frames);
    assert_eq!(frames[0], [0; 2]);
    pump(&[1; BLOCK * 2 + 4][..], tx).unwrap();
    m.render(&mut frames);
    assert_eq!(frames[479], [257; 2]);
    drop(handle);
    m.render(&mut frames);
    assert_eq!(frames[479], [0; 2]);
    assert!(m.streams.is_empty())
}

/// A held stream is silent and loses nothing: it goes on with the sample it stopped before.
#[test]
fn a_held_stream_goes_on_where_it_stopped() {
    let mut m = Mixer::default();
    let (tx, rx) = sync_channel(8);
    let handle = m.stream(Bus::Voice, voice(rx), false);
    pump(&[1; BLOCK][..], tx.clone()).unwrap();
    pump(&[2; BLOCK][..], tx).unwrap();
    let mut frames = [[0; 2]; 480];
    m.render(&mut frames);
    assert_eq!(frames[479], [257; 2]);
    handle.hold(true);
    for _ in 0..3 {
        m.render(&mut frames);
        assert_eq!(frames, [[0; 2]; 480]);
    }
    handle.hold(false);
    m.render(&mut frames);
    assert_eq!(frames[0], [514; 2]);
    // Nobody waits for a held stream whose owner is gone, and it isn't heard again.
    handle.hold(true);
    drop(handle);
    m.render(&mut frames);
    assert_eq!(frames, [[0; 2]; 480]);
    assert!(m.streams.is_empty())
}

/// Every sample carries its own number: the first piece once, then the loop from its first to its
/// last sample again and again, with none lost, added or doubled. No piece fills whole packets.
#[test]
fn a_loop_follows_the_first_piece_to_the_sample() {
    let piece = |from: i16, frames: i16| {
        let samples = (from..from + frames).flat_map(|n| [n, -n]);
        samples.flat_map(i16::to_le_bytes).collect::<Vec<u8>>()
    };
    const FIRST: usize = 1_003;
    const LOOP: usize = 701;
    let (first, again) = (piece(1, FIRST as i16), piece(5_000, LOOP as i16));
    let mut opened = 0;
    let mut source = Endless::new(io::Cursor::new(first), || {
        opened += 1;
        Ok(io::Cursor::new(again.clone()))
    })
    .unwrap();
    let mut m = Mixer::default();
    let (tx, rx) = sync_channel(100);
    let handle = m.stream(Bus::Voice, voice(rx), false);
    let mut bytes = vec![0; 20 * BLOCK];
    source.read_exact(&mut bytes).unwrap();
    pump(&bytes[..], tx).unwrap();
    let mut heard = vec![[0; 2]; 20 * 480];
    for block in heard.chunks_mut(480) {
        m.render(block)
    }
    // The stream begins with a fade of 5 ms.
    for (at, got) in heard.iter().enumerate().skip(240) {
        let n = match at.checked_sub(FIRST) {
            None => 1 + at,
            Some(at) => 5_000 + at % LOOP,
        } as i16;
        assert_eq!(*got, [n, -n], "sample {at}");
    }
    drop(handle);
    drop(source);
    assert_eq!(
        opened,
        (20 * 480 - FIRST).div_ceil(LOOP) + 1,
        "one ahead, never more"
    );
    // A loop without a sample ends the stream.
    let mut empty = Endless::new(&[1u8; 4][..], || Ok(&[][..])).unwrap();
    let mut all = Vec::new();
    assert_eq!(empty.read_to_end(&mut all).unwrap(), 4);
}

/// A stream ends over the time it is given, evenly, and also when its decoder is late. Dropped
/// without one it ends in 10 ms.
#[test]
fn a_stream_fades_out_over_the_time_it_is_given() {
    const LOUD: i16 = 10_000;
    let sound: Vec<u8> = std::iter::repeat_n(LOUD.to_le_bytes(), 2 * 480 * 100)
        .flatten()
        .collect();
    let play = |packets: usize| {
        let mut m = Mixer::default();
        let (tx, rx) = sync_channel(100);
        let handle = m.stream(Bus::Voice, voice(rx), false);
        pump(&sound[..packets * BLOCK], tx.clone()).unwrap();
        let mut start = [[0; 2]; 480];
        m.render(&mut start);
        assert_eq!(start[479], [LOUD; 2]);
        (m, handle, tx)
    };
    let (mut m, handle, _more) = play(100);
    handle.fade(Duration::from_millis(500));
    let mut out = vec![[0; 2]; 24_000];
    for (i, block) in out.chunks_mut(480).enumerate() {
        assert_eq!(m.streams.len(), 1, "block {i}");
        m.render(block)
    }
    assert!(
        out.windows(2).all(|w| w[1][0] <= w[0][0]),
        "never louder again"
    );
    for (at, share) in [(0, 1.), (6_000, 0.75), (12_000, 0.5), (18_000, 0.25)] {
        assert!(
            (f32::from(out[at][0]) - share * f32::from(LOUD)).abs() < 20.,
            "{at}: {}",
            out[at][0]
        );
    }
    assert!(out[23_900][0] > 0 && out[23_999] == [0; 2]);
    assert!(m.streams.is_empty(), "over after 24,000 samples");

    // Two packets are there and no more come: the fade takes its half second all the same.
    let (mut m, handle, _late) = play(2);
    handle.fade(Duration::from_millis(500));
    let mut block = [[0; 2]; 480];
    for i in 0..50 {
        assert_eq!(m.streams.len(), 1, "block {i}");
        m.render(&mut block)
    }
    assert!(m.streams.is_empty());

    let (mut m, handle, _more) = play(100);
    drop(handle);
    m.render(&mut block);
    assert!(block[479] == [0; 2] && m.streams.is_empty());
}

/// One that is opened held is silent, loses nothing, and begins with its first sample.
#[test]
fn a_stream_opened_held_begins_with_its_first_sample() {
    let mut m = Mixer::default();
    let (tx, rx) = sync_channel(8);
    let handle = m.stream(Bus::Voice, voice(rx), true);
    let numbered: Vec<u8> = (1..=960i16)
        .flat_map(|n| [n; 2])
        .flat_map(i16::to_le_bytes)
        .collect();
    pump(&numbered[..], tx).unwrap();
    let mut frames = [[0; 2]; 480];
    for _ in 0..3 {
        m.render(&mut frames);
        assert_eq!(frames, [[0; 2]; 480]);
    }
    handle.hold(false);
    m.render(&mut frames);
    // The fade of 5 ms at the start is over.
    assert_eq!(frames[479], [480; 2]);
    m.render(&mut frames);
    assert_eq!(frames[0], [481; 2]);
}

/// Two tracks stay on the same sample when the decoder of one is late, each follows the level it
/// names, both are held together, and the longer one plays on after the end of the other.
#[test]
fn two_tracks_stay_on_the_same_sample() {
    let numbered = |from: i16, step: i16| -> Vec<u8> {
        (0..1_920)
            .flat_map(|i| [from + i * step; 2])
            .flat_map(i16::to_le_bytes)
            .collect()
    };
    let (music, words) = (numbered(1, 1), numbered(10_000, 1));
    let mut m = Mixer::default();
    let (tx_music, rx_music) = sync_channel(8);
    let (tx_words, rx_words) = sync_channel(8);
    let lanes = vec![
        Lane::new(Bus::Music, 1., rx_music),
        Lane::new(Bus::Voice, 1., rx_words),
    ];
    let handle = m.stream(Bus::Voice, lanes, true);
    // All of the music is here at once, the words come later and are half as long.
    pump(&music[..], tx_music).unwrap();
    let mut frames = [[0; 2]; 480];
    handle.hold(false);
    m.render(&mut frames);
    assert_eq!(frames, [[0; 2]; 480], "the music waits for the words");
    pump(&words[..BLOCK], tx_words.clone()).unwrap();
    m.render(&mut frames);
    assert_eq!(frames[479], [480 + 10_479; 2]);
    m.render(&mut frames);
    assert_eq!(frames, [[0; 2]; 480], "and again in the middle");
    pump(&words[BLOCK..2 * BLOCK], tx_words).unwrap();
    // The player has turned the music off.
    m.volume(Bus::Music, 0., Duration::ZERO);
    m.render(&mut frames);
    assert_eq!((frames[0], frames[479]), ([10_480; 2], [10_959; 2]));
    handle.hold(true);
    m.render(&mut frames);
    assert_eq!(frames, [[0; 2]; 480]);
    handle.hold(false);
    m.volume(Bus::Music, 1., Duration::ZERO);
    m.render(&mut frames);
    assert_eq!(
        (frames[0], frames[479]),
        ([961; 2], [1_440; 2]),
        "the words are over"
    );
    m.render(&mut frames);
    assert_eq!(frames[479], [1_920; 2]);
    m.render(&mut frames);
    assert!(m.streams.is_empty());
}

/// Mixed for a level of a half, a track is as it was mixed from there up, and falls to nothing below.
#[test]
fn a_track_is_at_its_full_from_the_level_it_names() {
    const LOUD: i16 = 10_000;
    let sound: Vec<u8> = [LOUD.to_le_bytes(); 2 * 480 * 6].concat();
    let mut m = Mixer::default();
    let (tx, rx) = sync_channel(8);
    let lane = Lane {
        full_at: 0.5,
        ..Lane::new(Bus::Music, 1., rx)
    };
    let _handle = m.stream(Bus::Voice, vec![lane], false);
    pump(&sound[..], tx).unwrap();
    let mut frames = [[0; 2]; 480];
    for (level, heard) in [
        (0.5, LOUD),
        (0.75, LOUD),
        (1., LOUD),
        (0.25, LOUD / 2),
        (0., 0),
    ] {
        m.volume(Bus::Music, level, Duration::ZERO);
        m.render(&mut frames);
        assert_eq!(frames[479], [heard; 2], "at {level}");
    }
}

/// The two ways to decode give the same length for real files: the whole first piece and then
/// round after round of the loop.
#[cfg(feature = "vorbis")]
#[test]
fn a_loop_follows_a_vorbis_file_to_the_sample() {
    use crate::vorbis::Reader;
    // 9,601 samples, a tone and then silence, and a loop of 3,001 samples of another tone.
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
    let (first, again) = (dir.join("first.ogg"), dir.join("again.ogg"));
    let bytes = |path: &Path| {
        let mut all = Vec::new();
        Reader::open(path).unwrap().read_to_end(&mut all).unwrap();
        all
    };
    let (one, two) = (bytes(&first), bytes(&again));
    assert_eq!((one.len(), two.len()), (4 * 9_601, 4 * 3_001));
    let mut all = vec![0; one.len() + 3 * two.len()];
    Endless::new(Reader::open(&first).unwrap(), || Reader::open(&again))
        .unwrap()
        .read_exact(&mut all)
        .unwrap();
    assert!(all == [one, two.repeat(3)].concat());
}

#[test]
#[ignore = "needs ffmpeg and GW_AUDIO_FILE pointing to a local media file with sound"]
fn decode_into_offline_mixer() {
    let out = Output(Arc::default());
    let path = std::env::var("GW_AUDIO_FILE").unwrap();
    let _handle = out.play_file(Bus::Music, Path::new(&path), 1.).unwrap();
    let mut block = [[0; 2]; 480];
    for _ in 0..500 {
        out.mixer().render(&mut block);
        if block.as_flattened().iter().any(|&s| s != 0) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5))
    }
    panic!("no audio decoded")
}
