use super::*;
use image::Rgba;

fn last(image: &RgbaImage, usage: Usage) -> [u8; 4] {
    let bytes = cook(image, usage).unwrap();
    let dds = Dds::parse(&bytes).unwrap();
    dds.decode(dds.mip_count() - 1).unwrap()[(0, 0)].0
}

#[test]
fn odd_and_skinny_pyramids_keep_the_edges() {
    for (w, h) in [(1, 1), (1, 3), (1, 17), (9, 8), (10, 3), (8, 12), (19, 15)] {
        let image = RgbaImage::from_fn(w, h, |x, y| {
            Rgba([if x == w - 1 || y == h - 1 { 255 } else { 0 }, 0, 0, 255])
        });
        let bytes = cook(&image, Usage::Linear).unwrap();
        let dds = Dds::parse(&bytes).unwrap();
        assert_eq!(dds.compression(), Compression::Bc1);
        assert!(!dds.srgb());
        for level in 0..dds.mip_count() {
            let copy = dds.decode(level).unwrap();
            assert_eq!(
                copy.dimensions(),
                ((w >> level).max(1), (h >> level).max(1))
            );
        }
        let average = last(&image, Usage::Linear)[0];
        let expected = (255 * (w + h - 1) / (w * h)) as u8;
        assert!(
            average.abs_diff(expected) <= 5,
            "{w}x{h} {average} {expected}"
        );
        assert!(dds.decode(dds.mip_count()).is_err());
    }
    let image = RgbaImage::from_fn(5, 1, |x, _| Rgba([0, 0, 0, if x == 4 { 255 } else { 0 }]));
    assert_eq!(last(&image, Usage::Linear)[3], 51);
}

#[test]
fn colour_alpha_and_roughness_have_distinct_filters() {
    let stripes = RgbaImage::from_fn(16, 8, |x, _| {
        let v = if x % 2 == 0 { 255 } else { 0 };
        Rgba([v, v, v, 255])
    });
    for (usage, expected) in [
        (Usage::Colour, 188),
        (Usage::Linear, 128),
        (Usage::Orm, 180),
    ] {
        let value = last(&stripes, usage);
        assert!(value[1].abs_diff(expected) <= 2, "{usage:?} {value:?}");
    }
    let edge = RgbaImage::from_fn(8, 8, |x, _| {
        Rgba(if x % 2 == 0 {
            [255, 0, 0, 255]
        } else {
            [0, 0, 255, 0]
        })
    });
    assert_eq!(last(&edge, Usage::Colour), [255, 0, 0, 128]);
    let bytes = cook(&edge, Usage::Colour).unwrap();
    let dds = Dds::parse(&bytes).unwrap();
    assert_eq!(dds.compression(), Compression::Bc3);
    assert!(dds.srgb());
    assert_eq!(dds.blocks().len(), 7 * 16);
    let decoded = dds.decode(0).unwrap();
    assert_eq!(decoded[(1, 0)][3], 0);
    assert_eq!(decoded[(0, 0)].0, [255, 0, 0, 255]);
}

#[test]
fn normals_keep_their_hemisphere_and_reject_lost_channels() {
    let mut image = RgbaImage::from_fn(8, 4, |x, _| {
        Rgba([if x % 2 == 0 { 51 } else { 204 }, 128, 230, 255])
    });
    let bytes = cook(&image, Usage::Normal).unwrap();
    let dds = Dds::parse(&bytes).unwrap();
    assert_eq!(dds.compression(), Compression::Bc5);
    assert!(!dds.srgb());
    let decoded = dds.decode(0).unwrap();
    for (p, q) in image.pixels().zip(decoded.pixels()) {
        for c in 0..4 {
            assert!(p[c].abs_diff(q[c]) <= 1);
        }
    }
    let last = last(&image, Usage::Normal);
    assert!(last[0].abs_diff(128) <= 1 && last[2] >= 254);
    image[(0, 0)][2] = 32;
    assert!(cook(&image, Usage::Normal).is_err());
    image[(0, 0)] = Rgba([128, 128, 255, 0]);
    assert!(cook(&image, Usage::Normal).is_err());
}

