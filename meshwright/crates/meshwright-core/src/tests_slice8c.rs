//! Unit and integration tests for Slice 8c (image textures, de-lighting, seam repair,
//! repetition breaking, derived PBR maps, decals, styles, and image/decal checks).

use std::sync::Arc;

use crate::bake::bake_pbr_texture_set_with_timings;
use crate::decal::{parse_key_color, sample_decal_at, DecalLayer, DecalPlacement, DecalSpec};
use crate::delight::{delight_rgb8, measure_baked_light};
use crate::deposits::{DepositSpec, DepositTarget};
use crate::image::{
    analyze_and_render_check_image, decode_image_bytes, derive_pbr_maps_from_rgb8,
    get_or_prepare_image_maps, measure_seam_strength, repair_seams_rgb8, sha256_hex, ImageData,
    ImageKind, ImageSpec, ImageTileMode,
};
use crate::material::{compose_material_texel_ex, CoatingKind, MaterialSpec, PbrSample, TexelMasks};
use crate::math::{Anchor, Color, Vec3};
use crate::render::RenderMode;
use crate::scene::{Asset, Part, SceneNode};
use crate::style::{BakeQuality, StyleKind};
use crate::{build_asset_with_options, BuildOptions};

fn encode_png_rgb8(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, width, height);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().expect("png header");
        writer.write_image_data(rgb).expect("png data");
    }
    out
}

fn encode_png_rgba8(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, width, height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().expect("png header");
        writer.write_image_data(rgba).expect("png data");
    }
    out
}

fn make_image_data_rgb(name: &str, w: u32, h: u32, rgb: &[u8], use_kind: &str, size_m: f64) -> Arc<ImageData> {
    let png_bytes = encode_png_rgb8(w, h, rgb);
    Arc::new(
        ImageData::from_bytes(
            name.to_string(),
            &png_bytes,
            use_kind.to_string(),
            size_m,
            "synthetic_test".to_string(),
        )
        .expect("ImageData::from_bytes"),
    )
}

fn make_image_data_rgba(name: &str, w: u32, h: u32, rgba: &[u8], use_kind: &str, size_m: f64) -> Arc<ImageData> {
    let png_bytes = encode_png_rgba8(w, h, rgba);
    Arc::new(
        ImageData::from_bytes(
            name.to_string(),
            &png_bytes,
            use_kind.to_string(),
            size_m,
            "synthetic_test".to_string(),
        )
        .expect("ImageData::from_bytes"),
    )
}

fn mat_from_image(
    spec: ImageSpec,
    tint: Option<Color>,
    coating: Option<CoatingKind>,
    coating_tint: Option<Color>,
    wear: f64,
    grime: f64,
    seed: i64,
) -> MaterialSpec {
    let base = spec.fallback_base_material();
    MaterialSpec::new(base, tint, coating, coating_tint, wear, grime, 1.0, seed)
        .unwrap()
        .with_image_base(Some(spec))
}

fn default_col() -> Color {
    Color::parse("#887766").unwrap()
}

fn bottom_anchor() -> Anchor {
    Anchor::parse("bottom").unwrap()
}

fn make_clean_striped_wood_rgb(w: u32, h: u32) -> Vec<u8> {
    let mut rgb = vec![0u8; (w * h * 3) as usize];
    for y in 0..h {
        let fy = (y as f64) / (h as f64) * std::f64::consts::TAU * 6.0;
        for x in 0..w {
            let fx = (x as f64) / (w as f64) * std::f64::consts::TAU * 2.0;
            let stripe = 0.5 + 0.35 * fy.sin() + 0.15 * (fy * 2.0 + 0.3 * fx.sin()).sin();
            let r = (95.0 + 70.0 * stripe).clamp(0.0, 255.0) as u8;
            let g = (66.0 + 48.0 * stripe).clamp(0.0, 255.0) as u8;
            let b = (42.0 + 30.0 * stripe).clamp(0.0, 255.0) as u8;
            let idx = ((y * w + x) * 3) as usize;
            rgb[idx] = r;
            rgb[idx + 1] = g;
            rgb[idx + 2] = b;
        }
    }
    rgb
}

fn make_seamed_checker_rgb(w: u32, h: u32) -> Vec<u8> {
    let mut rgb = vec![0u8; (w * h * 3) as usize];
    for y in 0..h {
        for x in 0..w {
            let left = x < w / 2;
            let top = y < h / 2;
            let (r, g, b) = match (left, top) {
                (true, true) => (48, 36, 28),
                (false, true) => (210, 195, 175),
                (true, false) => (38, 52, 72),
                (false, false) => (185, 200, 215),
            };
            let idx = ((y * w + x) * 3) as usize;
            rgb[idx] = r;
            rgb[idx + 1] = g;
            rgb[idx + 2] = b;
        }
    }
    rgb
}

