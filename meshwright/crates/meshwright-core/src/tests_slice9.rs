use crate::build_asset_with_options;
use crate::checks::run_checks;
use crate::cover::{part_cover_ex, CoverOutcome};
use crate::deposits::{DepositSpec, DepositTarget};
use crate::glow::GlowSpec;
use crate::material::{BaseMaterial, CoatingKind, MaterialSpec};
use crate::toon::DetailTag;
use crate::transparent::CutoutPattern;
use crate::math::{Anchor, Color, Direction, Vec3};
use crate::painted::{
    apply_painted_checks, bake_painted_texture_set, bake_painted_texture_set_with_timings,
    check_atlas_seams, render_atlas_outline_tile, render_painted_labeled_lineup_with_view,
    synthesize_painted_texel, PaintedConfig,
};
use crate::pbr::render_pbr_labeled_lineup_with_view;
use crate::render::{LineupView, RenderMode, TileKind};
use crate::rig::{Bone, Skeleton};
use crate::scene::{Asset, Part, SceneNode};
use crate::style::{BakeQuality, StyleKind};
use crate::BuildOptions;

fn parse_glb_json(glb: &[u8]) -> serde_json::Value {
    assert!(glb.len() > 20);
    assert_eq!(&glb[0..4], b"glTF");
    let json_len = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
    serde_json::from_slice(&glb[20..20 + json_len]).expect("valid glTF JSON chunk")
}

fn png_dimensions(png: &[u8]) -> (u32, u32) {
    assert!(png.len() > 24);
    assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n");
    let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
    let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
    (w, h)
}

#[test]
fn painted_config_defaults_and_validation() {
    let def = PaintedConfig::default();
    assert_eq!(def.light, "up left front");
    assert!((def.warmth - 0.5).abs() < 1e-9);
    assert!((def.edges - 0.6).abs() < 1e-9);
    assert!((def.strokes - 0.5).abs() < 1e-9);
    assert!(!def.lit);
    assert!((def.light_dir.length() - 1.0).abs() < 1e-6);

    let custom = PaintedConfig::new("UP_Right", 0.8, 0.3, 0.7, true).unwrap();
    assert_eq!(custom.light, "up right");
    assert!(custom.light_dir.y > 0.5 && custom.light_dir.x < -0.5);
    assert!(custom.lit);

    assert!(PaintedConfig::new("", 0.5, 0.6, 0.5, false).is_err());
    assert!(PaintedConfig::new("up down", 0.5, 0.6, 0.5, false).is_err());
    assert!(PaintedConfig::new("diagonal", 0.5, 0.6, 0.5, false).is_err());
    assert!(PaintedConfig::new("up", -0.1, 0.6, 0.5, false).is_err());
    assert!(PaintedConfig::new("up", 0.5, 1.2, 0.5, false).is_err());
    assert!(PaintedConfig::new("up", 0.5, 0.6, f64::NAN, false).is_err());
}

#[test]
fn painted_synthesis_deterministic_warm_up_cool_down_metal_edges_and_stroke_axes() {
    let neutral = Color::parse("#808080").unwrap();
    let cfg = PaintedConfig::new("up", 0.7, 0.7, 0.6, false).unwrap();
    let mat_stone = MaterialSpec::new(
        BaseMaterial::Granite,
        Some(neutral.clone()),
        None,
        None,
        0.2,
        0.0,
        1.0,
        11,
    )
    .unwrap();

    // 1. Determinism
    let a = synthesize_painted_texel(
        &mat_stone,
        &cfg,
        0.25,
        0.15,
        0.8,
        0.3,
        false,
        false,
        [0.1, 0.5, 0.2],
        1.0,
        1.0,
        0.2,
        0.0,
        0.5,
        1.0,
        None,
        42,
    );
    let b = synthesize_painted_texel(
        &mat_stone,
        &cfg,
        0.25,
        0.15,
        0.8,
        0.3,
        false,
        false,
        [0.1, 0.5, 0.2],
        1.0,
        1.0,
        0.2,
        0.0,
        0.5,
        1.0,
        None,
        42,
    );
    assert_eq!(a, b);

    // 2. Up-facing is lighter AND warmer (higher R - B) than down-facing
    let cfg_light = PaintedConfig::new("up", 0.7, 0.0, 0.0, false).unwrap();
    let up_col = synthesize_painted_texel(
        &mat_stone,
        &cfg_light,
        0.25,
        0.15,
        0.8,
        0.3,
        false,
        false,
        [0.1, 0.8, 0.2],
        1.0, // facing light
        1.0,
        0.0,
        0.0,
        0.8,
        1.0,
        None,
        42,
    );
    let down_col = synthesize_painted_texel(
        &mat_stone,
        &cfg_light,
        0.25,
        0.15,
        0.8,
        0.3,
        false,
        false,
        [0.1, 0.1, 0.2],
        -1.0, // facing away from light
        1.0,
        0.0,
        0.0,
        0.1,
        1.0,
        None,
        42,
    );
    let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    assert!(
        luma(up_col) > luma(down_col) + 0.18,
        "up-facing ({up_col:?}) must be clearly lighter than down-facing ({down_col:?})"
    );
    assert!(
        (up_col[0] - up_col[2]) > 0.03,
        "up-facing ({up_col:?}) must shift warm (R > B)"
    );
    assert!(
        (down_col[2] - down_col[0]) > 0.02,
        "down-facing ({down_col:?}) must shift cool (B > R)"
    );

    // 3. Edge highlights are brighter on metal than on wood with identical base colour
    let mat_steel = MaterialSpec::new(
        BaseMaterial::Steel,
        Some(neutral.clone()),
        None,
        None,
        0.3,
        0.0,
        1.0,
        7,
    )
    .unwrap();
    let mat_wood = MaterialSpec::new(
        BaseMaterial::Oak,
        Some(neutral.clone()),
        None,
        None,
        0.3,
        0.0,
        1.0,
        7,
    )
    .unwrap();
    let cfg_no_stroke = PaintedConfig::new("up", 0.5, 0.8, 0.0, false).unwrap();
    let steel_mid = synthesize_painted_texel(
        &mat_steel,
        &cfg_no_stroke,
        0.2,
        0.2,
        0.5,
        0.5,
        false,
        false,
        [0.0, 0.5, 0.0],
        0.5,
        1.0,
        0.0,
        0.0,
        0.5,
        1.0,
        None,
        0,
    );
    let steel_edge = synthesize_painted_texel(
        &mat_steel,
        &cfg_no_stroke,
        0.2,
        0.2,
        0.5,
        0.5,
        false,
        false,
        [0.0, 0.5, 0.0],
        0.5,
        1.0,
        0.95,
        0.0,
        0.5,
        1.0,
        None,
        0,
    );
    let wood_mid = synthesize_painted_texel(
        &mat_wood,
        &cfg_no_stroke,
        0.2,
        0.2,
        0.5,
        0.5,
        false,
        false,
        [0.0, 0.5, 0.0],
        0.5,
        1.0,
        0.0,
        0.0,
        0.5,
        1.0,
        None,
        0,
    );
    let wood_edge = synthesize_painted_texel(
        &mat_wood,
        &cfg_no_stroke,
        0.2,
        0.2,
        0.5,
        0.5,
        false,
        false,
        [0.0, 0.5, 0.0],
        0.5,
        1.0,
        0.95,
        0.0,
        0.5,
        1.0,
        None,
        0,
    );
    let steel_lift = luma(steel_edge) - luma(steel_mid);
    let wood_lift = luma(wood_edge) - luma(wood_mid);
    assert!(
        steel_lift > wood_lift * 1.4,
        "metal edge lift ({steel_lift:.3}) must clearly exceed wood edge lift ({wood_lift:.3})"
    );

    // 4. Directional strokes follow each chart's long axis across wood, metal, stone, and cloth
    let cfg_strokes = PaintedConfig::new("up", 0.5, 0.0, 1.0, false).unwrap();
    for base in [
        BaseMaterial::Oak,
        BaseMaterial::Steel,
        BaseMaterial::Granite,
        BaseMaterial::Linen,
    ] {
        let mat = MaterialSpec::new(base, Some(neutral.clone()), None, None, 0.0, 0.0, 1.0, 19)
            .unwrap();
        // Horizontal chart (u_span=1.0 > v_span=0.25): variation along u must be smaller than along v
        let (mut du_h, mut dv_h) = (0.0_f64, 0.0_f64);
        let step = 0.008;
        for iy in 2..24 {
            let v = iy as f64 * step;
            for ix in 2..90 {
                let u = ix as f64 * step;
                let c0 = luma(synthesize_painted_texel(
                    &mat,
                    &cfg_strokes,
                    u,
                    v,
                    1.0,
                    0.25,
                    false,
                    false,
                    [0.0, 0.5, 0.0],
                    0.5,
                    1.0,
                    0.0,
                    0.0,
                    0.5,
                    1.0,
                    None,
                    3,
                )) as f64;
                let cu = luma(synthesize_painted_texel(
                    &mat,
                    &cfg_strokes,
                    u + step,
                    v,
                    1.0,
                    0.25,
                    false,
                    false,
                    [0.0, 0.5, 0.0],
                    0.5,
                    1.0,
                    0.0,
                    0.0,
                    0.5,
                    1.0,
                    None,
                    3,
                )) as f64;
                let cv = luma(synthesize_painted_texel(
                    &mat,
                    &cfg_strokes,
                    u,
                    v + step,
                    1.0,
                    0.25,
                    false,
                    false,
                    [0.0, 0.5, 0.0],
                    0.5,
                    1.0,
                    0.0,
                    0.0,
                    0.5,
                    1.0,
                    None,
                    3,
                )) as f64;
                du_h += (cu - c0).abs();
                dv_h += (cv - c0).abs();
            }
        }
        assert!(
            du_h < dv_h * 0.85,
            "base {:?} horizontal chart: |dI/du| ({du_h:.4}) should be < |dI/dv| ({dv_h:.4})",
            base
        );

        // Vertical chart (u_span=0.25 < v_span=1.0): variation along v must be smaller than along u
        let (mut du_v, mut dv_v) = (0.0_f64, 0.0_f64);
        for iy in 2..90 {
            let v = iy as f64 * step;
            for ix in 2..24 {
                let u = ix as f64 * step;
                let c0 = luma(synthesize_painted_texel(
                    &mat,
                    &cfg_strokes,
                    u,
                    v,
                    0.25,
                    1.0,
                    false,
                    false,
                    [0.0, 0.5, 0.0],
                    0.5,
                    1.0,
                    0.0,
                    0.0,
                    0.5,
                    1.0,
                    None,
                    3,
                )) as f64;
                let cu = luma(synthesize_painted_texel(
                    &mat,
                    &cfg_strokes,
                    u + step,
                    v,
                    0.25,
                    1.0,
                    false,
                    false,
                    [0.0, 0.5, 0.0],
                    0.5,
                    1.0,
                    0.0,
                    0.0,
                    0.5,
                    1.0,
                    None,
                    3,
                )) as f64;
                let cv = luma(synthesize_painted_texel(
                    &mat,
                    &cfg_strokes,
                    u,
                    v + step,
                    0.25,
                    1.0,
                    false,
                    false,
                    [0.0, 0.5, 0.0],
                    0.5,
                    1.0,
                    0.0,
                    0.0,
                    0.5,
                    1.0,
                    None,
                    3,
                )) as f64;
                du_v += (cu - c0).abs();
                dv_v += (cv - c0).abs();
            }
        }
        assert!(
            dv_v < du_v * 0.85,
            "base {:?} vertical chart: |dI/dv| ({dv_v:.4}) should be < |dI/du| ({du_v:.4})",
            base
        );
    }
}

