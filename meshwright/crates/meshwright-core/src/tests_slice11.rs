//! Slice 11 tests: glass, frosted_glass, liquid, lacquer clearcoat, cut-outs, shadows, and checks.

use crate::bake::bake_pbr_texture_set;
use crate::build_asset_with_options;
use crate::checks::{run_checks, CheckOutput};
use crate::gltf::parse_glb;
use crate::material::{
    compose_material_texel, sample_base_material, BaseMaterial, CoatingKind, MaterialSpec,
    TexelMasks,
};
use crate::math::{Anchor, Color, Direction, Vec3};
use crate::pbr::{
    render_pbr_labeled_lineup_with_view, render_pbr_view, PbrCameraKind, PbrChannel, ShadowMap,
    StudioIbl,
};
use crate::render::{render_parts_tile, LineupView, RenderMode, SceneFrame};
use crate::scene::{Asset, Part, PartKind, SceneNode};
use crate::style::{BakeQuality, StyleKind};
use crate::transparent::{
    apply_cutout_fringe_check, compute_refraction_offset_px, estimate_part_thickness_m,
    shade_pbr_pixel_with_clearcoat, CutoutPattern,
};
use crate::BuildOptions;

fn opts_realistic(quality: BakeQuality) -> BuildOptions {
    BuildOptions {
        style_override: Some(StyleKind::Realistic),
        quality,
        build_seed: 0,
    }
}

#[test]
fn new_optical_bases_and_lacquer_sampling_and_validation() {
    assert_eq!(BaseMaterial::parse("glass").unwrap(), BaseMaterial::Glass);
    assert_eq!(
        BaseMaterial::parse("frosted_glass").unwrap(),
        BaseMaterial::FrostedGlass
    );
    assert_eq!(BaseMaterial::parse("liquid").unwrap(), BaseMaterial::Liquid);
    assert_eq!(
        CoatingKind::parse("lacquer").unwrap(),
        CoatingKind::Lacquer
    );

    // Invalid clarity rejected
    assert!(MaterialSpec::new_ex(
        BaseMaterial::Liquid,
        None,
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
        Some(1.5),
        None
    )
    .is_err());
    assert!(MaterialSpec::new_ex(
        BaseMaterial::Liquid,
        None,
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
        Some(-0.1),
        None
    )
    .is_err());

    // Determinism, dielectric metalness = 0, valid roughness & normals across all 3 optical bases
    for base in BaseMaterial::OPTICAL_ALL {
        assert!(base.is_transparent());
        let s1 = sample_base_material(base, None, 0.25, 0.65, false, 2.0, 1.0, 7);
        let s2 = sample_base_material(base, None, 0.25, 0.65, false, 2.0, 1.0, 7);
        assert_eq!(s1.base_color, s2.base_color);
        assert_eq!(s1.roughness, s2.roughness);
        assert_eq!(s1.metalness, 0.0);
        assert!((0.04..=1.0).contains(&s1.roughness));
        if base == BaseMaterial::FrostedGlass {
            assert!(s1.roughness > 0.30, "frosted_glass should be rough/etched");
        } else {
            assert!(s1.roughness < 0.15, "{base:?} should be smooth");
        }
    }

    // Lacquer keeps base oak grain colour readable while reporting positive clearcoat factor
    let lac = MaterialSpec::new(
        BaseMaterial::Oak,
        None,
        Some(CoatingKind::Lacquer),
        None,
        0.1,
        0.0,
        1.0,
        0,
    )
    .unwrap();
    assert!(lac.has_clearcoat());
    assert!(lac.clearcoat_factor() > 0.8);
    assert!(lac.clearcoat_roughness() < 0.12);
    let masks = TexelMasks {
        ao: 1.0,
        edge_wear: 0.0,
        cavity: 0.0,
        height_m: 0.2,
        asset_height_m: 0.5,
        up_facing: 1.0,
    };
    let sample = compose_material_texel(&lac, 0.1, 0.2, [0.1, 0.2, 0.0], false, 2.0, None, masks);
    assert!(sample.base_color[0] > sample.base_color[2], "oak wood warmth shows under lacquer");
}