fn make_gradient_lit_rgb(w: u32, h: u32) -> Vec<u8> {
    let mut rgb = vec![0u8; (w * h * 3) as usize];
    for y in 0..h {
        let vy = (y as f64) / (h.saturating_sub(1).max(1) as f64);
        for x in 0..w {
            let vx = (x as f64) / (w.saturating_sub(1).max(1) as f64);
            let light = 0.28 + 0.50 * vx + 0.22 * vy;
            let tex = 0.92 + 0.08 * ((vx * 24.0).sin() * (vy * 24.0).cos());
            let r = (180.0 * light * tex).clamp(0.0, 255.0) as u8;
            let g = (145.0 * light * tex).clamp(0.0, 255.0) as u8;
            let b = (110.0 * light * tex).clamp(0.0, 255.0) as u8;
            let idx = ((y * w + x) * 3) as usize;
            rgb[idx] = r;
            rgb[idx + 1] = g;
            rgb[idx + 2] = b;
        }
    }
    rgb
}

fn make_bump_height_rgb(w: u32, h: u32) -> Vec<u8> {
    let mut rgb = vec![0u8; (w * h * 3) as usize];
    let cx = (w as f64) * 0.5;
    let cy = (h as f64) * 0.5;
    let rad = (w.min(h) as f64) * 0.35;
    for y in 0..h {
        for x in 0..w {
            let dx = (x as f64 - cx) / rad;
            let dy = (y as f64 - cy) / rad;
            let d2 = dx * dx + dy * dy;
            let bump = (-d2 * 1.8).exp();
            let v = (50.0 + 190.0 * bump).clamp(0.0, 255.0) as u8;
            let idx = ((y * w + x) * 3) as usize;
            rgb[idx] = v;
            rgb[idx + 1] = v;
            rgb[idx + 2] = v;
        }
    }
    rgb
}

fn make_alpha_emblem_rgba(w: u32, h: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let cx = (w as f64) * 0.5;
    let cy = (h as f64) * 0.5;
    let rad = (w.min(h) as f64) * 0.34;
    for y in 0..h {
        for x in 0..w {
            let dx = x as f64 - cx;
            let dy = y as f64 - cy;
            let inside = dx * dx + dy * dy <= rad * rad;
            let idx = ((y * w + x) * 4) as usize;
            if inside {
                rgba[idx] = 225;
                rgba[idx + 1] = 178;
                rgba[idx + 2] = 48;
                rgba[idx + 3] = 255;
            } else {
                rgba[idx] = 0;
                rgba[idx + 1] = 0;
                rgba[idx + 2] = 0;
                rgba[idx + 3] = 0;
            }
        }
    }
    rgba
}

fn make_white_key_emblem_rgb(w: u32, h: u32) -> Vec<u8> {
    let mut rgb = vec![255u8; (w * h * 3) as usize];
    let cx = (w as f64) * 0.5;
    let cy = (h as f64) * 0.5;
    let rad = (w.min(h) as f64) * 0.32;
    for y in 0..h {
        for x in 0..w {
            let dx = x as f64 - cx;
            let dy = y as f64 - cy;
            if dx * dx + dy * dy <= rad * rad {
                let idx = ((y * w + x) * 3) as usize;
                rgb[idx] = 185;
                rgb[idx + 1] = 36;
                rgb[idx + 2] = 32;
            }
        }
    }
    rgb
}

#[test]
fn sha256_and_decode_and_check_sheet_render() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );

    let rgb = make_clean_striped_wood_rgb(128, 128);
    let png = encode_png_rgb8(128, 128, &rgb);
    let dec = decode_image_bytes(&png).unwrap();
    assert_eq!((dec.width, dec.height, dec.has_alpha), (128, 128, false));

    let rgba = make_alpha_emblem_rgba(64, 64);
    let png_a = encode_png_rgba8(64, 64, &rgba);
    let dec_a = decode_image_bytes(&png_a).unwrap();
    assert_eq!((dec_a.width, dec_a.height, dec_a.has_alpha), (64, 64, true));

    let (report, check_jpg) =
        analyze_and_render_check_image("test_wood", &png, "tile", 1.0, "test").unwrap();
    assert_eq!(report.width, 128);
    assert_eq!(report.height, 128);
    assert!(!check_jpg.is_empty());
    assert_eq!(&check_jpg[0..3], b"\xff\xd8\xff");
    assert!(check_jpg.len() <= 400_000, "check JPEG should be <= 400 KB, got {}", check_jpg.len());
}

#[test]
fn seam_detection_and_repair_reduce_border_discontinuity() {
    let rgb = make_seamed_checker_rgb(128, 128);
    let (before, before_h, before_v) = measure_seam_strength(128, 128, &rgb);
    assert!(
        before > 0.35 && before_h > 0.35 && before_v > 0.35,
        "expected strong seam on split checker, got ({before}, {before_h}, {before_v})"
    );

    let repaired = repair_seams_rgb8(128, 128, &rgb);
    let (after, _, _) = measure_seam_strength(128, 128, &repaired);
    assert!(
        after < before * 0.45,
        "seam repair should strongly reduce seam strength: before={before}, after={after}"
    );
}

