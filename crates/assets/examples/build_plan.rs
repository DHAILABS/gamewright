//! Build a block-out plan from a JSON file and print its timing and counts.
use gw_assets::blockout;
use std::{path::Path, time::Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("usage: build_plan <path/to/plan.json> [out.glb]")?;
    let out = std::env::args().nth(2);
    let read = blockout::read(Path::new(&path)).map_err(std::io::Error::other)?;
    if let Some(line) = blockout::tweak::summary(&read.statuses) {
        eprintln!("{line}");
    }
    let start = Instant::now();
    let level = read.plan.build().map_err(std::io::Error::other)?;
    let elapsed = start.elapsed();
    if let Some(out) = out {
        let glb = level.glb().map_err(std::io::Error::other)?;
        std::fs::write(out, glb)?;
    }
    println!(
        "built in {:.3} s: {} triangles, {} colliders, {} cells",
        elapsed.as_secs_f64(),
        level.mesh.len() / 3,
        level.solids.len(),
        level.cells,
    );
    Ok(())
}
