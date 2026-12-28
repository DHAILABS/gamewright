//! Bounded snapshots at completed simulation ticks. Clones share immutable
//! payloads, so a debugger branch stays valid when the player rewrites time.
use std::{collections::VecDeque, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Retention {
    pub ticks: usize,
    /// Payload bytes charged by the host, excluding allocator metadata.
    pub bytes: usize,
}
impl Default for Retention {
    fn default() -> Self {
        Self {
            ticks: 1800,
            bytes: 32 * 1024 * 1024,
        }
    }
}
struct Point<T> {
    tick: u64,
    size: usize,
    value: T,
}
pub struct History<T> {
    limit: Retention,
    entries: VecDeque<Arc<Point<T>>>,
    bytes: usize,
}
impl<T> Clone for History<T> {
    fn clone(&self) -> Self {
        Self {
            limit: self.limit,
            entries: self.entries.clone(),
            bytes: self.bytes,
        }
    }
}
impl<T> History<T> {
    pub fn new(limit: Retention) -> Self {
        Self {
            limit,
            entries: VecDeque::new(),
            bytes: 0,
        }
    }
    pub fn bytes(&self) -> usize {
        self.bytes
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn oldest(&self) -> Option<u64> {
        Some(self.entries.front()?.tick)
    }
    pub fn latest(&self) -> Option<u64> {
        Some(self.entries.back()?.tick)
    }
    pub fn at(&self, tick: u64) -> Option<&T> {
        let i = self.entries.binary_search_by_key(&tick, |p| p.tick).ok()?;
        Some(&self.entries[i].value)
    }
    pub fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
    }
    pub fn truncate(&mut self, tick: u64) {
        while self.latest().is_some_and(|t| t > tick) {
            self.bytes -= self.entries.pop_back().unwrap().size;
        }
    }
    /// Diverging at a tick replaces that tick and discards its future.
    /// A snapshot larger than the entire budget invalidates the old timeline.
    pub fn push(&mut self, tick: u64, size: usize, value: T) -> bool {
        if size > self.limit.bytes || self.limit.ticks == 0 {
            self.clear();
            return false;
        }
        while self.latest().is_some_and(|t| t >= tick) {
            self.bytes -= self.entries.pop_back().unwrap().size;
        }
        while self.bytes > self.limit.bytes - size
            || self
                .oldest()
                .is_some_and(|t| tick - t > self.limit.ticks as u64)
        {
            self.bytes -= self.entries.pop_front().unwrap().size;
        }
        self.bytes += size;
        self.entries
            .push_back(Arc::new(Point { tick, size, value }));
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn forks_evict_and_diverge() {
        let mut h = History::new(Retention { ticks: 3, bytes: 6 });
        for tick in 0..10000 {
            assert!(h.push(tick, 1, tick));
        }
        assert_eq!(h.oldest(), Some(9996));
        let fork = h.clone();
        h.push(9997, 6, 7);
        assert_eq!(h.len(), 1);
        assert_eq!(h.bytes(), 6);
        assert_eq!(fork.at(9997), Some(&9997));
        assert_eq!(h.at(9997), Some(&7));
        h.truncate(1);
        assert_eq!(h.bytes(), 0);
        assert!(!h.push(1, 7, 1));
        assert!(h.is_empty());
        assert!(!History::new(Retention { ticks: 0, bytes: 1 }).push(1, 1, 1));
    }
}
