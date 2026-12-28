//! Films by the clock. A film is read and decoded on a thread of its own, which stays a few
//! pictures ahead; the thread that draws only takes what is there. Dropping a film ends both, and
//! its sound.
#[cfg(feature = "film")]
mod av1;
#[cfg(feature = "film")]
mod theora;
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::{Receiver, SyncSender, TryRecvError, sync_channel},
    },
    time::{Duration, Instant},
};
#[cfg(feature = "film")]
use std::path::{Path, PathBuf};

/// One picture of a film in its file's own size: its light, and its two colours at half of that
/// size, in BT.709's narrow range.
pub struct Picture {
    pub size: [u32; 2],
    pub planes: [Vec<u8>; 3],
    /// Its place in the file, from 0.
    pub number: u64,
    /// Pictures a second.
    pub rate: f64,
}
/// How many pictures are decoded ahead: half a second at 24. They come in bursts, for some wait
/// for others that are shown after them.
const AHEAD: usize = 12;

/// How a film is played.
#[derive(Default)]
pub struct Play {
    /// Where its sound goes: the file of the same name that ends in ogg, for Theora (ogv) the film's
    /// own. Without one, or without this, the film is silent.
    pub output: Option<gw_audio::Output>,
    /// The picture it begins with. Counted on past the end, as a loop counts.
    pub from: u64,
    /// When that picture is due. Otherwise it is shown as soon as it is there.
    pub at: Option<Instant>,
    /// After the last picture comes the first.
    pub again: bool,
}
/// What the thread that decodes has for the one that draws.
#[cfg_attr(not(feature = "film"), allow(dead_code))]
enum Made {
    /// The sound of the film, silent until its first picture is shown.
    Sound(gw_audio::Playback),
    /// A picture, and its place counted on through every round of a loop.
    Picture(u64, Picture),
}
/// What the two threads know of each other.
#[derive(Default)]
struct Shared {
    /// How many pictures are made, and at the end more than there are.
    made: AtomicU64,
    /// The place of the picture that is due. One who is behind it goes on from the last keyframe
    /// before it.
    due: AtomicU64,
}
/// Where the thread that decodes puts its work.
struct Out {
    made: SyncSender<Made>,
    shared: Arc<Shared>,
}
impl Out {
    /// Nobody has the film any more.
    #[cfg_attr(not(feature = "film"), allow(dead_code))]
    fn left(&self) -> bool {
        Arc::strong_count(&self.shared) < 2
    }
    /// False when nobody takes it any more.
    fn picture(&self, place: u64, p: Picture) -> bool {
        self.shared.made.fetch_add(1, Relaxed);
        self.made.send(Made::Picture(place, p)).is_ok()
    }
}
impl Drop for Out {
    fn drop(&mut self) {
        self.shared.made.fetch_add(AHEAD as u64, Relaxed);
    }
}
pub struct Movie {
    made: Receiver<Made>,
    shared: Arc<Shared>,
    sound: Option<gw_audio::Playback>,
    /// When its first picture was due.
    start: Option<Instant>,
    /// Since when it stands still.
    held: Option<Instant>,
    /// The places of the first picture and of the one shown last.
    first: u64,
    last: Option<u64>,
    /// Which one of the file that is, and how many there are in a second.
    number: u64,
    rate: f64,
}
pub enum Tick {
    Picture(Picture),
    Waiting,
    End,
}
impl Movie {
    /// Never waits, and never fails here: a film that isn't there ends before its first picture. One
    /// that can't be read says so in the log too.
    #[cfg(feature = "film")]
    pub fn open(path: &Path, play: Play) -> Self {
        let Play { output, from, at, again } = play;
        let (mut movie, out) = Self::new(from);
        movie.start = at;
        let path: PathBuf = path.to_owned();
        let read = std::thread::Builder::new().name("film".into()).spawn(move || {
            // The sound is ready before the first picture and begins with it.
            let old = path.extension().is_some_and(|e| e == "ogv");
            let beside = if old { path.clone() } else { path.with_extension("ogg") };
            if let Some(sound) = output.filter(|_| beside.is_file()).and_then(|o| {
                let track = gw_audio::Track { level: gw_audio::Bus::Effects, full_at: 1., file: &beside, again: None, gain: 0.65 };
                o.play_tracks(gw_audio::Bus::Effects, &[track], true).ok()
            }) && out.made.send(Made::Sound(sound)).is_err() {
                return;
            }
            let play = if old { theora::play } else { av1::play };
            if let Err(e) = play(&path, from, again, &out)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                eprintln!("The film {} stopped: {e}", path.display());
            }
        });
        if let Err(e) = read { eprintln!("No thread for a film: {e}") }
        movie
    }
    /// A film that begins at place `first`, and where its pictures go.
    fn new(first: u64) -> (Self, Out) {
        let (tx, made) = sync_channel(AHEAD);
        let shared = Arc::<Shared>::default();
        let out = Out { made: tx, shared: shared.clone() };
        (Self { made, shared, sound: None, start: None, held: None, first, last: None, number: 0, rate: 1. }, out)
    }
    /// A film of pictures that somebody else makes, without sound.
    pub fn of(pictures: impl IntoIterator<Item = Picture> + Send + 'static) -> Self {
        let (movie, out) = Self::new(0);
        std::thread::spawn(move || {
            for (place, p) in (0..).zip(pictures) {
                if !out.picture(place, p) { return }
            }
        });
        movie
    }
    /// Whether a picture was ever shown.
    pub fn began(&self) -> bool {
        self.last.is_some()
    }
    /// Which picture of the file was shown last.
    pub fn number(&self) -> u64 {
        self.number
    }
    /// How many seconds it has played, counted on through every round of a loop.
    pub fn played(&self) -> f64 {
        self.last.map_or(0., |last| (last - self.first) as f64 / self.rate)
    }
    /// The second of the file that is due, which is the sound's: where pictures come late, it is
    /// ahead of the one shown last.
    pub fn seconds(&self) -> f64 {
        let late = self.last.map_or(0, |last| self.shared.due.load(Relaxed).saturating_sub(last));
        (self.number + late) as f64 / self.rate
    }
    /// The place `ahead` pictures after the last one, counted on past the end, and when it is due.
    pub fn later(&self, ahead: u64) -> Option<(u64, Instant)> {
        let past = self.last? - self.first + ahead;
        Some((self.number + ahead, self.start? + Duration::from_secs_f64(past as f64 / self.rate)))
    }
    /// Stand still at the picture shown last, with its sound, or go on from there.
    pub fn hold(&mut self, held: bool) {
        if held {
            self.held.get_or_insert_with(Instant::now);
        } else if let Some(at) = self.held.take()
            && let Some(start) = &mut self.start
        {
            *start += at.elapsed();
        }
        if let Some(sound) = self.sound.as_ref().filter(|_| self.last.is_some()) {
            sound.hold(held)
        }
    }
    /// The picture that is due now, if it is another one than the last. Those that came too late
    /// are left out: the clock is the sound's, which waits for nothing once it plays.
    pub fn tick(&mut self) -> Tick {
        let mut tick = Tick::Waiting;
        // Half a second is there before a film begins, or all of a shorter one.
        if self.held.is_some() || self.start.is_none() && self.shared.made.load(Relaxed) < AHEAD as u64 {
            return tick;
        }
        loop {
            let past = match self.start {
                Some(at) => match Instant::now().checked_duration_since(at) {
                    Some(past) => past.as_secs_f64(),
                    None => return tick,
                },
                None => 0.,
            };
            let due = self.first + (past * self.rate) as u64;
            self.shared.due.store(due, Relaxed);
            if self.last.is_some_and(|last| last >= due) {
                return tick;
            }
            match self.made.try_recv() {
                Ok(Made::Sound(sound)) => self.sound = Some(sound),
                Ok(Made::Picture(place, p)) => {
                    if self.last.is_none() {
                        self.start.get_or_insert_with(Instant::now);
                        self.rate = p.rate;
                        if let Some(sound) = &self.sound { sound.hold(false) }
                    }
                    self.last = Some(place);
                    self.number = p.number;
                    tick = Tick::Picture(p)
                }
                Err(TryRecvError::Empty) => return tick,
                // The last picture is shown, also when it is taken here.
                Err(TryRecvError::Disconnected) if matches!(tick, Tick::Picture(_)) => return tick,
                Err(TryRecvError::Disconnected) => return Tick::End,
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    /// A small grey picture.
    pub(crate) fn grey(number: u64, rate: f64) -> Picture {
        Picture { size: [2, 2], planes: [vec![128; 4], vec![128], vec![128]], number, rate }
    }
    fn after(ms: u64) {
        std::thread::sleep(Duration::from_millis(ms))
    }

    /// A held film shows nothing new, and goes on with the next picture at its own pace, however
    /// long it was held.
    #[test]
    fn a_held_film_goes_on_with_the_next_picture() {
        let mut film = Movie::of((0..100).map(|n| grey(n, 30.)));
        after(50);
        assert!(matches!(film.tick(), Tick::Picture(_)));
        let shown = film.number();
        film.hold(true);
        film.hold(true);
        after(400);
        assert!(matches!(film.tick(), Tick::Waiting) && film.number() == shown);
        film.hold(false);
        // Far fewer than the pictures of the time it was held.
        film.tick();
        assert!(film.number() - shown < 6, "{} pictures were skipped", film.number() - shown);
        after(50);
        assert!(matches!(film.tick(), Tick::Picture(_)));
    }

    /// The pace is the file's own.
    #[test]
    fn a_film_runs_at_the_rate_of_its_file() {
        for rate in [10., 50.] {
            let mut film = Movie::of((0..500).map(move |n| grey(n, rate)));
            let began = Instant::now();
            while began.elapsed() < Duration::from_millis(600) {
                film.tick();
                after(2);
            }
            let due = began.elapsed().as_secs_f64() * rate;
            assert!((film.number() as f64 - due).abs() < 3. + rate * 0.05, "{} pictures and not {due:.0} at {rate}", film.number());
        }
    }

    /// The last picture stays as long as every other, and what was due while nobody looked is
    /// left out, not caught up with.
    #[test]
    fn the_end_comes_after_the_last_picture() {
        let mut film = Movie::of((0..3).map(|n| grey(n, 10.)));
        after(30);
        assert!(matches!(film.tick(), Tick::Picture(p) if p.number == 0));
        after(230);
        assert!(matches!(film.tick(), Tick::Picture(p) if p.number == 2));
        assert!(matches!(film.tick(), Tick::Waiting));
        after(100);
        assert!(matches!(film.tick(), Tick::End));
    }

    #[cfg(feature = "film")]
    mod files {
        use super::*;
        /// Eight pictures, 24 a second, 128 by 72, a keyframe every fourth. Their light is 40, 60, 80
        /// and so on to 180, the lower half is 20 darker.
        fn steps(play: Play) -> Movie {
            Movie::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/film/steps.ivf"), play)
        }
        fn next(film: &mut Movie) -> Option<Picture> {
            let began = Instant::now();
            loop {
                match film.tick() {
                    Tick::Picture(p) => return Some(p),
                    Tick::End => return None,
                    Tick::Waiting => after(1),
                }
                assert!(began.elapsed() < Duration::from_secs(5), "nothing comes");
            }
        }
        fn light(p: &Picture) -> [u8; 2] {
            let [w, h] = p.size.map(|v| v as usize);
            [p.planes[0][w / 2], p.planes[0][w * h - w / 2]]
        }
        #[test]
        fn a_file_gives_its_own_size_and_rate_and_begins_where_it_is_asked_to() {
            for from in [0, 2, 3, 5, 13] {
                let p = next(&mut steps(Play { from, again: true, ..Default::default() })).unwrap();
                assert_eq!((p.size, p.rate, p.number), ([128, 72], 24., from % 8));
                let [upper, lower] = light(&p).map(i32::from);
                let due = 40 + 20 * (from as i32 % 8);
                assert!((upper - due).abs() < 6 && (lower - due + 20).abs() < 6, "{upper} over {lower} in picture {from}");
            }
        }
        #[test]
        fn a_loop_goes_on_without_a_break() {
            let mut film = steps(Play { from: 6, again: true, ..Default::default() });
            let mut seen = vec![];
            let began = Instant::now();
            while seen.len() < 20 { seen.push(next(&mut film).unwrap().number) }
            assert!(began.elapsed() < Duration::from_millis(1100), "{:?}", began.elapsed());
            for w in seen.windows(2) { assert!((w[1] + 8 - w[0]) % 8 <= 2, "{seen:?}") }
            // Without `again` it ends.
            let mut film = steps(Play { from: 6, ..Default::default() });
            assert_eq!(std::iter::from_fn(|| next(&mut film)).last().unwrap().number, 7);
        }
        /// Two films that are joined at the same picture run side by side.
        #[test]
        fn a_film_joins_another_at_its_picture() {
            let mut one = steps(Play { again: true, ..Default::default() });
            next(&mut one);
            let (from, at) = one.later(4).unwrap();
            let mut two = steps(Play { from, at: Some(at), again: true, ..Default::default() });
            assert!(matches!(two.tick(), Tick::Waiting));
            let began = Instant::now();
            while began.elapsed() < Duration::from_millis(500) {
                (one.tick(), two.tick());
                after(2);
            }
            assert!(two.last.unwrap() > from + 5 && (one.number() + 8 - two.number()) % 8 <= 1, "{} and {}", one.number(), two.number());
        }
        /// Who can't keep up goes on from the last keyframe that is due, so the film moves and stays
        /// with the sound. Before that one the pictures come late, and none after the film's time.
        #[test]
        fn one_who_is_behind_leaves_pictures_out() {
            for (due, first) in [(3, 0), (5, 4), (8, 8)] {
                let (film, out) = Movie::new(0);
                film.shared.due.store(due, Relaxed);
                let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/film/steps.ivf");
                av1::play(&path, 0, false, &out).unwrap();
                drop(out);
                let seen: Vec<_> = film.made.iter().map(|m| match m { Made::Picture(place, p) => (place, p.number), Made::Sound(_) => panic!() }).collect();
                assert_eq!(seen, (first..8).map(|n| (n, n)).collect::<Vec<_>>(), "{due} is due");
            }
        }
        #[test]
        fn a_missing_file_is_a_film_that_ends() {
            assert!(next(&mut Movie::open(Path::new("nothing.ivf"), Play::default())).is_none());
        }
    }
}
