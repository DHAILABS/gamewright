//! Slice 29d: how many threads the print step uses.
//!
//! The hosted sandboxes have two cores. `MW_PRINT_THREADS` (read on every call, so a test or a
//! Python script can set it through `os.environ`) caps the threads of every parallel print step;
//! unset, the machine's parallelism is used up to each step's own cap. The number of threads never
//! changes a result: work is split the same way and joined in order.

/// The thread cap from `MW_PRINT_THREADS`, if set to a whole number of at least 1.
pub fn env_cap() -> Option<usize> {
    std::env::var("MW_PRINT_THREADS").ok().and_then(|s| s.trim().parse::<usize>().ok()).filter(|&n| n >= 1)
}

/// Threads for a print step whose own cap is `step_max`.
pub fn threads(step_max: usize) -> usize {
    let avail = std::thread::available_parallelism().map(|x| x.get()).unwrap_or(4);
    let n = avail.clamp(1, step_max.max(1));
    match env_cap() {
        Some(c) => n.min(c),
        None => n,
    }
}

/// `f` over `0..k` jobs (each a whole piece of work, such as one slab), on at most `threads(k)`
/// threads at once; results in job order, whatever the number of threads.
pub fn jobs<T: Send, F: Fn(usize) -> T + Sync>(k: usize, f: F) -> Vec<T> {
    let n = threads(k);
    if n <= 1 || k <= 1 {
        return (0..k).map(&f).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut done: Vec<(usize, T)> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..n)
            .map(|_| {
                let (f, next) = (&f, &next);
                s.spawn(move || {
                    let mut out = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= k {
                            break;
                        }
                        out.push((i, f(i)));
                    }
                    out
                })
            })
            .collect();
        hs.into_iter().flat_map(|h| h.join().expect("print job thread")).collect()
    });
    done.sort_by_key(|x| x.0);
    done.into_iter().map(|x| x.1).collect()
}

/// `f` over `0..n` on up to 8 threads (in order).
pub fn par_map<T: Send, F: Fn(usize) -> T + Sync>(n: usize, f: F) -> Vec<T> {
    let threads = threads(8);
    if n < 2048 || threads == 1 {
        return (0..n).map(&f).collect();
    }
    let chunk = n.div_ceil(threads);
    let parts: Vec<Vec<T>> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..threads)
            .map(|k| {
                let f = &f;
                s.spawn(move || ((k * chunk)..((k + 1) * chunk).min(n)).map(f).collect::<Vec<T>>())
            })
            .collect();
        hs.into_iter().map(|h| h.join().expect("print thread")).collect()
    });
    parts.into_iter().flatten().collect()
}
