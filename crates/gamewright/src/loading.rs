//! Loading jobs with cooperative cancellation and shared resident-resource limits.
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Bytes {
    pub cpu: usize,
    pub gpu: usize,
}
#[derive(Debug, Clone)]
pub struct Budget(Arc<Mutex<(Bytes, Bytes, Bytes)>>);
#[derive(Debug)]
pub struct Lease(Budget, Bytes);
impl Budget {
    pub fn new(limit: Bytes) -> Self {
        Self(Arc::new(Mutex::new((
            limit,
            Bytes::default(),
            Bytes::default(),
        ))))
    }
    /// Reserve both resources atomically. Keep the lease with the published object.
    pub fn reserve(&self, size: Bytes) -> Option<Lease> {
        let mut state = self.0.lock().unwrap();
        let (limit, mut used, _) = *state;
        used.cpu = used.cpu.checked_add(size.cpu)?;
        used.gpu = used.gpu.checked_add(size.gpu)?;
        if used.cpu > limit.cpu || used.gpu > limit.gpu {
            return None;
        }
        state.1 = used;
        state.2.cpu = state.2.cpu.max(used.cpu);
        state.2.gpu = state.2.gpu.max(used.gpu);
        Some(Lease(self.clone(), size))
    }
    pub fn resident(&self) -> Bytes {
        self.0.lock().unwrap().1
    }
    pub fn peak(&self) -> Bytes {
        self.0.lock().unwrap().2
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        let mut state = self.0.0.lock().unwrap();
        state.1.cpu -= self.1.cpu;
        state.1.gpu -= self.1.gpu;
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Status {
    pub phase: &'static str,
    pub percent: u8,
}
#[derive(Clone, Default)]
pub struct Progress {
    cancel: Arc<AtomicBool>,
    state: Arc<Mutex<Status>>,
}
impl Progress {
    /// Returns false when the owner no longer needs the result.
    pub fn checkpoint(&self, phase: &'static str, percent: u8) -> bool {
        *self.state.lock().unwrap() = Status {
            phase,
            percent: percent.min(100),
        };
        !self.cancel.load(Ordering::Acquire)
    }
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }
}
pub struct Preparation<T> {
    progress: Progress,
    rx: mpsc::Receiver<T>,
}
impl<T> Drop for Preparation<T> {
    fn drop(&mut self) {
        self.progress.cancel.store(true, Ordering::Release)
    }
}
impl<T: Send + 'static> Preparation<T> {
    pub fn spawn(work: impl FnOnce(Progress) -> T + Send + 'static) -> std::io::Result<Self> {
        let progress = Progress::default();
        let job = progress.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("gw-prepare".into())
            .spawn(move || {
                let _ = tx.send(work(job));
            })?;
        Ok(Self { progress, rx })
    }
    pub fn status(&self) -> Status {
        *self.progress.state.lock().unwrap()
    }
    /// Service the foreground first, even on a cache hit. A successful result can be taken once.
    pub fn poll(&self, mut service: impl FnMut(Status)) -> std::io::Result<Option<T>> {
        service(self.status());
        match self.rx.try_recv() {
            Ok(v) => Ok(Some(v)),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(_) => Err(std::io::Error::other("preparation ended without a result")),
        }
    }
    /// For applications with a synchronous setup entry point. Service may cancel with an error.
    pub fn wait(
        self,
        interval: Duration,
        mut service: impl FnMut(Status) -> std::io::Result<()>,
    ) -> std::io::Result<T> {
        loop {
            service(self.status())?;
            match self.rx.recv_timeout(interval) {
                Ok(v) => return Ok(v),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => return Err(std::io::Error::other("preparation worker stopped")),
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retained_leases_are_atomic() {
        let b = Budget::new(Bytes { cpu: 10, gpu: 30 });
        let a = b.reserve(Bytes { cpu: 4, gpu: 20 }).unwrap();
        assert!(b.reserve(Bytes { cpu: 2, gpu: 11 }).is_none());
        assert!(
            b.reserve(Bytes {
                cpu: usize::MAX,
                gpu: 0
            })
            .is_none()
        );
        assert_eq!(b.resident().cpu, 4);
        drop(a);
        assert_eq!(b.resident(), Bytes::default());
        assert_eq!(b.peak().gpu, 20)
    }
    #[test]
    fn connection_keeps_moving_while_scene_is_blocked() -> std::io::Result<()> {
        use std::net::UdpSocket;
        let client = UdpSocket::bind("127.0.0.1:0")?;
        let server = UdpSocket::bind("127.0.0.1:0")?;
        server.set_read_timeout(Some(Duration::from_secs(2)))?;
        let addr = server.local_addr()?;
        let job = Preparation::spawn(move |progress| -> std::io::Result<()> {
            progress.checkpoint("compiling", 40);
            for i in 0..32 {
                let mut buf = [0];
                server.recv_from(&mut buf)?;
                assert_eq!(buf[0], i)
            }
            Ok(())
        })?;
        let mut sequence = 0u8;
        job.wait(Duration::from_millis(2), |_| {
            client.send_to(&[sequence], addr)?;
            sequence = sequence.wrapping_add(1);
            Ok(())
        })??;
        assert!(sequence >= 32);
        Ok(())
    }
    #[test]
    fn cancellation_releases_worker() {
        let (tx, rx) = mpsc::channel();
        let job = Preparation::spawn(move |progress| {
            while !progress.cancelled() {
                std::thread::sleep(Duration::from_millis(1))
            }
            tx.send(()).unwrap();
        })
        .unwrap();
        drop(job);
        rx.recv_timeout(Duration::from_secs(1)).unwrap();
    }
}

/// Move a connection to a service thread while the caller is busy creating
/// resources. The callback must be bounded, e.g. use non-blocking socket I/O.
pub struct KeepAlive<T> {
    stop: mpsc::Sender<()>,
    task: Option<std::thread::JoinHandle<std::io::Result<T>>>,
}
impl<T: Send + 'static> KeepAlive<T> {
    pub fn start(
        mut state: T,
        period: Duration,
        mut service: impl FnMut(&mut T) -> std::io::Result<()> + Send + 'static,
    ) -> std::io::Result<Self> {
        if period.is_zero() {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        let (stop, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("gw-service".into())
            .spawn(move || {
                loop {
                    service(&mut state)?;
                    match rx.recv_timeout(period) {
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                        _ => return Ok(state),
                    }
                }
            })?;
        Ok(Self {
            stop,
            task: Some(thread),
        })
    }
    pub fn finished(&self) -> bool {
        self.task.as_ref().is_none_or(|t| t.is_finished())
    }
    pub fn resume(mut self) -> std::io::Result<T> {
        let _ = self.stop.send(());
        self.task
            .take()
            .unwrap()
            .join()
            .map_err(|_| std::io::Error::other("service panicked"))?
    }
}
impl<T> Drop for KeepAlive<T> {
    fn drop(&mut self) {
        let _ = self.stop.send(());
    }
}
#[test]
fn service_survives_owner_thread_block() {
    use std::net::UdpSocket;
    let server = UdpSocket::bind("127.0.0.1:0").unwrap();
    let client = UdpSocket::bind("127.0.0.1:0").unwrap();
    server
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    client.set_nonblocking(true).unwrap();
    let addr = client.local_addr().unwrap();
    let live = KeepAlive::start(client, Duration::from_millis(3), |c| {
        let mut data = [0; 32];
        match c.recv_from(&mut data) {
            Ok((n, peer)) => {
                c.send_to(&data[..n], peer)?;
                Ok(())
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(()),
            Err(e) => Err(e),
        }
    })
    .unwrap();
    let actor = std::thread::spawn(move || {
        for i in 0..8 {
            server.send_to(&[i], addr).unwrap();
            let mut reply = [0; 1];
            server.recv(&mut reply).unwrap();
            assert_eq!([i], reply);
        }
    });
    actor.join().unwrap();
    assert_eq!(live.resume().unwrap().local_addr().unwrap(), addr);
}
