//! Optional cache of the exact bounded pixels produced by the import path.
//! Store only bounded, small material maps.
use super::{Paint, Renderer};
use anyhow::{Result, ensure};
use gw_assets::{cache, fingerprint::Recipe};
use image::RgbaImage;
use std::{path::PathBuf, sync::atomic::{AtomicU64, Ordering::Relaxed}};

pub(crate) struct Store {
    dir: PathBuf,
    left: AtomicU64,
}
impl Store {
    pub(crate) fn new(dir: PathBuf, budget: u64) -> Self {
        let used = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter_map(|f| f.metadata().ok())
            .fold(0u64, |n, m| n.saturating_add(m.len()));
        Self {
            dir,
            left: AtomicU64::new(budget.saturating_sub(used)),
        }
    }
    /// A product of at most `limit` bytes, from the disk or made and stored.
    /// Bound new writes even on long journeys. Existing hits remain
    /// readable. Never clear another application's files to make room.
    pub(crate) fn bounded(
        &self, recipe: &Recipe, limit: usize, make: impl FnOnce() -> Result<Vec<u8>, String>,
    ) -> Result<(Vec<u8>, cache::Status), String> {
        let max_charge = limit as u64 + 32;
        let reserved = self.left.try_update(Relaxed, Relaxed, |left| left.checked_sub(max_charge)).is_ok();
        let result = cache::bounded_with_writes(&self.dir, recipe, limit, reserved, make);
        if reserved {
            let charge = match &result {
                Ok((raw, cache::Status::Built)) => raw.len() as u64 + 32,
                _ => 0,
            };
            self.left.fetch_add(max_charge - charge, Relaxed);
        }
        result
    }
}

pub(super) fn shrink(image: RgbaImage, limit: Option<u32>) -> RgbaImage {
    if let Some(side) = limit {
        let (w, h) = image.dimensions();
        let longest = w.max(h);
        if longest > side {
            let scaled = |v: u32| ((v as u64 * side as u64 / longest as u64) as u32).max(1);
            return image::imageops::thumbnail(&image, scaled(w), scaled(h));
        }
    }
    image
}

pub(super) fn decode(
    r: &Renderer,
    key: &str,
    bytes: &[u8],
    limit: Option<u32>,
) -> Result<(RgbaImage, bool)> {
    decode_with_store(r.paint.small_maps.as_deref(), key, bytes, limit)
}

pub(super) fn decode_with_store(
    store: Option<&Store>,
    key: &str,
    bytes: &[u8],
    limit: Option<u32>,
) -> Result<(RgbaImage, bool)> {
    let build = || Paint::decode(bytes).map(|v| shrink(v, limit));
    let (Some(store), Some(side @ 1..=512)) = (store, limit) else {
        return Ok((build()?, false));
    };
    let mut recipe = Recipe::new("gamewright.rgba8.thumbnail.v1");
    recipe
        .add("encoded-id", key.as_bytes())
        .map_err(anyhow::Error::msg)?;
    recipe
        .add("longest", &side.to_le_bytes())
        .map_err(anyhow::Error::msg)?;
    let limit = 8 + 4 * (side as usize).pow(2);
    let result = store.bounded(&recipe, limit, || {
        let image = build().map_err(|e| e.to_string())?;
        let (w, h) = image.dimensions();
        let mut data = image.into_raw();
        data.extend_from_slice(&w.to_le_bytes());
        data.extend_from_slice(&h.to_le_bytes());
        Ok(data)
    });
    let (mut raw, status) = result.map_err(anyhow::Error::msg)?;
    let n = raw.len();
    ensure!(n >= 8, "incomplete scaled texture");
    let w = u32::from_le_bytes(raw[n - 8..n - 4].try_into().unwrap());
    let h = u32::from_le_bytes(raw[n - 4..].try_into().unwrap());
    ensure!(
        w > 0 && h > 0 && w.max(h) <= side && n == 8 + 4 * (w * h) as usize,
        "bad scaled texture dimensions"
    );
    raw.truncate(n - 8);
    Ok((
        RgbaImage::from_raw(w, h, raw).unwrap(),
        status == cache::Status::Hit,
    ))
}