#[test]
fn painted_unlit_and_lit_exports_atlas_view_and_sheet() {
    let mat_oak = MaterialSpec::new(BaseMaterial::Oak, None, None, None, 0.3, 0.2, 1.0, 0).unwrap();
    let mat_iron =
        MaterialSpec::new(BaseMaterial::Steel, None, None, None, 0.4, 0.1, 1.0, 1).unwrap();

    let crate_box = Part::new_box(
        0.5,
        0.4,
        0.4,
        mat_oak.preview_color(),
        None,
        Some("crate".into()),
    )
    .unwrap()
    .apply_material(mat_oak)
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let band = Part::new_box(
        0.52,
        0.06,
        0.42,
        mat_iron.preview_color(),
        None,
        Some("band".into()),
    )
    .unwrap()
    .apply_material(mat_iron)
    .place(
        Anchor::parse("center").unwrap(),
        crate_box.at(Anchor::parse("center").unwrap()),
    );

    // 1. Default unlit painted asset
    let asset_unlit = Asset::new(
        "painted_crate".into(),
        vec![SceneNode::Part(crate_box.clone()), SceneNode::Part(band.clone())],
        Some(500),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Painted);

    let opts = BuildOptions {
        style_override: None,
        quality: BakeQuality::Draft,
        build_seed: 0,
    };
    let art_unlit =
        build_asset_with_options(&asset_unlit, None, RenderMode::Sheet, None, opts).unwrap();
    assert!(art_unlit.check.ok);
    assert!(
        art_unlit.check.warnings.is_empty(),
        "unexpected warnings: {:?}",
        art_unlit.check.warnings
    );
    assert_eq!(art_unlit.check.style.as_deref(), Some("painted"));
    let sheet_png = art_unlit.sheet_png.as_ref().unwrap();
    assert_eq!(png_dimensions(sheet_png), (2048, 1024)); // 3 base cols + maps/atlas col

    let glb_unlit = art_unlit.glb.as_ref().unwrap();
    let j_unlit = parse_glb_json(glb_unlit);
    assert_eq!(j_unlit["extensionsUsed"], serde_json::json!(["KHR_materials_unlit"]));
    assert_eq!(j_unlit["images"].as_array().unwrap().len(), 1);
    assert_eq!(j_unlit["images"][0]["mimeType"], "image/jpeg");
    let mat0 = &j_unlit["materials"][0];
    assert!(mat0["extensions"]["KHR_materials_unlit"].is_object());
    assert!(mat0.get("normalTexture").is_none());
    assert!(mat0.get("occlusionTexture").is_none());
    assert!(mat0["pbrMetallicRoughness"].get("metallicRoughnessTexture").is_none());
    for mesh in j_unlit["meshes"].as_array().unwrap() {
        for prim in mesh["primitives"].as_array().unwrap() {
            assert!(prim["attributes"].get("TEXCOORD_0").is_some());
            assert!(prim["attributes"].get("TANGENT").is_none());
        }
    }

    // 2. Matte lit painted asset (lit=True)
    let asset_lit = asset_unlit
        .clone()
        .with_painted(PaintedConfig::new("up left front", 0.5, 0.6, 0.5, true).unwrap());
    let art_lit =
        build_asset_with_options(&asset_lit, None, RenderMode::View, None, opts).unwrap();
    assert!(art_lit.check.ok);
    let glb_lit = art_lit.glb.as_ref().unwrap();
    let j_lit = parse_glb_json(glb_lit);
    assert!(j_lit.get("extensionsUsed").is_none());
    assert_eq!(j_lit["images"].as_array().unwrap().len(), 1);
    let mat_lit = &j_lit["materials"][0];
    assert!(mat_lit.get("extensions").is_none());
    assert!(mat_lit.get("normalTexture").is_none());
    assert_eq!(mat_lit["pbrMetallicRoughness"]["roughnessFactor"], 1.0);
    assert_eq!(mat_lit["pbrMetallicRoughness"]["metallicFactor"], 0.0);
    // Unlit vs matte-lit view renders must visibly differ
    assert_ne!(art_unlit.png.as_ref().unwrap(), art_lit.png.as_ref().unwrap());

    // 3. `--render atlas` works at 1024x1024 and draws cyan chart outlines
    let art_atlas = build_asset_with_options(
        &asset_unlit,
        None,
        RenderMode::Tile(TileKind::Atlas),
        None,
        opts,
    )
    .unwrap();
    assert!(art_atlas.check.ok);
    let atlas_png = art_atlas.png.as_ref().unwrap();
    assert_eq!(png_dimensions(atlas_png), (1024, 1024));

    let scene = asset_unlit.build_scene_mesh();
    let (pset, _) = bake_painted_texture_set(&scene, BakeQuality::Draft, 0.003, 0).unwrap();
    let atlas_img = render_atlas_outline_tile(
        &scene,
        &pset.layout,
        &pset.base_color_rgb,
        &pset.mask_chart_id,
        pset.size,
        1024,
        1024,
    );
    let cyan_pixels = atlas_img
        .rgb
        .chunks_exact(3)
        .filter(|px| px[0] < 60 && px[1] > 210 && px[2] > 235)
        .count();
    assert!(
        cyan_pixels > 500,
        "atlas view should render crisp cyan chart outlines (found {cyan_pixels})"
    );
}

