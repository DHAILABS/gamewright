//! Bounded background asset requests. Only the owner commits completed assets.
//! A cancelled or replaced job can finish, but cannot publish a stale result.
mod latest;
pub use latest::{Cancellation, Latest};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Waiting,
    Running,
    Retrying,
    Ready,
}
enum State<T> {
    Waiting,
    Running(u64),
    Retrying(Instant),
    Ready(Result<T, String>),
}
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub waiting: usize,
    pub running: usize,
    pub retrying: usize,
    pub ready: usize,
    pub failed: usize,
    pub cancelled_inflight: usize,
}
/// Share one budget across heterogeneous queues for a single render frame.
/// Count one complete asset kit per admission, including fallback geometry.
#[derive(Clone, Copy, Debug)]
pub struct UploadBudget {
    limit: usize,
    pub admitted: usize,
    pub deferred: usize,
    prioritize_late: bool,
    late_deferred: bool,
}
impl UploadBudget {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            admitted: 0,
            deferred: 0,
            prioritize_late: false,
            late_deferred: false,
        }
    }

    /// If early work filled the budget and blocked late work, give late work
    /// the next frame. Early work can claim again the following frame.
    pub fn next_frame(self) -> Self {
        let mut next = Self::new(self.limit);
        next.prioritize_late = self.late_deferred;
        next
    }

    pub fn prioritize_late(&self) -> bool {
        self.prioritize_late
    }

    pub fn late<T>(&mut self, claim: impl FnOnce(&mut Self) -> T) -> T {
        let deferred = self.deferred;
        let result = claim(self);
        self.late_deferred |= self.deferred > deferred;
        result
    }

    fn admit(&mut self) -> bool {
        if self.admitted >= self.limit {
            self.deferred += 1;
            return false;
        }
        self.admitted += 1;
        true
    }

}
pub struct Queue<K, T> {
    retries: Vec<Duration>,
    failures: BTreeMap<K, usize>,
    capacity: usize,
    tasks: BTreeMap<K, State<T>>,
    waiting: VecDeque<K>,
    inflight: usize,
    limit: usize,
    serial: u64,
    read: Arc<dyn Fn(K) -> Result<T, String> + Send + Sync>,
    send: mpsc::Sender<(K, u64, Result<T, String>)>,
    recv: mpsc::Receiver<(K, u64, Result<T, String>)>,
}
impl<K: Clone + Ord + Send + 'static, T: Send + 'static> Queue<K, T> {
    pub fn new(
        workers: usize,
        read: impl Fn(K) -> Result<T, String> + Send + Sync + 'static,
    ) -> Self {
        let (send, recv) = mpsc::channel();
        Self {
            tasks: BTreeMap::new(),
            retries: vec![],
            failures: Default::default(),
            capacity: usize::MAX,
            waiting: VecDeque::new(),
            inflight: 0,
            limit: workers.max(1),
            serial: 0,
            read: Arc::new(read),
            send,
            recv,
        }
    }
    /// Limit the combined number of running and unclaimed results.
    /// Waiting requests carry keys only. Each delay permits one more attempt.
    pub fn budget(mut self, capacity: usize, retries: Vec<Duration>) -> Self {
        self.capacity = capacity.max(1);
        self.retries = retries;
        self
    }
    pub fn stats(&self) -> Stats {
        let mut stats = Stats::default();
        for state in self.tasks.values() {
            match state {
                State::Waiting => stats.waiting += 1,
                State::Running(_) => stats.running += 1,
                State::Retrying(_) => stats.retrying += 1,
                State::Ready(Ok(_)) => stats.ready += 1,
                State::Ready(Err(_)) => stats.failed += 1,
            }
        }
        stats.cancelled_inflight = self.inflight - stats.running;
        stats
    }
    pub fn request(&mut self, key: K) {
        if self.tasks.contains_key(&key) {
            return;
        }
        self.waiting.push_back(key.clone());
        self.tasks.insert(key, State::Waiting);
        self.dispatch()
    }
    pub fn status(&self, key: &K) -> Option<Status> {
        self.tasks.get(key).map(|state| match state {
            State::Waiting => Status::Waiting,
            State::Running(_) => Status::Running,
            State::Ready(_) => Status::Ready,
            State::Retrying(_) => Status::Retrying,
        })
    }
    pub fn cancel(&mut self, key: &K) {
        self.failures.remove(key);
        if matches!(self.tasks.remove(key), Some(State::Waiting)) {
            self.waiting.retain(|k| k != key)
        }
    }
    /// A ready request stays queued when the frame budget is exhausted.
    /// Deferred counts attempted admissions, including repeated attempts.
    pub fn claim(&mut self, key: &K, budget: &mut UploadBudget) -> Option<Result<T, String>> {
        if self.status(key) != Some(Status::Ready) {
            return None;
        }
        if !budget.admit() {
            return None;
        }
        self.take(key)
    }
    pub fn take(&mut self, key: &K) -> Option<Result<T, String>> {
        if self.status(key) != Some(Status::Ready) {
            return None;
        }
        let Some(State::Ready(value)) = self.tasks.remove(key) else {
            unreachable!()
        };
        self.failures.remove(key);
        Some(value)
    }
    /// Drain results without blocking. Call once each frame, including while
    /// waiting for a cancelled worker to release its slot.
    pub fn poll(&mut self) {
        self.poll_at(Instant::now());
    }
    fn poll_at(&mut self, now: Instant) {
        while let Ok((k, id, result)) = self.recv.try_recv() {
            self.inflight -= 1;
            if matches!(self.tasks.get(&k),Some(State::Running(current)) if *current==id) {
                if result.is_err() {
                    let attempt = self.failures.entry(k.clone()).or_default();
                    if let Some(deadline) = self
                        .retries
                        .get(*attempt)
                        .and_then(|delay| now.checked_add(*delay))
                    {
                        *attempt += 1;
                        self.tasks.insert(k, State::Retrying(deadline));
                        continue;
                    }
                }
                self.tasks.insert(k, State::Ready(result));
            }
        }
        for (key, state) in self.tasks.iter_mut() {
            if matches!(state,State::Retrying(deadline) if now>=*deadline) {
                self.waiting.push_back(key.clone());
                *state = State::Waiting;
            }
        }
        self.dispatch()
    }
    fn dispatch(&mut self) {
        if self.waiting.is_empty() || self.inflight >= self.limit {
            return;
        }
        let mut reserved = self.inflight
            + self
                .tasks
                .values()
                .filter(|s| matches!(s, State::Ready(_)))
                .count();
        while self.inflight < self.limit && reserved < self.capacity {
            if self.waiting.is_empty() {
                break;
            }
            // Others are at work: `poll` comes back to it.
            let Some(place) = Place::take() else {
                break;
            };
            reserved += 1;
            let key = self.waiting.pop_front().expect("somebody waits");
            self.serial = self.serial.wrapping_add(1);
            let id = self.serial;
            let send = self.send.clone();
            let read = self.read.clone();
            let task = key.clone();
            let handle = thread::Builder::new()
                .name("gw-asset".into())
                .spawn(move || {
                    let _place = place;
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        read(task.clone())
                    }))
                    .unwrap_or_else(|_| Err("asset worker panicked".into()));
                    drop(_place);
                    let _ = send.send((task, id, result));
                });
            let state = match handle {
                Ok(_) => {
                    self.inflight += 1;
                    State::Running(id)
                }
                Err(error) => State::Ready(Err(error.to_string())),
            };
            self.tasks.insert(key, state);
        }
    }
}
/// One of the workers that all queues of the program have between them, however many queues there
/// are: a third of what the machine runs at once, and never less than two. The rest is for the
/// picture, the sound and the net.
struct Place;
static WORKING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
impl Place {
    #[allow(deprecated)] // Newer Rust calls it try_update.
    fn take() -> Option<Self> {
        use std::sync::atomic::Ordering::Relaxed;
        static MOST: std::sync::LazyLock<usize> =
            std::sync::LazyLock::new(|| thread::available_parallelism().map_or(2, |n| (n.get() / 3).max(2)));
        // Tests run side by side, and each counts on the workers of its own queue.
        if cfg!(test) {
            WORKING.fetch_add(1, Relaxed);
            return Some(Self);
        }
        WORKING.fetch_update(Relaxed, Relaxed, |n| (n < *MOST).then_some(n + 1)).ok().map(|_| Self)
    }
}
impl Drop for Place {
    fn drop(&mut self) {
        WORKING.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}
#[test]
fn bounded_requests_drop_stale_completions() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};
    let calls = AtomicUsize::new(0);
    let mut q = Queue::new(1, move |n| {
        let id = calls.fetch_add(1, Ordering::Relaxed);
        if n == 2 {
            Err("bad mesh".into())
        } else {
            Ok(id)
        }
    });
    q.request(1);
    q.request(1);
    q.request(2);
    assert_eq!(q.status(&2), Some(Status::Waiting));
    q.cancel(&1);
    q.request(1);
    let start = Instant::now();
    while q.status(&1) != Some(Status::Ready) {
        assert!(start.elapsed() < Duration::from_secs(3));
        q.poll();
        std::thread::yield_now();
    }
    assert_eq!(q.take(&2).unwrap(), Err("bad mesh".into()));
    assert_eq!(q.take(&1), Some(Ok(2)));
    assert_eq!(q.take(&1), None);
}

