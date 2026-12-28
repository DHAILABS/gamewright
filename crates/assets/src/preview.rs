//! Cook transparent RGBA8 thumbnails directly from GLBs. Sizes are logical
//! output pixels. Bump the recipe version if the rendering algorithm changes.
use crate::{
    Asset,
    cache::{Status, fixed},
    fingerprint::Recipe,
    thumbnail, thumbnail_painted,
    Picture,
};
use std::path::Path;
pub struct Preview {
    pub id: String,
    pub status: Status,
    pub pixels: Vec<u8>,
}
pub fn load(dir: &Path, source: &[u8], size: u32) -> Result<Preview, String> {
    cook(dir, "gamewright.thumbnail.rgba8.v1", source, size, |asset| thumbnail(asset, size))
}
/// The same with the colours of the model's images, which `picture` decodes.
pub fn load_painted(dir: &Path, source: &[u8], size: u32, picture: impl Fn(&[u8]) -> Option<Picture>) -> Result<Preview, String> {
    cook(dir, "gamewright.thumbnail.painted.rgba8.v1", source, size, |asset| thumbnail_painted(asset, size, picture))
}
fn cook(dir: &Path, version: &str, source: &[u8], size: u32, draw: impl FnOnce(&Asset) -> Option<Vec<u8>>) -> Result<Preview, String> {
    if !(1..=1024).contains(&size) {
        return Err("preview side must be 1..=1024".into());
    }
    let mut recipe = Recipe::new(version);
    recipe.add("glb", source)?;
    recipe.add("side", &size.to_le_bytes())?;
    let (pixels, status) = fixed(dir, &recipe, (size * size * 4) as usize, || {
        draw(&Asset::from_glb(source)?).ok_or_else(|| "empty thumbnail".to_owned())
    })?;
    Ok(Preview {
        id: recipe.id(),
        status,
        pixels,
    })
}