#[test]
fn painted_checks_fire_on_bad_cases_and_pass_on_good_cases() {
    // 1. `painted_flat` & `painted_value` (too dark) on a near-black block with zero strokes/edges
    let near_black = Color::parse("#040404").unwrap();
    let mat_dark = MaterialSpec::new(
        BaseMaterial::Plaster,
        Some(near_black.clone()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
    )
    .unwrap();
    let dark_part = Part::new_box(0.4, 0.4, 0.4, near_black, None, Some("dark_slab".into()))
        .unwrap()
        .apply_material(mat_dark)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let dark_asset = Asset::new("too_dark".into(), vec![SceneNode::Part(dark_part)], None, None)
        .unwrap()
        .with_style(StyleKind::Painted)
        .with_painted(PaintedConfig::new("up", 0.0, 0.0, 0.0, false).unwrap());
    let dark_scene = dark_asset.build_scene_mesh();
    let (dark_pset, _) =
        bake_painted_texture_set(&dark_scene, BakeQuality::Draft, 0.003, 0).unwrap();
    let mut chk_dark = run_checks(&dark_asset, &dark_scene, None);
    apply_painted_checks(&mut chk_dark, &dark_asset, &dark_scene, &dark_pset, 512);
    let codes_dark: Vec<&str> = chk_dark.warnings.iter().map(|w| w.code.as_str()).collect();
    assert!(
        codes_dark.contains(&"painted_value"),
        "expected painted_value on too-dark asset; got {codes_dark:?}"
    );
    assert!(
        codes_dark.contains(&"painted_flat"),
        "expected painted_flat on pitch-black flat part; got {codes_dark:?}"
    );
    let flat_w = chk_dark
        .warnings
        .iter()
        .find(|w| w.code == "painted_flat")
        .unwrap();
    assert_eq!(flat_w.part.as_deref(), Some("dark_slab"));

    // 2. `painted_value` (too narrow) on a uniform synthetic painted texture
    let mat_mid =
        MaterialSpec::new(BaseMaterial::Plaster, Some(Color::parse("#808080").unwrap()), None, None, 0.0, 0.0, 1.0, 0)
            .unwrap();
    let mid_box = Part::new_box(
        0.4,
        0.4,
        0.4,
        mat_mid.preview_color(),
        None,
        Some("flat_sticker".into()),
    )
    .unwrap()
    .apply_material(mat_mid)
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let mid_asset = Asset::new("narrow_val".into(), vec![SceneNode::Part(mid_box)], None, None)
        .unwrap()
        .with_style(StyleKind::Painted);
    let mid_scene = mid_asset.build_scene_mesh();
    let (mid_pset, _) = bake_painted_texture_set(&mid_scene, BakeQuality::Draft, 0.003, 0).unwrap();
    let mut uniform_pset = (*mid_pset).clone();
    // Overwrite every pixel to a single flat mid-grey sticker colour
    for px in uniform_pset.base_color_rgb.chunks_exact_mut(3) {
        px.copy_from_slice(&[136, 136, 136]);
    }
    let mut chk_narrow = run_checks(&mid_asset, &mid_scene, None);
    apply_painted_checks(&mut chk_narrow, &mid_asset, &mid_scene, &uniform_pset, 512);
    let codes_narrow: Vec<&str> = chk_narrow.warnings.iter().map(|w| w.code.as_str()).collect();
    assert!(
        codes_narrow.contains(&"painted_flat"),
        "expected painted_flat on uniform sticker; got {codes_narrow:?}"
    );
    assert!(
        codes_narrow.contains(&"painted_value"),
        "expected painted_value on narrow uniform asset; got {codes_narrow:?}"
    );

    // 3. `atlas_seam`: clean smooth cylinder passes; injecting a sharp colour jump across its
    // wrap-around back seam fires `atlas_seam` naming the cylinder!
    let mat_terra =
        MaterialSpec::new(BaseMaterial::Terracotta, None, None, None, 0.2, 0.1, 1.0, 5).unwrap();
    let cyl = Part::new_cylinder(
        0.18,
        0.45,
        16,
        vec![mat_terra.preview_color()],
        None,
        Some("clay_drum".into()),
    )
    .unwrap()
    .apply_material(mat_terra)
    .smooth(40.0)
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let cyl_asset = Asset::new("drum_test".into(), vec![SceneNode::Part(cyl)], None, None)
        .unwrap()
        .with_style(StyleKind::Painted);
    let cyl_scene = cyl_asset.build_scene_mesh();
    let (cyl_pset, _) = bake_painted_texture_set(&cyl_scene, BakeQuality::Draft, 0.003, 0).unwrap();
    let clean_seams =
        check_atlas_seams(&cyl_scene, &cyl_pset.layout, &cyl_pset.base_color_rgb, cyl_pset.size);
    assert!(
        clean_seams.is_empty(),
        "cleanly painted cylinder must have zero atlas_seam warnings, got: {clean_seams:?}"
    );

    // Paint the left half of the cylinder side chart bright white and the right half dark navy
    // so the wrap-around back seam (left edge meeting right edge) has a huge colour jump!
    let mut broken_rgb = cyl_pset.base_color_rgb.clone();
    let s = cyl_pset.size as usize;
    // Find the largest chart (the curved side strip of the cylinder)
    let side_chart = cyl_pset
        .layout
        .charts
        .iter()
        .max_by_key(|c| (c.px_w as usize) * (c.px_h as usize))
        .unwrap();
    for y in side_chart.px_y..(side_chart.px_y + side_chart.px_h) {
        for x in side_chart.px_x..(side_chart.px_x + side_chart.px_w) {
            let idx = ((y as usize) * s + (x as usize)) * 3;
            let on_first_half = if !side_chart.rotated {
                x < side_chart.px_x + side_chart.px_w / 2
            } else {
                y < side_chart.px_y + side_chart.px_h / 2
            };
            if on_first_half {
                broken_rgb[idx..idx + 3].copy_from_slice(&[245, 240, 220]);
            } else {
                broken_rgb[idx..idx + 3].copy_from_slice(&[28, 36, 82]);
            }
        }
    }
    let broken_seams = check_atlas_seams(&cyl_scene, &cyl_pset.layout, &broken_rgb, cyl_pset.size);
    assert_eq!(broken_seams.len(), 1, "expected atlas_seam to fire on seam jump");
    assert_eq!(broken_seams[0].code, "atlas_seam");
    assert_eq!(broken_seams[0].part.as_deref(), Some("clay_drum"));
}

#[test]
fn flat_and_realistic_styles_are_byte_for_byte_unaffected_by_painted_config() {
    let mat = MaterialSpec::new(BaseMaterial::Oak, None, None, None, 0.3, 0.2, 1.0, 0).unwrap();
    let p = Part::new_box(0.4, 0.4, 0.4, mat.preview_color(), None, Some("crate".into()))
        .unwrap()
        .apply_material(mat)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);

    let a_flat_default = Asset::new("same_flat".into(), vec![SceneNode::Part(p.clone())], None, None)
        .unwrap()
        .with_style(StyleKind::Flat);
    let a_flat_with_painted = a_flat_default
        .clone()
        .with_painted(PaintedConfig::new("up right", 1.0, 1.0, 1.0, true).unwrap());

    let r1 = build_asset_with_options(
        &a_flat_default,
        None,
        RenderMode::View,
        None,
        BuildOptions::default(),
    )
    .unwrap();
    let r2 = build_asset_with_options(
        &a_flat_with_painted,
        None,
        RenderMode::View,
        None,
        BuildOptions::default(),
    )
    .unwrap();
    assert_eq!(r1.glb, r2.glb);
    assert_eq!(r1.png, r2.png);

    let a_real_default = Asset::new("same_real".into(), vec![SceneNode::Part(p)], None, None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let a_real_with_painted = a_real_default
        .clone()
        .with_painted(PaintedConfig::new("up right", 1.0, 1.0, 1.0, true).unwrap());
    let opts = BuildOptions {
        style_override: None,
        quality: BakeQuality::Draft,
        build_seed: 0,
    };
    let rr1 = build_asset_with_options(&a_real_default, None, RenderMode::View, None, opts).unwrap();
    let rr2 =
        build_asset_with_options(&a_real_with_painted, None, RenderMode::View, None, opts).unwrap();
    assert_eq!(rr1.glb, rr2.glb);
    assert_eq!(rr1.png, rr2.png);
}

#[test]
fn painted_round2_crevice_lines_staves_and_hue_safe_metal_edges() {
    let cfg = PaintedConfig::default();

    // 1. Hue-safe cool iron edge highlights (never sweep blue-grey iron through magenta/pink)
    let iron = MaterialSpec::new(
        BaseMaterial::CastIron,
        Some(crate::math::Color::parse("#545b64").unwrap()),
        None,
        None,
        0.35,
        0.15,
        1.0,
        0,
    )
    .unwrap();
    for &ndotl in &[-0.9_f32, -0.3, 0.2, 0.8] {
        for &ew in &[0.0_f32, 0.5, 0.95] {
            let c = synthesize_painted_texel(
                &iron,
                &cfg,
                0.22,
                0.02,
                0.9,
                0.05,
                false,
                false,
                [0.1, 0.2, 0.1],
                ndotl,
                0.6,
                ew,
                0.0,
                0.2,
                0.5,
                None,
                7,
            );
            // Magenta/pink would have both R and B strongly above G
            let magenta_excess = (c[0] - c[1]).min(c[2] - c[1]);
            assert!(
                magenta_excess < 0.03,
                "iron edge/shadow at ndotl={ndotl}, ew={ew} produced magenta tint: {c:?}"
            );
        }
    }

    // 2. Cylindrical oak staves are periodic across the seam and paint distinct dark stave grooves
    let oak = MaterialSpec::new(
        BaseMaterial::Oak,
        Some(crate::math::Color::parse("#8f5e36").unwrap()),
        None,
        None,
        0.2,
        0.1,
        1.0,
        0,
    )
    .unwrap();
    let c_start = synthesize_painted_texel(
        &oak,
        &cfg,
        0.0,
        0.15,
        1.0,
        0.30,
        true,
        false,
        [0.15, 0.15, 0.0],
        0.4,
        1.0,
        0.0,
        0.0,
        0.15,
        0.30,
        None,
        11,
    );
    let c_end = synthesize_painted_texel(
        &oak,
        &cfg,
        1.0,
        0.15,
        1.0,
        0.30,
        true,
        false,
        [0.15, 0.15, 0.0],
        0.4,
        1.0,
        0.0,
        0.0,
        0.15,
        0.30,
        None,
        11,
    );
    for ch in 0..3 {
        assert!(
            (c_start[ch] - c_end[ch]).abs() < 1e-4,
            "cylindrical oak staves must wrap seamlessly: {c_start:?} vs {c_end:?}"
        );
    }
    let mut min_luma = 1.0_f32;
    let mut max_luma = 0.0_f32;
    for i in 0..200 {
        let u = i as f64 / 200.0;
        let c = synthesize_painted_texel(
            &oak,
            &cfg,
            u,
            0.15,
            1.0,
            0.30,
            true,
            false,
            [0.15, 0.15, 0.0],
            0.4,
            1.0,
            0.0,
            0.0,
            0.15,
            0.30,
            None,
            11,
        );
        let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        min_luma = min_luma.min(y);
        max_luma = max_luma.max(y);
    }
    assert!(
        max_luma - min_luma > 0.18,
        "stave grooves and per-stave variation must produce clear contrast (got {:.3})",
        max_luma - min_luma
    );

    // 3. Part-contact crevice lines darken the surface where a separate part meets a board
    let mat_board = MaterialSpec::new(BaseMaterial::Oak, None, None, None, 0.1, 0.0, 1.0, 0).unwrap();
    let mat_block =
        MaterialSpec::new(BaseMaterial::Terracotta, None, None, None, 0.1, 0.0, 1.0, 1).unwrap();
    let board = Part::new_box(0.5, 0.04, 0.3, mat_board.preview_color(), None, Some("board".into()))
        .unwrap()
        .apply_material(mat_board)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let block = Part::new_box(0.14, 0.14, 0.14, mat_block.preview_color(), None, Some("block".into()))
        .unwrap()
        .apply_material(mat_block)
        .place(
            Anchor::parse("bottom").unwrap(),
            board.at(Anchor::parse("top").unwrap()),
        );

    let solo_asset = Asset::new("solo".into(), vec![SceneNode::Part(board.clone())], None, None)
        .unwrap()
        .with_style(StyleKind::Painted);
    let pair_asset = Asset::new(
        "pair".into(),
        vec![SceneNode::Part(board), SceneNode::Part(block)],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Painted);

    let solo_scene = solo_asset.build_scene_mesh();
    let pair_scene = pair_asset.build_scene_mesh();
    let (solo_tex, _) = bake_painted_texture_set(&solo_scene, BakeQuality::Draft, 0.002, 0).unwrap();
    let (pair_tex, _) = bake_painted_texture_set(&pair_scene, BakeQuality::Draft, 0.002, 0).unwrap();
    let dark_fraction = |tex: &crate::painted::PaintedTextureSet| -> f64 {
        let mut dark = 0_usize;
        let mut total = 0_usize;
        for (idx, &cid) in tex.mask_chart_id.iter().enumerate() {
            if cid < 0 || tex.layout.charts[cid as usize].rep_mesh_idx != 0 {
                continue;
            }
            total += 1;
            let p = idx * 3;
            let y = 0.2126 * (tex.base_color_rgb[p] as f64 / 255.0)
                + 0.7152 * (tex.base_color_rgb[p + 1] as f64 / 255.0)
                + 0.0722 * (tex.base_color_rgb[p + 2] as f64 / 255.0);
            if y < 0.22 {
                dark += 1;
            }
        }
        dark as f64 / total.max(1) as f64
    };
    let solo_dark = dark_fraction(&solo_tex);
    let pair_dark = dark_fraction(&pair_tex);
    assert!(
        pair_dark > solo_dark + 0.015,
        "resting block must paint dark contact crevice/AO onto board (solo={solo_dark:.4}, pair={pair_dark:.4})"
    );
}

#[test]
fn painted_with_soft_cover_cover_shells_rig_and_lineup_views() {
    // 1. Soft cover + sheltered bench + closed cover shell in painted style
    let mat_wood = MaterialSpec::new(
        BaseMaterial::Oak,
        Some(Color::parse("#8a5832").unwrap()),
        None,
        None,
        0.2,
        0.1,
        1.0,
        0,
    )
    .unwrap();
    let mat_stone = MaterialSpec::new(
        BaseMaterial::Granite,
        Some(Color::parse("#78746e").unwrap()),
        None,
        None,
        0.2,
        0.1,
        1.0,
        1,
    )
    .unwrap();
    let snow = Color::parse("#eef2f6").unwrap();

    let post_l = Part::new_box(0.08, 0.55, 0.08, mat_wood.preview_color(), None, Some("post_l".into()))
        .unwrap()
        .apply_material(mat_wood.clone())
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.35, 0.0, 0.0));
    let post_r = Part::new_box(0.08, 0.55, 0.08, mat_wood.preview_color(), None, Some("post_r".into()))
        .unwrap()
        .apply_material(mat_wood.clone())
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.35, 0.0, 0.0));
    let roof_raw = Part::new_box(0.90, 0.05, 0.55, mat_wood.preview_color(), None, Some("roof".into()))
        .unwrap()
        .apply_material(mat_wood.clone())
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.55, 0.0));
    let roof_node = match part_cover_ex(
        &roof_raw,
        snow.clone(),
        Direction::parse("up").unwrap(),
        40.0,
        0.85,
        0.25,
        0.025,
        0.18,
        true,
        Some(0),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Group(g) => SceneNode::Group(g),
        CoverOutcome::Part(p) => SceneNode::Part(p),
    };
    let bench_raw = Part::new_box(0.42, 0.24, 0.22, mat_wood.preview_color(), None, Some("bench".into()))
        .unwrap()
        .apply_material(mat_wood.clone())
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let bench_node = match part_cover_ex(
        &bench_raw,
        snow.clone(),
        Direction::parse("up").unwrap(),
        40.0,
        0.85,
        0.35,
        0.0,
        0.16,
        true,
        Some(1),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Group(g) => SceneNode::Group(g),
        CoverOutcome::Part(p) => SceneNode::Part(p),
    };
    let pad_raw = Part::new_box(0.24, 0.18, 0.24, mat_stone.preview_color(), None, Some("stone_pad".into()))
        .unwrap()
        .apply_material(mat_stone)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.65, 0.0, 0.0));
    let pad_node = match part_cover_ex(
        &pad_raw,
        snow,
        Direction::parse("up").unwrap(),
        40.0,
        0.90,
        0.30,
        0.0,
        0.14,
        true,
        Some(2),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Group(g) => SceneNode::Group(g),
        CoverOutcome::Part(p) => SceneNode::Part(p),
    };

    let shelter = Asset::new(
        "painted_shelter".into(),
        vec![
            SceneNode::Part(post_l),
            SceneNode::Part(post_r),
            roof_node,
            bench_node,
            pad_node,
        ],
        Some(2000),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Painted);

    let res = build_asset_with_options(
        &shelter,
        None,
        RenderMode::View,
        None,
        BuildOptions {
            style_override: None,
            quality: BakeQuality::Draft,
            build_seed: 0,
        },
    )
    .unwrap();
    assert!(res.check.ok, "errors: {:?}", res.check.errors);
    let shells = res
        .check
        .cover_shells
        .as_ref()
        .expect("expected cover_shells entry in painted report");
    assert_eq!(shells.len(), 1);
    assert_eq!(shells[0].part, "roof_cover");

    // Verify exposed snow shell paints bright white while sheltered bench stays warm brown
    let sc = shelter.build_scene_mesh();
    let (pset, _) = bake_painted_texture_set(&sc, BakeQuality::Draft, 0.003, 0).unwrap();
    let mean_part_rgb = |name: &str| -> [f64; 3] {
        let mi = sc.meshes.iter().position(|m| m.name == name).unwrap();
        let mut acc = [0.0_f64; 3];
        let mut n = 0_usize;
        for (idx, &cid) in pset.mask_chart_id.iter().enumerate() {
            if cid >= 0 && pset.layout.charts[cid as usize].rep_mesh_idx == mi {
                let p = idx * 3;
                acc[0] += pset.base_color_rgb[p] as f64 / 255.0;
                acc[1] += pset.base_color_rgb[p + 1] as f64 / 255.0;
                acc[2] += pset.base_color_rgb[p + 2] as f64 / 255.0;
                n += 1;
            }
        }
        assert!(n > 0, "part {name} had 0 atlas texels");
        [acc[0] / n as f64, acc[1] / n as f64, acc[2] / n as f64]
    };
    let shell_rgb = mean_part_rgb("roof_cover");
    let bench_rgb = mean_part_rgb("bench");
    assert!(
        shell_rgb[0] > 0.65 && shell_rgb[2] > 0.65,
        "roof_cover shell must paint bright snowy colour (got {shell_rgb:?})"
    );
    assert!(
        bench_rgb[0] > bench_rgb[2] + 0.12,
        "sheltered bench must stay warm bare oak, not snow-covered (got {bench_rgb:?})"
    );

    // 2. Rig report & bones overlay on painted parts tile
    let root_bone = Bone::new(
        "root".into(),
        Vec3::new(0.0, 0.15, 0.0),
        Vec3::new(0.0, 0.55, 0.0),
        None,
    )
    .unwrap();
    let arm_bone = Bone::new(
        "arm".into(),
        Vec3::new(0.0, 0.55, 0.0),
        Vec3::new(0.35, 0.65, 0.0),
        Some("root".into()),
    )
    .unwrap();
    let skel = Skeleton::new("mini_rig".into(), vec![root_bone, arm_bone], None).unwrap();
    let base_p = Part::new_box(0.24, 0.50, 0.24, mat_wood.preview_color(), None, Some("torso".into()))
        .unwrap()
        .apply_material(mat_wood.clone())
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .on_bone("root".into())
        .unwrap();
    let arm_p = Part::new_box(0.32, 0.10, 0.10, mat_wood.preview_color(), None, Some("arm_part".into()))
        .unwrap()
        .apply_material(mat_wood)
        .place(Anchor::parse("right").unwrap(), Vec3::new(0.12, 0.55, 0.0))
        .on_bone("arm".into())
        .unwrap();
    let rigged = Asset::new(
        "painted_rig".into(),
        vec![SceneNode::Skeleton(skel), SceneNode::Part(base_p), SceneNode::Part(arm_p)],
        Some(1000),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Painted);
    let rig_res = build_asset_with_options(
        &rigged,
        None,
        RenderMode::Tile(TileKind::Parts),
        None,
        BuildOptions {
            style_override: None,
            quality: BakeQuality::Draft,
            build_seed: 0,
        },
    )
    .unwrap();
    assert!(rig_res.check.ok, "rig errors: {:?}", rig_res.check.errors);
    let rig_rep = rig_res.check.rig.as_ref().expect("rig report must be present in painted style");
    assert_eq!(rig_rep.skeletons.len(), 1);
    assert_eq!(rig_rep.parts.len(), 2);
    let parts_png = rig_res.png.as_ref().expect("parts tile png");
    let dec = png::Decoder::new(parts_png.as_slice());
    let mut reader = dec.read_info().unwrap();
    let mut buf = vec![0_u8; reader.output_buffer_size()];
    reader.next_frame(&mut buf).unwrap();
    let gold_px = buf
        .chunks_exact(3)
        .filter(|px| px[0] > 210 && px[1] > 165 && px[2] < 95)
        .count();
    assert!(gold_px > 40, "expected gold bone overlay pixels on painted parts tile (found {gold_px})");

    // 3. Painted lineup views (Front, FrontLeft, Top) deterministic and distinct from PBR
    let sc0 = shelter.build_scene_mesh();
    let items = vec![
        ("seed 0".to_string(), &sc0, 0_i64),
        ("seed 1".to_string(), &sc0, 1_i64),
    ];
    for view in [LineupView::Front, LineupView::FrontLeft, LineupView::Top] {
        let p_a = render_painted_labeled_lineup_with_view(&items, None, view, BakeQuality::Draft, 0.003).unwrap();
        let p_b = render_painted_labeled_lineup_with_view(&items, None, view, BakeQuality::Draft, 0.003).unwrap();
        assert_eq!((p_a.width, p_a.height), (1024, 556));
        assert_eq!(p_a.rgb, p_b.rgb, "painted lineup {:?} must be deterministic", view);
    }
    let p_fl = render_painted_labeled_lineup_with_view(&items, None, LineupView::FrontLeft, BakeQuality::Draft, 0.003).unwrap();
    let r_fl = render_pbr_labeled_lineup_with_view(&items, None, LineupView::FrontLeft, BakeQuality::Draft, 0.003).unwrap();
    assert_ne!(p_fl.rgb, r_fl.rgb, "painted and realistic lineups must differ");
}

