//! Per-observer area transitions. Feed a complete contact set each tick so
//! removing or filtering a shape also produces an exit.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change<K> {
    Exit(K),
    Enter(K),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Contacts<K: Ord>(BTreeSet<K>);
impl<K: Ord> Default for Contacts<K> {
    fn default() -> Self {
        Self(BTreeSet::new())
    }
}
impl<K: Ord + Clone> Contacts<K> {
    pub fn active(&self) -> impl Iterator<Item = &K> {
        self.0.iter()
    }
    pub fn contains(&self, key: &K) -> bool {
        self.0.contains(key)
    }
    /// Duplicate keys represent several volumes belonging to one logical
    /// area. Send exits before enters, then order by key for deterministic replay.
    pub fn update(
        &mut self,
        overlapping: impl IntoIterator<Item = K>,
        mut emit: impl FnMut(Change<K>),
    ) {
        let next = overlapping.into_iter().collect::<BTreeSet<_>>();
        for key in self.0.difference(&next) {
            emit(Change::Exit(key.clone()))
        }
        for key in next.difference(&self.0) {
            emit(Change::Enter(key.clone()))
        }
        self.0 = next;
    }
    /// Separate activation and release distances prevent edge chatter.
    /// Non-finite observations are treated as missing.
    pub fn distances(
        &mut self,
        observations: impl IntoIterator<Item = (K, f32)>,
        enter: f32,
        exit: f32,
        emit: impl FnMut(Change<K>),
    ) {
        let next = observations
            .into_iter()
            .filter_map(|(key, d)| {
                let radius = if self.contains(&key) {
                    exit.max(enter)
                } else {
                    enter
                };
                (d.is_finite() && d >= 0. && d < radius).then_some(key)
            })
            .collect::<Vec<_>>();
        self.update(next, emit)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use Change::*;
    #[test]
    fn shared_keys_and_disappearing_areas() {
        let mut c = Contacts::default();
        let mut log = vec![];
        c.update([2, 1, 2], |v| log.push(v));
        c.update([1, 2], |v| log.push(v));
        c.update([0, 2], |v| log.push(v));
        c.update([], |v| log.push(v));
        assert_eq!(
            log,
            [Enter(1), Enter(2), Exit(1), Enter(0), Exit(0), Exit(2)]
        );
    }
    #[test]
    fn distances_debounce_and_drop_invalid_observations() {
        let mut c = Contacts::default();
        let mut log = vec![];
        for d in [1.1, 0.9, 1.05, 1.09, 1.1, 0.8, f32::NAN] {
            c.distances([("zone", d)], 1., 1.1, |v| log.push(v));
        }
        assert_eq!(
            log,
            [Enter("zone"), Exit("zone"), Enter("zone"), Exit("zone")]
        )
    }
}
