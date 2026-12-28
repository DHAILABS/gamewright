//! Asynchronous scene handoffs. Retain the entire old view until the next one is ready.
use crate::{
    queue::{Demand, Queue, UploadBudget},
    residency::Residency,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
/// A read-only reference. The underlying Arc stays private so a weak reference
/// cannot be promoted during retirement.
pub struct Lease<T>(Arc<T>);
impl<T> Clone for Lease<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<T> std::ops::Deref for Lease<T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.0.as_ref()
    }
}
pub struct Stream<K, T> {
    requests: Demand<K, (usize, T)>,
    cache: Residency<K, Arc<T>>,
    visible: BTreeSet<K>,
    retained: BTreeMap<K, u64>,
}
pub struct Update<K, T> {
    pub ready: bool,
    pub retired: Vec<(K, T)>,
    pub failed: Option<(K, String)>,
    pub excess_bytes: usize,
}
impl<K: Ord + Clone + Send + 'static, T: Send + 'static> Stream<K, T> {
    pub fn new(queue: Queue<K, (usize, T)>, bytes: usize) -> Self {
        Self {
            requests: queue.into(),
            cache: Residency::new(bytes),
            visible: BTreeSet::new(),
            retained: BTreeMap::new(),
        }
    }
    pub fn visible(&self) -> impl Iterator<Item = (&K, &T)> {
        self.visible
            .iter()
            .map(|k| (k, self.cache.get(k).unwrap().as_ref()))
    }
    /// A reference keeps an asset resident across view changes until dropped.
    /// Loading is coalesced by key. A reference never outlives its data.
    pub fn acquire(&self, key: &K) -> Option<Lease<T>> {
        self.cache.get(key).cloned().map(Lease)
    }
    pub fn usage(&self) -> impl Iterator<Item = (&K, usize, usize, bool)> {
        self.cache
            .entries()
            .map(|(k, a, cost)| (k, cost, Arc::strong_count(a) - 1, self.visible.contains(k)))
    }
    /// Resources outside both views that still have clients after the given
    /// number of consecutive polls. These are candidates for leak inspection.
    pub fn retained(&self, polls: u64) -> impl Iterator<Item = (&K, u64, usize)> {
        self.retained.iter().filter_map(move |(k, &age)| {
            let count = Arc::strong_count(self.cache.get(k)?) - 1;
            (age >= polls && count > 0).then_some((k, age, count))
        })
    }
    pub fn bytes(&self) -> usize {
        self.cache.bytes()
    }
    pub fn stats(&self) -> crate::queue::Stats {
        self.requests.stats()
    }
    pub fn failures(&self) -> &BTreeSet<K> {
        self.requests.failures()
    }
    pub fn poll(&mut self, wanted: &BTreeSet<K>, budget: &mut UploadBudget) -> Update<K, T> {
        self.advance(wanted, budget, true)
    }
    /// Warm a prospective view without replacing or unpinning the visible one.
    /// Like poll, this replaces pending demand. Both sets can exceed the cache limit.
    pub fn prefetch(&mut self, wanted: &BTreeSet<K>, budget: &mut UploadBudget) -> Update<K, T> {
        self.advance(wanted, budget, false)
    }
    fn advance(
        &mut self,
        wanted: &BTreeSet<K>,
        budget: &mut UploadBudget,
        publish: bool,
    ) -> Update<K, T> {
        let mut failed = None;
        let missing = wanted
            .iter()
            .filter(|k| self.cache.get(k).is_none())
            .cloned();
        self.requests.sync(missing);
        while let Some((key, result)) = self.requests.claim_ready(budget) {
            match result {
                Ok((cost, asset)) => {
                    self.cache.insert(key, cost, Arc::new(asset));
                }
                Err(e) => {
                    failed = Some((key, e));
                    break;
                }
            }
        }
        let ready = wanted.iter().all(|k| self.cache.get(k).is_some());
        if ready && publish {
            self.visible.clone_from(wanted)
        }
        let mut keep: BTreeSet<_> = self.visible.union(wanted).cloned().collect();
        self.retained.retain(|k, _| {
            !keep.contains(k) && self.cache.get(k).is_some_and(|a| Arc::strong_count(a) > 1)
        });
        for (key, asset, _) in self.cache.entries() {
            if Arc::strong_count(asset) > 1 && keep.insert(key.clone()) {
                let age = self.retained.entry(key.clone()).or_default();
                *age = age.saturating_add(1);
            }
        }
        let retired = self
            .cache
            .trim(keep)
            .into_iter()
            .map(|(k, a)| (k, Arc::into_inner(a).expect("unleased asset")))
            .collect();
        Update {
            ready,
            retired,
            failed,
            excess_bytes: self.cache.excess(),
        }
    }
}
#[test]
fn failed_zone_keeps_old_world_and_successful_handoff_evicts_it() {
    let mut s = Stream::new(
        Queue::new(2, |key| {
            if key == 3 {
                Err("bad chunk".into())
            } else {
                Ok((10, key))
            }
        }),
        20,
    );
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(5);
    for (wanted, before, after) in [
        (vec![1], vec![], vec![1]),
        (vec![2, 3], vec![1], vec![1]),
        (vec![2, 4], vec![1], vec![2, 4]),
        (vec![], vec![2, 4], vec![]),
    ] {
        let wanted = wanted.into_iter().collect();
        loop {
            assert!(std::time::Instant::now() < limit);
            let frame = s.poll(&wanted, &mut UploadBudget::new(1));
            let current = s.visible().map(|(_, v)| *v).collect::<Vec<_>>();
            if frame.ready || frame.failed.is_some() {
                assert_eq!(current, after);
                if after == [2, 4] {
                    assert_eq!(frame.retired, [(1, 1)]);
                }
                break;
            }
            assert_eq!(current, before);
            std::thread::yield_now();
        }
    }
}

