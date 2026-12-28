//! One snapshot followed by contiguous, possibly duplicated log rows.
#[derive(Default, Debug)]
pub struct Cursor {
    through: Option<i64>,
    waiting: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Row {
    Apply,
    Ignore,
    Resnapshot,
}

impl Cursor {
    pub fn snapshot(&mut self, through: i64) -> bool {
        if self.through.is_some_and(|last| through < last) {
            return false;
        }
        self.through = Some(through);
        self.waiting = false;
        true
    }

    pub fn row(&mut self, seq: i64) -> Row {
        let Some(last) = self.through else {
            return Row::Ignore;
        };
        if self.waiting || seq <= last {
            return Row::Ignore;
        }
        if last.checked_add(1) != Some(seq) {
            self.waiting = true;
            return Row::Resnapshot;
        }
        self.through = Some(seq);
        Row::Apply
    }
}

#[test]
fn duplicate_delivery_gap_and_snapshot_race() {
    let mut c = Cursor::default();
    assert_eq!(c.row(1), Row::Ignore);
    assert!(c.snapshot(40));
    assert_eq!(c.row(41), Row::Apply);
    assert_eq!(c.row(41), Row::Ignore);
    assert_eq!(c.row(43), Row::Resnapshot);
    assert_eq!(c.row(42), Row::Ignore);
    assert!(!c.snapshot(40));
    assert!(c.snapshot(44));
    assert_eq!(c.row(45), Row::Apply);
}

/// Preserve bounded authoritative rows that race a snapshot. Local player
/// commands never enter this queue. Replay commits only a contiguous suffix.
#[derive(Debug)]
pub struct Buffered<T, const N: usize> {
    through: Option<i64>,
    waiting: bool,
    queued: std::collections::BTreeMap<i64, T>,
    lost: Option<i64>,
}
impl<T, const N: usize> Default for Buffered<T, N> {
    fn default() -> Self {
        Self {
            through: None,
            waiting: false,
            queued: Default::default(),
            lost: None,
        }
    }
}
#[derive(Debug, PartialEq, Eq)]
pub enum Catchup<T> {
    Stale,
    Resnapshot,
    Ready(Vec<T>),
}
impl<T: Clone, const N: usize> Buffered<T, N> {
    pub fn row(&mut self, seq: i64, row: &T) -> Row {
        if self.through.is_some_and(|n| seq <= n) {
            return Row::Ignore;
        }
        let mut result = Row::Ignore;
        if let Some(last) = self.through
            && !self.waiting
        {
            if last.checked_add(1) == Some(seq) {
                self.through = Some(seq);
                return Row::Apply;
            }
            self.waiting = true;
            result = Row::Resnapshot;
        }
        if !self.queued.contains_key(&seq) {
            if self.queued.len() == N {
                // Keep the newest rows. A replacement snapshot must cover
                // every discarded sequence before this view can be published.
                let lost = if self.queued.first_key_value().is_some_and(|(&k, _)| k < seq) {
                    let (first, _) = self.queued.pop_first().unwrap();
                    self.queued.insert(seq, row.clone());
                    first
                } else {
                    seq
                };
                self.lost = Some(self.lost.map_or(lost, |n| n.max(lost)));
            } else {
                self.queued.insert(seq, row.clone());
            }
        }
        result
    }
    pub fn snapshot(&mut self, through: i64) -> Catchup<T> {
        if self.through.is_some_and(|last| through < last) {
            return Catchup::Stale;
        }
        self.queued.retain(|&n, _| n > through);
        self.through = Some(through);
        let mut end = through;
        self.waiting = self.lost.is_some_and(|n| n > through)
            || self.queued.keys().any(|&n| {
                let gap = end.checked_add(1) != Some(n);
                end = n;
                gap
            });
        if self.waiting {
            return Catchup::Resnapshot;
        }
        self.through = Some(end);
        self.lost = None;
        Catchup::Ready(std::mem::take(&mut self.queued).into_values().collect())
    }
}

#[test]
fn snapshot_races_replay_once_or_stay_unpublished() {
    use Catchup::*;
    let mut log = Buffered::<u8, 4>::default();
    assert_eq!(log.row(11, &1), Row::Ignore);
    assert_eq!(log.snapshot(10), Ready(vec![1]));
    assert_eq!(log.row(14, &4), Row::Resnapshot);
    assert_eq!(log.row(14, &4), Row::Ignore);
    assert_eq!(log.row(15, &5), Row::Ignore);
    assert_eq!(log.snapshot(12), Resnapshot);
    assert_eq!(log.snapshot(11), Stale);
    assert_eq!(log.row(13, &3), Row::Ignore);
    assert_eq!(log.snapshot(12), Ready(vec![3, 4, 5]));
    assert_eq!(log.row(15, &5), Row::Ignore);
    assert_eq!(log.row(16, &6), Row::Apply);
}
#[test]
fn overflow_requires_a_snapshot_covering_the_lost_prefix() {
    use Catchup::*;
    let mut log = Buffered::<i64, 2>::default();
    for seq in [9, 7, 8, 6, 9, 10] {
        log.row(seq, &seq);
    }
    assert_eq!(log.snapshot(7), Resnapshot);
    assert_eq!(log.snapshot(8), Ready(vec![9, 10]));
    assert_eq!(log.snapshot(i64::MAX), Ready(vec![]));
    assert_eq!(log.row(i64::MAX, &1), Row::Ignore);
    let mut none = Buffered::<(), 0>::default();
    none.row(5, &());
    assert_eq!(none.snapshot(3), Resnapshot);
    assert_eq!(none.snapshot(5), Ready(vec![]));
}
