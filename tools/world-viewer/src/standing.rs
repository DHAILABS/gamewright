//! A picture that stands still leaves a trace. The thread that draws says which step it is in; a
//! thread of its own looks once a second whether pictures are still finished. After ten seconds
//! without one it writes the step to the log. A call into the graphics driver that has not come back
//! after thirty cannot be broken off, so the program ends then as with a lost card (`crate::lost`).
use std::{
    cell::Cell,
    sync::{Mutex, MutexGuard, Once},
    time::Duration,
};

/// Seconds without a finished picture until the step is written down.
const TOLD: u32 = 10;
/// Seconds in one and the same call into the driver until the program ends.
const GIVEN_UP: u32 = 30;
/// The step from one finished picture to the next one's start.
const BETWEEN: &str = "the wait for the next picture";

#[derive(Clone, Copy, PartialEq, Debug)]
struct Now {
    step: &'static str,
    driver: bool,
    /// Counts the steps, so that the same call is told from the next one like it.
    steps: u64,
    pictures: u64,
    watched: bool,
}
static NOW: Mutex<Now> = Mutex::new(Now { step: BETWEEN, driver: false, steps: 0, pictures: 0, watched: false });
thread_local! {
    /// Whether this thread draws the pictures that are watched. Others draw into pictures of their own.
    static DRAWS: Cell<bool> = const { Cell::new(false) };
}
// Keep the longest uninterrupted part of each update, including nested
// driver calls. No allocation or logging on ordinary pictures.
#[derive(Clone, Copy)]
struct Timing {
    start: std::time::Instant,
    since: std::time::Instant,
    step: &'static str,
    longest: (&'static str, Duration),
}
thread_local! {
    static TIMING: Cell<Option<Timing>> = const { Cell::new(None) };
}
pub struct Picture;
pub fn picture() -> Picture {
    let start = std::time::Instant::now();
    TIMING.set(Some(Timing { start, since: start, step: "input", longest: ("input", Duration::ZERO) }));
    Picture
}
fn part(next: &'static str) {
    if let Some(mut t) = TIMING.get() {
        let now = std::time::Instant::now();
        let elapsed = now.duration_since(t.since);
        if elapsed > t.longest.1 { t.longest = (t.step, elapsed); }
        t.since = now;
        t.step = next;
        TIMING.set(Some(t));
    }
}
impl Drop for Picture {
    fn drop(&mut self) {
        part(BETWEEN);
        if let Some(t) = TIMING.take() {
            let time = t.since.duration_since(t.start);
            if time > Duration::from_millis(100) {
                crate::told::keep_at(t.since, format!("Slow picture {:.1} ms, longest in {} ({:.1} ms)",
                    time.as_secs_f64() * 1000., t.longest.0, t.longest.1.as_secs_f64() * 1000.));
            }
        }
    }
}

fn now() -> MutexGuard<'static, Now> {
    NOW.lock().unwrap_or_else(|e| e.into_inner())
}
fn enter(step: &'static str, driver: bool) -> (&'static str, bool) {
    part(step);
    let mut now = now();
    let before = (now.step, now.driver);
    (now.step, now.driver) = (step, driver);
    now.steps += 1;
    before
}

/// The thread that draws goes on to this step. The words go to the log and into the report.
pub fn step(name: &'static str) {
    if DRAWS.get() { enter(name, false); } else { part(name); }
}
/// A call into the graphics driver, which may wait as long as it likes.
pub fn driver<T>(name: &'static str, call: impl FnOnce() -> T) -> T {
    if !DRAWS.get() { return call(); }
    let (step, driver) = enter(name, true);
    let out = call();
    enter(step, driver);
    out
}
/// A picture is finished, and more are to follow from this thread.
pub fn finished() {
    static WATCH: Once = Once::new();
    WATCH.call_once(|| {
        let _ = std::thread::Builder::new().name("pictures".into()).spawn(|| {
            let mut watch = Watch::default();
            loop {
                std::thread::sleep(Duration::from_secs(1));
                let seen = *now();
                match watch.second(seen) {
                    Some(Word::Tell) => eprintln!("{}", line(seen.step)),
                    Some(Word::End) => crate::lost::stands(seen.step),
                    None => {}
                }
            }
        });
    });
    DRAWS.set(true);
    enter(BETWEEN, false);
    let mut now = now();
    now.pictures += 1;
    now.watched = true;
}
/// No picture is due: the window is small, or a place loads.
pub fn rest() {
    now().watched = false;
}
/// The launcher knows this line by its beginning and takes the step into the report.
fn line(step: &str) -> String {
    format!("Picture stands still in {step}")
}

#[derive(PartialEq, Debug)]
enum Word { Tell, End }
/// Counts looks and not the clock: a computer that slept comes back with one look, not with hours.
#[derive(Default)]
struct Watch {
    last: Option<Now>,
    still: u32,
    same: u32,
}
impl Watch {
    fn second(&mut self, now: Now) -> Option<Word> {
        let last = self.last.replace(now);
        let Some(last) = last.filter(|l| now.watched && l.watched && l.pictures == now.pictures) else {
            (self.still, self.same) = (0, 0);
            return None;
        };
        self.still += 1;
        self.same = if last.steps == now.steps { self.same + 1 } else { 0 };
        if now.driver && self.same == GIVEN_UP { return Some(Word::End); }
        (self.still == TOLD).then_some(Word::Tell)
    }
}

#[test]
fn a_picture_that_stands_still_names_its_step_and_only_the_driver_ends_the_game() {
    let at = |step, driver, steps, pictures| Now { step, driver, steps, pictures, watched: true };
    let run = |now: &dyn Fn(u64) -> Now| {
        let mut watch = Watch::default();
        (0..60).filter_map(|s| watch.second(now(s)).map(|w| (s, w))).collect::<Vec<_>>()
    };
    assert_eq!(run(&|s| at("the scenery", false, s, s)), []);
    assert_eq!(run(&|_| at("the scenery", false, 3, 7)), [(10, Word::Tell)]);
    assert_eq!(run(&|_| at("the wait for the screen", true, 3, 7)), [(10, Word::Tell), (30, Word::End)]);
    // Calls that come back, one after another, without a picture: told, and not the end.
    assert_eq!(run(&|s| at("the wait for the screen", true, s, 7)), [(10, Word::Tell)]);
    assert_eq!(run(&|_| Now { watched: false, ..at("", true, 3, 7) }), []);
    assert_eq!(line("the scenery"), "Picture stands still in the scenery");
}