#[test]
fn failed_assets_release_capacity_during_backoff_and_can_recover() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let calls = AtomicUsize::new(0);
    let mut q = Queue::new(4, move |key| {
        if key == 1 && calls.fetch_add(1, Ordering::Relaxed) == 0 {
            Err("missing".into())
        } else {
            Ok(key)
        }
    })
    .budget(1, vec![Duration::from_secs(2)]);
    q.request(1);
    q.request(2);
    assert_eq!(q.stats().waiting, 1);
    let now = Instant::now();
    while q.status(&2) != Some(Status::Ready) {
        assert!(now.elapsed() < Duration::from_secs(3));
        q.poll_at(now);
        thread::yield_now();
    }
    assert_eq!(q.stats().retrying, 1);
    q.poll_at(now + Duration::from_secs(2));
    assert_eq!(q.stats().waiting, 1);
    assert_eq!(q.take(&2), Some(Ok(2)));
    while q.status(&1) != Some(Status::Ready) {
        assert!(now.elapsed() < Duration::from_secs(3));
        q.poll_at(now + Duration::from_secs(2));
        thread::yield_now();
    }
    assert_eq!(q.take(&1), Some(Ok(1)));
    assert_eq!(q.stats(), Stats::default());
}

#[test]
fn shared_upload_budget_preserves_ready_results() {
    let mut a = Queue::new(1, Ok);
    let mut b = Queue::new(1, |_: u32| Err::<String, _>("asset".into()));
    a.tasks.insert("building", State::Ready(Ok("building")));
    b.tasks.insert(1, State::Ready(Err("asset".into())));
    let mut frame = UploadBudget::new(1);
    assert_eq!(b.claim(&2, &mut frame), None);
    assert_eq!(a.claim(&"building", &mut frame), Some(Ok("building")));
    assert_eq!(b.claim(&1, &mut frame), None);
    assert_eq!((frame.admitted, frame.deferred), (1, 1));
    assert_eq!(b.status(&1), Some(Status::Ready));
    assert_eq!(
        b.claim(&1, &mut UploadBudget::new(1)),
        Some(Err("asset".into()))
    );
}