#[test]
fn strict_payload_bounds_and_legacy_files() {
    assert!(cook(&RgbaImage::new(0, 8), Usage::Colour).is_err());
    assert!(cook(&RgbaImage::new(8193, 1), Usage::Colour).is_err());
    for (alpha, code) in [(255, b"DXT1"), (91, b"DXT5")] {
        let red = RgbaImage::from_pixel(12, 4, Rgba([255, 0, 0, alpha]));
        let source = cook(&red, Usage::Colour).unwrap();
        for i in 0..source.len() {
            assert!(Dds::parse(&source[..i]).is_err());
        }
        let mut extra = source.clone();
        extra.push(0);
        assert!(Dds::parse(&extra).is_err());
        for (word, value) in [
            (0, 0u32),
            (1, 0),
            (2, 0x800000),
            (3, 0),
            (4, u32::MAX),
            (6, 2),
            (7, 2),
            (19, 4),
            (20, 0),
            (21, 0),
            (28, 512),
            (32, 99),
            (33, 4),
            (34, 4),
            (35, 2),
            (36, 2),
        ] {
            let mut bad = source.clone();
            bad[4 * word..4 * word + 4].copy_from_slice(&value.to_le_bytes());
            assert!(Dds::parse(&bad).is_err(), "word {word}");
        }
        let mut legacy = source.clone();
        legacy[84..88].copy_from_slice(code);
        legacy.drain(128..148);
        assert_eq!(Paint::decode(&legacy).unwrap(), red);
    }
}

#[test]
fn repeated_cooks_preserve_gradients_and_alpha() {
    let image = RgbaImage::from_fn(80, 44, |x, y| {
        Rgba([
            (x * 3) as u8,
            (y * 5) as u8,
            (x * 2 + y * 2) as u8,
            (x * 2 + y * 2) as u8,
        ])
    });
    let bytes = cook(&image, Usage::Linear).unwrap();
    assert_eq!(bytes, cook(&image, Usage::Linear).unwrap());
    let decoded = Paint::decode(&bytes).unwrap();
    let mut error = [0u64; 4];
    for (p, q) in image.pixels().zip(decoded.pixels()) {
        for i in 0..4 {
            error[i] += u64::from(p[i].abs_diff(q[i])).pow(2);
        }
    }
    for (i, n) in error.into_iter().enumerate() {
        let rms = (n as f64 / (80. * 44.)).sqrt();
        assert!(rms < if i == 3 { 1.5 } else { 6. }, "channel {i} rms {rms}");
    }
}

#[test]
fn model_preparation_splits_roles_reuses_outputs_and_recovers_from_corruption() -> Result<()> {
    use gw_assets::{Material, Texture};
    let dir = tempfile::tempdir()?;
    let mut png = std::io::Cursor::new(Vec::new());
    RgbaImage::from_pixel(16, 8, Rgba([128, 128, 255, 255]))
        .write_to(&mut png, image::ImageFormat::Png)?;
    let src = Texture {
        bytes: png.into_inner(),
        wrap: [Wrap::Mirror, Wrap::Clamp],
    };
    let m = Material {
        base: Some(0),
        glow: Some(0),
        rough: Some(0),
        occlusion: Some(0),
        normal: Some(0),
        ..Default::default()
    };
    let prepare = || -> Result<_> {
        let mut models = vec![m.clone(), m.clone()];
        let mut textures = vec![src.clone()];
        let stats = cook_materials(&mut models, &mut textures, Some(dir.path()))?;
        assert_eq!(stats.maps, 3);
        assert_eq!(models[0], models[1]);
        assert_eq!(
            models[0].all_images(),
            [Some(0), Some(1), Some(2), Some(2), Some(0), None]
        );
        assert!(textures.iter().all(|t| t.wrap == src.wrap));
        assert!(Dds::parse(&textures[0].bytes)?.srgb());
        assert_eq!(
            Dds::parse(&textures[1].bytes)?.compression(),
            Compression::Bc5
        );
        assert!(!Dds::parse(&textures[2].bytes)?.srgb());
        Ok((textures, stats))
    };
    let (original, first) = prepare()?;
    assert_eq!(first.built, 3);
    let (again, warm) = prepare()?;
    assert_eq!(warm.cache_hits, 3);
    assert_eq!(original, again);
    let file = std::fs::read_dir(dir.path())?.next().unwrap()?.path();
    let mut data = std::fs::read(&file)?;
    data[HEADER] ^= 1;
    std::fs::write(&file, data)?;
    let (repaired, stats) = prepare()?;
    assert_eq!(stats.cache_hits, 2);
    assert_eq!(stats.built, 1);
    assert_eq!(original, repaired);

    let mut bad = vec![
        m,
        Material {
            glow: Some(99),
            ..Default::default()
        },
    ];
    let before = bad.clone();
    let mut textures = vec![src.clone()];
    assert!(cook_materials(&mut bad, &mut textures, None).is_err());
    assert_eq!(before, bad);
    assert_eq!(textures, vec![src]);
    Ok(())
}