#[test]
fn delight_removes_known_linear_gradient() {
    let rgb = make_gradient_lit_rgb(128, 128);
    let before = measure_baked_light(128, 128, &rgb);
    assert!(before > 0.35, "expected strong linear lighting gradient, got {before}");

    let res = delight_rgb8(128, 128, &rgb);
    assert!(
        res.removed > 0.25 && res.baked_light_after < before * 0.45,
        "de-lighting should remove most of the gradient: before={}, after={}, removed={}",
        res.baked_light_before,
        res.baked_light_after,
        res.removed
    );
}

#[test]
fn derived_normal_from_known_dome_points_outward() {
    let w = 128u32;
    let h = 128u32;
    let rgb = make_bump_height_rgb(w, h);
    let (_heights, normals, _rough, _ao) =
        derive_pbr_maps_from_rgb8(w, h, &rgb, Some(ImageKind::Stone), None, 0.7, true);

    let left_idx = ((h / 2) * w + (w / 2 - 18)) as usize;
    let right_idx = ((h / 2) * w + (w / 2 + 18)) as usize;
    let top_idx = ((h / 2 - 18) * w + (w / 2)) as usize;

    let n_left = normals[left_idx];
    let n_right = normals[right_idx];
    let n_top = normals[top_idx];

    assert!(n_left[0] < -0.015, "left dome slope should point toward -X, got {n_left:?}");
    assert!(n_right[0] > 0.015, "right dome slope should point toward +X, got {n_right:?}");
    assert!(n_left[2] > 0.5 && n_right[2] > 0.5, "Z component must remain positive");
    assert!(
        n_top[1].abs() > 0.015,
        "top dome slope should have strong Y normal tilt, got {n_top:?}"
    );
    assert!(
        (n_left[0] + n_right[0]).abs() < 0.01,
        "left/right normal X should be antisymmetric: left={n_left:?}, right={n_right:?}"
    );
}

#[test]
fn repetition_breaking_is_seamless_and_seeded() {
    let rgb = make_clean_striped_wood_rgb(128, 128);
    let data = make_image_data_rgb("wood_tile", 128, 128, &rgb, "tile", 1.0);
    let spec = ImageSpec::new(
        data,
        Some(1.0),
        Some(ImageKind::Wood),
        None,
        None,
        0.5,
        true,
        ImageTileMode::Blend,
        0.0,
    )
    .unwrap();

    let (s_before, _) = spec.sample_pbr(0.998, 0.35, 1.0, 42, None, true, None);
    let (s_after, _) = spec.sample_pbr(1.002, 0.35, 1.0, 42, None, true, None);
    let diff = (s_before.base_color[0] - s_after.base_color[0]).abs()
        + (s_before.base_color[1] - s_after.base_color[1]).abs()
        + (s_before.base_color[2] - s_after.base_color[2]).abs();
    assert!(
        diff < 0.12,
        "stochastic tile='blend' should stay continuous across u=1.0, diff={diff}"
    );

    let mut same_delta = 0.0f32;
    let mut diff_seed_delta = 0.0f32;
    for i in 0..12 {
        let u = 0.17 + i as f64 * 0.43;
        let v = 0.29 + i as f64 * 0.37;
        let (a1, _) = spec.sample_pbr(u, v, 1.0, 10, None, true, None);
        let (a2, _) = spec.sample_pbr(u, v, 1.0, 10, None, true, None);
        let (b1, _) = spec.sample_pbr(u, v, 1.0, 99, None, true, None);
        for c in 0..3 {
            same_delta += (a1.base_color[c] - a2.base_color[c]).abs();
            diff_seed_delta += (a1.base_color[c] - b1.base_color[c]).abs();
        }
    }
    assert!(same_delta < 1e-6, "same seed must sample identically");
    assert!(
        diff_seed_delta > 0.05,
        "different seeds should produce distinct stochastic layouts (delta={diff_seed_delta})"
    );
}