#[test]
fn gltf_exports_for_glass_frosted_liquid_lacquer_and_cutout() {
    let mat_glass = MaterialSpec::new_ex(
        BaseMaterial::Glass,
        Some(Color::parse("#d8efe8").unwrap()),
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
        None,
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
        Some(0.70),
        None,
    )
    .unwrap();
    let mat_liquid = MaterialSpec::new_ex(
        BaseMaterial::Liquid,
        Some(Color::parse("#b82432").unwrap()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
        Some(0.75),
        None,
    )
    .unwrap();
    let mat_lacquer = MaterialSpec::new(
        BaseMaterial::Oak,
        None,
        Some(CoatingKind::Lacquer),
        None,
        0.1,
        0.0,
        1.0,
        0,
    )
    .unwrap();
    let mat_grille = MaterialSpec::new_ex(
        BaseMaterial::Brass,
        None,
        None,
        None,
        0.2,
        0.0,
        1.0,
        0,
        None,
        Some(CutoutPattern::Grille),
    )
    .unwrap();

    let base = Part::new_box(0.40, 0.04, 0.20, mat_lacquer.preview_color(), None, Some("tray".into()))
        .unwrap()
        .apply_material(mat_lacquer)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let top_y = base.at(Anchor::parse("top").unwrap()).y;

    let glass_box = Part::new_box(0.08, 0.14, 0.08, mat_glass.preview_color(), None, Some("clear_vessel".into()))
        .unwrap()
        .apply_material(mat_glass)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.12, top_y, 0.0));
    let liq_core = Part::new_box(0.06, 0.09, 0.06, mat_liquid.preview_color(), None, Some("red_liquid".into()))
        .unwrap()
        .apply_material(mat_liquid)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.12, top_y + 0.005, 0.0));
    let frosted_box = Part::new_box(0.08, 0.12, 0.08, mat_frosted.preview_color(), None, Some("frosted_vessel".into()))
        .unwrap()
        .apply_material(mat_frosted)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, top_y, 0.0));
    let inner_stone = Part::new_box(0.04, 0.06, 0.04, Color::parse("#888888").unwrap(), None, Some("inner_core".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, top_y + 0.005, 0.0));
    let grille = Part::new_box(0.10, 0.12, 0.005, mat_grille.preview_color(), None, Some("brass_grille".into()))
        .unwrap()
        .apply_material(mat_grille)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.12, top_y, 0.0));

    let asset = Asset::new(
        "optical_combo".into(),
        vec![
            SceneNode::Part(base),
            SceneNode::Part(glass_box),
            SceneNode::Part(liq_core),
            SceneNode::Part(frosted_box),
            SceneNode::Part(inner_stone),
            SceneNode::Part(grille),
        ],
        None,
        None,
    )
    .unwrap();

    let art = build_asset_with_options(
        &asset,
        None,
        RenderMode::None,
        None,
        opts_realistic(BakeQuality::Draft),
    )
    .unwrap();
    assert!(art.check.ok);
    let glb = art.glb.as_ref().unwrap();
    let (json, _) = parse_glb(glb).unwrap();

    // Cutout present => base_color image is RGBA PNG
    let imgs = json["images"].as_array().unwrap();
    assert_eq!(imgs.len(), 3);
    assert_eq!(imgs[0]["mimeType"].as_str().unwrap(), "image/png");
    assert_eq!(imgs[1]["mimeType"].as_str().unwrap(), "image/jpeg");
    assert_eq!(imgs[2]["mimeType"].as_str().unwrap(), "image/png");

    // All 4 Khronos optical extensions declared in extensionsUsed
    let exts: Vec<&str> = json["extensionsUsed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(exts.contains(&"KHR_materials_clearcoat"));
    assert!(exts.contains(&"KHR_materials_transmission"));
    assert!(exts.contains(&"KHR_materials_ior"));
    assert!(exts.contains(&"KHR_materials_volume"));

    let mats = json["materials"].as_array().unwrap();
    // Lacquer material has KHR_materials_clearcoat
    let lac_mat = mats
        .iter()
        .find(|m| m["extensions"]["KHR_materials_clearcoat"].is_object())
        .expect("expected lacquer material");
    assert!(lac_mat["extensions"]["KHR_materials_clearcoat"]["clearcoatFactor"].as_f64().unwrap() > 0.5);

    // Cutout material has alphaMode MASK and doubleSided true
    let mask_mat = mats
        .iter()
        .find(|m| m["alphaMode"].as_str() == Some("MASK"))
        .expect("expected MASK material");
    assert_eq!(mask_mat["doubleSided"].as_bool(), Some(true));
    assert!((mask_mat["alphaCutoff"].as_f64().unwrap() - 0.5).abs() < 1e-4);

    // Transparent materials have alphaMode BLEND, fallback alpha < 1.0, transmission, ior, volume thickness > 0
    let blend_mats: Vec<_> = mats
        .iter()
        .filter(|m| m["alphaMode"].as_str() == Some("BLEND"))
        .collect();
    assert!(blend_mats.len() >= 3, "expected glass, frosted_glass, liquid materials");
    for bm in &blend_mats {
        let alpha = bm["pbrMetallicRoughness"]["baseColorFactor"][3].as_f64().unwrap();
        assert!(alpha > 0.1 && alpha < 0.96, "fallback alpha out of range: {alpha}");
        assert!(bm["extensions"]["KHR_materials_transmission"]["transmissionFactor"].as_f64().unwrap() > 0.1);
        let ior = bm["extensions"]["KHR_materials_ior"]["ior"].as_f64().unwrap();
        assert!(ior >= 1.3 && ior <= 1.6, "unexpected ior: {ior}");
        assert!(bm["extensions"]["KHR_materials_volume"]["thicknessFactor"].as_f64().unwrap() > 0.0);
    }
}

