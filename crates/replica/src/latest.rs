//! Nonblocking reads for panels and streamed resources. One worker plus one
//! replacement per slot. Only the most recently requested value can publish.
//! For reads only. A cancelled worker can still run to completion.
use std::thread::{self, JoinHandle};
type Job<T> = Box<dyn FnOnce() -> T + Send + 'static>;
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Spawn,
    Panicked,
}
pub struct Latest<T> {
    running: Option<JoinHandle<T>>,
    queued: Option<Job<T>>,
    active: bool,
    failed: bool,
}
impl<T> Default for Latest<T> {
    fn default() -> Self {
        Self {
            running: None,
            queued: None,
            active: false,
            failed: false,
        }
    }
}
impl<T: Send + 'static> Latest<T> {
    /// Starting a newer read invalidates even a finished, uncollected reply.
    pub fn request(&mut self, read: impl FnOnce() -> T + Send + 'static) {
        self.active = true;
        self.failed = false;
        self.queued = Some(Box::new(read));
        self.launch();
    }
    fn launch(&mut self) {
        if self.running.is_none()
            && let Some(job) = self.queued.take()
        {
            match thread::Builder::new()
                .name("gamewright-read".into())
                .spawn(job)
            {
                Ok(job) => self.running = Some(job),
                Err(_) => self.failed = true,
            }
        }
    }
    pub fn pending(&self) -> bool {
        self.active
    }
    pub fn cancel(&mut self) {
        self.queued = None;
        self.failed = false;
        self.active = false;
    }
    /// Call once per frame, including during refresh. An obsolete worker
    /// releases its replacement when the caller next polls.
    pub fn poll(&mut self) -> Option<Result<T, Error>> {
        if self.running.as_ref().is_some_and(JoinHandle::is_finished) {
            let value = self.running.take().unwrap().join();
            if self.active && self.queued.is_none() {
                self.active = false;
                return Some(value.map_err(|_| Error::Panicked));
            }
            self.launch();
        }
        if std::mem::take(&mut self.failed) {
            self.active = false;
            return Some(Err(Error::Spawn));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};
    fn finish(s: &mut Latest<i32>) -> Result<i32, Error> {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(v) = s.poll() {
                return v;
            }
            assert!(Instant::now() < deadline);
            thread::yield_now();
        }
    }
    #[test]
    fn coalesces_and_never_publishes_an_old_result() {
        let mut s = Latest::default();
        let (tx, rx) = mpsc::channel();
        s.request(move || rx.recv().unwrap());
        for _ in 0..512 {
            s.request(|| panic!("superseded job reached worker"));
        }
        s.request(|| 3);
        assert!(s.pending() && s.poll().is_none());
        tx.send(1).unwrap();
        assert_eq!(finish(&mut s), Ok(3));
        assert!(!s.pending() && s.poll().is_none());
    }
    #[test]
    fn cancellation_and_worker_failure_allow_reuse() {
        let mut s = Latest::default();
        s.request(|| 4);
        s.cancel();
        assert!(!s.pending() && s.poll().is_none());
        s.request(|| panic!("failed decoder"));
        assert_eq!(finish(&mut s), Err(Error::Panicked));
        s.request(|| 6);
        assert_eq!(finish(&mut s), Ok(6));
    }
}