#[test]
fn wood_grain_follows_board_longest_axis_and_rotate_overrides() {
    let rgb = make_clean_striped_wood_rgb(128, 128);
    let data = make_image_data_rgb("grain_wood", 128, 128, &rgb, "tile", 0.5);

    let spec_default = ImageSpec::new(
        data.clone(),
        Some(0.5),
        Some(ImageKind::Wood),
        None,
        None,
        0.5,
        true,
        ImageTileMode::Plain,
        0.0,
    )
    .unwrap();
    let spec_rot90 = ImageSpec::new(
        data,
        Some(0.5),
        Some(ImageKind::Wood),
        None,
        None,
        0.5,
        true,
        ImageTileMode::Plain,
        90.0,
    )
    .unwrap();

    let mat_default = mat_from_image(spec_default, None, None, None, 0.0, 0.0, 0);
    let mat_rot90 = mat_from_image(spec_rot90, None, None, None, 0.0, 0.0, 0);

    assert!(mat_default.is_wood_aligned());
    // Explicit rotate=90 overrides automatic board-axis wood alignment
    assert!(!mat_rot90.is_wood_aligned());

    let board_x = Part::new_box(1.0, 0.14, 0.04, default_col(), None, Some("board_x".to_string()))
        .unwrap()
        .apply_material(mat_default.clone())
        .place(bottom_anchor(), Vec3::ZERO);
    let post_y = Part::new_box(0.14, 1.0, 0.04, default_col(), None, Some("post_y".to_string()))
        .unwrap()
        .apply_material(mat_default)
        .place(bottom_anchor(), Vec3::new(0.8, 0.0, 0.0));
    let board_rot = Part::new_box(1.0, 0.14, 0.04, default_col(), None, Some("board_rot".to_string()))
        .unwrap()
        .apply_material(mat_rot90.clone())
        .place(bottom_anchor(), Vec3::new(-0.8, 0.0, 0.0));

    let asset = Asset::new(
        "wood_orient".to_string(),
        vec![SceneNode::Part(board_x), SceneNode::Part(post_y), SceneNode::Part(board_rot)],
        Some(200),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);

    let mesh = asset.build_scene_mesh();
    let (set, _ms, _stages) =
        bake_pbr_texture_set_with_timings(&mesh, BakeQuality::Draft, 0.0, 0).unwrap();
    assert!(!set.base_color_rgb.is_empty());

    let img = mat_rot90.image_base.as_ref().unwrap();
    let (s0_a, _) = img.sample_pbr(0.05, 0.25, 1.0, 0, None, false, None);
    let (s0_b, _) = img.sample_pbr(0.11, 0.25, 1.0, 0, None, false, None);
    let diff_u = (s0_a.base_color[0] - s0_b.base_color[0]).abs()
        + (s0_a.base_color[1] - s0_b.base_color[1]).abs();
    assert!(
        diff_u > 0.02,
        "rotate=90 should turn horizontal stripes vertical so sampling along U varies (diff={diff_u})"
    );
}

#[test]
fn coatings_wear_grime_and_deposits_layer_on_image_base() {
    let rgb = make_clean_striped_wood_rgb(128, 128);
    let data = make_image_data_rgb("oak_coat", 128, 128, &rgb, "tile", 1.0);
    let img_spec = ImageSpec::new(
        data,
        Some(1.0),
        Some(ImageKind::Wood),
        None,
        None,
        0.5,
        true,
        ImageTileMode::Auto,
        0.0,
    )
    .unwrap();

    let bare = mat_from_image(img_spec.clone(), None, None, None, 0.0, 0.0, 1);
    let painted = mat_from_image(
        img_spec.clone(),
        None,
        Some(CoatingKind::Paint),
        Some(Color::parse("#2855a0").unwrap()),
        0.50,
        0.0,
        1,
    );
    let varnished = mat_from_image(img_spec, None, Some(CoatingKind::Varnish), None, 0.2, 0.3, 1);

    let iron_strap = Part::new_box(0.1, 0.5, 0.05, default_col(), None, Some("iron_strap".to_string()))
        .unwrap()
        .place(bottom_anchor(), Vec3::ZERO);
    let dep = DepositSpec::new(DepositTarget::from_part(&iron_strap), CoatingKind::Rust, 0.2, 0.85, 0.0).unwrap();
    let varnished_with_dep = varnished.clone().with_deposits(vec![dep]);
    assert_eq!(varnished_with_dep.deposits.len(), 1);

    let flat_masks = TexelMasks {
        ao: 1.0,
        edge_wear: 0.0,
        cavity: 0.0,
        height_m: 0.5,
        asset_height_m: 1.0,
        up_facing: 0.8,
    };
    let edge_masks = TexelMasks {
        edge_wear: 0.95,
        ..flat_masks
    };

    let (s_bare, ao_bare) =
        compose_material_texel_ex(&bare, 0.3, 0.4, [0.1, 0.5, 0.2], false, 2.0, None, flat_masks, false);
    let (s_paint_flat, _) =
        compose_material_texel_ex(&painted, 0.3, 0.4, [0.1, 0.5, 0.2], false, 2.0, None, flat_masks, false);
    let (s_paint_edge, _) =
        compose_material_texel_ex(&painted, 0.3, 0.4, [0.1, 0.5, 0.2], false, 2.0, None, edge_masks, false);
    let (s_varnish_flat, _) =
        compose_material_texel_ex(&varnished, 0.3, 0.4, [0.1, 0.5, 0.2], false, 2.0, None, flat_masks, false);

    assert!(ao_bare > 0.3 && ao_bare <= 1.0);
    assert!(s_paint_flat.base_color[2] > s_bare.base_color[2] + 0.05);
    assert!(s_paint_edge.base_color[2] < s_paint_flat.base_color[2]);
    assert!(s_varnish_flat.roughness < s_bare.roughness);
}

