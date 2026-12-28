//! gamewright audio. The same mixer drives offline renders and live output.
//!
//! ```
//! use gw_audio::{Bus, Clip, Mixer};
//! use std::time::Duration;
//! let mut mix = Mixer::default();
//! let music = Clip::pcm(vec![0; 48000 * 4]).unwrap();
//! mix.crossfade(Bus::Music, Some(&music), 0.6, Duration::from_secs(1));
//! mix.play(Bus::Ui, &music, 0.2);
//! mix.render(&mut [[0; 2]; 480]);
//! ```
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
mod device;
pub mod input;
mod dynamics;
mod offline;
mod wave;
pub use dynamics::{Duck, Meters};
mod space;
mod spatial;
pub mod acoustics;
pub use space::{Score, Zone};
#[cfg(feature = "vorbis")]
mod vorbis;
#[cfg(feature = "vorbis")]
pub use vorbis::length;
mod music;
mod stems;
mod stream;
#[cfg(feature = "tap")]
mod tap;
#[cfg(feature = "tap")]
pub use tap::{Ear, Recording};
pub use spatial::{Emitter, Listener};
pub use stream::{Playback, Track};
pub use music::{Feed, Looped, TrackId};
pub const RATE: u32 = 48_000;
#[derive(Clone)]
pub struct Clip(Arc<Vec<u8>>);
impl Clip {
    /// Interleaved signed little-endian stereo PCM at RATE, without a header.
    pub fn pcm(data: Vec<u8>) -> std::io::Result<Self> {
        if data.is_empty() || !data.len().is_multiple_of(4) {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        Ok(Self(Arc::new(data)))
    }
    pub fn load(path: impl AsRef<std::path::Path>) -> std::io::Result<Self> {
        Self::pcm(std::fs::read(path)?)
    }
    /// Without the quiet before the sound: it begins `lead` before the first sample as loud as
    /// `share` of its loudest one.
    pub fn from_first_sound(self, share: f32, lead: Duration) -> Self {
        let loud = |f: &[u8; 4]| {
            i16::from_le_bytes([f[0], f[1]]).unsigned_abs().max(i16::from_le_bytes([f[2], f[3]]).unsigned_abs())
        };
        let frames = self.0.as_chunks::<4>().0;
        let peak = frames.iter().map(loud).max().unwrap_or(0);
        let first = frames.iter().position(|f| loud(f) > 0 && f32::from(loud(f)) >= f32::from(peak) * share);
        match first.unwrap_or(0).saturating_sub((lead.as_secs_f64() * f64::from(RATE)) as usize) {
            0 => self,
            start => Self(Arc::new(self.0[4 * start..].to_vec())),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bus {
    Music,
    Ambience,
    Effects,
    Ui,
    Voice,
}
const BUSES: usize = Bus::Voice as usize + 1;
/// One playing sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoiceId(u64);
/// How a clip is played once.
#[derive(Clone, Copy, Debug)]
pub struct Shot {
    pub gain: f32,
    /// What is given up when too much plays: the lowest rank first.
    pub rank: u8,
    /// 1 plays the clip as it is, 2 an octave higher and twice as fast. Held to 0.25 to 4.
    pub pitch: f32,
    /// Where it sounds from. None for a sound with no place.
    pub at: Option<Emitter>,
}
impl Shot {
    /// The rank of `play` and `play_at`.
    pub const RANK: u8 = 128;
}
/// Single sounds at the same time.
const SHOTS: usize = 32;
/// A sound that has to give way goes quiet in this time, without a click.
const YIELD: Duration = Duration::from_millis(5);
#[derive(Clone, Copy, Default)]
struct Ramp {
    value: f32,
    target: f32,
    left: u64,
}
fn level(v: f32) -> f32 {
    if v.is_finite() { v.clamp(0., 1.) } else { 0. }
}
impl Ramp {
    fn set(&mut self, v: f32, d: Duration) {
        self.left = (d.as_secs_f64() * RATE as f64).round() as u64;
        self.target = v;
        if self.left == 0 {
            self.value = v
        }
    }
    fn tick(&mut self) -> f32 {
        if self.left > 0 {
            self.value += (self.target - self.value) / self.left as f32;
            self.left -= 1;
        }
        self.value
    }
}
struct Voice {
    id: VoiceId,
    rank: u8,
    spatial: Option<spatial::Spatial>,
    clip: Clip,
    pos: usize,
    fraction: f32,
    /// The pitch it was started with. `rate` is that with the shift of a passing source.
    pitch: f32,
    rate: f32,
    bus: Bus,
    looping: bool,
    power: Ramp,
}
impl Voice {
    fn done(&self) -> bool {
        self.pos == self.clip.0.len() || (self.power.left == 0 && self.power.target == 0.)
    }
    /// It fades to its end already.
    fn leaves(&self) -> bool {
        self.power.target == 0.
    }
    /// How much a single sound is worth keeping: its rank, then how near it is, then how much of
    /// it is still to come.
    fn worth(&self, listener: Listener) -> (u8, f32, f32) {
        let far = self.spatial.as_ref().map_or(0., |s| s.distance(listener));
        (self.rank, -far, (self.clip.0.len() - self.pos) as f32 / self.rate)
    }
}
pub struct Mixer {
    stems: stems::Stems,
    reverb: space::Reverb,
    dynamics: dynamics::Dynamics,
    listener: Listener,
    next_voice: u64,
    voices: Vec<Voice>,
    streams: Vec<stream::Stream>,
    tracks: Vec<music::Track>,
    master: Ramp,
    buses: [Ramp; BUSES],
    #[cfg(feature = "tap")]
    tap: Option<tap::Tap>,
}
impl Default for Mixer {
    fn default() -> Self {
        let unity = Ramp {
            value: 1.,
            target: 1.,
            left: 0,
        };
        Self {
            stems: Default::default(),
            dynamics: Default::default(),
            reverb: Default::default(),
            listener: Listener::default(),
            next_voice: 0,
            voices: Vec::with_capacity(2 * SHOTS + 3 * BUSES + spatial::LOOPS),
            streams: Vec::with_capacity(8),
            tracks: Vec::new(),
            master: unity,
            buses: [unity; BUSES],
            #[cfg(feature = "tap")]
            tap: None,
        }
    }
}
impl Mixer {
    pub fn volume(&mut self, bus: Bus, gain: f32, fade: Duration) {
        self.buses[bus as usize].set(level(gain), fade)
    }
    pub fn master(&mut self, gain: f32, fade: Duration) {
        self.master.set(level(gain), fade)
    }
    /// One-shots overlap. All of these have the same rank and no place.
    pub fn play(&mut self, bus: Bus, clip: &Clip, gain: f32) {
        self.shoot(bus, clip, Shot { gain, rank: Shot::RANK, pitch: 1., at: None });
    }
    /// Play a clip once. When too many play, the one of the lowest rank goes, of those the most
    /// distant, and of those the one nearest its end. That can be the new one: None. So is one
    /// that nobody would hear.
    pub fn shoot(&mut self, bus: Bus, clip: &Clip, shot: Shot) -> Option<VoiceId> {
        let gain = level(shot.gain);
        if gain == 0. || !shot.pitch.is_finite() {
            return None;
        }
        let spatial = match shot.at {
            Some(source) => {
                let s = spatial::Spatial::new(source, self.listener)?;
                if s.distance(self.listener) >= source.far {
                    return None;
                }
                Some(s)
            }
            None => None,
        };
        let new = self.voice_of(bus, clip, false, gain, Duration::ZERO, spatial, shot.rank, shot.pitch.clamp(0.25, 4.));
        self.voices.retain(|v| !v.done());
        let playing = |v: &&Voice| !v.looping && !v.leaves();
        if self.voices.iter().filter(playing).count() >= SHOTS {
            let listener = self.listener;
            let order = |a: (u8, f32, f32), b: (u8, f32, f32)| {
                a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.total_cmp(&b.2))
            };
            let least = self.voices.iter().filter(playing)
                .min_by(|a, b| order(a.worth(listener), b.worth(listener)))?;
            if order(new.worth(listener), least.worth(listener)).is_le() {
                return None;
            }
            let id = least.id;
            self.give_way(id);
        }
        let id = new.id;
        self.voices.push(new);
        Some(id)
    }
    /// Whether `id` still plays and is not on its way out.
    pub fn sounding(&self, id: VoiceId) -> bool {
        self.voices.iter().any(|v| v.id == id && !v.done() && !v.leaves())
    }
    /// End a single sound for the sake of another.
    fn give_way(&mut self, id: VoiceId) {
        let fading = self.voices.iter().filter(|v| !v.looping && v.leaves()).count();
        if let Some(i) = self.voices.iter().position(|v| v.id == id) {
            // One that has not begun makes no click.
            if self.voices[i].pos == 0 || fading >= SHOTS {
                self.voices.remove(i);
            } else {
                self.voices[i].power.set(0., YIELD);
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn voice_of(
        &mut self,
        bus: Bus,
        clip: &Clip,
        looping: bool,
        gain: f32,
        fade: Duration,
        spatial: Option<spatial::Spatial>,
        rank: u8,
        pitch: f32,
    ) -> Voice {
        self.next_voice = self.next_voice.wrapping_add(1);
        let mut power = Ramp::default();
        power.set(gain * gain, fade);
        Voice {
            id: VoiceId(self.next_voice),
            rank,
            spatial,
            clip: clip.clone(),
            pos: 0,
            fraction: 0.,
            pitch,
            rate: pitch,
            bus,
            looping,
            power,
        }
    }
    /// Start a loop. The background layer of a bus holds two: what comes and what goes.
    fn push_loop(
        &mut self,
        bus: Bus,
        clip: &Clip,
        gain: f32,
        fade: Duration,
        spatial: Option<spatial::Spatial>,
    ) -> Option<VoiceId> {
        if gain == 0. {
            return None;
        }
        if spatial.is_none() {
            let layer = |v: &Voice| v.looping && v.bus == bus && v.spatial.is_none();
            if self.voices.iter().filter(|v| layer(v)).count() > 2
                && let Some(i) = self.voices.iter().position(layer)
            {
                self.voices.remove(i);
            }
        }
        let new = self.voice_of(bus, clip, true, gain, fade, spatial, u8::MAX, 1.);
        let id = new.id;
        self.voices.push(new);
        Some(id)
    }
    /// Replace the looping layer of one bus. Ramp power for equal-power transitions.
    /// Reversing a transition reuses the old cursor. None fades the layer to silence.
    pub fn crossfade(&mut self, bus: Bus, next: Option<&Clip>, gain: f32, fade: Duration) {
        let gain = level(gain);
        let mut found = false;
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.looping && v.bus == bus && v.spatial.is_none())
        {
            let keep = next.is_some_and(|c| Arc::ptr_eq(&c.0, &v.clip.0));
            found |= keep;
            let power = if keep { gain * gain } else { 0. };
            if v.power.target != power || fade.is_zero() {
                v.power.set(power, fade)
            }
        }
        self.voices.retain(|v| !v.done());
        if !found && let Some(c) = next {
            self.push_loop(bus, c, gain, fade, None);
        }
    }
    pub fn stop(&mut self, bus: Bus, fade: Duration) {
        if bus == Bus::Music {
            self.stems.stop(fade);
        }
        for s in &mut self.streams {
            s.stop(bus, fade)
        }
        for t in &mut self.tracks {
            t.stop(bus, fade)
        }
        for v in &mut self.voices {
            if v.bus == bus {
                v.power.set(0., fade)
            }
        }
        self.voices.retain(|v| !v.done());
    }
    /// Fully overwrite the destination. No allocations or device access.
    pub fn render(&mut self, frames: &mut [[i16; 2]]) {
        for s in &mut self.streams {
            s.prepare()
        }
        for frame in frames.iter_mut() {
            let master = self.master.tick();
            let gains = self.buses.each_mut().map(Ramp::tick);
            let mut sums = [[0f32; 2]; BUSES];
            self.stems
                .render(&mut sums[Bus::Music as usize], gains[Bus::Music as usize]);
            for v in &mut self.voices {
                if v.done() {
                    continue;
                }
                let sum = &mut sums[v.bus as usize];
                let scale = v.power.tick().sqrt() * gains[v.bus as usize];
                if let Some(s) = &mut v.spatial && s.waiting() {
                    continue;
                }
                let frame = |at: usize| {
                    let b = &v.clip.0[at..at + 4];
                    [i16::from_le_bytes([b[0], b[1]]) as f32, i16::from_le_bytes([b[2], b[3]]) as f32]
                };
                let mut samples = frame(v.pos);
                // Another pitch falls between two samples.
                if v.fraction > 0. {
                    let after = match v.pos + 4 {
                        end if end < v.clip.0.len() => frame(end),
                        _ if v.looping => frame(0),
                        _ => [0.; 2],
                    };
                    for (s, next) in samples.iter_mut().zip(after) {
                        *s += (next - *s) * v.fraction;
                    }
                }
                v.fraction += v.rate;
                let whole = v.fraction as usize;
                v.fraction -= whole as f32;
                v.pos += 4 * whole;
                if v.looping {
                    v.pos %= v.clip.0.len()
                } else {
                    v.pos = v.pos.min(v.clip.0.len())
                }
                if let Some(spatial) = &mut v.spatial {
                    let mono = spatial.filter((samples[0] + samples[1]) * 0.5) * scale;
                    for (s, channel) in sum.iter_mut().zip(&mut spatial.channels) {
                        *s += mono * channel.tick();
                    }
                } else {
                    for (s, input) in sum.iter_mut().zip(samples) {
                        *s += input * scale;
                    }
                }
            }
            for s in &mut self.streams {
                s.sample(&gains, &mut sums[s.bus as usize])
            }
            for t in &mut self.tracks {
                t.sample(&gains, &mut sums)
            }
            self.reverb.process(&mut sums);
            *frame = self.dynamics.mix(sums, master);
        }
        #[cfg(feature = "tap")]
        self.heard(frames);
        self.stems.release();
        self.voices.retain(|v| !v.done());
        self.streams.retain(|s| !s.done());
    }
}
/// Drop the last handle to stop. The output thread never holds the mixer lock during device I/O.
#[derive(Clone)]
pub struct Output(Arc<Mutex<Mixer>>);
impl Output {
    pub fn mixer(&self) -> std::sync::MutexGuard<'_, Mixer> {
        self.0.lock().unwrap()
    }
    #[cfg(target_os = "linux")]
    pub fn open(name: &str) -> std::io::Result<Self> {
        use libpulse_binding::{
            def::BufferAttr,
            sample::{Format, Spec},
            stream::Direction,
        };
        use libpulse_simple_binding::Simple;
        use std::io::Error;
        let spec = Spec {
            format: Format::S16le,
            channels: 2,
            rate: RATE,
        };
        let attr = BufferAttr {
            maxlength: u32::MAX,
            tlength: 480 * 4 * 3,
            prebuf: u32::MAX,
            minreq: 480 * 4,
            fragsize: u32::MAX,
        };
        let out = Simple::new(
            None,
            name,
            Direction::Playback,
            None,
            "Game audio",
            &spec,
            None,
            Some(&attr),
        )
        .map_err(|e| Error::other(format!("{e:?}")))?;
        let output = Self(Arc::default());
        let mixer = Arc::downgrade(&output.0);
        std::thread::Builder::new()
            .name("gw-audio".into())
            .spawn(move || {
                let mut block = [[0; 2]; 480];
                let mut bytes = [0; 480 * 4];
                while let Some(m) = mixer.upgrade() {
                    m.lock().unwrap().render(&mut block);
                    for (dst, s) in bytes
                        .as_chunks_mut::<2>()
                        .0
                        .iter_mut()
                        .zip(block.as_flattened())
                    {
                        dst.copy_from_slice(&s.to_le_bytes())
                    }
                    if let Err(e) = out.write(&bytes) {
                        eprintln!("gamewright audio stopped {e:?}");
                        break;
                    }
                }
            })?;
        Ok(output)
    }
    /// Windows and macOS play through the default device in its own format.
    /// The stream name is a Linux sound server concept and is unused here.
    #[cfg(not(target_os = "linux"))]
    pub fn open(_: &str) -> std::io::Result<Self> {
        let output = Self(Arc::default());
        device::start(Arc::downgrade(&output.0))?;
        Ok(output)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use Bus::*;
    const NOW: Duration = Duration::ZERO;
    fn clip(samples: &[i16]) -> Clip {
        Clip::pcm(samples.iter().flat_map(|s| s.to_le_bytes()).collect()).unwrap()
    }
    #[test]
    fn overlap_loop_and_retire() {
        let mut m = Mixer::default();
        let c = clip(&[10, 20, 30, 40]);
        m.crossfade(Music, Some(&c), 1., NOW);
        m.play(Ui, &c, 1.);
        m.play(Ui, &c, 1.);
        let mut f = [[0; 2]; 3];
        m.render(&mut f);
        assert_eq!(f, [[30, 60], [90, 120], [10, 20]]);
        assert_eq!(m.voices.len(), 1);
    }
    #[test]
    fn interrupt_keeps_phase_and_equal_power() {
        let mut m = Mixer::default();
        let a = clip(&[100, 0, 200, 0, 300, 0]);
        let b = clip(&[0, 100]);
        let mut f = [[0; 2]];
        let two = Duration::from_micros(42);
        m.crossfade(Music, Some(&a), 1., NOW);
        m.render(&mut f);
        m.crossfade(Music, Some(&b), 1., two);
        m.render(&mut f);
        assert_eq!(f[0], [141, 71]);
        m.crossfade(Music, Some(&a), 1., NOW);
        m.render(&mut f);
        assert_eq!(f[0], [300, 0]);
        m.stop(Music, two);
        m.render(&mut f);
        assert_eq!(f[0], [71, 0]);
        m.render(&mut f);
        assert_eq!(f[0], [0; 2]);
        assert!(m.voices.is_empty())
    }
    #[test]
    fn repeating_selection_does_not_restart_a_fade() {
        let mut m = Mixer::default();
        let music = clip(&[800, 800]);
        let mut f = [[0; 2]];
        for _ in 0..48 {
            m.crossfade(Music, Some(&music), 1., Duration::from_millis(1));
            m.render(&mut f)
        }
        assert_eq!(f[0], [800; 2])
    }
    #[test]
    fn buses_and_limits() {
        assert!(Clip::pcm(vec![0; 3]).is_err());
        let mut m = Mixer::default();
        let c = clip(&[30000, -30000]);
        for _ in 0..100 {
            m.play(Effects, &c, 1.)
        }
        assert_eq!(m.voices.len(), 32);
        let mut f = [[0; 2]];
        m.render(&mut f);
        assert_eq!(f[0], [32767, -32768]);
        m.master(0.5, NOW);
        m.volume(Ui, 0., NOW);
        m.play(Ui, &c, 1.);
        m.play(Voice, &c, 1.);
        m.render(&mut f);
        assert_eq!(f[0], [15000, -15000]);
    }
    /// The oldest is not what goes: the least important is, and of those the farthest.
    #[test]
    fn when_full_the_lowest_rank_goes_then_the_most_distant() {
        let mut m = Mixer::default();
        let c = clip(&[1000; 4000]);
        let shot = |rank, x: f32| Shot {
            gain: 0.1, rank, pitch: 1.,
            at: Some(Emitter { position: [x, 0., 0.], near: 1., far: 100. }),
        };
        // The first, oldest one matters most.
        let own = m.shoot(Effects, &c, shot(4, 1.)).unwrap();
        let far = m.shoot(Effects, &c, shot(1, 90.)).unwrap();
        let near = m.shoot(Effects, &c, shot(1, 3.)).unwrap();
        for i in 0..SHOTS - 3 {
            m.shoot(Effects, &c, shot(2, 5. + i as f32)).unwrap();
        }
        m.render(&mut [[0; 2]; 10]);
        assert!(m.shoot(Effects, &c, shot(1, 95.)).is_none(), "the new one matters least");
        assert!(m.sounding(far));
        let blow = m.shoot(Effects, &c, shot(3, 2.)).unwrap();
        assert_eq!((m.sounding(far), m.sounding(near)), (false, true));
        m.shoot(Effects, &c, shot(3, 2.)).unwrap();
        assert!(!m.sounding(near));
        for _ in 0..100 {
            m.shoot(Effects, &c, shot(3, 2.));
        }
        assert!(m.sounding(own) && m.sounding(blow));
        // What gave way is gone in a moment, and nobody plays what cannot be heard.
        assert!(m.voices.len() > SHOTS);
        m.render(&mut [[0; 2]; 480]);
        assert_eq!(m.voices.len(), SHOTS);
        assert!(m.shoot(Effects, &c, shot(9, 100.)).is_none());
    }
    #[test]
    fn a_pitch_is_played_between_the_samples_and_a_clip_starts_at_its_sound() {
        let mut m = Mixer::default();
        let c = clip(&[0, 0, 0, 0, 1000, 1000, 2000, 2000, 3000, 3000]);
        let c = c.from_first_sound(0.1, NOW);
        assert_eq!(c.frames(), 3);
        m.shoot(Effects, &c, Shot { gain: 1., rank: 1, pitch: 0.5, at: None }).unwrap();
        let mut f = [[0; 2]; 7];
        m.render(&mut f);
        assert_eq!(f.map(|s| s[0]), [1000, 1500, 2000, 2500, 3000, 1500, 0]);
    }
    #[test]
    #[ignore = "needs a desktop sound server"]
    fn silent_output() {
        let _o = Output::open("gamewright silent check").unwrap();
        std::thread::sleep(Duration::from_millis(90))
    }
}
