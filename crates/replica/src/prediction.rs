//! Prediction of the locally controlled object. Interpolate remote objects with motion::Track.
use std::collections::VecDeque;
#[derive(Debug, Clone)]
pub struct Prediction<T, I> {
    state: T,
    revision: u64,
    through: u64,
    sent: u64,
    limit: usize,
    pending: VecDeque<(u64, I)>,
}
impl<T, I> Prediction<T, I> {
    pub fn new(state: T, revision: u64, through: u64, limit: usize) -> Self {
        Self {
            state,
            revision,
            through,
            sent: through,
            limit,
            pending: VecDeque::new(),
        }
    }
    pub fn state(&self) -> &T {
        &self.state
    }
    pub fn unconfirmed(&self) -> impl Iterator<Item = &(u64, I)> {
        self.pending.iter()
    }
    pub fn predict(&mut self, input: I, step: impl FnOnce(&mut T, &I)) -> Option<u64> {
        if self.pending.len() >= self.limit {
            return None;
        }
        let seq = self.sent.checked_add(1)?;
        step(&mut self.state, &input);
        self.pending.push_back((seq, input));
        self.sent = seq;
        Some(seq)
    }
    /// Reject out-of-order snapshots and impossible acknowledgements without changing the projection.
    pub fn reconcile(
        &mut self,
        revision: u64,
        through: u64,
        mut authoritative: T,
        step: impl Fn(&mut T, &I),
    ) -> bool {
        if revision <= self.revision || through < self.through || through > self.sent {
            return false;
        }
        while self.pending.front().is_some_and(|p| p.0 <= through) {
            self.pending.pop_front();
        }
        for (_, input) in &self.pending {
            step(&mut authoritative, input);
        }
        self.revision = revision;
        self.through = through;
        self.state = authoritative;
        true
    }
}
#[test]
fn correction_replays_exactly_unacknowledged_inputs() {
    let step = |x: &mut i32, v: &i32| *x += *v;
    let mut p = Prediction::new(0, 10, 0, 2);
    assert_eq!(p.predict(5, step), Some(1));
    assert_eq!(p.predict(2, step), Some(2));
    assert_eq!(p.predict(6, step), None);
    assert!(p.reconcile(11, 1, 3, step));
    assert_eq!(*p.state(), 5);
    for (revision, seq) in [(10, 2), (11, 1), (12, 0), (13, 3)] {
        assert!(!p.reconcile(revision, seq, 99, step));
    }
    assert_eq!(*p.state(), 5);
    assert!(p.reconcile(14, 2, 4, step));
    assert_eq!(*p.state(), 4);
    assert_eq!(p.unconfirmed().count(), 0);
}

/// Bounded history for a simulation whose solver cannot be cloned. Each
/// prediction stores a comparison key extracted *after* applying its input.
/// Keep the live solver if the server agrees. Otherwise restore the snapshot
/// and replay every remaining command, refreshing comparison keys as you go.
pub struct History<I, K> {
    base: u64,
    entries: VecDeque<(I, K)>,
    limit: usize,
}
impl<I, K: PartialEq> History<I, K> {
    pub fn new(ack: u64, limit: usize) -> Self {
        Self {
            base: ack,
            entries: VecDeque::new(),
            limit,
        }
    }
    pub fn full(&self) -> bool {
        self.entries.len() >= self.limit
    }
    pub fn through(&self) -> u64 {
        self.base
    }
    pub fn record(&mut self, input: I, key: K) -> Option<u64> {
        if self.full() {
            return None;
        }
        let id = self.base.checked_add(self.entries.len() as u64 + 1)?;
        self.entries.push_back((input, key));
        Some(id)
    }
    /// Always include the oldest still unconfirmed input for loss recovery.
    pub fn batch(&self, limit: usize) -> impl Iterator<Item = (u64, &I)> {
        self.entries
            .iter()
            .take(limit)
            .enumerate()
            .map(|(i, (input, _))| (self.base + i as u64 + 1, input))
    }
    /// None means delayed, duplicate or impossible acknowledgement. Some(true)
    /// means rollback. A failed replay never changes the history or live solver.
    pub fn confirm<S, E>(
        &mut self,
        ack: u64,
        key: &K,
        live: &mut S,
        restore: impl FnOnce() -> Result<S, E>,
        mut step: impl FnMut(&mut S, &I) -> Result<K, E>,
    ) -> Result<Option<bool>, E> {
        if ack <= self.base || ack - self.base > self.entries.len() as u64 {
            return Ok(None);
        }
        let count = (ack - self.base) as usize;
        let correct = self.entries[count - 1].1 != *key;
        if correct {
            let mut next = restore()?;
            let keys = self
                .entries
                .iter()
                .skip(count)
                .map(|(i, _)| step(&mut next, i))
                .collect::<Result<Vec<_>, _>>()?;
            for (entry, k) in self.entries.iter_mut().skip(count).zip(keys) {
                entry.1 = k
            }
            *live = next;
        }
        self.entries.drain(..count);
        self.base = ack;
        Ok(Some(correct))
    }
}
#[test]
fn failed_rollback_keeps_solver_and_history() {
    let mut h = History::new(0, 3);
    for n in 1..=3 {
        assert_eq!(h.record(1, n), Some(n as u64))
    }
    assert!(h.full());
    let mut live = 3;
    assert!(
        h.confirm(1, &0, &mut live, || Ok(0), |_, _| Err(()))
            .is_err()
    );
    assert_eq!((live, h.through()), (3, 0));
    assert_eq!(
        h.confirm(
            1,
            &0,
            &mut live,
            || Ok::<_, ()>(0),
            |s, i| {
                *s += *i;
                Ok(*s)
            }
        ),
        Ok(Some(true))
    );
    assert_eq!((live, h.through()), (2, 1));
    assert_eq!(
        h.confirm(2, &1, &mut live, || Err::<_, ()>(()), |_, _| Err(())),
        Ok(Some(false))
    );
    assert_eq!(h.batch(1).collect::<Vec<_>>(), [(3, &1)]);
}
