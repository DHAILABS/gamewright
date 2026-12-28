//! A sliding window on an ordered route. Units can be metres along a spline.
//! Buffer the next page ahead while retaining the complete visible set.
use crate::{
    queue::{Queue, UploadBudget},
    streaming::Stream,
};
use std::collections::BTreeSet;

pub struct Travel<T> {
    inner: Stream<i32, T>,
    length: f64,
    behind: i32,
    ahead: i32,
    center: Option<i32>,
    published: u64,
    peak: usize,
    budget: usize,
    page_limit: usize,
}
impl<T: Send + 'static> Travel<T> {
    /// Byte costs are caller-reported payload sizes. Reserve both visible sets
    /// for teleports plus one speculative page. Two builds may be in flight.
    pub fn new(
        length: f64,
        behind: i32,
        ahead: i32,
        budget: usize,
        load: impl Fn(i32) -> Result<(usize, T), String> + Send + Sync + 'static,
    ) -> Result<Self, &'static str> {
        if !length.is_finite()
            || length <= 0.
            || !(0..=64).contains(&behind)
            || !(0..=64).contains(&ahead)
        {
            return Err("invalid route window");
        }
        let page_limit = budget / (2 * (behind + ahead + 1) as usize + 1);
        if page_limit == 0 {
            return Err("insufficient route budget");
        }
        let queue = Queue::new(2, move |key| {
            let (size, item) = load(key)?;
            if size == 0 || size > page_limit {
                return Err(format!("page {key} needs {size} bytes, limit {page_limit}"));
            }
            Ok((size, item))
        })
        .budget(2, vec![]);
        Ok(Self {
            inner: Stream::new(queue, budget),
            length,
            behind,
            ahead,
            center: None,
            published: 0,
            peak: 0,
            budget,
            page_limit,
        })
    }
    /// True on a complete publication, including the initial view.
    pub fn advance(
        &mut self,
        metres: f64,
        velocity: f64,
        uploads: &mut UploadBudget,
    ) -> Result<bool, String> {
        let cell = (metres / self.length).floor();
        if !velocity.is_finite() || !cell.is_finite() || cell.abs() > 2_000_000_000. {
            return Err("invalid route coordinate".into());
        }
        let i = cell as i32;
        let mut pages: BTreeSet<_> = (i - self.behind..=i + self.ahead).collect();
        let change = self.center != Some(i);
        let update = if change {
            self.inner.poll(&pages, uploads)
        } else {
            pages.insert(if velocity < 0. {
                i - self.behind - 1
            } else {
                i + self.ahead + 1
            });
            self.inner.prefetch(&pages, uploads)
        };
        if let Some((_, e)) = update.failed {
            return Err(e);
        }
        self.peak = self.peak.max(self.inner.bytes());
        if update.excess_bytes != 0 {
            return Err("route budget exceeded".into());
        }
        if change && update.ready {
            self.center = Some(i);
            self.published += 1;
            Ok(true)
        } else {
            Ok(false)
        }
    }
    pub fn pages(&self) -> impl Iterator<Item = (&i32, &T)> {
        self.inner.visible()
    }
    pub fn center(&self) -> Option<i32> {
        self.center
    }
    pub fn publications(&self) -> u64 {
        self.published
    }
    pub fn peak_bytes(&self) -> usize {
        self.peak
    }
    pub fn bytes(&self) -> usize {
        self.inner.bytes()
    }
    /// Payload bound including two concurrent builds, excluding allocator overhead.
    pub fn bound(&self) -> usize {
        self.budget + 2 * self.page_limit
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounds_forward_backward_and_discontinuous_travel() {
        let mut t = Travel::new(40., 2, 3, 1300, |i| Ok((100, i))).unwrap();
        for i in [0, 1, 2, 71000, -4, -5] {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
            loop {
                let mut b = UploadBudget::new(1);
                let changed = t.advance(i as f64 * 40., 1., &mut b).unwrap();
                assert!(b.admitted <= 1 && t.bytes() <= 1300);
                if changed {
                    break;
                }
                assert!(std::time::Instant::now() < deadline);
                std::thread::yield_now();
            }
            assert_eq!(
                t.pages().map(|(_, p)| *p).collect::<Vec<_>>(),
                (i - 2..=i + 3).collect::<Vec<_>>()
            );
            t.advance(i as f64 * 40., -1., &mut UploadBudget::new(1))
                .unwrap();
        }
        assert_eq!(t.publications(), 6);
    }
}
