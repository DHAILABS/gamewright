//! Deterministic byte budget for already uploaded assets. The owner supplies
//! the set needed by both the displayed and incoming scenes on each change.
use std::collections::{BTreeMap, BTreeSet};

struct Entry<T> {
    cost: usize,
    epoch: u64,
    asset: T,
}
pub struct Residency<K, T> {
    assets: BTreeMap<K, Entry<T>>,
    budget: usize,
    bytes: u128,
    epoch: u64,
}
impl<K: Ord + Clone, T> Residency<K, T> {
    pub fn new(budget: usize) -> Self {
        Self {
            assets: BTreeMap::new(),
            budget,
            bytes: 0,
            epoch: 0,
        }
    }
    pub fn get(&self, key: &K) -> Option<&T> {
        self.assets.get(key).map(|v| &v.asset)
    }
    pub fn entries(&self) -> impl Iterator<Item = (&K, &T, usize)> {
        self.assets.iter().map(|(k, e)| (k, &e.asset, e.cost))
    }
    pub fn bytes(&self) -> usize {
        self.bytes.min(usize::MAX as u128) as usize
    }
    pub fn excess(&self) -> usize {
        self.bytes
            .saturating_sub(self.budget as u128)
            .min(usize::MAX as u128) as usize
    }
    pub fn set_budget(&mut self, bytes: usize) {
        self.budget = bytes;
    }
    /// Stage a kit before trimming. Account for shared buffers just once.
    /// Return replaced resources so the caller can reclaim their handles.
    pub fn insert(&mut self, key: K, cost: usize, asset: T) -> Option<T> {
        self.bytes += cost as u128;
        self.assets
            .insert(
                key,
                Entry {
                    cost,
                    epoch: self.epoch,
                    asset,
                },
            )
            .map(|old| {
                self.bytes -= old.cost as u128;
                old.asset
            })
    }
    /// Touch current demand and remove the oldest inactive kits first.
    /// Simultaneous uses tie-break by key. A live scene can exceed the budget.
    pub fn trim(&mut self, active: impl IntoIterator<Item = K>) -> Vec<(K, T)> {
        self.epoch = self.epoch.saturating_add(1);
        let active = active.into_iter().collect::<BTreeSet<_>>();
        for key in &active {
            if let Some(v) = self.assets.get_mut(key) {
                v.epoch = self.epoch;
            }
        }
        if self.excess() == 0 {
            return vec![];
        }
        let mut inactive = self
            .assets
            .iter()
            .filter(|(k, _)| !active.contains(*k))
            .map(|(k, v)| (v.epoch, k.clone()))
            .collect::<Vec<_>>();
        inactive.sort_unstable();
        let mut retired = vec![];
        for (_, key) in inactive {
            if self.excess() == 0 {
                break;
            }
            let entry = self.assets.remove(&key).unwrap();
            self.bytes -= entry.cost as u128;
            retired.push((key, entry.asset));
        }
        retired
    }
}

#[test]
fn protect_both_sides_of_a_handoff() {
    let mut r = Residency::new(10);
    r.insert("old", 8, 1);
    r.insert("new", 7, 2);
    assert!(r.trim(["old", "new", "new"]).is_empty());
    assert_eq!(r.excess(), 5);
    assert_eq!(r.trim(["new"]), vec![("old", 1)]);
    assert_eq!(r.bytes(), 7);
    assert_eq!(r.insert("new", 4, 3), Some(2));
    r.set_budget(0);
    assert_eq!(r.trim([]), vec![("new", 3)]);
    assert_eq!(r.bytes(), 0);
}
#[test]
fn recent_revisits_survive_and_cost_does_not_wrap() {
    let mut r = Residency::new(10);
    for key in [1, 2, 3] {
        r.insert(key, 3, key);
    }
    r.trim([1, 2, 3]);
    r.trim([1]);
    r.insert(4, 4, 4);
    assert_eq!(r.trim([4]), vec![(2, 2)]);
    assert_eq!(r.get(&1), Some(&1));
    r.insert(5, usize::MAX, 5);
    r.insert(6, usize::MAX, 6);
    r.trim([5, 6]);
    assert_eq!(r.excess(), usize::MAX);
    assert_eq!(r.trim([]).len(), 2);
    assert_eq!(r.bytes(), 0);
}
