//! Cook GPU-ready texture files without opening a window or requesting a device.
use anyhow::{Context, Result, ensure};
use clap::{Parser, ValueEnum};
use image::{ImageFormat, ImageReader, Limits};
use std::{
    fs::File,
    io::Write,
    path::{Path, PathBuf},
};
use world_viewer::paint::dds::{Dds, MAX_SIDE, Usage, cook};

#[derive(Parser)]
#[command(about = "Build a mipmapped DDS from a PNG, JPEG, BMP or TGA")]
struct Args {
    source: PathBuf,
    /// A new DDS path. Existing files are left alone.
    output: PathBuf,
    /// Colour averages in linear light. ORM filters roughness squared.
    #[arg(long, value_enum, default_value = "colour")]
    usage: Kind,
    /// Optional decoded PNG for checking the compressed texture.
    #[arg(long)]
    preview: Option<PathBuf>,
    /// Inspect a smaller level in the preview. Level zero is full resolution.
    #[arg(long, requires = "preview")]
    mip: Option<u32>,
}

#[derive(Clone, Copy, ValueEnum)]
enum Kind {
    Colour,
    Linear,
    Normal,
    Orm,
}

fn create(path: &Path) -> Result<File> {
    File::create_new(path).with_context(|| format!("creating new file {}", path.display()))
}

fn main() -> Result<()> {
    let args = Args::parse();
    let mut reader = ImageReader::open(&args.source)?.with_guessed_format()?;
    ensure!(
        matches!(
            reader.format(),
            Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Bmp | ImageFormat::Tga)
        ),
        "expected PNG, JPEG, BMP or TGA"
    );
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    reader.limits(limits);
    let image = reader.decode()?.into_rgba8();
    let usage = match args.usage {
        Kind::Colour => Usage::Colour,
        Kind::Normal => Usage::Normal,
        Kind::Linear => Usage::Linear,
        Kind::Orm => Usage::Orm,
    };
    let bytes = cook(&image, usage)?;
    let dds = Dds::parse(&bytes)?;
    let preview = if let Some(path) = args.preview {
        ensure!(
            path != args.output && !path.try_exists()?,
            "preview needs its own new path"
        );
        Some((path, dds.decode(args.mip.unwrap_or(0))?))
    } else {
        None
    };
    create(&args.output)?.write_all(&bytes)?;
    if let Some((path, pixels)) = preview {
        let mut writer = std::io::BufWriter::new(create(&path)?);
        pixels.write_to(&mut writer, ImageFormat::Png)?;
        writer.flush()?;
    }
    let [w, h] = dds.size();
    println!(
        "{}",
        serde_json::json!({
            "width":w,"height":h,"mips":dds.mip_count(),"format":format!("{:?}",dds.compression()),
            "srgb":dds.srgb(),"file_bytes":bytes.len(),"block_bytes":dds.blocks().len(),
            "rgba_bytes":dds.rgba_bytes(),"block_aligned":w%4==0 && h%4==0,
        })
    );
    Ok(())
}
