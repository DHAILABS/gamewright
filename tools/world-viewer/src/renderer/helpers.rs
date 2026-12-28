//! Threads that ask the graphics card for memory or send to it beside the
//! drawing thread. The renderer waits for them before it goes: a driver that is
//! still at work while the program ends can take the program down with it.
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Default)]
pub(crate) struct Helpers(Arc<(Mutex<usize>, Condvar)>);

struct Busy(Arc<(Mutex<usize>, Condvar)>);
impl Drop for Busy {
    // Also when the thread panics.
    fn drop(&mut self) {
        *self.0.0.lock().unwrap() -= 1;
        self.0.1.notify_all();
    }
}

impl Helpers {
    pub(crate) fn spawn<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static) -> std::thread::JoinHandle<T> {
        *self.0.0.lock().unwrap() += 1;
        let busy = Busy(self.0.clone());
        std::thread::spawn(move || {
            let _busy = busy;
            work()
        })
    }
    #[cfg(test)]
    pub(crate) fn busy(&self) -> Arc<(Mutex<usize>, Condvar)> {
        self.0.clone()
    }
}
impl Drop for Helpers {
    fn drop(&mut self) {
        // The work takes milliseconds. Do not hang for good if a driver does.
        let (count, done) = &*self.0;
        let _ = done.wait_timeout_while(count.lock().unwrap(), Duration::from_secs(5), |n| *n > 0);
    }
}

#[test]
fn leaving_waits_for_the_helpers_even_if_one_fails() {
    let helpers = Helpers::default();
    let count = helpers.busy();
    let _detached = helpers.spawn(|| std::thread::sleep(Duration::from_millis(50)));
    let failed = helpers.spawn(|| panic!("on purpose"));
    drop(helpers);
    assert_eq!(*count.0.lock().unwrap(), 0);
    assert!(failed.join().is_err());
}