#[test]
fn all_four_styles_treat_image_materials_distinctly() {
    let calm_rgb = make_clean_striped_wood_rgb(128, 128);
    let calm_data = make_image_data_rgb("calm_wood", 128, 128, &calm_rgb, "tile", 1.0);
    let calm_spec = ImageSpec::new(
        calm_data,
        Some(1.0),
        Some(ImageKind::Wood),
        None,
        None,
        0.5,
        true,
        ImageTileMode::Auto,
        0.0,
    )
    .unwrap();

    let mut busy_rgb = vec![0u8; 128 * 128 * 3];
    for y in 0..128usize {
        for x in 0..128usize {
            let v = if ((x + y) & 1) == 0 { 235u8 } else { 30u8 };
            let idx = (y * 128 + x) * 3;
            busy_rgb[idx] = v;
            busy_rgb[idx + 1] = 255 - v;
            busy_rgb[idx + 2] = if (x & 1) == 0 { 210 } else { 55 };
        }
    }
    let busy_data = make_image_data_rgb("busy_noise", 128, 128, &busy_rgb, "tile", 1.0);
    let busy_spec = ImageSpec::new(
        busy_data,
        Some(1.0),
        Some(ImageKind::Stone),
        None,
        None,
        0.5,
        true,
        ImageTileMode::Auto,
        0.0,
    )
    .unwrap();

    let calm_prep = get_or_prepare_image_maps(&calm_spec).unwrap();
    let busy_prep = get_or_prepare_image_maps(&busy_spec).unwrap();
    assert!(!calm_prep.toon_used_average(), "calm striped image should use flat quantized toon map");
    assert!(busy_prep.toon_used_average(), "high-busyness checkerboard should fall back to average colour in toon");

    let mat = mat_from_image(calm_spec, None, None, None, 0.2, 0.1, 0);
    let make_asset = |style: StyleKind| {
        let box_part = Part::new_box(0.6, 0.4, 0.4, default_col(), None, Some("crate".to_string()))
            .unwrap()
            .apply_material(mat.clone())
            .place(bottom_anchor(), Vec3::ZERO);
        Asset::new("style_test".to_string(), vec![SceneNode::Part(box_part)], Some(500), None)
            .unwrap()
            .with_style(style)
    };

    for style in [StyleKind::Flat, StyleKind::Toon, StyleKind::Painted, StyleKind::Realistic] {
        let art = build_asset_with_options(
            &make_asset(style),
            None,
            RenderMode::parse("front left").unwrap(),
            None,
            BuildOptions {
                style_override: Some(style),
                quality: BakeQuality::Draft,
                build_seed: 0,
            },
        )
        .unwrap();
        assert!(art.check.ok, "style {style:?} failed: {:?}", art.check.errors);
        assert!(art.glb.is_some(), "style {style:?} should export GLB");
        assert!(art.png.is_some(), "style {style:?} should render PNG");
        assert_eq!(art.check.images.len(), 1);
    }
}