#[test]
fn clearcoat_lobe_adds_glossy_highlight_over_rough_wood() {
    let ibl = StudioIbl::global();
    let n = [0.0_f32, 1.0, 0.0];
    // View direction near mirror reflection of KEY_LIGHT_DIR for strong specular response
    let v = [-0.48_f32, 0.72, -0.50];
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let v = [v[0] / len, v[1] / len, v[2] / len];
    let base_wood = [0.18_f32, 0.08, 0.04];

    let bare = shade_pbr_pixel_with_clearcoat(base_wood, 0.72, 0.0, 1.0, n, n, v, 1.0, 0.0, 0.06, ibl);
    let lacquered = shade_pbr_pixel_with_clearcoat(base_wood, 0.72, 0.0, 1.0, n, n, v, 1.0, 1.0, 0.06, ibl);

    let luma_bare = 0.2126 * bare[0] + 0.7152 * bare[1] + 0.0722 * bare[2];
    let luma_lac = 0.2126 * lacquered[0] + 0.7152 * lacquered[1] + 0.0722 * lacquered[2];
    assert!(
        luma_lac > luma_bare + 0.08,
        "clearcoat should add a clear specular highlight over rough wood: bare={luma_bare}, lac={luma_lac}"
    );
}

#[test]
fn refraction_offset_and_transparent_sorting_determinism() {
    // 1. Analytic refraction offset: angled normal produces non-zero shift; head-on produces zero
    let cam_right = Vec3::new(1.0, 0.0, 0.0);
    let cam_up = Vec3::new(0.0, 1.0, 0.0);
    let (dx0, dy0) = compute_refraction_offset_px([0.0, 0.0, 1.0], cam_right, cam_up, 1.5, 0.01, 0.2, 512);
    assert!(dx0.abs() < 1e-6 && dy0.abs() < 1e-6);
    let (dx1, dy1) = compute_refraction_offset_px([0.6, 0.3, 0.74], cam_right, cam_up, 1.5, 0.01, 0.2, 512);
    assert!(dx1.abs() > 1.0 && dy1.abs() > 0.5, "expected visible refraction shift, got ({dx1}, {dy1})");

    // 2. Sorting determinism: layered transparent panes render identically across runs
    //    AND render identically regardless of scene mesh declaration order (front-first vs back-first)!
    let mat_red = MaterialSpec::new_ex(
        BaseMaterial::Glass,
        Some(Color::parse("#d04040").unwrap()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
        Some(0.75),
        None,
    )
    .unwrap();
    let mat_blue = MaterialSpec::new_ex(
        BaseMaterial::Glass,
        Some(Color::parse("#3060d0").unwrap()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
        Some(0.75),
        None,
    )
    .unwrap();
    let plinth = Part::new_box(0.30, 0.02, 0.30, Color::parse("#909090").unwrap(), None, Some("plinth".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let pane_front = Part::new_box(0.18, 0.18, 0.008, mat_red.preview_color(), None, Some("pane_front".into()))
        .unwrap()
        .apply_material(mat_red)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.02, 0.05));
    let pane_back = Part::new_box(0.18, 0.18, 0.008, mat_blue.preview_color(), None, Some("pane_back".into()))
        .unwrap()
        .apply_material(mat_blue)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.02, -0.05));

    let a1 = Asset::new("sort_a".into(), vec![SceneNode::Part(plinth.clone()), SceneNode::Part(pane_front.clone()), SceneNode::Part(pane_back.clone())], None, None).unwrap();
    let a2 = Asset::new("sort_a".into(), vec![SceneNode::Part(plinth), SceneNode::Part(pane_back), SceneNode::Part(pane_front)], None, None).unwrap();

    let s1 = a1.build_scene_mesh();
    let s2 = a2.build_scene_mesh();
    let (pbr1, _) = bake_pbr_texture_set(&s1, BakeQuality::Draft, 0.003, 0).unwrap();
    let (pbr2, _) = bake_pbr_texture_set(&s2, BakeQuality::Draft, 0.003, 0).unwrap();
    let f1 = SceneFrame::from_scene(&s1, 30.0, 1.12);
    let f2 = SceneFrame::from_scene(&s2, 30.0, 1.12);

    let r1a = render_pbr_view(&s1, &pbr1, f1, PbrCameraKind::OrthoFront, 128, 128, 1, PbrChannel::Shaded, None, &[0.0], false, None);
    let r1b = render_pbr_view(&s1, &pbr1, f1, PbrCameraKind::OrthoFront, 128, 128, 1, PbrChannel::Shaded, None, &[0.0], false, None);
    assert_eq!(r1a.rgb, r1b.rgb, "transparent render must be strictly deterministic");

    let r2 = render_pbr_view(&s2, &pbr2, f2, PbrCameraKind::OrthoFront, 128, 128, 1, PbrChannel::Shaded, None, &[0.0], false, None);
    // Front red pane must sit in front of back blue pane in BOTH declaration orders (center pixel matches within 2/255)
    let center = (64 * 128 + 64) * 3;
    for c in 0..3 {
        let diff = (r1a.rgb[center + c] as i32 - r2.rgb[center + c] as i32).abs();
        assert!(
            diff <= 2,
            "back-to-front order should be invariant to part order: r1={:?}, r2={:?}",
            &r1a.rgb[center..center + 3],
            &r2.rgb[center..center + 3]
        );
    }
}

