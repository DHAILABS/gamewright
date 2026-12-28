//! Reconcile optimistic writes against complete snapshots of a set (one per stream).
//! A sequence is assigned on the wire. Request IDs belong to the local session.
pub mod interest;
pub mod latest;
pub mod link;
pub mod meter;
pub mod motion;
pub mod prediction;
pub mod recovery;
pub mod session;
pub mod stream;
pub mod transport;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Resolution {
    Unknown,
    Refused,
    Confirmed,
    AwaitingFrame,
}

#[derive(Debug)]
struct Intent<K> {
    key: K,
    present: bool,
    sequence: u64,
}

#[derive(Debug)]
pub struct Replica<K> {
    confirmed: BTreeSet<K>,
    pending: BTreeMap<u64, Intent<K>>,
    through: u64,
    generation: u64,
    revision: u64,
    last_id: Option<u64>,
    last_sequence: u64,
}
impl<K: Ord> Default for Replica<K> {
    fn default() -> Self {
        Self {
            confirmed: BTreeSet::new(),
            pending: BTreeMap::new(),
            through: 0,
            generation: 0,
            revision: 0,
            last_id: None,
            last_sequence: 0,
        }
    }
}
impl<K: Ord> Replica<K> {
    pub fn confirmed(&self) -> &BTreeSet<K> {
        &self.confirmed
    }
    pub fn pending(&self) -> impl Iterator<Item = u64> + '_ {
        self.pending.keys().copied()
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn projected(&self, key: &K) -> bool {
        self.pending
            .values()
            .find(|i| &i.key == key)
            .map_or_else(|| self.confirmed.contains(key), |i| i.present)
    }
    /// IDs and wire sequence numbers strictly increase within one connection.
    pub fn send(&mut self, id: u64, sequence: u64, key: K, present: bool) -> bool {
        if self.last_id.is_some_and(|n| id <= n)
            || sequence <= self.last_sequence.max(self.through)
            || self.pending.values().any(|i| i.key == key)
        {
            return false;
        }
        self.pending.insert(
            id,
            Intent {
                key,
                present,
                sequence,
            },
        );
        self.last_id = Some(id);
        self.last_sequence = sequence;
        self.revision += 1;
        true
    }
    pub fn answer(&mut self, id: u64, ok: bool) -> Resolution {
        let Some(intent) = self.pending.get(&id) else {
            return Resolution::Unknown;
        };
        if ok && self.confirmed.contains(&intent.key) != intent.present {
            return Resolution::AwaitingFrame;
        }
        self.pending.remove(&id);
        self.revision += 1;
        if ok {
            Resolution::Confirmed
        } else {
            Resolution::Refused
        }
    }
    /// The transport adapter supplies complete snapshots in its chosen delivery order.
    /// An older command watermark can never retire newer requests.
    pub fn replace(&mut self, through: u64, confirmed: BTreeSet<K>) {
        self.generation += 1;
        self.confirmed = confirmed;
        self.through = self.through.max(through);
        let before = self.pending.len();
        self.pending.retain(|_, i| i.sequence > self.through);
        self.revision += (before - self.pending.len()) as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn answer_updates_one_overlay_without_changing_authority() {
        let mut state = Replica::default();
        state.replace(0, BTreeSet::from(["a"]));
        assert!(state.send(10, 1, "a", true));
        assert!(state.send(11, 2, "b", true));
        assert!(!state.send(12, 3, "b", false));
        assert_eq!(state.answer(10, true), Resolution::Confirmed);
        assert_eq!(state.answer(10, false), Resolution::Unknown);
        assert_eq!(state.answer(11, true), Resolution::AwaitingFrame);
        assert!(state.projected(&"b"));
        assert!(!state.confirmed().contains("b"));
        assert_eq!(state.generation(), 1);
        state.replace(2, BTreeSet::from(["a", "b"]));
        assert_eq!(state.pending().count(), 0);
        assert_eq!(state.answer(11, true), Resolution::Unknown);
    }
    #[test]
    fn delayed_reply_cannot_cancel_a_retry() {
        let mut r = Replica::default();
        assert!(r.send(1, 2, 8, true));
        assert_eq!(r.answer(1, false), Resolution::Refused);
        assert!(!r.send(1, 3, 8, true));
        assert!(r.send(2, 3, 8, true));
        r.replace(2, BTreeSet::new());
        r.replace(1, BTreeSet::new());
        assert_eq!(r.answer(1, true), Resolution::Unknown);
        assert_eq!(r.pending().collect::<Vec<_>>(), [2]);
    }
}

#[cfg(feature="private")]
pub mod private;