#[test]
fn decals_direction_around_alpha_key_paint_wear_and_all_styles() {
    let alpha_rgba = make_alpha_emblem_rgba(64, 64);
    let alpha_data = make_image_data_rgba("alpha_badge", 64, 64, &alpha_rgba, "decal", 0.3);
    let alpha_spec = ImageSpec::new(
        alpha_data,
        Some(0.3),
        None,
        None,
        None,
        0.0,
        false,
        ImageTileMode::Plain,
        0.0,
    )
    .unwrap();

    let white_rgb = make_white_key_emblem_rgb(64, 64);
    let white_data = make_image_data_rgb("white_badge", 64, 64, &white_rgb, "decal", 0.3);
    let white_spec = ImageSpec::new(
        white_data,
        Some(0.3),
        None,
        None,
        None,
        0.0,
        false,
        ImageTileMode::Plain,
        0.0,
    )
    .unwrap();

    let box_part = Part::new_box(0.6, 0.6, 0.6, Color::parse("#775533").unwrap(), None, Some("panel".to_string()))
        .unwrap()
        .place(bottom_anchor(), Vec3::ZERO);
    let decal_keyed = DecalSpec::new(
        white_spec,
        DecalPlacement::parse("front").unwrap(),
        [0.0, 0.0],
        [0.4, 0.4],
        0.0,
        DecalLayer::Paint,
        Some(parse_key_color("white").unwrap()),
        box_part.bounds(),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, 0.0, 1.0),
    )
    .unwrap();
    let center_sample = sample_decal_at(&decal_keyed, Vec3::new(0.0, 0.3, 0.3), Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let corner_alpha = sample_decal_at(&decal_keyed, Vec3::new(0.18, 0.48, 0.3), Vec3::new(0.0, 0.0, 1.0))
        .map_or(0.0, |s| s.2);
    assert!(center_sample.2 > 0.9, "center of keyed emblem should be opaque");
    assert!(corner_alpha < 0.05, "white corner should be keyed transparent");

    let decal_alpha = DecalSpec::new(
        alpha_spec.clone(),
        DecalPlacement::parse("front").unwrap(),
        [0.0, 0.0],
        [0.4, 0.4],
        0.0,
        DecalLayer::Print,
        None,
        box_part.bounds(),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, 0.0, 1.0),
    )
    .unwrap();
    let a_center = sample_decal_at(&decal_alpha, Vec3::new(0.0, 0.3, 0.3), Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let a_corner = sample_decal_at(&decal_alpha, Vec3::new(0.18, 0.48, 0.3), Vec3::new(0.0, 0.0, 1.0))
        .map_or(0.0, |s| s.2);
    assert!(a_center.2 > 0.9 && a_corner < 0.05);

    let worn_masks = TexelMasks {
        ao: 1.0,
        edge_wear: 0.98,
        cavity: 0.85,
        height_m: 0.05,
        asset_height_m: 0.6,
        up_facing: 0.5,
    };
    let base_sample = PbrSample {
        base_color: [0.05, 0.05, 0.05],
        roughness: 0.6,
        metalness: 0.0,
        micro_normal: [0.0, 0.0, 1.0],
    };
    let worn_mat = MaterialSpec::new(
        crate::material::BaseMaterial::Oak,
        None,
        None,
        None,
        0.95,
        0.6,
        1.0,
        0,
    )
    .unwrap();
    let mut s_paint = base_sample;
    crate::decal::apply_decals_to_pbr_sample(
        &[decal_keyed.clone()],
        Vec3::new(0.0, 0.3, 0.3),
        Vec3::new(0.0, 0.0, 1.0),
        &mut s_paint,
        &worn_mat,
        worn_masks,
        None,
        0,
    );
    let mut decal_print = decal_keyed;
    decal_print.layer = DecalLayer::Print;
    let mut s_print = base_sample;
    crate::decal::apply_decals_to_pbr_sample(
        &[decal_print],
        Vec3::new(0.0, 0.3, 0.3),
        Vec3::new(0.0, 0.0, 1.0),
        &mut s_print,
        &worn_mat,
        worn_masks,
        None,
        0,
    );
    assert!(
        s_print.base_color[0] > s_paint.base_color[0] + 0.05,
        "layer='paint' should wear/grime more than crisp layer='print' (print={}, paint={})",
        s_print.base_color[0],
        s_paint.base_color[0]
    );

    let cyl = Part::new_cylinder(
        0.12,
        0.30,
        24,
        vec![Color::parse("#d8cfb8").unwrap()],
        None,
        Some("can".to_string()),
    )
        .unwrap()
        .place(bottom_anchor(), Vec3::ZERO)
        .apply_decal(
            alpha_spec,
            DecalPlacement::Around,
            [0.0, 0.0],
            [0.35, 0.20],
            0.0,
            DecalLayer::Print,
            None,
        )
        .unwrap();

    for style in [StyleKind::Flat, StyleKind::Toon, StyleKind::Painted, StyleKind::Realistic] {
        let asset = Asset::new("decal_cyl".to_string(), vec![SceneNode::Part(cyl.clone())], Some(500), None)
            .unwrap()
            .with_style(style);
        let art = build_asset_with_options(
            &asset,
            None,
            RenderMode::parse("front left").unwrap(),
            None,
            BuildOptions {
                style_override: Some(style),
                quality: BakeQuality::Draft,
                build_seed: 0,
            },
        )
        .unwrap();
        assert!(art.check.ok, "decal cylinder in {style:?} failed: {:?}", art.check.errors);
        let glb = art.glb.as_ref().unwrap();
        assert!(
            glb.windows(10).any(|w| w == b"image/jpeg" || w == b"image/png\0"),
            "decal cylinder GLB in {style:?} must carry baked texture"
        );
    }
}