#[test]
fn cutout_patterns_alpha_dilation_and_shadows_through_cutout_and_glass() {
    // 1. Every cutout pattern + custom outline produces both solid and cut-out texels with clean edge dilation
    let diamond = CutoutPattern::from_outline(
        &[(0.5, 0.90), (0.85, 0.50), (0.5, 0.10), (0.15, 0.50)],
        false,
        false,
    )
    .unwrap();
    for pat in [
        CutoutPattern::Holes,
        CutoutPattern::Slots,
        CutoutPattern::Grille,
        CutoutPattern::Lattice,
        diamond,
    ] {
        let mat = MaterialSpec::new_ex(
            BaseMaterial::Brass,
            None,
            None,
            None,
            0.2,
            0.0,
            1.0,
            0,
            None,
            Some(pat.clone()),
        )
        .unwrap();
        let panel = Part::new_box(0.24, 0.24, 0.006, mat.preview_color(), None, Some("panel".into()))
            .unwrap()
            .apply_material(mat)
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let asset = Asset::new("cut_test".into(), vec![SceneNode::Part(panel)], None, None).unwrap();
        let scene = asset.build_scene_mesh();
        let (pbr, _) = bake_pbr_texture_set(&scene, BakeQuality::Draft, 0.003, 0).unwrap();
        let alpha = pbr.base_color_alpha.as_ref().expect("cutout must produce alpha channel");
        let n_solid = alpha.iter().enumerate().filter(|&(i, &a)| pbr.mask_chart_id[i] >= 0 && a >= 128).count();
        let n_hole = alpha.iter().enumerate().filter(|&(i, &a)| pbr.mask_chart_id[i] >= 0 && a < 128).count();
        assert!(n_solid > 100 && n_hole > 100, "cutout {:?} expected solid ({n_solid}) and hole ({n_hole}) texels", pat.kind_str());

        // Properly dilated cutout must pass `cutout_fringe` with zero warnings
        let mut chk = run_checks(&asset, &scene, None);
        apply_cutout_fringe_check(&mut chk, &scene, &pbr);
        assert!(
            !chk.warnings.iter().any(|w| w.code == "cutout_fringe"),
            "unexpected cutout_fringe on properly dilated {:?}",
            pat.kind_str()
        );
    }

    // 2. Shadow through cutout grille has BOTH lit holes and shadowed bars!
    let mat_grille = MaterialSpec::new_ex(
        BaseMaterial::Brass,
        None,
        None,
        None,
        0.1,
        0.0,
        2.0, // larger cells so shadow map clearly resolves holes and bars
        0,
        None,
        Some(CutoutPattern::Grille),
    )
    .unwrap();
    let grille = Part::new_box(0.40, 0.40, 0.006, mat_grille.preview_color(), None, Some("grille".into()))
        .unwrap()
        .apply_material(mat_grille)
        .turn(90.0, Direction::Left, None) // horizontal roof-like grille above floor
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.25, 0.0));
    let asset_g = Asset::new("shadow_grille".into(), vec![SceneNode::Part(grille)], None, None).unwrap();
    let scene_g = asset_g.build_scene_mesh();
    let (pbr_g, _) = bake_pbr_texture_set(&scene_g, BakeQuality::Draft, 0.003, 0).unwrap();
    let frame_g = SceneFrame::from_scene(&scene_g, 30.0, 1.12);
    let sm_g = ShadowMap::build_with_pbr(&scene_g, Some(&pbr_g), frame_g, &[0.0]);

    let mut min_lit = 1.0_f32;
    let mut max_lit_under = 0.0_f32;
    // Key light comes from (+0.48, +0.72, +0.50), so shadow of y=0.25 plane lands around (-0.17, 0, -0.17)
    for ix in -12..=4 {
        for iz in -12..=4 {
            let gp = Vec3::new(ix as f64 * 0.02, 0.0, iz as f64 * 0.02);
            let s = sm_g.sample_pcf(gp, [0.0, 1.0, 0.0]);
            if s < min_lit {
                min_lit = s;
            }
            if ix >= -10 && ix <= -3 && iz >= -10 && iz <= -3 && s > max_lit_under {
                max_lit_under = s;
            }
        }
    }
    assert!(min_lit < 0.75, "grille bars should cast shadow (min_lit={min_lit})");
    assert!(max_lit_under > 0.35, "grille holes should transmit light (max_lit_under={max_lit_under})");

    // 3. Transparent coloured liquid casts a lighter, tinted shadow (red > blue/green and > 0)
    let mat_ruby = MaterialSpec::new_ex(
        BaseMaterial::Liquid,
        Some(Color::parse("#d82828").unwrap()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
        Some(0.85),
        None,
    )
    .unwrap();
    let ruby_block = Part::new_box(0.24, 0.24, 0.24, mat_ruby.preview_color(), None, Some("ruby".into()))
        .unwrap()
        .apply_material(mat_ruby)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let asset_r = Asset::new("shadow_ruby".into(), vec![SceneNode::Part(ruby_block)], None, None).unwrap();
    let scene_r = asset_r.build_scene_mesh();
    let (pbr_r, _) = bake_pbr_texture_set(&scene_r, BakeQuality::Draft, 0.003, 0).unwrap();
    let frame_r = SceneFrame::from_scene(&scene_r, 30.0, 1.12);
    let sm_r = ShadowMap::build_with_pbr(&scene_r, Some(&pbr_r), frame_r, &[0.0]);

    // Sample in the shadow cast behind the cube along -KEY_LIGHT_DIR
    let sh_rgb = sm_r.sample_pcf_rgb(Vec3::new(-0.14, 0.0, -0.14), [0.0, 1.0, 0.0]);
    assert!(
        sh_rgb[0] > 0.35 && sh_rgb[0] < 0.98,
        "transparent shadow should be lighter than opaque (sh_rgb={sh_rgb:?})"
    );
    assert!(
        sh_rgb[0] > sh_rgb[1] + 0.10 && sh_rgb[0] > sh_rgb[2] + 0.10,
        "ruby liquid shadow should be tinted red (sh_rgb={sh_rgb:?})"
    );
}

