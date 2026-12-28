//! CPU-only model preparation. No baking work in the draw loop.
use super::*;
use anyhow::Context;
use gw_assets::{Material, Texture, cache, fingerprint::Recipe};
use std::{collections::HashMap, path::Path};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CookReport {
    pub maps: usize,
    pub cache_hits: usize,
    pub built: usize,
    pub uncached: usize,
    pub block_bytes: u64,
    pub rgba_bytes: u64,
}

/// Replace the image table of an imported rigid model or skin on a loading
/// thread. Call before sharing the model. Drops unused images and remaps slots,
/// splitting a source used in more than one colour space. Failure leaves both
/// caller-owned tables unchanged. The optional cache is for local trusted assets.
pub fn cook_materials(
    materials: &mut [Material],
    textures: &mut Vec<Texture>,
    dir: Option<&Path>,
) -> Result<CookReport> {
    let mut report = CookReport::default();
    let mut remapped = materials.to_vec();
    let mut output = Vec::new();
    let mut indices = HashMap::new();
    let mut prepare = |slot: &mut Option<u32>, usage: Usage| -> Result<()> {
        let Some(index) = *slot else { return Ok(()) };
        if let Some(&mapped) = indices.get(&(index, usage)) {
            *slot = Some(mapped);
            return Ok(());
        }
        let src = textures
            .get(index as usize)
            .with_context(|| format!("missing material image {index}"))?;
        let bytes = if src.bytes.starts_with(b"DDS ") {
            src.bytes.clone()
        } else {
            let build = || -> Result<Vec<u8>> {
                let mut reader = image::ImageReader::new(std::io::Cursor::new(&src.bytes))
                    .with_guessed_format()?;
                let mut limits = image::Limits::default();
                limits.max_image_width = Some(MAX_SIDE);
                limits.max_image_height = Some(MAX_SIDE);
                reader.limits(limits);
                cook(&reader.decode()?.into_rgba8(), usage)
            };
            if let Some(dir) = dir {
                let mut recipe = Recipe::new("gamewright.model.dds.v1");
                let role = match usage {
                    Usage::Colour => "colour",
                    Usage::Linear => "linear",
                    Usage::Orm => "orm",
                    Usage::Normal => "normal",
                };
                recipe.add(role, &src.bytes).map_err(anyhow::Error::msg)?;
                let max = HEADER + chain_bytes(Compression::Bc3, [MAX_SIDE; 2]);
                let (bytes, status) =
                    cache::bounded(dir, &recipe, max, || build().map_err(|e| e.to_string()))
                        .map_err(anyhow::Error::msg)?;
                match status {
                    cache::Status::Hit => report.cache_hits += 1,
                    cache::Status::Built => report.built += 1,
                    cache::Status::Uncached => report.uncached += 1,
                }
                bytes
            } else {
                report.uncached += 1;
                build()?
            }
        };
        let file = Dds::parse(&bytes)?;
        ensure!(
            file.srgb() == (usage == Usage::Colour),
            "wrong colour space for {usage:?} image {index}"
        );
        ensure!(
            file.compression() != Compression::Bc5 || usage == Usage::Normal,
            "BC5 image {index} needs a normal slot"
        );
        report.maps += 1;
        report.block_bytes += file.blocks().len() as u64;
        report.rgba_bytes += file.rgba_bytes();
        let mapped = u32::try_from(output.len())?;
        indices.insert((index, usage), mapped);
        *slot = Some(mapped);
        output.push(Texture {
            bytes,
            wrap: src.wrap,
        });
        Ok(())
    };
    for material in &mut remapped {
        prepare(&mut material.base, Usage::Colour)?;
        prepare(&mut material.normal, Usage::Normal)?;
        prepare(&mut material.rough, Usage::Orm)?;
        prepare(&mut material.occlusion, Usage::Orm)?;
        prepare(&mut material.glow, Usage::Colour)?;
        prepare(&mut material.overlay, Usage::Colour)?;
    }
    materials.clone_from_slice(&remapped);
    *textures = output;
    Ok(report)
}
