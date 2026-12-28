use anyhow::{Result, ensure, Context};
use image::{RgbaImage, imageops};
use serde_json::{Value, json};
use std::{fs::OpenOptions, path::PathBuf};
use crate::host::PhysicalSize;

pub struct Picture {
    pub id: Value,
    path: PathBuf,
    width: Option<u32>,
    crop: Option<[u32; 4]>,
}

impl Picture {
    pub fn new(id: Value, dir: &Option<PathBuf>, name: Option<String>, width: Option<u32>,
               crop: Option<[u32; 4]>, frame: u64) -> Result<Self> {
        let dir = dir.as_ref().context("look requires GW_DRIVE_DIR")?;
        let name = name.unwrap_or_else(|| format!("frame-{}-{frame}.png", std::process::id()));
        ensure!(name.len() <= 128 && !name.starts_with('.') && name.ends_with(".png")
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
            "expected a plain .png filename");
        ensure!(width.is_none_or(|w| (1..=8192).contains(&w)), "width must be 1..8192");
        Ok(Self { id, path: dir.join(name), width, crop })
    }

    pub fn save(&self, frame: u64, size: PhysicalSize<u32>, pixels: &RgbaImage) -> Result<Value> {
        let (w, h) = (size.width, size.height);
        let [x, y, cw, ch] = self.crop.unwrap_or([0, 0, w, h]);
        ensure!(cw > 0 && ch > 0 && cw <= w && ch <= h && x <= w - cw && y <= h - ch,
            "crop outside window");
        let width = self.width.unwrap_or(cw);
        let height = ((width as u64 * ch as u64 + cw as u64 / 2) / cw as u64).max(1);
        ensure!(width <= 8192 && height <= 8192 && width as u64 * height <= 16777216,
            "picture too large");
        let height = height as u32;
        // Map window pixels to the current adaptive render resolution.
        let (pw, ph) = pixels.dimensions();
        ensure!(pw > 0 && ph > 0, "empty frame");
        let scale = |v: u32, p: u32, n: u32| (v as u64 * p as u64 / n as u64) as u32;
        let (left, top) = (scale(x, pw, w), scale(y, ph, h));
        let crop = imageops::crop_imm(pixels, left, top,
            (scale(x + cw, pw, w) - left).max(1), (scale(y + ch, ph, h) - top).max(1));
        let output = imageops::resize(&*crop, width, height, imageops::FilterType::Triangle);
        // Atomic exclusive create refuses symlinks, hard links and existing files.
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        let mut file = opts.open(&self.path)?;
        if let Err(e) = image::write_buffer_with_format(&mut file, output.as_raw(), width, height,
                image::ExtendedColorType::Rgba8, image::ImageFormat::Png) {
            let _ = std::fs::remove_file(&self.path);
            return Err(e.into());
        }
        Ok(json!({"frame":frame,"path":self.path,"size":[width,height],"window":[w,h],
                  "crop":[x,y,cw,ch]}))
    }
}
