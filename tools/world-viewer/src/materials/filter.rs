//! Surface pyramids. Reduce disjoint 2x2 footprints so each source texel
//! contributes equally, including the edges of a repeating texture.
use image::RgbaImage;
use std::sync::LazyLock;

pub(crate) struct Transfer {
    pub(crate) decode: [u32; 256],
    pub(crate) encode: Vec<u8>,
}
pub(crate) static SRGB: LazyLock<Transfer> = LazyLock::new(|| Transfer {
    decode: std::array::from_fn(|i| {
        let v = i as f64 / 255.;
        let l = if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        };
        (l * 65535.).round() as u32
    }),
    encode: (0..=65535)
        .map(|i| {
            let l = i as f64 / 65535.;
            let v = if l <= 0.0031308 {
                12.92 * l
            } else {
                1.055 * l.powf(1. / 2.4) - 0.055
            };
            (255. * v).round() as u8
        })
        .collect(),
});

/// Input has already been validated as square, power-of-two RGBA8.
/// Accumulate at 16-bit precision to avoid feeding quantized mip colours
/// back into the next level. Linear normal components retain their mean.
pub(super) fn pyramid(image: RgbaImage, channel: usize) -> Vec<RgbaImage> {
    let mut w = image.width() as usize;
    let mut levels = vec![image];
    let lut = &*SRGB;
    let mut previous = Vec::<u16>::new();
    while w > 1 {
        let mut next = Vec::with_capacity(w * w);
        let mut pixels = Vec::with_capacity(w * w);
        let src = levels[0].as_raw();
        for y in 0..w / 2 {
            for x in 0..w / 2 {
                let start = (y * w + x) * 8;
                for c in 0..4 {
                    let i = start + c;
                    let j = i + w * 4;
                    let decode = |v: u8| match (channel, c) {
                        (0, 0..=2) => lut.decode[v as usize],
                        (2, 1) => u32::from(v).pow(2),
                        _ => u32::from(v) * 257,
                    };
                    let sum = if previous.is_empty() {
                        decode(src[i]) + decode(src[i + 4]) + decode(src[j]) + decode(src[j + 4])
                    } else {
                        u32::from(previous[i])
                            + u32::from(previous[i + 4])
                            + u32::from(previous[j])
                            + u32::from(previous[j + 4])
                    };
                    // Round halfway cases to even to avoid cumulative brightening.
                    let mean = (sum + 1 + ((sum >> 2) & 1)) / 4;
                    next.push(mean as u16);
                    pixels.push(match (channel, c) {
                        (0, 0..=2) => lut.encode[mean as usize],
                        // GGX uses alpha = roughness squared.
                        (2, 1) => (mean as f32).sqrt().round() as u8,
                        _ => ((mean + 128) / 257) as u8,
                    });
                }
            }
        }
        previous = next;
        w /= 2;
        levels.push(RgbaImage::from_raw(w as u32, w as u32, pixels).unwrap());
    }
    levels
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    #[test]
    fn checker_has_half_radiance_and_linear_coverage() {
        let checker = RgbaImage::from_fn(4, 4, |x, y| {
            Rgba([if (x + y) % 2 == 0 { 255 } else { 0 }; 4])
        });
        for (channel, expected) in [[188, 188, 188, 128], [128; 4], [128, 180, 128, 128]]
            .into_iter()
            .enumerate()
        {
            let levels = pyramid(checker.clone(), channel);
            assert_eq!(levels.len(), 3);
            assert_eq!(levels[0], checker);
            for level in &levels[1..] {
                assert!(level.pixels().all(|p| p.0 == expected));
            }
        }
    }
    #[test]
    fn constant_colors_round_trip() {
        for c in 0..=255 {
            let image = RgbaImage::from_pixel(4, 4, Rgba([c; 4]));
            for channel in 0..3 {
                assert_eq!(pyramid(image.clone(), channel)[2].as_raw(), &[c; 4]);
            }
        }
    }
}

#[test]
fn authored_albedo_preserves_light_at_distance() {
    let games = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games");
    let measure = |path: std::path::PathBuf| {
        let image = image::open(&path).unwrap().into_rgba8();
        let levels = pyramid(image, 0);
        let light = |im: &RgbaImage| {
            let mut sum = 0u64;
            for p in im.pixels() {
                for c in &p.0[..3] {
                    sum += u64::from(SRGB.decode[*c as usize]);
                }
            }
            sum as f64 / f64::from(im.width() * im.height())
        };
        let start = light(&levels[0]);
        for (level, im) in levels.iter().enumerate().skip(1) {
            let drift = light(im) / start - 1.;
            assert!(drift.abs() < 0.015, "{path:?}, mip {level}: {drift}");
        }
    };
    for name in ["grass", "rock", "rough_cobble"] {
        measure(games.join(format!("../examples/ground/{name}_albedo.jpg")));
    }
    for name in ["concrete_floor_02", "concrete_wall_004", "wood_table_001"] {
        measure(games.join(format!("room/materials/{name}_diff_1k.jpg")));
    }
}