/// Frame-driven imports for a changing set of missing assets. The owner keeps
/// uploaded resources and excludes them from subsequent calls to update.
/// Terminal errors are reported once until the key leaves and re-enters demand.
pub struct Demand<K, T> {
    queue: Queue<K, T>,
    failed: std::collections::BTreeSet<K>,
    retry_after: Option<Duration>,
    retry_at: BTreeMap<K, Instant>,
}
impl<K: Clone + Ord + Send + 'static, T: Send + 'static> From<Queue<K, T>> for Demand<K, T> {
    fn from(queue: Queue<K, T>) -> Self {
        Self {
            queue,
            failed: Default::default(),
            retry_after: None,
            retry_at: Default::default(),
        }
    }
}
impl<K: Clone + Ord + Send + 'static, T: Send + 'static> Demand<K, T> {
    /// Try a failed key again if it is still needed after this delay.
    pub fn retry_while_needed(mut self, delay: Duration) -> Self {
        self.retry_after = Some(delay);
        self
    }

    pub fn failures(&self) -> &std::collections::BTreeSet<K> {
        &self.failed
    }
    pub fn stats(&self) -> Stats {
        self.queue.stats()
    }
    /// Supply every missing key each frame, even with zero upload allowance.
    /// Discard stale completions before dispatching more work. Accept at most
    /// one result, in key order among ready assets.
    pub fn update(
        &mut self,
        missing: impl IntoIterator<Item = K>,
        budget: &mut UploadBudget,
    ) -> Option<(K, Result<T, String>)> {
        self.sync(missing);
        self.claim_ready(budget)
    }