#[test]
fn painted_with_glass_liquid_lacquer_and_cutout() {
    // 1. Combined painted asset with lacquered wood frame, clear glass pane, frosted glass block,
    //    coloured liquid cylinder, and cutout brass grille.
    let mat_lacquer = MaterialSpec::new(
        BaseMaterial::Oak,
        Some(Color::parse("#6a2c1c").unwrap()),
        Some(CoatingKind::Lacquer),
        None,
        0.10,
        0.04,
        1.0,
        0,
    )
    .unwrap();
    let mat_glass = MaterialSpec::new_ex(
        BaseMaterial::Glass,
        Some(Color::parse("#eef5f4").unwrap()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
        Some(0.92),
        None,
    )
    .unwrap();
    let mat_frosted = MaterialSpec::new_ex(
        BaseMaterial::FrostedGlass,
        Some(Color::parse("#e4ece8").unwrap()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        1,
        Some(0.72),
        None,
    )
    .unwrap();
    let mat_liquid = MaterialSpec::new_ex(
        BaseMaterial::Liquid,
        Some(Color::parse("#c42230").unwrap()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        2,
        Some(0.76),
        None,
    )
    .unwrap();
    let mat_grille = MaterialSpec::new_ex(
        BaseMaterial::Brass,
        None,
        None,
        None,
        0.15,
        0.05,
        1.0,
        3,
        None,
        Some(CutoutPattern::Grille),
    )
    .unwrap();

    let base_slab = Part::new_box(0.40, 0.04, 0.26, mat_lacquer.preview_color(), None, Some("tray".into()))
        .unwrap()
        .apply_material(mat_lacquer)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let crimson_core = Part::new_box(0.14, 0.16, 0.08, mat_liquid.preview_color(), None, Some("potion_block".into()))
        .unwrap()
        .apply_material(mat_liquid)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.07, 0.04, 0.0));
    let front_pane = Part::new_box(0.34, 0.20, 0.006, mat_glass.preview_color(), None, Some("front_glass".into()))
        .unwrap()
        .apply_material(mat_glass.clone())
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.04, 0.09));
    let frosted_block = Part::new_box(0.08, 0.14, 0.08, mat_frosted.preview_color(), None, Some("frosted_cube".into()))
        .unwrap()
        .apply_material(mat_frosted)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.10, 0.04, 0.0));
    let back_grille = Part::new_box(0.34, 0.20, 0.005, mat_grille.preview_color(), None, Some("brass_grille".into()))
        .unwrap()
        .apply_material(mat_grille)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.04, -0.09));

    let asset = Asset::new(
        "painted_cabinet".into(),
        vec![
            SceneNode::Part(base_slab),
            SceneNode::Part(crimson_core),
            SceneNode::Part(front_pane),
            SceneNode::Part(frosted_block),
            SceneNode::Part(back_grille),
        ],
        Some(1500),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Painted);

    let opts = BuildOptions {
        style_override: None,
        quality: BakeQuality::Draft,
        build_seed: 0,
    };
    let res1 = build_asset_with_options(&asset, None, RenderMode::View, None, opts).unwrap();
    let res2 = build_asset_with_options(&asset, None, RenderMode::View, None, opts).unwrap();
    assert!(res1.check.ok, "errors: {:?}", res1.check.errors);
    let bad_codes: Vec<&str> = res1
        .check
        .warnings
        .iter()
        .map(|w| w.code.as_str())
        .filter(|c| matches!(*c, "cutout_fringe" | "glass_thin" | "painted_flat" | "atlas_seam"))
        .collect();
    assert!(bad_codes.is_empty(), "unexpected optical/painted warnings: {:?}", res1.check.warnings);
    assert_eq!(res1.glb, res2.glb, "painted optical glb must be deterministic");
    assert_eq!(res1.png, res2.png, "painted optical png must be deterministic");

    // Verify glTF JSON carries KHR_materials_unlit + BLEND + MASK + doubleSided + lossless RGBA PNG
    let gltf = parse_glb_json(res1.glb.as_ref().expect("painted optical glb"));
    let exts: Vec<&str> = gltf["extensionsUsed"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(exts.contains(&"KHR_materials_unlit"), "expected KHR_materials_unlit: {exts:?}");
    let mats = gltf["materials"].as_array().unwrap();
    assert!(
        mats.iter().any(|m| m["alphaMode"] == "BLEND" && m["doubleSided"] == true),
        "expected BLEND doubleSided material for painted glass/liquid: {mats:?}"
    );
    assert!(
        mats.iter().any(|m| m["alphaMode"] == "MASK" && m["doubleSided"] == true),
        "expected MASK doubleSided material for painted cutout: {mats:?}"
    );
    assert_eq!(
        gltf["images"][0]["mimeType"], "image/png",
        "cutout painted atlas must embed lossless RGBA PNG"
    );

    // Verify the crimson interior clearly shows through the painted glass pane in the rendered PNG
    let png = res1.png.as_ref().expect("view png");
    let dec = png::Decoder::new(png.as_slice());
    let mut reader = dec.read_info().unwrap();
    let mut buf = vec![0_u8; reader.output_buffer_size()];
    reader.next_frame(&mut buf).unwrap();
    let red_px = buf
        .chunks_exact(3)
        .filter(|px| px[0] > 140 && (px[0] as i32 - px[1] as i32) > 45 && (px[0] as i32 - px[2] as i32) > 40)
        .count();
    assert!(
        red_px > 200,
        "crimson liquid behind painted glass pane must show through clearly (found {red_px} red px)"
    );

    // Verify painted glass atlas carries distinct diagonal highlight contrast
    let scene = asset.build_scene_mesh();
    let (baked, _) = bake_painted_texture_set(&scene, BakeQuality::Draft, 0.003, 0).unwrap();
    let s = baked.layout.atlas_size as usize;
    let mut g_min = 1.0_f32;
    let mut g_max = 0.0_f32;
    for py in 0..s {
        for px in 0..s {
            let cid = baked.mask_chart_id[py * s + px];
            if cid >= 0 {
                let mi = baked.layout.charts[cid as usize].rep_mesh_idx;
                if scene.meshes[mi].name == "front_glass" {
                    let p3 = (py * s + px) * 3;
                    let r = baked.base_color_rgb[p3] as f32 / 255.0;
                    let g = baked.base_color_rgb[p3 + 1] as f32 / 255.0;
                    let b = baked.base_color_rgb[p3 + 2] as f32 / 255.0;
                    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                    g_min = g_min.min(y);
                    g_max = g_max.max(y);
                }
            }
        }
    }
    assert!(
        g_max - g_min > 0.16,
        "painted glass must carry crisp highlight contrast (got min={g_min:.3}, max={g_max:.3})"
    );

    // 2. Optical check `glass_thin` still fires in painted style for a paper-thin 0.5 mm glass sheet
    let thin_pane = Part::new_box(0.24, 0.24, 0.0005, mat_glass.preview_color(), None, Some("wafer_glass".into()))
        .unwrap()
        .apply_material(mat_glass)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let thin_asset = Asset::new("thin_painted_glass".into(), vec![SceneNode::Part(thin_pane)], Some(500), None)
        .unwrap()
        .with_style(StyleKind::Painted);
    let thin_res = build_asset_with_options(&thin_asset, None, RenderMode::View, None, opts).unwrap();
    assert!(
        thin_res.check.warnings.iter().any(|w| w.code == "glass_thin"),
        "expected glass_thin warning in painted style, got {:?}",
        thin_res.check.warnings
    );
}

