//! Cross a procedural height field and teleport while holding a starting cell.
use glam::DVec2;
use gw_assets::{
    queue::{Queue, UploadBudget},
    region::{Chunk, Region},
    streaming::Stream,
};
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};
fn main() -> Result<(), String> {
    let mut grid = Region::new(64., vec![1, 2], 0.05)?;
    let mut stream = Stream::new(
        Queue::new(3, |key: Chunk| {
            let step = 1 << key.detail;
            let mut heights = vec![];
            for z in (0..=64).step_by(step) {
                for x in (0..=64).step_by(step) {
                    let gx = key.cell.x * 64 + x as i64;
                    let gz = key.cell.z * 64 + z as i64;
                    heights
                        .push(((gx as f64 / 150.).sin() * (gz as f64 / 100.).cos() * 24.) as f32);
                }
            }
            Ok((heights.len() * 4, heights))
        })
        .budget(6, vec![]),
        0,
    );
    let start = Instant::now();
    let mut old = BTreeSet::new();
    let mut held = None;
    let mut loaded = 0;
    let mut peak = 0;
    for page in (0..32).chain([10_000_000, -20_000_000]) {
        let eye = DVec2::new(page as f64 * 64. + 32., 32.);
        let desired = grid.wanted(eye)?;
        loop {
            let mut budget = UploadBudget::new(4);
            let state = stream.poll(&desired, &mut budget);
            peak = peak.max(stream.bytes());
            loaded += budget.admitted;
            if let Some((_, e)) = state.failed {
                return Err(e);
            }
            let visible = stream.visible().map(|(k, _)| *k).collect::<BTreeSet<_>>();
            assert!(budget.admitted <= 4);
            if state.ready {
                assert_eq!(visible, desired);
                break;
            }
            assert_eq!(visible, old);
            if start.elapsed() > Duration::from_secs(60) {
                return Err("load timeout".into());
            }
            std::thread::yield_now();
        }
        if page == 0 {
            held = stream.acquire(desired.first().unwrap());
        }
        old = desired;
    }
    assert!(!held.as_ref().unwrap().is_empty());
    drop(held);
    stream.poll(&BTreeSet::new(), &mut UploadBudget::new(0));
    assert_eq!(stream.bytes(), 0);
    println!(
        "34 views, {loaded} loads, {peak} peak resident bytes, {:?} elapsed",
        start.elapsed()
    );
    Ok(())
}
