//! A model gives way to its next version in time, and so does a thing at the end of its range.
//! How far the eye is into a band decides nothing: who stands still never looks at half a change.
use super::*;
use figure_versions::HOLD;
use std::{sync::{Mutex, MutexGuard}, time::Instant};

/// Seconds in which one version gives way to the next.
pub(crate) const CHANGE: f32 = figure_versions::CHANGE;
/// What was out of view for so many seconds is right at once when it comes back,
const FORGET: f32 = 0.5;
/// and so is everything after the eye has jumped by more metres than this.
const JUMP: f32 = 5.;

#[derive(Clone, Copy)]
struct Shown {
    /// 0 is the model itself, then its stand-ins.
    level: usize,
    before: usize,
    since: Instant,
    seen: Instant,
}
/// Which version each instance of a batch shows.
#[derive(Default)]
pub(super) struct Changes(Mutex<State>);
#[derive(Default)]
pub(super) struct State {
    eye: Option<Vec3>,
    shown: Vec<Option<Shown>>,
}
impl Changes {
    pub fn open(&self, eye: Vec3) -> MutexGuard<'_, State> {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if state.eye.is_none_or(|old| old.distance(eye) > JUMP) { state.shown.clear(); }
        state.eye = Some(eye);
        state
    }
    pub fn forget(&mut self) {
        *self = Self::default();
    }
}
impl State {
    /// A cached run still counts as seen for the next transition.
    pub fn keep(&mut self, instances: &[usize], now: Instant) {
        for &i in instances {
            if let Some(Some(s)) = self.shown.get_mut(i) { s.seen = now; }
        }
    }
    /// The version instance `i` shows now, and during a change the one it had and how far the
    /// new one has come. `want` names the right one, given the one it has. A change that has
    /// begun runs to its end, so that one of the two is always whole.
    pub fn step(&mut self, i: usize, now: Instant, last: usize, want: impl Fn(Option<usize>) -> usize)
        -> (usize, Option<(usize, f32)>) {
        if self.shown.len() <= i { self.shown.resize(i + 1, None); }
        let known = self.shown[i].filter(|s| {
            now.duration_since(s.seen).as_secs_f32() < FORGET && s.level.max(s.before) <= last
        });
        let Some(mut s) = known else {
            let level = want(None);
            self.shown[i] = Some(Shown { level, before: level, since: now, seen: now });
            return (level, None);
        };
        s.seen = now;
        if now.duration_since(s.since).as_secs_f32() >= CHANGE { s.before = s.level; }
        if s.before == s.level {
            s.level = want(Some(s.level));
            s.since = now;
        }
        self.shown[i] = Some(s);
        let t = now.duration_since(s.since).as_secs_f32() / CHANGE;
        (s.level, (s.before != s.level).then_some((s.before, t)))
    }
}
impl PixelScale {
    /// The version to draw where `old` was drawn before. A stand-in comes where its band ends:
    /// from there on its maker found it right.
    pub(super) fn settle(self, center: Vec3, r: f32, stand_ins: &[StandIn], old: Option<usize>) -> usize {
        let d2 = center.distance_squared(self.eye);
        if d2 <= r * r { return 0; }
        let pixels = r * (self.focal_scale / d2).sqrt();
        lighter::borders(stand_ins, self.triangle, self.whole).enumerate().take_while(|(i, (below, width))| {
            let hold = match old {
                Some(old) if old > *i => 1. + HOLD,
                Some(_) => 1. - HOLD,
                None => 1.,
            };
            pixels < (below - width) * hold
        }).count()
    }
}

/// How much of each placed model is drawn at the end of its range: all or nothing, but for the
/// moment in which it comes or goes.
#[derive(Default)]
pub(crate) struct Ends {
    last: Option<(Vec3, Instant)>,
    step: f32,
    shares: Vec<Option<(bool, f32)>>,
    pub(crate) revision: u64,
}
impl Ends {
    pub fn frame(&mut self, eye: Vec3, now: Instant) {
        let passed = self.last.replace((eye, now)).and_then(|(old, then)| {
            let s = now.duration_since(then).as_secs_f32();
            (s < FORGET && old.distance(eye) <= JUMP).then_some(s)
        });
        if passed.is_none() {
            self.shares.clear();
            self.revision = self.revision.wrapping_add(1);
        }
        self.step = passed.unwrap_or(0.) / CHANGE;
    }
    /// `by_distance` falls from 1 to 0 over the last fifth of the range.
    pub fn share(&mut self, n: usize, by_distance: f32) -> f32 {
        if self.shares.len() <= n { self.shares.resize(n + 1, None); }
        let old = self.shares[n];
        let drawn = match old {
            Some((true, _)) => by_distance > 0.25,
            Some((false, _)) => by_distance >= 0.75,
            None => by_distance >= 0.5,
        };
        let end = f32::from(u8::from(drawn));
        let share = old.map_or(end, |(_, s)| s + (end - s).clamp(-self.step, self.step));
        self.shares[n] = Some((drawn, share));
        share
    }
}

#[test]
fn one_version_is_whole_at_every_moment_of_a_change() {
    // The share of a pixel's threshold as `bayer4` gives it, and what `detail_mask` keeps.
    let keeps = |mask: f32, bayer: f32| {
        if mask >= 0. { return true; }
        let far = mask < -2.;
        (bayer < if far { -3. - mask } else { -1. - mask }) == far
    };
    let pixels = || (0..16).map(|k| (k as f32 + 0.5) / 16.);
    let start = Instant::now();
    let at = |s: f32| start + std::time::Duration::from_secs_f32(s);
    let mut state = State::default();
    assert_eq!(state.step(0, at(0.), 1, |_| 0), (0, None));
    // One step over the border, then the hero stands still.
    let mut seen = 0;
    for frame in 1..60 {
        let now = 0.01 * frame as f32;
        let (level, before) = state.step(0, at(now), 1, |_| 1);
        assert_eq!(level, 1);
        let Some((before, t)) = before else {
            assert!(now > CHANGE, "over at {now} s");
            continue;
        };
        seen += 1;
        assert_eq!(before, 0);
        assert!(now < CHANGE + 0.02, "still changing at {now} s");
        let [near, far] = detail_masks(t);
        assert!(pixels().all(|b| keeps(near, b)) || pixels().all(|b| keeps(far, b)), "open at {t}");
    }
    assert!(seen > 20);
    // The same for a thing at the end of its range: nobody stands before half of it.
    let mut ends = Ends::default();
    ends.frame(Vec3::ZERO, at(0.));
    assert_eq!(ends.share(0, 1.), 1.);
    for frame in 1..40 {
        ends.frame(Vec3::ZERO, at(0.01 * frame as f32));
        ends.share(0, 0.2);
    }
    assert_eq!(ends.share(0, 0.5), 0.);
}
