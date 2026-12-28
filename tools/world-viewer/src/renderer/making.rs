//! Graphics programs are made side by side, for every renderer of this process: on all threads
//! of the machine but two, the largest first. An empty program store costs a player this wait
//! once, and one after another it was minutes.
//!
//! The same program is never made twice at the same time. Two devices cannot share one, but the
//! driver keeps what the first of them made, so the second has it at once when its turn comes.
use std::{
    any::Any,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Condvar, LazyLock, Mutex, MutexGuard, mpsc},
};

pub(crate) struct Queue<K> {
    state: Mutex<State<K>>,
    turn: Condvar,
    hands: usize,
}
struct State<K> {
    waiting: Vec<Job<K>>,
    /// What is being made at this moment.
    now: Vec<K>,
    busy: usize,
    next: u64,
}
struct Job<K> {
    number: u64,
    key: K,
    size: usize,
    make: Box<dyn FnOnce() + Send>,
}
/// Something being made. `made` returns it, and makes it here if nobody has begun.
pub(crate) struct Soon<K: 'static, T> {
    queue: &'static Queue<K>,
    number: u64,
    got: mpsc::Receiver<Result<T, Box<dyn Any + Send>>>,
}

/// One thread stays free for the window and one for everything else. Whoever waits for a
/// program helps, so it counts as one of those that make them.
pub(super) static HANDS: LazyLock<usize> = LazyLock::new(|| {
    let asked = std::env::var("GW_PROGRAM_THREADS").ok().and_then(|n| n.parse().ok());
    asked.unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(2))).max(1)
});

