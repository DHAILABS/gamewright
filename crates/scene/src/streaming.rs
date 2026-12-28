//! Asynchronous world partitions. Keep the previous cut visible until every
//! page of the next cut is ready. Coordinates are doubles until projection.
use glam::DVec3;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cell {
    pub center: DVec3,
    pub radius: f64,
    pub page: String,
    #[serde(default)]
    pub children: Vec<Cell>,
}
impl Cell {
    pub fn validate(&self, pages: &mut BTreeSet<String>) -> Result<(), String> {
        if !(self.center.is_finite() && self.radius.is_finite() && self.radius > 0.)
            || !pages.insert(self.page.clone())
        {
            return Err(format!("duplicate page or invalid bounds: {}", self.page));
        }
        for c in &self.children {
            c.validate(pages)?;
        }
        Ok(())
    }
    /// A coarse parent and its detailed children are mutually exclusive.
    pub fn cut(&self, eye: DVec3, out: &mut BTreeSet<String>) {
        if !self.children.is_empty()
            && self.center.distance_squared(eye) <= self.radius * self.radius
        {
            for c in &self.children {
                c.cut(eye, out)
            }
        } else {
            out.insert(self.page.clone());
        }
    }
}
#[derive(Clone, Copy, Default, Debug, Serialize)]
pub struct Stats {
    pub loads: u64,
    pub evictions: u64,
    pub hits: u64,
    pub bytes: usize,
    pub swaps: u64,
    pub stale_batches: u64,
    pub failures: u64,
    pub peak_bytes: usize,
    pub budget: usize,
    pub loading: bool,
}
type Batch<T> = Result<Vec<(String, T, usize)>, String>;
struct Entry<T> {
    data: Arc<T>,
    size: usize,
    used: u64,
}
pub struct Pages<T> {
    worker: mpsc::Sender<(u64, usize, Vec<String>)>,
    epoch: Arc<AtomicU64>,
    ready: mpsc::Receiver<Batch<T>>,
    pending: Option<u64>,
    wanted: BTreeSet<String>,
    active: BTreeSet<String>,
    cache: BTreeMap<String, Entry<T>>,
    budget: usize,
    stats: Stats,
}
impl<T> Drop for Pages<T> {
    fn drop(&mut self) {
        // A blocking read may complete. Suppress the rest of the retired cut.
        self.epoch.fetch_add(1, Ordering::AcqRel);
    }
}
impl<T: Send + 'static> Pages<T> {
    /// Budget applies to published and cached pages. Temporary staging is
    /// independently limited to one batch of at most the same byte budget.
    pub fn new(
        budget: usize,
        mut load: impl FnMut(&str) -> Result<(T, usize), String> + Send + 'static,
    ) -> Self {
        let (worker, jobs) = mpsc::channel::<(u64, usize, Vec<String>)>();
        let epoch = Arc::new(AtomicU64::new(0));
        let current = epoch.clone();
        let (done, ready) = mpsc::channel();
        thread::spawn(move || {
            for (request, budget, names) in jobs {
                let mut left = budget;
                let batch = names
                    .into_iter()
                    .map(|key| {
                        if request != current.load(Ordering::Acquire) {
                            return Err("superseded".into());
                        }
                        let (data, n) = load(&key)?;
                        left = left
                            .checked_sub(n)
                            .ok_or_else(|| format!("staging budget exceeded: {key}"))?;
                        Ok((key, data, n))
                    })
                    .collect();
                if done.send(batch).is_err() {
                    break;
                }
            }
        });
        Self {
            worker,
            epoch,
            ready,
            pending: None,
            wanted: BTreeSet::new(),
            active: BTreeSet::new(),
            cache: BTreeMap::new(),
            budget,
            stats: Stats::default(),
        }
    }
    pub fn request(&mut self, cut: BTreeSet<String>) -> Result<(), String> {
        if cut != self.wanted {
            self.epoch.fetch_add(1, Ordering::AcqRel);
            self.wanted = cut;
        }
        self.start()
    }
    fn start(&mut self) -> Result<(), String> {
        if self.pending.is_some() || self.active == self.wanted {
            return Ok(());
        }
        let missing: Vec<_> = self
            .wanted
            .iter()
            .filter(|n| !self.cache.contains_key(*n))
            .cloned()
            .collect();
        let request = self.epoch.load(Ordering::Acquire);
        self.worker
            .send((request, self.budget, missing))
            .map_err(|_| "page worker stopped")?;
        self.pending = Some(request);
        Ok(())
    }
    /// False while loading. Only the most recent request may publish.
    pub fn poll(&mut self, wait: bool) -> Result<bool, String> {
        self.start()?; // a previous poll may have failed without changing the cut
        while self.pending.is_some() {
            let response = if wait {
                self.ready.recv().map_err(|_| "page worker stopped")?
            } else {
                match self.ready.try_recv() {
                    Ok(b) => b,
                    Err(mpsc::TryRecvError::Empty) => return Ok(false),
                    Err(_) => return Err("page worker stopped".into()),
                }
            };
            if self.pending.take().unwrap() != self.epoch.load(Ordering::Acquire) {
                self.stats.stale_batches += 1;
                drop(response);
                self.start()?;
                continue;
            }
            let batch = response.inspect_err(|_| self.stats.failures += 1)?;
            let pinned: usize = self
                .wanted
                .iter()
                .filter_map(|k| self.cache.get(k))
                .map(|e| e.size)
                .sum();
            let incoming: usize = batch.iter().map(|b| b.2).sum();
            if incoming > self.budget - pinned {
                self.stats.failures += 1;
                return Err("active page budget exceeded".into());
            }
            self.stats.swaps += 1;
            self.stats.hits += (self.wanted.len() - batch.len()) as u64;
            Self::trim(
                &mut self.cache,
                &mut self.stats,
                &self.wanted,
                self.budget - incoming,
            );
            for (k, v, n) in batch {
                self.stats.loads += 1;
                self.stats.bytes += n;
                self.cache.insert(
                    k,
                    Entry {
                        data: Arc::new(v),
                        size: n,
                        used: self.stats.swaps,
                    },
                );
            }
            self.stats.peak_bytes = self.stats.peak_bytes.max(self.stats.bytes);
            self.active.clone_from(&self.wanted);
            for k in &self.active {
                self.cache.get_mut(k).unwrap().used = self.stats.swaps;
            }
        }
        Ok(self.active == self.wanted)
    }
    pub fn active(&self) -> impl Iterator<Item = (&str, &T)> {
        self.active
            .iter()
            .map(|k| (k.as_str(), self.cache[k].data.as_ref()))
    }
    fn trim(
        cache: &mut BTreeMap<String, Entry<T>>,
        stats: &mut Stats,
        pinned: &BTreeSet<String>,
        target: usize,
    ) {
        if stats.bytes <= target {
            return;
        }
        let mut order: Vec<_> = cache
            .iter()
            .filter(|(k, _)| !pinned.contains(*k))
            .map(|(k, v)| (v.used, k.clone()))
            .collect();
        order.sort_unstable();
        for (_, key) in order {
            if stats.bytes <= target {
                break;
            }
            stats.bytes -= cache.remove(&key).unwrap().size;
            stats.evictions += 1;
        }
    }
    /// An active page stays pinned. A rejected reduction leaves the old
    /// budget, visible cut and pending work intact. Replan stale staging.
    pub fn set_budget(&mut self, bytes: usize) -> Result<(), String> {
        if self.budget == bytes {
            return Ok(());
        }
        let pinned: usize = self.active.iter().map(|k| self.cache[k].size).sum();
        if pinned > bytes {
            return Err("active cut exceeds new budget".into());
        }
        self.budget = bytes;
        self.epoch.fetch_add(1, Ordering::AcqRel);
        Self::trim(&mut self.cache, &mut self.stats, &self.active, bytes);
        self.start()
    }
    pub fn stats(&self) -> Stats {
        Stats {
            budget: self.budget,
            loading: self.pending.is_some(),
            ..self.stats
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cut(s: &str) -> BTreeSet<String> {
        s.split_whitespace().map(str::to_string).collect()
    }
    #[test]
    fn stale_work_stops_between_pages_even_if_original_cut_returns() {
        let (tx, started) = mpsc::channel();
        let (go, rx) = mpsc::channel();
        let mut first = true;
        let mut p = Pages::new(16, move |k| {
            tx.send(k.to_owned()).unwrap();
            if first {
                first = false;
                rx.recv().unwrap();
            }
            Ok((k.to_owned(), 1))
        });
        p.request(cut("a b c d")).unwrap();
        assert_eq!(started.recv().unwrap(), "a");
        p.request(cut("x")).unwrap();
        p.request(cut("a b c d")).unwrap();
        go.send(()).unwrap();
        assert!(p.poll(true).unwrap());
        assert_eq!(started.try_iter().collect::<Vec<_>>(), ["a", "b", "c", "d"]);
        assert_eq!(p.stats().stale_batches, 1);
        assert_eq!(p.stats().swaps, 1);
    }
    #[test]
    fn retries_preserve_previous_cut_and_resize_pins_it() {
        let mut once = true;
        let mut p = Pages::new(6, move |k| {
            if k == "c" && once {
                once = false;
                return Err("transient".into());
            }
            Ok((k.to_owned(), 2))
        });
        p.request(cut("a b")).unwrap();
        p.poll(true).unwrap();
        p.request(cut("c")).unwrap();
        assert!(p.poll(true).is_err());
        assert_eq!(p.active().count(), 2);
        assert!(p.poll(true).unwrap());
        assert_eq!(p.stats().failures, 1);
        assert_eq!(p.stats().peak_bytes, 6);
        assert!(p.set_budget(1).is_err());
        assert_eq!(p.stats().budget, 6);
        p.set_budget(2).unwrap();
        assert_eq!(p.stats().bytes, 2);
        assert_eq!(p.stats().evictions, 2);
        assert_eq!(p.active().next().unwrap().0, "c");
        p.request(cut("a b")).unwrap();
        p.set_budget(4).unwrap();
        assert!(p.poll(true).unwrap());
        assert_eq!(p.stats().bytes, 4);
    }
    #[test]
    fn paging() {
        let mut p = Pages::new(2, |s| {
            if s == "bad" {
                Err("bad disk".into())
            } else {
                Ok((s.to_string(), 1))
            }
        });
        p.request(cut("a b")).unwrap();
        assert!(p.poll(true).unwrap());
        p.request(cut("bad")).unwrap();
        assert!(p.poll(true).is_err());
        p.request(cut("a b c")).unwrap();
        assert!(p.poll(true).is_err());
        assert_eq!(
            p.active().map(|(_, v)| v.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        p.request(cut("bad")).unwrap();
        p.request(cut("c b")).unwrap();
        assert!(p.poll(true).unwrap());
        assert_eq!((p.stats.evictions, p.stats.bytes, p.stats.hits), (1, 2, 1));
    }
    #[test]
    fn hierarchy() {
        let origin = DVec3::splat(1e12);
        let mut root = Cell {
            center: origin,
            radius: 2.,
            page: "a".into(),
            children: vec![],
        };
        let mut leaf = root.clone();
        leaf.page = "b".into();
        root.children.push(leaf);
        let mut out = BTreeSet::new();
        root.cut(origin + DVec3::X * 3., &mut out);
        assert_eq!(out, cut("a"));
        out.clear();
        root.cut(origin + DVec3::X * 0.01, &mut out);
        assert_eq!(out, cut("b"));
    }
}
