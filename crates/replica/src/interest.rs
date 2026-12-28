//! Presence is a sparse stream. A reliable announcement opens a lifetime,
//! updates replace only its newest sample, and removal ends it immediately.
use std::collections::BTreeMap;

pub struct Member<P, S> {
    pub profile: P,
    pub generation: u64,
    revision: u64,
    newest: Option<(i64, S)>,
}
impl<P, S> Member<P, S> {
    /// Arrival order within a lifetime, including same-millisecond corrections.
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn sample(&self) -> Option<(i64, &S)> {
        self.newest.as_ref().map(|(time, value)| (*time, value))
    }
}
pub struct Interest<K, P, S> {
    entries: BTreeMap<K, Member<P, S>>,
    serial: u64,
}
impl<K, P, S> Default for Interest<K, P, S> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
            serial: 0,
        }
    }
}
impl<K: Ord, P, S> Interest<K, P, S> {
    /// Profile refreshes retain stationary entities. A later re-entry gets
    /// a fresh generation even if the same identifier and profile recur.
    pub fn announce(&mut self, key: K, profile: P) {
        if let Some(member) = self.entries.get_mut(&key) {
            member.profile = profile;
        } else {
            self.serial = self.serial.wrapping_add(1);
            self.entries.insert(
                key,
                Member {
                    profile,
                    generation: self.serial,
                    revision: 0,
                    newest: None,
                },
            );
        }
    }
    pub fn update(&mut self, key: &K, time: i64, value: S) -> bool {
        let Some(member) = self.entries.get_mut(key) else {
            return false;
        };
        if member.newest.as_ref().is_some_and(|(t, _)| time < *t) {
            return false;
        }
        member.revision = member.revision.wrapping_add(1);
        member.newest = Some((time, value));
        true
    }
    pub fn remove(&mut self, key: &K) {
        self.entries.remove(key);
    }
    pub fn clear(&mut self) {
        self.entries.clear()
    }
    pub fn get(&self, key: &K) -> Option<&Member<P, S>> {
        self.entries.get(key)
    }
    pub fn iter(&self) -> impl Iterator<Item = (&K, &Member<P, S>)> {
        self.entries.iter()
    }
}
#[test]
fn profile_refresh_does_not_remove_stationary_actors_or_revive_departed_ones() {
    let mut group = Interest::default();
    assert!(!group.update(&1, 10, 4));
    group.announce(1, "first");
    assert!(group.update(&1, 20, 5));
    let first = group.get(&1).unwrap().generation;
    group.announce(1, "updated");
    assert_eq!(group.get(&1).unwrap().generation, first);
    assert!(!group.update(&1, 5, 3));
    assert_eq!(group.get(&1).unwrap().sample(), Some((20, &5)));
    assert_eq!(group.get(&1).unwrap().revision(), 1);
    assert!(group.update(&1, 20, 7));
    assert_eq!(group.get(&1).unwrap().revision(), 2);
    assert_eq!(group.get(&1).unwrap().sample(), Some((20, &7)));
    group.remove(&1);
    assert!(!group.update(&1, 21, 6));
    group.announce(1, "updated");
    assert_ne!(group.get(&1).unwrap().generation, first);
    assert_eq!(group.get(&1).unwrap().sample(), None);
    group.clear();
    assert_eq!(group.iter().count(), 0);
}
