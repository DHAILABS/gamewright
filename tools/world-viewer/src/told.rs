//! What the program wrote to its log in the last [`KEPT`], held in memory for a player's report.
//! `eprintln!` in this crate and in the game goes through [`line`].
use std::{
    collections::VecDeque,
    fmt::Arguments,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

pub const KEPT: Duration = Duration::from_secs(90);
/// So that a fault that writes without end does not fill the memory. The newest stay.
const MOST: usize = 10_000;

#[derive(Default)]
pub struct Ring(VecDeque<(Instant, String)>);
impl Ring {
    pub const fn new() -> Self {
        Self(VecDeque::new())
    }
    pub fn push(&mut self, at: Instant, line: String) {
        while self.0.len() >= MOST || self.0.front().is_some_and(|l| at.saturating_duration_since(l.0) > KEPT) {
            self.0.pop_front();
        }
        self.0.push_back((at, line));
    }
    /// The lines of the time before `now`, oldest first, and how long ago each was written.
    pub fn before(&self, now: Instant) -> Vec<(Duration, String)> {
        self.0.iter().map(|(at, line)| (now.saturating_duration_since(*at), line.clone())).filter(|l| l.0 <= KEPT).collect()
    }
}

static RING: Mutex<Ring> = Mutex::new(Ring::new());
fn ring() -> MutexGuard<'static, Ring> {
    RING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Write the line to the log and keep it.
pub fn line(words: Arguments) {
    let words = words.to_string();
    std::eprintln!("{words}");
    keep(words);
}
/// Keep a line that the log does not have.
pub fn keep(words: String) {
    keep_at(Instant::now(), words);
}
pub fn keep_at(at: Instant, words: String) {
    ring().push(at, words);
}
/// The last lines ([`Ring::before`]).
pub fn last(now: Instant) -> Vec<(Duration, String)> {
    ring().before(now)
}