#[test]
fn optical_checks_fire_on_bad_cases_and_pass_on_good_cases() {
    // 1. `glass_thin` fires on 1 mm glass pane & 1 mm hollow glass lathe; silent on 4 mm glass
    let mat_glass = MaterialSpec::new(BaseMaterial::Glass, None, None, None, 0.0, 0.0, 1.0, 0).unwrap();
    let thin_pane = Part::new_box(0.20, 0.20, 0.001, mat_glass.preview_color(), None, Some("thin_pane".into()))
        .unwrap()
        .apply_material(mat_glass.clone())
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let a_thin = Asset::new("thin_test".into(), vec![SceneNode::Part(thin_pane)], None, None).unwrap();
    let art_thin = build_asset_with_options(&a_thin, None, RenderMode::None, None, opts_realistic(BakeQuality::Draft)).unwrap();
    assert!(
        art_thin.check.warnings.iter().any(|w| w.code == "glass_thin" && w.part.as_deref() == Some("thin_pane")),
        "expected glass_thin on 1 mm pane, got {:?}",
        art_thin.check.warnings
    );

    // Also verify hollow lathe wall thickness estimation
    let thin_cup = Part::new_lathe_ex(
        vec![(0.05, 0.0), (0.05, 0.15)],
        Some(16),
        false,
        None,
        Some(0.001),
        vec![mat_glass.preview_color()],
        None,
        Some("thin_cup".into()),
        PartKind::Lathe,
    )
    .unwrap()
    .apply_material(mat_glass.clone())
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let cup_mesh = thin_cup.build_mesh("thin_cup".into(), "test/thin_cup".into());
    let cup_thick = estimate_part_thickness_m(&cup_mesh);
    assert!(cup_thick < 0.0015, "expected ~1 mm hollow wall thickness, got {cup_thick}");

    // 2. `transparent_inside` fires on an empty glass cylinder with nothing behind it, silent when liquid is inside
    let empty_jar = Part::new_lathe_ex(
        vec![(0.06, 0.0), (0.06, 0.18)],
        Some(20),
        false,
        None,
        Some(0.005),
        vec![mat_glass.preview_color()],
        None,
        Some("empty_jar".into()),
        PartKind::Lathe,
    )
    .unwrap()
    .apply_material(mat_glass.clone())
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let a_empty = Asset::new("empty_jar_asset".into(), vec![SceneNode::Part(empty_jar.clone())], None, None).unwrap();
    let art_empty = build_asset_with_options(&a_empty, None, RenderMode::None, None, opts_realistic(BakeQuality::Draft)).unwrap();
    assert!(
        art_empty.check.warnings.iter().any(|w| w.code == "transparent_inside" && w.part.as_deref() == Some("empty_jar")),
        "expected transparent_inside on empty jar, got {:?}",
        art_empty.check.warnings
    );
    assert!(
        !art_empty.check.warnings.iter().any(|w| w.code == "glass_thin"),
        "5 mm jar should not trigger glass_thin"
    );

    let mat_liq = MaterialSpec::new(
        BaseMaterial::Liquid,
        Some(Color::parse("#289050").unwrap()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
    )
    .unwrap();
    let fill_liq = Part::new_cylinder(0.052, 0.12, 18, vec![mat_liq.preview_color()], None, Some("jar_liquid".into()))
        .unwrap()
        .apply_material(mat_liq)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.005, 0.0));
    let a_filled = Asset::new("filled_jar_asset".into(), vec![SceneNode::Part(empty_jar), SceneNode::Part(fill_liq)], None, None).unwrap();
    let art_filled = build_asset_with_options(&a_filled, None, RenderMode::None, None, opts_realistic(BakeQuality::Draft)).unwrap();
    assert!(
        !art_filled.check.warnings.iter().any(|w| w.code == "transparent_inside"),
        "filled jar should NOT trigger transparent_inside: {:?}",
        art_filled.check.warnings
    );

    // 3. `cutout_fringe` fires when alpha=0 edge texels are corrupted to pure black (simulating missing dilation)
    let mat_cut = MaterialSpec::new_ex(
        BaseMaterial::Brass,
        None,
        None,
        None,
        0.1,
        0.0,
        1.0,
        0,
        None,
        Some(CutoutPattern::Holes),
    )
    .unwrap();
    let cut_plate = Part::new_box(0.24, 0.24, 0.005, mat_cut.preview_color(), None, Some("perf_plate".into()))
        .unwrap()
        .apply_material(mat_cut)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let a_cut = Asset::new("fringe_test".into(), vec![SceneNode::Part(cut_plate)], None, None).unwrap();
    let scene_cut = a_cut.build_scene_mesh();
    let (pbr_ok, _) = bake_pbr_texture_set(&scene_cut, BakeQuality::Draft, 0.003, 0).unwrap();
    let mut pbr_corrupt = (*pbr_ok).clone();
    let alpha = pbr_corrupt.base_color_alpha.as_ref().unwrap().clone();
    for (i, &a) in alpha.iter().enumerate() {
        if a < 128 {
            pbr_corrupt.base_color_rgb[i * 3] = 0;
            pbr_corrupt.base_color_rgb[i * 3 + 1] = 0;
            pbr_corrupt.base_color_rgb[i * 3 + 2] = 0;
        }
    }
    let mut chk_bad: CheckOutput = run_checks(&a_cut, &scene_cut, None);
    apply_cutout_fringe_check(&mut chk_bad, &scene_cut, &pbr_corrupt);
    assert!(
        chk_bad.warnings.iter().any(|w| w.code == "cutout_fringe" && w.part.as_deref() == Some("perf_plate")),
        "expected cutout_fringe on blackened alpha=0 edge texels"
    );
}

