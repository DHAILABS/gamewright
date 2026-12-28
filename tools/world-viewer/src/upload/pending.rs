//! CPU preparation and cancellable queue submissions for a thread-affine renderer.
use crate::renderer::Renderer;
use gamewright::loading::{Budget, Bytes, Lease, Preparation, Progress, Status};
use std::{
    io::{Error, Result},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use wgpu::{Buffer, BufferDescriptor, BufferUsages, Maintain};

/// Keep this lease with the resident data.
pub struct Resident {
    pub buffer: Buffer,
    _gpu: Lease,
}

pub struct Pending {
    worker: Option<Preparation<Result<(Vec<u8>, Lease)>>>,
    dst: Option<Resident>,
    src: Option<(Vec<u8>, Lease)>,
    offset: usize,
    size: usize,
    finished: Arc<AtomicBool>,
    usage: BufferUsages,
}
impl Pending {
    /// Create an aligned upload. Reserve memory before starting any work.
    pub fn start(
        budget: &Budget,
        size: usize,
        usage: BufferUsages,
        r: &Renderer,
        build: impl FnOnce(Progress) -> Result<Vec<u8>> + Send + 'static,
    ) -> Result<Self> {
        if size == 0
            || size % 4 != 0
            || size as u64 > r.device().limits().max_buffer_size
            || usage.intersects(BufferUsages::MAP_WRITE | BufferUsages::MAP_READ)
        {
            return Err(Error::other("invalid staging buffer"));
        }
        let cpu = budget
            .reserve(Bytes { cpu: size, gpu: 0 })
            .ok_or_else(|| Error::other("CPU staging budget"))?;
        let gpu = budget
            .reserve(Bytes { cpu: 0, gpu: size })
            .ok_or_else(|| Error::other("GPU staging budget"))?;
        let buffer = r.device().create_buffer(&BufferDescriptor {
            label: Some("Async buffer"),
            size: size as u64,
            usage: usage | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let worker = Preparation::spawn(move |progress| build(progress).map(|data| (data, cpu)))?;
        Ok(Self {
            worker: Some(worker),
            dst: Some(Resident { buffer, _gpu: gpu }),
            src: None,
            offset: 0,
            size,
            finished: Arc::default(),
            usage,
        })
    }
    pub fn usage(&self) -> BufferUsages {
        self.usage
    }
    pub fn status(&self) -> Status {
        if let Some(job) = &self.worker {
            let mut s = job.status();
            s.percent /= 2;
            return s;
        }
        Status {
            phase: if self.offset == self.size {
                "Awaiting GPU"
            } else {
                "Uploading"
            },
            percent: if self.finished.load(Ordering::Acquire) {
                100
            } else {
                50 + (self.offset as u64 * 49 / self.size as u64) as u8
            },
        }
    }
    /// Supply a non-blocking service callback. Dropping the pending job cancels
    /// CPU work and prevents a partial resource from being published.
    pub fn poll(
        &mut self,
        r: &Renderer,
        bytes: usize,
        mut service: impl FnMut(Status) -> Result<()>,
    ) -> Result<Option<Resident>> {
        service(self.status())?;
        if bytes < 4 || self.dst.is_none() {
            return Err(Error::other("invalid upload poll"));
        }
        if let Some(job) = &self.worker {
            let Some(src) = job.poll(|_| {})? else {
                return Ok(None);
            };
            let (src, cpu) = src?;
            if src.len() != self.size {
                return Err(Error::other("CPU payload length mismatch"));
            }
            self.worker = None;
            self.src = Some((src, cpu));
        }
        if let Some((src, _)) = &self.src {
            let end = self.offset.saturating_add(bytes & !3).min(self.size);
            r.queue().write_buffer(
                &self.dst.as_ref().unwrap().buffer,
                self.offset as u64,
                &src[self.offset..end],
            );
            r.queue().submit([]);
            self.offset = end;
            if end == self.size {
                self.src = None;
                let done = self.finished.clone();
                r.queue()
                    .on_submitted_work_done(move || done.store(true, Ordering::Release));
            }
        }
        r.device().poll(Maintain::Poll);
        if self.finished.load(Ordering::Acquire) {
            return Ok(self.dst.take());
        }
        Ok(None)
    }
}
#[test]
fn chunks_and_cancel() -> anyhow::Result<()> {
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };
    let r = Renderer::headless()?;
    let budget = Budget::new(Bytes {
        cpu: 4096,
        gpu: 4096,
    });
    let start = || {
        Pending::start(&budget, 4096, BufferUsages::COPY_SRC, &r, |p| {
            p.checkpoint("decoding", 40);
            Ok((0..4096).map(|i| i as u8).collect())
        })
    };
    let mut pending = start()?;
    assert!(start().is_err());
    assert!(
        pending
            .poll(&r, 256, |_| Err(Error::other("quit")))
            .is_err()
    );
    drop(pending);
    let begin = Instant::now();
    while budget.resident().cpu != 0 {
        assert!(begin.elapsed() < Duration::from_secs(5));
        std::thread::yield_now();
    }
    let mut pending = start()?;
    let mut count = 0;
    let result = loop {
        if let Some(done) = pending.poll(&r, 256, |_| {
            count += 1;
            Ok(())
        })? {
            break done;
        }
        assert!(begin.elapsed() < Duration::from_secs(10));
        std::thread::yield_now();
    };
    assert!(count >= 16);
    assert_eq!(budget.resident(), Bytes { cpu: 0, gpu: 4096 });
    let read = r.device().create_buffer(&BufferDescriptor {
        label: None,
        size: 4096,
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = r.device().create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(&result.buffer, 0, &read, 0, 4096);
    r.queue().submit([encoder.finish()]);
    let (tx, rx) = mpsc::channel();
    read.slice(..)
        .map_async(wgpu::MapMode::Read, move |v| tx.send(v).unwrap());
    r.device().poll(Maintain::Wait);
    rx.recv()??;
    assert!(
        read.slice(..)
            .get_mapped_range()
            .iter()
            .enumerate()
            .all(|(i, v)| *v == i as u8)
    );
    read.unmap();
    drop(result);
    assert_eq!(budget.resident(), Bytes::default());
    Ok(())
}
