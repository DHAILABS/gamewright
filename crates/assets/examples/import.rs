//! Compare a source import with the first and repeated cached imports.
use gw_assets::rigid;
use std::{path::PathBuf, time::Instant};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let cache = args.next().ok_or("provide cache directory and GLB paths")?;
    for path in args {
        let bytes = std::fs::read(&path)?;
        for _ in 0..5 {
            let start = Instant::now();
            let mesh = rigid::import(&bytes)?;
            let loaded = Instant::now();
            let (cooked, status) = rigid::load(&cache, &bytes)?;
            let end = Instant::now();
            assert_eq!(mesh, cooked);
            println!(
                "{}",
                serde_json::json!({"file":path,"vertices":mesh.len(),"source_us":(loaded-start).as_micros(),"cache_us":(end-loaded).as_micros(),"status":format!("{status:?}")})
            );
        }
    }
    Ok(())
}