#[test]
fn painted_with_blacking_deposits_mortarless_brick_stage_timings_and_unlit() {
    let cfg = PaintedConfig::default();

    // 1. Blacking coating paints as dark worn metal with bright edges (explicit & auto-promoted)
    let blacked_iron = MaterialSpec::new(
        BaseMaterial::CastIron,
        None,
        Some(CoatingKind::Blacking),
        None,
        0.45,
        0.05,
        1.0,
        0,
    )
    .unwrap();
    let auto_blacked = MaterialSpec::new(
        BaseMaterial::CastIron,
        Some(Color::parse("#2e3034").unwrap()),
        None,
        None,
        0.45,
        0.05,
        1.0,
        1,
    )
    .unwrap();
    for (label, mat) in [("explicit blacking", &blacked_iron), ("auto blacking", &auto_blacked)] {
        let flat = synthesize_painted_texel(
            mat, &cfg, 0.12, 0.12, 0.4, 0.4, false, false, [0.1, 0.2, 0.1],
            0.35, 0.9, 0.0, 0.0, 0.2, 0.5, None, 13,
        );
        let edge = synthesize_painted_texel(
            mat, &cfg, 0.12, 0.12, 0.4, 0.4, false, false, [0.1, 0.2, 0.1],
            0.35, 0.9, 0.95, 0.0, 0.2, 0.5, None, 13,
        );
        let flat_luma = 0.2126 * flat[0] + 0.7152 * flat[1] + 0.0722 * flat[2];
        let edge_luma = 0.2126 * edge[0] + 0.7152 * edge[1] + 0.0722 * edge[2];
        assert!(
            flat_luma < 0.44,
            "{label} flat face should read as dark metal (got {flat_luma:.3})"
        );
        assert!(
            edge_luma > flat_luma + 0.25,
            "{label} convex edges should wear bright metallic (flat={flat_luma:.3}, edge={edge_luma:.3})"
        );
    }

    // 2. Mortarless brick (mortar=False) paints as a single brick with no dark mortar lines
    let brick_wall = MaterialSpec::new(
        BaseMaterial::Brick,
        Some(Color::parse("#a84e36").unwrap()),
        None,
        None,
        0.1,
        0.0,
        1.0,
        5,
    )
    .unwrap();
    let single_brick = brick_wall.clone().with_mortar(false);
    let mut wall_min_y = 1.0_f32;
    let mut single_min_y = 1.0_f32;
    for i in 0..80 {
        let cv = i as f64 * 0.002; // spans across 0.075 m mortar row boundary
        let cw = synthesize_painted_texel(
            &brick_wall, &cfg, 0.10, cv, 0.4, 0.4, false, false, [0.1, 0.2, 0.1],
            0.4, 1.0, 0.0, 0.0, 0.2, 0.5, None, 5,
        );
        let cs = synthesize_painted_texel(
            &single_brick, &cfg, 0.10, cv, 0.4, 0.4, false, false, [0.1, 0.2, 0.1],
            0.4, 1.0, 0.0, 0.0, 0.2, 0.5, None, 5,
        );
        let yw = 0.2126 * cw[0] + 0.7152 * cw[1] + 0.0722 * cw[2];
        let ys = 0.2126 * cs[0] + 0.7152 * cs[1] + 0.0722 * cs[2];
        wall_min_y = wall_min_y.min(yw);
        single_min_y = single_min_y.min(ys);
    }
    assert!(
        single_min_y > wall_min_y + 0.12,
        "mortar=False single brick must omit dark mortar grooves (single_min={single_min_y:.3}, wall_min={wall_min_y:.3})"
    );

    // 3. Full painted build with blacking, auto-blacking, near(soot/rust) deposits, mortarless brick,
    //    and stage timings verification (uncached stages + cache_hit).
    let base_pad = Part::new_box(0.64, 0.04, 0.30, Color::parse("#d8d0c0").unwrap(), None, Some("pad".into()))
        .unwrap()
        .apply_material(
            MaterialSpec::new(
                BaseMaterial::Plaster,
                Some(Color::parse("#d8d0c0").unwrap()),
                None,
                None,
                0.05,
                0.0,
                1.0,
                0,
            )
            .unwrap(),
        )
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let flue = Part::new_box(0.08, 0.10, 0.08, blacked_iron.preview_color(), None, Some("flue".into()))
        .unwrap()
        .apply_material(blacked_iron)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.18, 0.04, 0.04));
    let boss = Part::new_box(0.06, 0.06, 0.06, auto_blacked.preview_color(), None, Some("boss".into()))
        .unwrap()
        .apply_material(auto_blacked)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.18, 0.12, 0.04));
    let dep_soot = DepositSpec::new(DepositTarget::from_part(&flue), CoatingKind::Soot, 0.11, 0.95, 0.14).unwrap();
    let dep_rust = DepositSpec::new(DepositTarget::from_part(&boss), CoatingKind::Rust, 0.10, 0.95, 0.02).unwrap();
    let mat_wall = MaterialSpec::new(
        BaseMaterial::Plaster,
        Some(Color::parse("#ded6c4").unwrap()),
        None,
        None,
        0.04,
        0.0,
        1.0,
        2,
    )
    .unwrap()
    .with_deposits(vec![dep_soot, dep_rust]);
    let wall = Part::new_box(0.60, 0.36, 0.04, mat_wall.preview_color(), None, Some("wall".into()))
        .unwrap()
        .apply_material(mat_wall)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.04, -0.02));
    let brick = Part::new_box(0.20, 0.07, 0.09, single_brick.preview_color(), None, Some("brick_one".into()))
        .unwrap()
        .apply_material(single_brick)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.18, 0.04, 0.05));

    let asset = Asset::new(
        "painted_8b_hearth".into(),
        vec![
            SceneNode::Part(base_pad),
            SceneNode::Part(wall),
            SceneNode::Part(flue),
            SceneNode::Part(boss),
            SceneNode::Part(brick),
        ],
        Some(1500),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Painted);

    let opts = BuildOptions {
        style_override: None,
        quality: BakeQuality::Draft,
        build_seed: 42,
    };
    let res1 = build_asset_with_options(&asset, None, RenderMode::View, None, opts).unwrap();
    assert!(res1.check.ok, "errors: {:?}", res1.check.errors);
    assert!(
        !res1.check.warnings.iter().any(|w| w.code == "metal_tint"),
        "auto-blacking should not emit metal_tint warning: {:?}",
        res1.check.warnings
    );
    assert!(
        res1.check.notes.iter().any(|n| n.code == "metal_tint_blacking"),
        "expected metal_tint_blacking info note: {:?}",
        res1.check.notes
    );

    // Verify all 8 painted bake stages are reported on uncached build, and cache_hit on repeat
    let stage_names: Vec<&str> = res1.bake_stages_ms.iter().map(|(k, _)| k.as_str()).collect();
    for expected in ["atlas", "bvh", "edges", "raster", "masks", "compose", "dilate", "encode"] {
        assert!(
            stage_names.contains(&expected),
            "missing painted bake stage {expected:?} in {stage_names:?}"
        );
    }
    let scene = asset.build_scene_mesh();
    let (baked, _, hit_stages) =
        bake_painted_texture_set_with_timings(&scene, BakeQuality::Draft, 0.003, 42).unwrap();
    assert_eq!(hit_stages.len(), 1);
    assert_eq!(hit_stages[0].0, "cache_hit");

    // Verify painted wall carries dark soot near flue, warm rust near boss, and pale plaster far away
    let s = baked.layout.atlas_size as usize;
    let mut soot_dark_px = 0_usize;
    let mut rust_warm_px = 0_usize;
    let mut clean_pale_px = 0_usize;
    for py in 0..s {
        for px in 0..s {
            let cid = baked.mask_chart_id[py * s + px];
            if cid >= 0 {
                let mi = baked.layout.charts[cid as usize].rep_mesh_idx;
                if scene.meshes[mi].name == "wall" {
                    let p3 = (py * s + px) * 3;
                    let r = baked.base_color_rgb[p3] as f32 / 255.0;
                    let g = baked.base_color_rgb[p3 + 1] as f32 / 255.0;
                    let b = baked.base_color_rgb[p3 + 2] as f32 / 255.0;
                    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                    if y < 0.32 && (r - b).abs() < 0.14 {
                        soot_dark_px += 1;
                    }
                    if r > 0.42 && (r - b) > 0.22 && (r - g) > 0.12 {
                        rust_warm_px += 1;
                    }
                    if y > 0.72 && (r - b).abs() < 0.18 {
                        clean_pale_px += 1;
                    }
                }
            }
        }
    }
    assert!(soot_dark_px > 50, "expected painted soot plume texels on wall (got {soot_dark_px})");
    assert!(rust_warm_px > 50, "expected painted rust deposit texels on wall (got {rust_warm_px})");
    assert!(clean_pale_px > 200, "expected clean pale plaster outside deposit reach (got {clean_pale_px})");
}

