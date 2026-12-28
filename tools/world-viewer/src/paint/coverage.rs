//! Compact compatibility path. Opaque images are never visited. Bound both
//! the transient decoder and the live exception pool independently of scene size.
use super::*;

const SIDE: u32 = 128;
const SLOTS: usize = 64;
fn mask(bytes: &[u8]) -> Option<image::RgbaImage> {
    if bytes.starts_with(b"DDS ") {
        let d = dds::Dds::parse(bytes).ok()?;
        let level = (0..d.mip_count()).find(|i| d.size().iter().all(|n| (n >> i) <= SIDE))?;
        return d.decode(level).ok();
    }
    let mut input = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(20 << 20);
    input.limits(limits);
    let image = input.decode().ok()?;
    Some(if image.width().max(image.height()) > SIDE {
        image.thumbnail(SIDE, SIDE).into_rgba8()
    } else {
        image.into_rgba8()
    })
}

pub(super) fn surfaces(
    r: &Renderer,
    materials: &[gw_assets::Material],
    textures: &[gw_assets::Texture],
) -> Vec<Surface> {
    let mut tiles = r.paint.tiles.lock().unwrap();
    tiles.prune();
    materials
        .iter()
        .map(|m| {
            if !(m.cutoff.is_some() || m.blend) || m.base.is_none() {
                return Surface::plain(r);
            }
            let pair = m.base.and_then(|i| textures.get(i as usize)).and_then(|t| {
                let key = (format!("coverage/{}", image_key(t)), false, Some(SIDE));
                if let Some(existing) = tiles.entries.get(&key).and_then(|(p, _)| p.upgrade()) {
                    return Some((existing, t.wrap));
                }
                if tiles.entries.len() >= SLOTS {
                    return None;
                }
                let image = mask(&t.bytes)?;
                let pixels = Arc::new(Paint::linear(r, &image, t.wrap));
                tiles.decodes += 1;
                tiles.insert(key, &pixels);
                Some((pixels, t.wrap))
            });
            let Some((pixels, wrap)) = pair else {
                let c = &r.paint.mask_fallbacks;
                c.set(c.get() + 1);
                return Surface::plain(r);
            };
            let mut p = (*pixels).clone();
            p.wrap = wrap;
            let mut surface = Surface::new(
                r,
                &Look {
                    base: Some(&p),
                    cutoff: m.cutoff,
                    blend: m.blend,
                    alpha: m.alpha,
                    ..Default::default()
                },
            );
            surface._tiles = Arc::from([pixels]);
            surface
        })
        .collect()
}
