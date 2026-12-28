//! End-to-end CPU tests for the texture tool. No graphics device required.
use image::{Rgb, RgbImage};
use std::process::Command;
use world_viewer::paint::dds::Dds;

#[test]
fn import_file_formats_and_preview_a_smaller_mip() -> anyhow::Result<()> {
    let folder = tempfile::tempdir()?;
    let pixels = RgbImage::from_fn(12, 8, |x, y| Rgb([x as u8 * 11, y as u8 * 20, 144]));
    for ext in ["png", "jpg", "bmp", "tga"] {
        let source = folder.path().join(format!("asset.{ext}"));
        let output = source.with_extension(format!("{ext}.dds"));
        let preview = source.with_extension(format!("{ext}.png"));
        pixels.save(&source)?;
        let result = Command::new(env!("CARGO_BIN_EXE_texture"))
            .arg(&source)
            .arg(&output)
            .args(["--preview"])
            .arg(&preview)
            .args(["--mip", "1"])
            .output()?;
        assert!(
            result.status.success(),
            "{ext}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let metadata: serde_json::Value = serde_json::from_slice(&result.stdout)?;
        assert_eq!(metadata["format"], "Bc1");
        assert_eq!(metadata["mips"], 4);
        let bytes = std::fs::read(output)?;
        let dds = Dds::parse(&bytes)?;
        assert_eq!(metadata["block_bytes"], dds.blocks().len());
        assert_eq!(metadata["rgba_bytes"], dds.rgba_bytes());
        assert_eq!(image::open(preview)?.into_rgba8(), dds.decode(1)?);
    }
    Ok(())
}

#[test]
fn reject_clobbering_and_invalid_options_before_writing() -> anyhow::Result<()> {
    let folder = tempfile::tempdir()?;
    let input = folder.path().join("source.png");
    let output = folder.path().join("asset.dds");
    RgbImage::from_pixel(4, 4, Rgb([10, 20, 0])).save(&input)?;
    let original = std::fs::read(&input)?;
    for args in [
        &["--usage", "normal"][..],
        &["--mip", "1"],
        &["--preview", "source.png"],
        &["--preview", "copy.png", "--mip", "8"],
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_texture"))
            .current_dir(folder.path())
            .arg(&input)
            .arg(&output)
            .args(args)
            .output()?;
        assert!(!result.status.success());
        assert!(!output.exists());
    }
    let result = Command::new(env!("CARGO_BIN_EXE_texture"))
        .arg(&input)
        .arg(&input)
        .output()?;
    assert!(!result.status.success());
    assert_eq!(original, std::fs::read(input)?);
    Ok(())
}