#[test]
fn non_optical_assets_unchanged_and_parts_tile_marks_optical_parts() {
    // 1. Standard realistic opaque asset produces exact Slice 8 single-material JPEG/JPEG/PNG GLB with no extensionsUsed
    let mat_oak = MaterialSpec::new(BaseMaterial::Oak, None, None, None, 0.2, 0.1, 1.0, 0).unwrap();
    let crate_part = Part::new_box(0.4, 0.4, 0.4, mat_oak.preview_color(), None, Some("crate".into()))
        .unwrap()
        .apply_material(mat_oak)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let a_op = Asset::new("opaque_prop".into(), vec![SceneNode::Part(crate_part)], None, None).unwrap();
    let art1 = build_asset_with_options(&a_op, None, RenderMode::View, None, opts_realistic(BakeQuality::Draft)).unwrap();
    let art2 = build_asset_with_options(&a_op, None, RenderMode::View, None, opts_realistic(BakeQuality::Draft)).unwrap();
    assert_eq!(art1.glb, art2.glb);
    assert_eq!(art1.png, art2.png);
    let (j_op, _) = parse_glb(art1.glb.as_ref().unwrap()).unwrap();
    assert!(j_op.get("extensionsUsed").is_none(), "opaque asset must not emit extensionsUsed");
    assert_eq!(j_op["materials"].as_array().unwrap().len(), 1);
    assert_eq!(j_op["images"][0]["mimeType"].as_str(), Some("image/jpeg"));

    // 2. Parts tile visibly marks transparent & masked parts compared to an opaque part of identical geometry
    let mat_glass = MaterialSpec::new(BaseMaterial::Glass, None, None, None, 0.0, 0.0, 1.0, 0).unwrap();
    let mat_cut = MaterialSpec::new_ex(
        BaseMaterial::Brass,
        None,
        None,
        None,
        0.1,
        0.0,
        1.0,
        0,
        None,
        Some(CutoutPattern::Lattice),
    )
    .unwrap();
    let p_a = Part::new_box(0.20, 0.20, 0.20, Color::parse("#808080").unwrap(), None, Some("left_p".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.15, 0.0, 0.0));
    let p_b = Part::new_box(0.20, 0.20, 0.20, Color::parse("#808080").unwrap(), None, Some("right_p".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.15, 0.0, 0.0));

    let s_plain = Asset::new("pt_plain".into(), vec![SceneNode::Part(p_a.clone()), SceneNode::Part(p_b.clone())], None, None)
        .unwrap()
        .build_scene_mesh();
    let s_opt = Asset::new(
        "pt_opt".into(),
        vec![
            SceneNode::Part(p_a.apply_material(mat_glass)),
            SceneNode::Part(p_b.apply_material(mat_cut)),
        ],
        None,
        None,
    )
    .unwrap()
    .build_scene_mesh();
    let frame = SceneFrame::from_scene(&s_plain, 30.0, 1.12);
    let (img_plain, _) = render_parts_tile(&s_plain, frame, 512, 512, 1);
    let (img_opt, _) = render_parts_tile(&s_opt, frame, 512, 512, 1);
    assert_ne!(
        img_plain.rgb, img_opt.rgb,
        "parts tile must visibly mark transparent and masked parts"
    );
}

