//! A single lazy background worker for replaceable CPU previews.
//! At most one active job and one unstarted job per owner.
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

type Job = Box<dyn FnOnce() + Send>;
#[derive(Default)]
pub struct Latest {
    next: Arc<Mutex<Option<Job>>>,
    wake: Option<mpsc::SyncSender<()>>,
    token: Option<Arc<AtomicBool>>,
}
pub struct Cancellation(Arc<AtomicBool>);
impl Cancellation {
    pub fn cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}
impl Latest {
    /// Cancel the active computation cooperatively and discard queued work.
    /// Drop the old receiver as well. A result may already be in its channel.
    pub fn cancel(&mut self) {
        if let Some(previous) = self.token.take() {
            previous.store(true, Ordering::Release);
        }
        let old = self.next.lock().unwrap().take();
        drop(old);
    }
    /// Use the returned receiver in place of the old receiver. A panic or
    /// failure to launch disconnects it. The caller never waits for a worker.
    pub fn submit<T: Send + 'static>(
        &mut self,
        compute: impl FnOnce(&Cancellation) -> T + Send + 'static,
    ) -> mpsc::Receiver<T> {
        self.cancel();
        let (send, receive) = mpsc::channel();
        if self.wake.is_none() {
            let (tx, rx) = mpsc::sync_channel(1);
            let next = self.next.clone();
            if std::thread::Builder::new()
                .name("preview".into())
                .spawn(move || {
                    while rx.recv().is_ok() {
                        let job = next.lock().unwrap().take();
                        if let Some(job) = job {
                            // Each job owns its inputs. Keep the lane available if one panics.
                            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                        }
                    }
                })
                .is_err()
            {
                return receive;
            }
            self.wake = Some(tx);
        }
        let token = Cancellation(Arc::new(AtomicBool::new(false)));
        self.token = Some(token.0.clone());
        *self.next.lock().unwrap() = Some(Box::new(move || {
            if !token.cancelled() {
                let result = compute(&token);
                if !token.cancelled() {
                    let _ = send.send(result);
                }
            }
        }));
        match self.wake.as_ref().unwrap().try_send(()) {
            Ok(()) | Err(mpsc::TrySendError::Full(())) => (),
            Err(mpsc::TrySendError::Disconnected(())) => {
                self.wake = None;
                self.cancel();
            }
        }
        receive
    }
}
impl Drop for Latest {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    const WAIT: Duration = Duration::from_secs(5);
    #[test]
    fn burst_only_runs_first_and_last() {
        let mut lane = Latest::default();
        let (started, ready) = mpsc::channel();
        let (release, hold) = mpsc::channel();
        let first = lane.submit(move |token| {
            started.send(std::thread::current().id()).unwrap();
            hold.recv_timeout(WAIT).unwrap();
            assert!(token.cancelled());
            1
        });
        let worker = ready.recv_timeout(WAIT).unwrap();
        let mut skipped = vec![];
        for i in 0..500 {
            skipped.push(lane.submit(move |_| i));
        }
        let last = lane.submit(|_| std::thread::current().id());
        release.send(()).unwrap();
        assert_eq!(last.recv_timeout(WAIT).unwrap(), worker);
        for rx in skipped.into_iter().chain([first]) {
            assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        }
    }
    #[test]
    fn dropping_owner_cancels_both_slots() {
        let mut lane = Latest::default();
        let (started, ready) = mpsc::channel();
        let (release, hold) = mpsc::channel();
        let active = lane.submit(move |token| {
            started.send(()).unwrap();
            hold.recv_timeout(WAIT).unwrap();
            token.cancelled()
        });
        ready.recv_timeout(WAIT).unwrap();
        let queued = lane.submit(|_| 42);
        drop(lane);
        release.send(()).unwrap();
        assert_eq!(
            queued.recv_timeout(WAIT),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
        assert_eq!(
            active.recv_timeout(WAIT),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }
}

#[test]
fn rapid_restart_never_loses_the_final_request() {
    let mut lane = Latest::default();
    for i in 0..100 {
        for _ in 0..32 {
            drop(lane.submit(|_| 42));
        }
        let response = lane.submit(move |_| i);
        assert_eq!(
            response
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap(),
            i
        );
    }
}