    // Reconcile once per demand change. Removing a completed task cannot
    // invalidate the remaining requests in the same frame.
    pub(crate) fn sync(&mut self, missing: impl IntoIterator<Item = K>) {
        let needed: std::collections::BTreeSet<_> = missing.into_iter().collect();
        self.failed.retain(|key| needed.contains(key));
        if !self.retry_at.is_empty() {
            let now = Instant::now();
            self.retry_at.retain(|key, at| {
                if *at <= now {
                    self.failed.remove(key);
                    false
                } else {
                    needed.contains(key)
                }
            });
        }
        let stale: Vec<_> = self
            .queue
            .tasks
            .keys()
            .filter(|k| !needed.contains(*k))
            .cloned()
            .collect();
        for k in stale {
            self.queue.cancel(&k);
        }
        self.queue.poll();
        for k in needed.difference(&self.failed) {
            if self.queue.status(k).is_none() {
                self.queue.request(k.clone());
            }
        }
    }
    pub(crate) fn claim_ready(
        &mut self,
        budget: &mut UploadBudget,
    ) -> Option<(K, Result<T, String>)> {
        self.queue.poll();
        let k = self
            .queue
            .tasks
            .iter()
            .find_map(|(k, state)| matches!(state, State::Ready(_)).then(|| k.clone()))?;
        let result = self.queue.claim(&k, budget)?;
        if result.is_err() {
            self.failed.insert(k.clone());
            if let Some(at) = self.retry_after.and_then(|delay| Instant::now().checked_add(delay)) {
                self.retry_at.insert(k.clone(), at);
            }
        }
        Some((k, result))
    }
}
#[test]
fn demand_cancels_waiting_work_and_retries_on_reentry() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let calls = Arc::new(AtomicUsize::new(0));
    let spy = calls.clone();
    let mut assets = Demand::from(
        Queue::new(1, move |k| {
            let n = spy.fetch_add(1, Ordering::Relaxed);
            if k == 1 && n == 0 {
                Err("unavailable".into())
            } else {
                Ok(k)
            }
        })
        .budget(1, vec![]),
    );
    let mut budget = UploadBudget::new(0);
    assets.update([1, 1, 2], &mut budget);
    let start = Instant::now();
    while budget.deferred == 0 {
        assert!(start.elapsed() < Duration::from_secs(3));
        assert!(assets.update([1, 2], &mut budget).is_none());
        thread::yield_now();
    }
    let mut budget = UploadBudget::new(2);
    assert_eq!(
        assets.update([1], &mut budget),
        Some((1, Err("unavailable".into())))
    );
    assert!(assets.failures().contains(&1));
    assert!(assets.update([1], &mut budget).is_none());
    assert_eq!(assets.stats(), Stats::default());
    assets.update([], &mut budget);
    assert!(assets.failures().is_empty());
    loop {
        assert!(start.elapsed() < Duration::from_secs(3));
        if let Some(pair) = assets.update([1], &mut budget) {
            assert_eq!(pair, (1, Ok(1)));
            break;
        }
        thread::yield_now();
    }
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    assert_eq!(budget.admitted, 2);
}

#[test]
fn demand_retries_a_failed_asset_that_remains_needed() {
    let attempt = std::sync::atomic::AtomicUsize::new(0);
    let mut assets = Demand::from(Queue::new(1, move |key| {
        if attempt.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 {
            Err("temporary failure".into())
        } else {
            Ok(key)
        }
    })).retry_while_needed(Duration::from_millis(20));
    let next = |assets: &mut Demand<u32, u32>| {
        let start = Instant::now();
        loop {
            assert!(start.elapsed() < Duration::from_secs(3));
            if let Some(result) = assets.update([7], &mut UploadBudget::new(1)) {
                break result;
            }
            thread::yield_now();
        }
    };
    assert_eq!(next(&mut assets), (7, Err("temporary failure".into())));
    assert!(assets.failures().contains(&7));
    assert_eq!(next(&mut assets), (7, Ok(7)));
    assert!(assets.failures().is_empty());
}


#[test]
fn phased_upload_budget_gives_blocked_work_the_next_turn() {
    let mut budget = UploadBudget::new(1);
    for _ in 0..3 {
        assert!(budget.admit());
        assert!(!budget.late(UploadBudget::admit));
        assert_eq!((budget.admitted, budget.deferred), (1, 1));

        budget = budget.next_frame();
        assert!(budget.prioritize_late());
        assert!(budget.late(UploadBudget::admit));
        assert!(!budget.admit());
        assert_eq!((budget.admitted, budget.deferred), (1, 1));
        budget = budget.next_frame();
        assert!(!budget.prioritize_late());
    }
    assert!(budget.admit());
    budget.late(|_| ());
    assert!(!budget.admit(), "wildlife also shares the budget");
    assert!(!budget.next_frame().prioritize_late(), "wildlife can't reserve a portrait slot");

    assert!(!budget.late(UploadBudget::admit));
    budget = budget.next_frame();
    assert!(budget.prioritize_late());
    budget.late(|_| ());
    assert!(budget.admit(), "a cancelled portrait leaves the slot for buildings");
}