#[test]
fn merge_slice7b_slice11_soft_cover_shells_and_lineup_views() {
    use crate::cover::{part_cover_ex, CoverOutcome};
    use crate::transparent::part_is_transparent;

    let mat_lacq = MaterialSpec::new(
        BaseMaterial::Oak,
        Some(Color::parse("#6a2c1f").unwrap()),
        Some(CoatingKind::Lacquer),
        None,
        0.05,
        0.0,
        1.0,
        0,
    )
    .unwrap();
    let mat_glass = MaterialSpec::new(BaseMaterial::Glass, None, None, None, 0.0, 0.0, 1.0, 0).unwrap();
    let mat_cut = MaterialSpec::new_ex(
        BaseMaterial::Brass,
        None,
        None,
        None,
        0.08,
        0.0,
        1.0,
        0,
        None,
        Some(CutoutPattern::Grille),
    )
    .unwrap();

    let snow = Color::parse("#dce4ec").unwrap();
    let base_raw = Part::new_box(0.36, 0.04, 0.24, mat_lacq.preview_color(), None, Some("lacq_base".into()))
        .unwrap()
        .apply_material(mat_lacq)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let base_node = match part_cover_ex(
        &base_raw,
        snow.clone(),
        Direction::Up,
        45.0,
        0.55,
        0.35,
        0.0,
        0.06,
        true,
        Some(3),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Part(p) => SceneNode::Part(p),
        CoverOutcome::Group(g) => SceneNode::Group(g),
    };

    let pane_raw = Part::new_box(0.28, 0.20, 0.006, mat_glass.preview_color(), None, Some("glass_pane".into()))
        .unwrap()
        .apply_material(mat_glass)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.04, 0.0));
    let pane_node = match part_cover_ex(
        &pane_raw,
        snow,
        Direction::Up,
        45.0,
        0.80,
        0.0,
        0.012,
        0.06,
        false,
        Some(5),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Part(p) => SceneNode::Part(p),
        CoverOutcome::Group(g) => SceneNode::Group(g),
    };

    let grille = Part::new_box(0.28, 0.20, 0.005, mat_cut.preview_color(), None, Some("back_grille".into()))
        .unwrap()
        .apply_material(mat_cut)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.04, -0.06));

    let asset = Asset::new(
        "cold_frame".into(),
        vec![base_node, pane_node, SceneNode::Part(grille)],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);

    let scene = asset.build_scene_mesh();
    // Cover shell created on top of a glass pane must remain opaque snow, not transparent glass
    let shell_mesh = scene
        .meshes
        .iter()
        .find(|m| m.cover_shell_meta.is_some())
        .expect("expected cover shell mesh on glass_pane");
    assert!(
        !part_is_transparent(shell_mesh),
        "cover shell on glass must be opaque snow, not transparent"
    );

    let art = build_asset_with_options(&asset, None, RenderMode::View, None, opts_realistic(BakeQuality::Draft))
        .unwrap();
    let (g, _) = parse_glb(art.glb.as_ref().unwrap()).unwrap();
    let exts: Vec<&str> = g["extensionsUsed"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(exts.contains(&"KHR_materials_transmission"));
    assert!(exts.contains(&"KHR_materials_clearcoat"));
    assert!(g["materials"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m.get("alphaMode").and_then(|v| v.as_str()) == Some("MASK")));

    // PBR lineup views (`Front`, `FrontLeft`, `Top`) render optical assets deterministically
    for lv in [LineupView::Front, LineupView::FrontLeft, LineupView::Top] {
        let items = vec![
            ("seed 0".to_string(), &scene, 0_i64),
            ("seed 1".to_string(), &scene, 1_i64),
        ];
        let img_a =
            render_pbr_labeled_lineup_with_view(&items, None, lv, BakeQuality::Draft, 0.003).unwrap();
        let img_b =
            render_pbr_labeled_lineup_with_view(&items, None, lv, BakeQuality::Draft, 0.003).unwrap();
        assert_eq!(img_a.rgb, img_b.rgb, "PBR optical lineup {lv:?} must be deterministic");
        assert!(img_a.width > 512 && img_a.height >= 512);
    }
}