#[test]
fn all_image_and_decal_checks_fire_on_bad_cases() {
    // 1. image_seam + image_repeats on seamed checker with tile="plain"
    let seamed_rgb = make_seamed_checker_rgb(128, 128);
    let seamed_data = make_image_data_rgb("seamed", 128, 128, &seamed_rgb, "tile", 0.3);
    let seamed_spec = ImageSpec::new(
        seamed_data,
        Some(0.3),
        Some(ImageKind::Stone),
        None,
        None,
        0.5,
        true,
        ImageTileMode::Plain,
        0.0,
    )
    .unwrap();
    let mat_seamed = mat_from_image(seamed_spec, None, None, None, 0.0, 0.0, 0);
    let slab = Part::new_box(2.0, 0.2, 2.0, default_col(), None, Some("slab".to_string()))
        .unwrap()
        .apply_material(mat_seamed)
        .place(bottom_anchor(), Vec3::ZERO);
    let a_seamed = Asset::new("chk_seam".to_string(), vec![SceneNode::Part(slab)], Some(200), None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let r_seamed = build_asset_with_options(
        &a_seamed,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Realistic),
            quality: BakeQuality::Draft,
            build_seed: 0,
        },
    )
    .unwrap();
    let codes: Vec<&str> = r_seamed.check.warnings.iter().map(|w| w.code.as_str()).collect();
    assert!(codes.contains(&"image_seam"), "expected image_seam warning, got {codes:?}");
    assert!(codes.contains(&"image_repeats"), "expected image_repeats warning, got {codes:?}");

    // 2. image_blurry on tiny 32x32 image stretched to 2.0 m
    let tiny_rgb = make_clean_striped_wood_rgb(32, 32);
    let tiny_data = make_image_data_rgb("tiny", 32, 32, &tiny_rgb, "tile", 2.0);
    let tiny_spec = ImageSpec::new(
        tiny_data,
        Some(2.0),
        Some(ImageKind::Wood),
        None,
        None,
        0.5,
        true,
        ImageTileMode::Auto,
        0.0,
    )
    .unwrap();
    let mat_tiny = mat_from_image(tiny_spec, None, None, None, 0.0, 0.0, 0);
    let b_tiny = Part::new_box(1.0, 1.0, 1.0, default_col(), None, Some("big_box".to_string()))
        .unwrap()
        .apply_material(mat_tiny)
        .place(bottom_anchor(), Vec3::ZERO);
    let a_blur = Asset::new("chk_blur".to_string(), vec![SceneNode::Part(b_tiny)], Some(200), None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let r_blur = build_asset_with_options(
        &a_blur,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Realistic),
            quality: BakeQuality::Standard,
            build_seed: 0,
        },
    )
    .unwrap();
    let blur_codes: Vec<&str> = r_blur.check.warnings.iter().map(|w| w.code.as_str()).collect();
    assert!(blur_codes.contains(&"image_blurry"), "expected image_blurry warning, got {blur_codes:?}");

    // 3. image_lit on a picture with harsh localized dark/bright contrast
    let mut harsh_rgb = vec![0u8; 128 * 128 * 3];
    for y in 0..128u32 {
        for x in 0..128u32 {
            let v = if x < 58 { 14u8 } else { 242u8 };
            let idx = ((y * 128 + x) * 3) as usize;
            harsh_rgb[idx] = v;
            harsh_rgb[idx + 1] = v;
            harsh_rgb[idx + 2] = v;
        }
    }
    let harsh_data = make_image_data_rgb("harsh_lit", 128, 128, &harsh_rgb, "tile", 1.0);
    let harsh_spec = ImageSpec::new(
        harsh_data,
        Some(1.0),
        Some(ImageKind::Stone),
        None,
        None,
        0.5,
        true,
        ImageTileMode::Auto,
        0.0,
    )
    .unwrap();
    let mat_harsh = mat_from_image(harsh_spec, None, None, None, 0.0, 0.0, 0);
    let b_harsh = Part::new_box(0.6, 0.6, 0.6, default_col(), None, Some("lit_box".to_string()))
        .unwrap()
        .apply_material(mat_harsh)
        .place(bottom_anchor(), Vec3::ZERO);
    let a_lit = Asset::new("chk_lit".to_string(), vec![SceneNode::Part(b_harsh)], Some(200), None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let r_lit = build_asset_with_options(
        &a_lit,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Realistic),
            quality: BakeQuality::Draft,
            build_seed: 0,
        },
    )
    .unwrap();
    let lit_codes: Vec<&str> = r_lit.check.warnings.iter().map(|w| w.code.as_str()).collect();
    assert!(lit_codes.contains(&"image_lit"), "expected image_lit warning, got {lit_codes:?}");

    // 4. decal_off_surface + decal_stretched
    let badge_rgba = make_alpha_emblem_rgba(64, 64);
    let badge_data = make_image_data_rgba("badge", 64, 64, &badge_rgba, "decal", 0.3);
    let badge_spec = ImageSpec::new(
        badge_data,
        Some(0.3),
        None,
        None,
        None,
        0.0,
        false,
        ImageTileMode::Plain,
        0.0,
    )
    .unwrap();

    let off_box = Part::new_box(0.4, 0.4, 0.4, default_col(), None, Some("off_box".to_string()))
        .unwrap()
        .place(bottom_anchor(), Vec3::ZERO)
        .apply_decal(
            badge_spec.clone(),
            DecalPlacement::parse("front").unwrap(),
            [1.5, 0.0],
            [0.2, 0.2],
            0.0,
            DecalLayer::Print,
            None,
        )
        .unwrap();
    let a_off = Asset::new("chk_off".to_string(), vec![SceneNode::Part(off_box)], Some(200), None).unwrap();
    let r_off = build_asset_with_options(&a_off, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    let off_codes: Vec<&str> = r_off.check.warnings.iter().map(|w| w.code.as_str()).collect();
    assert!(off_codes.contains(&"decal_off_surface"), "expected decal_off_surface, got {off_codes:?}");

    let grazing_box = Part::new_box(0.6, 0.6, 0.02, default_col(), None, Some("graze_panel".to_string()))
        .unwrap()
        .place(bottom_anchor(), Vec3::ZERO)
        .rotate_around(Vec3::new(0.0, 1.0, 0.0), 66.0, Vec3::ZERO)
        .apply_decal(
            badge_spec,
            DecalPlacement::parse("front").unwrap(),
            [0.0, 0.0],
            [0.25, 0.25],
            0.0,
            DecalLayer::Print,
            None,
        )
        .unwrap();
    let a_graze = Asset::new("chk_graze".to_string(), vec![SceneNode::Part(grazing_box)], Some(200), None).unwrap();
    let r_graze = build_asset_with_options(&a_graze, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    let graze_codes: Vec<&str> = r_graze.check.warnings.iter().map(|w| w.code.as_str()).collect();
    assert!(graze_codes.contains(&"decal_stretched"), "expected decal_stretched, got {graze_codes:?}");
}

#[test]
fn image_and_decal_glb_export_is_deterministic() {
    let rgb = make_clean_striped_wood_rgb(128, 128);
    let data = make_image_data_rgb("det_wood", 128, 128, &rgb, "tile", 0.8);
    let spec = ImageSpec::new(
        data,
        Some(0.8),
        Some(ImageKind::Wood),
        None,
        None,
        0.5,
        true,
        ImageTileMode::Auto,
        0.0,
    )
    .unwrap();
    let badge_rgba = make_alpha_emblem_rgba(64, 64);
    let badge_data = make_image_data_rgba("det_badge", 64, 64, &badge_rgba, "decal", 0.25);
    let badge_spec = ImageSpec::new(
        badge_data,
        Some(0.25),
        None,
        None,
        None,
        0.0,
        false,
        ImageTileMode::Plain,
        0.0,
    )
    .unwrap();
    let mat = mat_from_image(spec, None, Some(CoatingKind::Varnish), None, 0.3, 0.2, 5);
    let part = Part::new_box(0.7, 0.4, 0.5, default_col(), None, Some("chest".to_string()))
        .unwrap()
        .apply_material(mat)
        .place(bottom_anchor(), Vec3::ZERO)
        .apply_decal(
            badge_spec,
            DecalPlacement::parse("top").unwrap(),
            [0.0, 0.0],
            [0.25, 0.25],
            0.0,
            DecalLayer::Paint,
            None,
        )
        .unwrap();
    let asset = Asset::new("det_asset".to_string(), vec![SceneNode::Part(part)], Some(500), None)
        .unwrap()
        .with_style(StyleKind::Realistic);

    let opts = BuildOptions {
        style_override: Some(StyleKind::Realistic),
        quality: BakeQuality::Draft,
        build_seed: 5,
    };
    let a = build_asset_with_options(&asset, None, RenderMode::None, None, opts).unwrap();
    let b = build_asset_with_options(&asset, None, RenderMode::None, None, opts).unwrap();
    assert_eq!(a.glb.unwrap(), b.glb.unwrap(), "GLB output must be byte-for-byte deterministic");
}

#[test]
fn toon_outline_scales_proportionally_with_asset_size_and_honours_explicit_override() {
    use crate::toon::ToonConfig;

    let build_box_toon = |size: f64, explicit_outline: Option<f64>| {
        let p = Part::new_box(size, size, size, Color::parse("#4a88b8").unwrap(), None, Some("cube".to_string()))
            .unwrap()
            .place(bottom_anchor(), Vec3::ZERO);
        let mut a = Asset::new("sz_test".to_string(), vec![SceneNode::Part(p)], Some(200), None)
            .unwrap()
            .with_style(StyleKind::Toon);
        if let Some(w) = explicit_outline {
            let cfg = ToonConfig::new(
                3,
                Color::parse("#3a4a6a").unwrap(),
                0.35,
                0.30,
                w,
                Color::parse("#1d1b22").unwrap(),
            )
            .unwrap();
            a = a.with_toon(Some(cfg));
        }
        build_asset_with_options(
            &a,
            None,
            RenderMode::View,
            None,
            BuildOptions {
                style_override: Some(StyleKind::Toon),
                quality: BakeQuality::Standard,
                build_seed: 0,
            },
        )
        .unwrap()
    };

    let small = build_box_toon(0.20, None);
    let medium = build_box_toon(1.00, None);
    let large = build_box_toon(4.00, None);

    let w_small = small.check.toon.as_ref().unwrap().outline_m;
    let w_med = medium.check.toon.as_ref().unwrap().outline_m;
    let w_large = large.check.toon.as_ref().unwrap().outline_m;

    assert!(
        (w_med / w_small - 5.0).abs() < 0.15,
        "1.0m outline ({w_med}) should be ~5x 0.2m outline ({w_small})"
    );
    assert!(
        (w_large / w_med - 4.0).abs() < 0.15,
        "4.0m outline ({w_large}) should be ~4x 1.0m outline ({w_med})"
    );
    for (label, res) in [("small", &small), ("medium", &medium), ("large", &large)] {
        assert!(
            !res.check.warnings.iter().any(|w| w.code == "outline_gap"),
            "{label} asset should have zero outline_gap warnings, got {:?}",
            res.check.warnings
        );
    }

    // Explicit outline width is preserved verbatim regardless of asset size.
    let explicit = build_box_toon(0.20, Some(0.011));
    assert!(
        (explicit.check.toon.as_ref().unwrap().outline_m - 0.011).abs() < 1e-4,
        "explicit outline=0.011 must be honoured verbatim"
    );
}
