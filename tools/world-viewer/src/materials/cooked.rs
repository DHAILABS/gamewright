//! Cache the full chain in channel-major, largest-level-first order.
//! Dimensions and channels are fixed by the recipe, never by untrusted headers.
use super::Prepared;
use gw_assets::{
    cache::{self, Status},
    fingerprint::Recipe,
};
use std::path::Path;

impl Prepared {
    pub fn cached(dir: &Path, maps: [&[u8]; 3], size: u32) -> Result<(Self, Status), String> {
        if !size.is_power_of_two() || size > 2048 {
            return Err("cached material side must be a power of two through 2048".into());
        }
        let mut recipe = Recipe::new("gamewright.surface.rgba8.linear-mips.v1");
        recipe.add("side", &size.to_le_bytes())?;
        for (role, bytes) in ["albedo", "normal", "arm"].into_iter().zip(maps) {
            recipe.add(role, bytes)?;
        }
        let levels = 0..=size.ilog2();
        let length = |level: u32| 4 * (size as usize >> level).pow(2);
        let total = 3 * levels.clone().map(length).sum::<usize>();
        let mut decoded = None;
        let (bytes, status) = cache::fixed(dir, &recipe, total, || {
            let value = Self::decode(maps, size)?;
            let mut data = Vec::with_capacity(total);
            for pixels in value.channels.iter().flatten() {
                data.extend_from_slice(pixels.as_raw())
            }
            decoded = Some(value);
            Ok(data)
        })?;
        if let Some(value) = decoded {
            return Ok((value, status));
        }
        let mut input = bytes.as_slice();
        let channels = std::array::from_fn(|_| {
            levels
                .clone()
                .map(|level| {
                    let side = size >> level;
                    let (head, rest) = input.split_at(length(level));
                    input = rest;
                    image::RgbaImage::from_raw(side, side, head.to_vec()).unwrap()
                })
                .collect()
        });
        Ok((Self { channels, size }, status))
    }
}

#[test]
fn cache_validates_all_levels_and_rebuilds_one_changed_input() {
    use image::ImageFormat;
    let dir = std::env::temp_dir().join(format!(
        "gw-mips-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let encode = |seed: u8| {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_fn(8, 8, |x, y| {
            image::Rgba([x as u8 * 30, y as u8 * 30, seed, 255])
        })
        .write_to(&mut png, ImageFormat::Png)
        .unwrap();
        png.into_inner()
    };
    let buffers = [encode(12), encode(34), encode(56)];
    let maps = buffers.each_ref().map(Vec::as_slice);
    let reference = Prepared::decode(maps, 8).unwrap();
    let check = |status| {
        let (value, got) = Prepared::cached(&dir, maps, 8).unwrap();
        assert_eq!(got, status);
        assert_eq!(value.channels, reference.channels);
    };
    check(Status::Built);
    check(Status::Hit);
    let path = std::fs::read_dir(&dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[256] ^= 1;
    std::fs::write(&path, bytes).unwrap();
    check(Status::Built);
    assert_eq!(
        Prepared::cached(&dir, [maps[0], maps[1], &encode(57)], 8)
            .unwrap()
            .1,
        Status::Built
    );
    assert!(Prepared::cached(&dir, maps, 4).is_err());
    assert!(Prepared::cached(&dir, maps, 0).is_err());
    assert_eq!(
        Prepared::cached(&path, maps, 8).unwrap().1,
        Status::Uncached
    );
    check(Status::Hit);
    std::fs::remove_dir_all(dir).unwrap();
}