impl<K: PartialEq + Clone + Send + 'static> Queue<K> {
    pub const fn new(hands: usize) -> Self {
        let state = State { waiting: vec![], now: vec![], busy: 0, next: 0 };
        Self { state: Mutex::new(state), turn: Condvar::new(), hands }
    }
    fn lock(&self) -> MutexGuard<'_, State<K>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Put `make` in the queue. Among those that wait, the one with the largest `size` goes first.
    pub fn add<T: Send + 'static>(
        &'static self, key: K, size: usize, make: impl FnOnce() -> T + Send + 'static,
    ) -> Soon<K, T> {
        let (tell, got) = mpsc::channel();
        let make = Box::new(move || {
            // Nobody may be waiting any more. The driver keeps the program all the same.
            let _ = tell.send(catch_unwind(AssertUnwindSafe(make)));
        });
        let mut state = self.lock();
        let number = state.next;
        state.next += 1;
        state.waiting.push(Job { number, key, size, make });
        if state.busy + 1 < self.hands {
            let named = std::thread::Builder::new().name(format!("programs-{}", state.busy + 1));
            state.busy += usize::from(named.spawn(|| self.work()).is_ok());
        }
        drop(state);
        self.turn.notify_all();
        Soon { queue: self, number, got }
    }
    fn work(&self) {
        let mut state = self.lock();
        loop {
            let free = (0..state.waiting.len()).filter(|&i| !state.now.contains(&state.waiting[i].key));
            if let Some(i) = free.max_by_key(|&i| (state.waiting[i].size, std::cmp::Reverse(state.waiting[i].number))) {
                state = self.run(state, i);
            } else if state.waiting.is_empty() {
                state.busy -= 1;
                return;
            } else {
                state = self.turn.wait(state).unwrap_or_else(|e| e.into_inner());
            }
        }
    }
    fn run<'a>(&'a self, mut state: MutexGuard<'a, State<K>>, i: usize) -> MutexGuard<'a, State<K>> {
        let job = state.waiting.remove(i);
        state.now.push(job.key.clone());
        drop(state);
        (job.make)();
        let mut state = self.lock();
        if let Some(i) = state.now.iter().position(|k| *k == job.key) {
            state.now.swap_remove(i);
        }
        self.turn.notify_all();
        state
    }
    fn help(&self, number: u64) {
        let mut state = self.lock();
        while let Some(i) = state.waiting.iter().position(|j| j.number == number) {
            if state.now.contains(&state.waiting[i].key) {
                state = self.turn.wait(state).unwrap_or_else(|e| e.into_inner());
            } else {
                drop(self.run(state, i));
                return;
            }
        }
    }
}
impl<K, T> Drop for Soon<K, T> {
    /// Nobody waits for it any more. What has not begun need not be made.
    fn drop(&mut self) {
        let mut state = self.queue.state.lock().unwrap_or_else(|e| e.into_inner());
        state.waiting.retain(|j| j.number != self.number);
        drop(state);
        self.queue.turn.notify_all();
    }
}
impl<K: PartialEq + Clone + Send, T> Soon<K, T> {
    /// What was made, or what went wrong with it, if it is there by now. Ask no more after that.
    pub fn poll(&self) -> Option<Result<T, Box<dyn Any + Send>>> {
        self.got.try_recv().ok()
    }
    pub fn made(self) -> T {
        self.queue.help(self.number);
        match self.got.recv() {
            Ok(Ok(made)) => made,
            Ok(Err(broke)) => std::panic::resume_unwind(broke),
            Err(_) => unreachable!("a job always answers"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::Arc, time::Duration};

    #[test]
    fn different_programs_are_made_at_the_same_time_and_the_same_one_is_not() {
        static QUEUE: Queue<&str> = Queue::new(4);
        // (being made now, the most at once) of the same key and of all together.
        let seen = Arc::new(Mutex::new([(0, 0); 2]));
        let make = |same: bool| {
            let seen = seen.clone();
            move || {
                let count = |by: i32| {
                    let mut seen = seen.lock().unwrap();
                    for (i, s) in seen.iter_mut().enumerate() {
                        if i == 1 || same {
                            s.0 += by;
                            s.1 = s.1.max(s.0);
                        }
                    }
                };
                count(1);
                std::thread::sleep(Duration::from_millis(40));
                count(-1);
                same
            }
        };
        let all = [("sky", true), ("sky", true), ("sun", false), ("ground", false), ("sky", true), ("plants", false)]
            .map(|(key, same)| (QUEUE.add(key, 1, make(same)), same));
        for (soon, same) in all {
            assert_eq!(soon.made(), same);
        }
        let [(_, same), (_, together)] = *seen.lock().unwrap();
        assert_eq!(same, 1, "one program was made twice at the same time");
        assert!((2..=4).contains(&together), "{together} were made at once");
    }
    #[test]
    fn looking_whether_it_is_there_never_waits() {
        static BEHIND: Queue<u32> = Queue::new(2);
        let (open, gate) = mpsc::channel::<()>();
        let soon = BEHIND.add(0, 0, move || { gate.recv().unwrap(); 7 });
        assert!(soon.poll().is_none());
        open.send(()).unwrap();
        let made = loop {
            if let Some(made) = soon.poll() { break made; }
            std::thread::yield_now();
        };
        assert!(matches!(made, Ok(7)));
        let broken = BEHIND.add(1, 0, || -> u32 { panic!("no such program") });
        let made = loop {
            if let Some(made) = broken.poll() { break made; }
            std::thread::yield_now();
        };
        assert!(made.is_err());
    }
    #[test]
    fn the_largest_goes_first_and_one_that_breaks_stops_nobody() {
        // One hand: no thread of its own, whoever waits makes it.
        static ALONE: Queue<u32> = Queue::new(1);
        let here = std::thread::current().id();
        let broken = ALONE.add(1, 9, || -> u32 { panic!("no such program") });
        let whole = ALONE.add(1, 1, move || std::thread::current().id());
        assert!(catch_unwind(AssertUnwindSafe(|| broken.made())).is_err());
        assert_eq!(whole.made(), here);

        static ONE_THREAD: Queue<u32> = Queue::new(2);
        let (open, gate) = mpsc::channel::<()>();
        let order = Arc::new(Mutex::new(vec![]));
        let first = ONE_THREAD.add(0, 0, move || gate.recv().unwrap());
        while !ONE_THREAD.lock().now.contains(&0) {
            std::thread::yield_now();
        }
        let sizes = [3, 8, 5].map(|size| {
            let order = order.clone();
            ONE_THREAD.add(size as u32, size, move || order.lock().unwrap().push(size))
        });
        open.send(()).unwrap();
        first.made();
        while order.lock().unwrap().len() < 3 {
            std::thread::yield_now();
        }
        assert_eq!(*order.lock().unwrap(), [8, 5, 3]);
        sizes.into_iter().for_each(Soon::made);
    }
}