#[test]
fn two_consumers_share_one_read_and_eviction_waits_for_both() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let count = Arc::new(AtomicUsize::new(0));
    let worker = count.clone();
    let mut stream = Stream::new(
        Queue::new(2, move |key| {
            worker.fetch_add(1, Ordering::SeqCst);
            Ok((8, key))
        }),
        0,
    );
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !stream
        .poll(&BTreeSet::from([3]), &mut UploadBudget::new(1))
        .ready
    {
        assert!(std::time::Instant::now() < until);
        std::thread::yield_now();
    }
    let a = stream.acquire(&3).unwrap();
    let b = stream.acquire(&3).unwrap();
    assert!(std::ptr::eq(&*a, &*b));
    let clear = |s: &mut Stream<i32, i32>| s.poll(&BTreeSet::new(), &mut UploadBudget::new(1));
    assert_eq!(clear(&mut stream).excess_bytes, 8);
    assert_eq!(stream.usage().next(), Some((&3, 8, 2, false)));
    drop(a);
    assert!(clear(&mut stream).retired.is_empty());
    assert_eq!(stream.retained(2).next(), Some((&3, 2, 1)));
    drop(b);
    assert_eq!(clear(&mut stream).retired, [(3, 3)]);
    assert_eq!(stream.bytes(), 0);
    assert!(stream.retained(0).next().is_none());
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[test]
fn prefetch_pins_both_views_until_commit_even_without_cache_space() {
    let mut stream = Stream::new(Queue::new(2, |key: i32| Ok((10, key))), 0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let current = BTreeSet::from([1]);
    let next = BTreeSet::from([2, 3]);
    while !stream.poll(&current, &mut UploadBudget::new(1)).ready {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    loop {
        let update = stream.prefetch(&next, &mut UploadBudget::new(1));
        assert_eq!(stream.visible().map(|(_, v)| *v).collect::<Vec<_>>(), [1]);
        assert!(update.retired.is_empty());
        if update.ready {
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    let update = stream.poll(&next, &mut UploadBudget::new(0));
    assert!(update.ready);
    assert_eq!(update.retired, [(1, 1)]);
}