#[test]
fn painted_with_glow_bloom_detail_tags_and_no_toon_outlines() {
    let mat_iron = MaterialSpec::new(
        BaseMaterial::CastIron,
        None,
        Some(CoatingKind::Blacking),
        None,
        0.35,
        0.05,
        1.0,
        0,
    )
    .unwrap();
    let mat_ember = MaterialSpec::new(
        BaseMaterial::GlazedCeramic,
        Some(Color::parse("#ffcf54").unwrap()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        1,
    )
    .unwrap();
    let glow_spec = GlowSpec::new(Color::parse("#ffcf54").unwrap(), 2.8).unwrap();

    let base_dish = Part::new_box(0.24, 0.04, 0.24, mat_iron.preview_color(), None, Some("lamp_base".into()))
        .unwrap()
        .apply_material(mat_iron.clone())
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let stud = Part::new_box(0.025, 0.025, 0.025, mat_iron.preview_color(), None, Some("corner_stud".into()))
        .unwrap()
        .apply_material(mat_iron)
        .with_detail_tag(DetailTag::Fine)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.09, 0.04, 0.09));
    let ember_glow = Part::new_box(0.08, 0.10, 0.08, mat_ember.preview_color(), None, Some("ember_core".into()))
        .unwrap()
        .apply_material(mat_ember.clone())
        .with_glow(glow_spec)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.04, 0.0));
    let ember_plain = Part::new_box(0.08, 0.10, 0.08, mat_ember.preview_color(), None, Some("ember_core".into()))
        .unwrap()
        .apply_material(mat_ember)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.04, 0.0));

    let lamp_glow = Asset::new(
        "painted_lamp".into(),
        vec![
            SceneNode::Part(base_dish.clone()),
            SceneNode::Part(stud.clone()),
            SceneNode::Part(ember_glow),
        ],
        Some(500),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Painted);
    let lamp_plain = Asset::new(
        "painted_lamp".into(),
        vec![
            SceneNode::Part(base_dish.clone()),
            SceneNode::Part(stud),
            SceneNode::Part(ember_plain),
        ],
        Some(500),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Painted);

    let opts = BuildOptions {
        style_override: None,
        quality: BakeQuality::Draft,
        build_seed: 0,
    };
    let r_glow = build_asset_with_options(&lamp_glow, None, RenderMode::View, None, opts).unwrap();
    let r_glow2 = build_asset_with_options(&lamp_glow, None, RenderMode::View, None, opts).unwrap();
    let r_plain = build_asset_with_options(&lamp_plain, None, RenderMode::View, None, opts).unwrap();

    assert!(r_glow.check.ok, "errors: {:?}", r_glow.check.errors);
    assert!(
        !r_glow.check.warnings.iter().any(|w| matches!(w.code.as_str(), "painted_flat" | "glow_unlit")),
        "unexpected warnings on glowing painted lamp: {:?}",
        r_glow.check.warnings
    );
    // Painted keeps `.detail("fine")` parts and emits zero toon outlines
    assert!(r_glow.check.omitted_parts.is_empty());
    assert!(r_glow.check.toon.is_none());
    assert_eq!(r_glow.check.triangles, 36, "painted lamp must have 36 surface tris and 0 outline tris");
    assert_eq!(r_glow.glb, r_glow2.glb, "painted glow glb must be deterministic");
    assert_eq!(r_glow.png, r_glow2.png, "painted glow png must be deterministic");
    assert_ne!(r_glow.png, r_plain.png, "painted glow + bloom render must differ from non-glow");

    // Verify glTF JSON has KHR_materials_unlit + KHR_materials_emissive_strength + emissiveFactor,
    // and ZERO toon outline materials or extras.meshwright.toon
    let gltf = parse_glb_json(r_glow.glb.as_ref().expect("painted glow glb"));
    let exts: Vec<&str> = gltf["extensionsUsed"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(exts.contains(&"KHR_materials_unlit"), "expected unlit: {exts:?}");
    assert!(
        exts.contains(&"KHR_materials_emissive_strength"),
        "expected emissive strength extension: {exts:?}"
    );
    let mats = gltf["materials"].as_array().unwrap();
    assert!(
        mats.iter().any(|m| m.get("emissiveFactor").is_some()),
        "expected emissiveFactor on glowing painted material: {mats:?}"
    );
    assert!(
        mats.iter().all(|m| m.get("extras").is_none()),
        "painted GLB must not carry toon extras: {mats:?}"
    );

    // Verify `glow_unlit` fires in painted style when a glowing core is completely enclosed
    let outer_box = Part::new_box(0.30, 0.30, 0.30, Color::parse("#7a5a40").unwrap(), None, Some("outer_shell".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let buried_ember = Part::new_box(0.06, 0.06, 0.06, Color::parse("#ffcf54").unwrap(), None, Some("hidden_ember".into()))
        .unwrap()
        .with_glow(GlowSpec::new(Color::parse("#ffcf54").unwrap(), 2.5).unwrap())
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let hidden_asset = Asset::new(
        "hidden_painted_glow".into(),
        vec![SceneNode::Part(outer_box), SceneNode::Part(buried_ember)],
        Some(500),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Painted);
    let hidden_res = build_asset_with_options(&hidden_asset, None, RenderMode::Sheet, None, opts).unwrap();
    assert!(
        hidden_res.check.warnings.iter().any(|w| w.code == "glow_unlit"),
        "expected glow_unlit warning in painted style, got {:?}",
        hidden_res.check.warnings
    );

    // Verify `--render atlas` works on `style="toon"` too
    let toon_atlas = build_asset_with_options(
        &lamp_glow,
        None,
        RenderMode::Tile(TileKind::Atlas),
        None,
        BuildOptions {
            style_override: Some(StyleKind::Toon),
            quality: BakeQuality::Draft,
            build_seed: 0,
        },
    )
    .unwrap();
    assert!(toon_atlas.check.ok);
    assert_eq!(png_dimensions(toon_atlas.png.as_ref().expect("toon atlas png")), (1024, 1024));
}
