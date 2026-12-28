use gw_assets::{
    package::{Builder, Package},
    rigid,
};
fn main() -> Result<(), String> {
    let dir = std::path::Path::new("target/example-package");
    let file = std::env::args()
        .nth(1)
        .unwrap_or("captures/wilderness/ridge_spruce/ridge_spruce.glb".into());
    let glb = std::fs::read(file).map_err(|e| e.to_string())?;
    let mut builder = Builder::new(dir)?;
    builder.rigid("tree", &glb)?;
    let report = builder.finish()?;
    let pack = Package::open(dir)?;
    pack.verify()?;
    let restored = pack.rigid("tree")?;
    assert_eq!(restored, rigid::import(&glb)?);
    println!(
        "{} bytes to {} bytes, {} writes",
        restored.len() * 24,
        pack.load("tree", "geometry")?.len(),
        report.written
    );
    Ok(())
}
