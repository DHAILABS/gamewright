//! Bounded parallel loading for small batches of independent assets.
use std::sync::atomic::{AtomicUsize, Ordering};

/// Run on a loading thread. Workers take the next item as soon as they finish.
/// Preserve input order, including individual errors returned by the loader.
/// Zero or one worker selects sequential execution.
pub fn load<K: Sync, T: Send>(keys: &[K], workers: usize, read: impl Fn(&K) -> T + Sync) -> Vec<T> {
    let workers = workers.min(keys.len());
    if workers <= 1 {
        return keys.iter().map(read).collect();
    }
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        let mut results: Vec<_> = (0..keys.len()).map(|_| None).collect();
        let jobs: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut local = vec![];
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(key) = keys.get(index) else { break };
                        local.push((index, read(key)));
                    }
                    local
                })
            })
            .collect();
        for job in jobs {
            for (index, value) in job.join().expect("asset loader panicked") {
                results[index] = Some(value);
            }
        }
        results.into_iter().map(Option::unwrap).collect()
    })
}

#[test]
fn work_overlaps_and_keeps_order_and_errors() {
    let barrier = std::sync::Barrier::new(2);
    let keys = [4, 3, 2, 1];
    let values = load(&keys, 2, |&key| {
        if key >= 3 {
            barrier.wait();
        }
        if key == 3 { Err(key) } else { Ok(key * 2) }
    });
    assert_eq!(values, [Ok(8), Err(3), Ok(4), Ok(2)]);
    assert_eq!(load(&keys, 0, |k| *k), keys);
    assert!(load::<u32, _>(&[], 3, |k| *k).is_empty());
}
