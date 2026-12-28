use crate::checks::{apply_glow_unlit_check, apply_toon_view_checks, run_checks};
use crate::gltf::{export_glb_with_atlas, export_glb_with_pbr, export_glb_with_toon, parse_glb};
use crate::glow::{apply_bloom_hdr, GlowSpec};
use crate::material::{BaseMaterial, CoatingKind, MaterialSpec};
use crate::math::{Anchor, Color, Palette, Vec3};
use crate::outline::{
    build_outline_mesh, build_outline_scene, build_split_normal_outline_mesh,
    is_closed_outline_hull, OutlineOverride,
};
use crate::pbr::PbrCameraKind;
use crate::render::{RenderMode, SceneFrame};
use crate::scene::{Asset, Group, Part, SceneNode};
use crate::style::{BakeQuality, StyleKind};
use crate::toon::{
    render_toon_view_with_outlines, shade_toon_pixel, DetailTag, ToonConfig, TOON_CONTRACT_VERSION,
};
use crate::{build_asset_with_options, BuildOptions};

#[test]
fn toon_ramp_bands_shadow_tint_rim_and_metal_specular() {
    let base = Color::parse("#d86048").unwrap().to_linear_rgb();
    let cool_shadow = Color::parse("#284088").unwrap();
    let cfg3 = ToonConfig::new(
        3,
        cool_shadow.clone(),
        0.50,
        0.35,
        0.012,
        Color::parse("#1d1b22").unwrap(),
    )
    .unwrap();
    let cfg2 = ToonConfig::new(
        2,
        cool_shadow.clone(),
        0.50,
        0.0,
        0.012,
        Color::parse("#1d1b22").unwrap(),
    )
    .unwrap();
    let cfg_no_tint = ToonConfig::new(
        3,
        cool_shadow,
        0.0,
        0.0,
        0.012,
        Color::parse("#1d1b22").unwrap(),
    )
    .unwrap();

    // Key light dir is [0.480, 0.720, 0.501] normalized.
    let v = [0.0_f32, 0.0, 1.0];
    let n_lit = [0.480_f32, 0.720, 0.501];
    let n_mid = [0.0_f32, -0.20, 0.980];
    let n_dark = [-0.6_f32, -0.6, -0.529];

    let (c_dark, b_dark) = shade_toon_pixel(base, n_dark, v, false, None, 1.0, &cfg3);
    let (c_mid, b_mid) = shade_toon_pixel(base, n_mid, v, false, None, 1.0, &cfg3);
    let (c_lit, b_lit) = shade_toon_pixel(base, n_lit, v, false, None, 1.0, &cfg3);
    assert_eq!(b_dark, 0);
    assert_eq!(b_mid, 1);
    assert_eq!(b_lit, 2);
    assert!(c_dark[0] < c_mid[0] && c_mid[0] < c_lit[0]);

    // 2-band ramp only outputs bands 0 and 1
    let (_, b2_dark) = shade_toon_pixel(base, n_dark, v, false, None, 1.0, &cfg2);
    let (_, b2_lit) = shade_toon_pixel(base, n_lit, v, false, None, 1.0, &cfg2);
    assert_eq!(b2_dark, 0);
    assert_eq!(b2_lit, 1);

    // Shadow tint shifts shadow toward blue compared to shadow_amount = 0
    let (c_dark_plain, _) = shade_toon_pixel(base, n_dark, v, false, None, 1.0, &cfg_no_tint);
    let blue_ratio_tinted = c_dark[2] / (c_dark[0] + 1e-5);
    let blue_ratio_plain = c_dark_plain[2] / (c_dark_plain[0] + 1e-5);
    assert!(
        blue_ratio_tinted > blue_ratio_plain * 1.4,
        "expected shadow tint to boost blue/red ratio: tinted={blue_ratio_tinted} vs plain={blue_ratio_plain}"
    );

    // Silhouette rim light lifts grazing normal (N·V ~ 0.1) above non-rim
    let n_grazing = [0.99_f32, 0.10, 0.10];
    let (c_rim, _) = shade_toon_pixel(base, n_grazing, v, false, None, 1.0, &cfg3);
    let (c_norim, _) = shade_toon_pixel(base, n_grazing, v, false, None, 1.0, &cfg_no_tint);
    assert!(
        c_rim[0] + c_rim[1] + c_rim[2] > c_norim[0] + c_norim[1] + c_norim[2] + 0.15,
        "expected rim light lift at grazing angle"
    );

    // Hard specular highlight for metallic base at half-vector alignment
    let l_len = (0.480_f32 * 0.480 + 0.720 * 0.720 + 0.501 * 0.501).sqrt();
    let l = [0.480 / l_len, 0.720 / l_len, 0.501 / l_len];
    let h_raw = [l[0] + v[0], l[1] + v[1], l[2] + v[2]];
    let h_len = (h_raw[0] * h_raw[0] + h_raw[1] * h_raw[1] + h_raw[2] * h_raw[2]).sqrt();
    let n_spec = [h_raw[0] / h_len, h_raw[1] / h_len, h_raw[2] / h_len];
    let (c_metal, _) = shade_toon_pixel(base, n_spec, v, true, None, 1.0, &cfg_no_tint);
    let (c_dielec, _) = shade_toon_pixel(base, n_spec, v, false, None, 1.0, &cfg_no_tint);
    assert!(
        c_metal[0] + c_metal[1] + c_metal[2] > c_dielec[0] + c_dielec[1] + c_dielec[2] + 0.3,
        "expected metal specular highlight on half-vector"
    );
}

#[test]
fn cube_outline_hull_is_closed_flipped_unlit_and_gap_free_with_overrides() {
    let cube = Part::new_box(
        0.8,
        0.8,
        0.8,
        Color::parse("#5588cc").unwrap(),
        None,
        Some("cube".into()),
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);

    let pm = cube.build_mesh("cube".into(), "test/cube".into());
    let hull = build_outline_mesh(&pm, 0, 0.02);

    // 1. Watertight closed hull (every directed edge matched at all 8 cube corners)
    assert_eq!(hull.triangles.len(), pm.triangles.len());
    assert!(is_closed_outline_hull(&hull), "cube outline hull must be watertight");

    // 2. Flipped winding: every hull triangle normal points INWARD (opposite original face normal)
    for (orig, out) in pm.triangles.iter().zip(hull.triangles.iter()) {
        assert!(
            orig.normal.dot(out.normal) < -0.99,
            "outline triangle must have flipped winding (dot={})",
            orig.normal.dot(out.normal)
        );
        // Every hull vertex strictly outside original cube bounds
        for v in out.v {
            assert!(
                v.x.abs() > 0.4 + 0.005 || (v.y - 0.4).abs() > 0.4 + 0.005 || v.z.abs() > 0.4 + 0.005
            );
        }
    }

    // 3. No outline gaps in rendered ID pass for welded cube hull, AND outline_gap FIRES for
    //    intentionally split-normal unwelded cube hull!
    let asset = Asset::new("cube_test".into(), vec![SceneNode::Part(cube)], None, None)
        .unwrap()
        .with_style(StyleKind::Toon);
    let (scene, _) = asset.build_scene_mesh_for_style(StyleKind::Toon).unwrap();
    let cfg = ToonConfig::default();
    let frame = SceneFrame::from_scene(&scene, 30.0, 1.12);
    let welded = build_outline_scene(&scene, &cfg);
    let (_, diag_ok) = render_toon_view_with_outlines(
        &scene,
        &welded,
        &cfg,
        frame,
        PbrCameraKind::Perspective {
            azimuth_deg: 35.0,
            elevation_deg: 30.0,
        },
        256,
        256,
        2,
        None,
        &[0.0],
        false,
        true,
    );
    assert_eq!(
        diag_ok.unwrap().outline_gap_pixels[0],
        0,
        "welded cube outline must have zero background gap pixels"
    );

    let broken = vec![build_split_normal_outline_mesh(&scene.meshes[0], 0, 0.03)];
    let (_, diag_bad) = render_toon_view_with_outlines(
        &scene,
        &broken,
        &cfg,
        frame,
        PbrCameraKind::Perspective {
            azimuth_deg: 35.0,
            elevation_deg: 30.0,
        },
        256,
        256,
        2,
        None,
        &[0.0],
        false,
        true,
    );
    let diag_bad = diag_bad.unwrap();
    assert!(
        diag_bad.outline_gap_pixels[0] >= 4,
        "unwelded split-normal cube hull must produce visible corner gap pixels (got {})",
        diag_bad.outline_gap_pixels[0]
    );
    let mut chk = run_checks(&asset, &scene, None);
    apply_toon_view_checks(&mut chk, &scene, &diag_bad);
    assert!(
        chk.warnings
            .iter()
            .any(|w| w.code == "outline_gap" && w.part.as_deref() == Some("cube")),
        "expected outline_gap warning naming 'cube'"
    );

    // 4. Per-part outline override: custom width & disabled (None)
    let p_wide = Part::new_box(0.4, 0.4, 0.4, Color::parse("#cc6644").unwrap(), None, Some("wide".into()))
        .unwrap()
        .with_outline(OutlineOverride::Width(0.03))
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let p_off = Part::new_box(0.3, 0.3, 0.3, Color::parse("#44aa88").unwrap(), None, Some("no_line".into()))
        .unwrap()
        .with_outline(OutlineOverride::Off)
        .place(Anchor::parse("bottom").unwrap(), p_wide.at(Anchor::parse("top").unwrap()));
    let asset_ov = Asset::new(
        "ov_test".into(),
        vec![SceneNode::Part(p_wide), SceneNode::Part(p_off)],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Toon);
    let (sc_ov, _) = asset_ov.build_scene_mesh_for_style(StyleKind::Toon).unwrap();
    let hulls = build_outline_scene(&sc_ov, &cfg);
    assert_eq!(hulls.len(), 1);
    assert_eq!(hulls[0].part_name, "wide");
    assert!((hulls[0].width_m - 0.03).abs() < 1e-12);
}

#[test]
fn glow_bloom_only_above_white_and_deterministic_plus_gltf_extension() {
    // 1. Sub-white pixels produce zero bloom (exact no-op)
    let mut sub_white = vec![[0.95_f32, 0.80, 0.50]; 64 * 64];
    let before = sub_white.clone();
    assert!(!apply_bloom_hdr(&mut sub_white, 64, 64, 0.85));
    assert_eq!(sub_white, before);

    // 2. Super-white center pixel blooms cleanly onto neighbors and is bit-deterministic
    let mut hdr1 = vec![[0.10_f32, 0.10, 0.10]; 64 * 64];
    hdr1[32 * 64 + 32] = [3.0, 2.0, 0.5];
    let mut hdr2 = hdr1.clone();
    assert!(apply_bloom_hdr(&mut hdr1, 64, 64, 0.85));
    assert!(apply_bloom_hdr(&mut hdr2, 64, 64, 0.85));
    assert_eq!(hdr1, hdr2);
    // Neighbor 2 pixels away gained warm R/G bloom, while B (<= 1.0) stayed untouched!
    let nb = hdr1[32 * 64 + 34];
    assert!(nb[0] > 0.11, "expected red bloom on neighbor, got {}", nb[0]);
    assert!(nb[1] > 0.105, "expected green bloom on neighbor, got {}", nb[1]);
    assert!((nb[2] - 0.10).abs() < 1e-6, "sub-white blue channel must not bloom");

    // 3. Glow exports emissiveFactor + KHR_materials_emissive_strength in flat, toon, AND realistic
    let mat_glow = MaterialSpec::new(
        BaseMaterial::GlazedCeramic,
        Some(Color::parse("#ffcc66").unwrap()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
    )
    .unwrap()
    .with_glow(Some(
        GlowSpec::new(Color::parse("#ffcc66").unwrap(), 2.5).unwrap(),
    ));
    let cube = Part::new_box(
        0.5,
        0.5,
        0.5,
        Color::parse("#ffcc66").unwrap(),
        None,
        Some("beacon".into()),
    )
    .unwrap()
    .apply_material(mat_glow)
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);

    for style in [StyleKind::Flat, StyleKind::Toon, StyleKind::Realistic] {
        let asset = Asset::new("glow_box".into(), vec![SceneNode::Part(cube.clone())], None, None)
            .unwrap()
            .with_style(style);
        let art = build_asset_with_options(
            &asset,
            None,
            RenderMode::None,
            None,
            BuildOptions {
                style_override: Some(style),
                quality: BakeQuality::Draft,
                build_seed: 0,
            },
        )
        .unwrap();
        assert!(art.check.ok);
        let (json, _) = parse_glb(art.glb.as_ref().unwrap()).unwrap();
        let exts = json["extensionsUsed"].as_array().expect("extensionsUsed");
        assert!(
            exts.iter()
                .any(|e| e.as_str() == Some("KHR_materials_emissive_strength")),
            "style {:?} missing KHR_materials_emissive_strength in extensionsUsed",
            style
        );
        let mats = json["materials"].as_array().unwrap();
        let glowing = mats
            .iter()
            .find(|m| m.get("emissiveFactor").is_some())
            .expect("expected material with emissiveFactor");
        let ef = glowing["emissiveFactor"].as_array().unwrap();
        assert!(ef[0].as_f64().unwrap() > 0.9);
        assert!(ef[1].as_f64().unwrap() > 0.5);
        assert!(
            (glowing["extensions"]["KHR_materials_emissive_strength"]["emissiveStrength"]
                .as_f64()
                .unwrap()
                - 2.5)
                .abs()
                < 1e-4
        );
    }
}

#[test]
fn detail_tags_omitted_in_toon_kept_in_flat_and_reported() {
    let body = Part::new_box(0.6, 0.6, 0.6, Color::parse("#4477aa").unwrap(), None, Some("body".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let rivet = Part::new_box(0.03, 0.03, 0.03, Color::parse("#d8aa48").unwrap(), None, Some("rivet".into()))
        .unwrap()
        .with_detail_tag(DetailTag::Fine)
        .place(Anchor::parse("back").unwrap(), body.at(Anchor::parse("front").unwrap()));
    let asset = Asset::new(
        "tagged".into(),
        vec![SceneNode::Part(body), SceneNode::Part(rivet)],
        None,
        None,
    )
    .unwrap();

    let flat_art = build_asset_with_options(
        &asset,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Flat),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(flat_art.check.parts.len(), 2);
    assert!(flat_art.check.omitted_parts.is_empty());

    let toon_art = build_asset_with_options(
        &asset,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Toon),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(toon_art.check.parts.len(), 1);
    assert_eq!(toon_art.check.parts[0].name, "body");
    assert_eq!(toon_art.check.omitted_parts.len(), 1);
    assert_eq!(toon_art.check.omitted_parts[0].name, "rivet");
    assert_eq!(toon_art.check.omitted_parts[0].detail, "fine");
    assert_eq!(toon_art.check.omitted_parts[0].style, "toon");
}

#[test]
fn toon_extras_contract_fields_and_unlit_outline_material() {
    let metal_mat = MaterialSpec::new(BaseMaterial::Brass, None, None, None, 0.0, 0.0, 1.0, 0).unwrap();
    let stone_mat = MaterialSpec::new(BaseMaterial::Granite, None, None, None, 0.0, 0.0, 1.0, 0).unwrap();
    let base = Part::new_box(0.6, 0.4, 0.6, stone_mat.preview_color(), None, Some("base".into()))
        .unwrap()
        .apply_material(stone_mat)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let cap = Part::new_cylinder(0.2, 0.2, 16, vec![metal_mat.preview_color()], None, Some("cap".into()))
        .unwrap()
        .apply_material(metal_mat)
        .place(Anchor::parse("bottom").unwrap(), base.at(Anchor::parse("top").unwrap()));

    let cfg = ToonConfig::new(
        2,
        Color::parse("#2e3c5c").unwrap(),
        0.4,
        0.25,
        0.015,
        Color::parse("#121018").unwrap(),
    )
    .unwrap();
    let asset = Asset::new(
        "contract_test".into(),
        vec![SceneNode::Part(base), SceneNode::Part(cap)],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Toon)
    .with_toon(Some(cfg.clone()));

    let (scene, _) = asset.build_scene_mesh_for_style(StyleKind::Toon).unwrap();
    let outlines = build_outline_scene(&scene, &cfg);
    let glb = export_glb_with_toon(&scene, &cfg, &outlines);
    let (json, _) = parse_glb(&glb).unwrap();

    let exts = json["extensionsUsed"].as_array().unwrap();
    assert!(exts.iter().any(|e| e.as_str() == Some("KHR_materials_unlit")));

    let mats = json["materials"].as_array().unwrap();
    let outline_mat = mats
        .iter()
        .find(|m| m["name"].as_str() == Some("toon_outline"))
        .expect("toon_outline material");
    assert!(outline_mat["extensions"].get("KHR_materials_unlit").is_some());
    assert_eq!(outline_mat["extras"]["meshwright"]["toon"]["outline"], true);
    assert_eq!(
        outline_mat["extras"]["meshwright"]["toon"]["version"],
        TOON_CONTRACT_VERSION
    );

    let granite_mat = mats
        .iter()
        .find(|m| m["name"].as_str() == Some("granite"))
        .expect("granite material");
    assert_eq!(granite_mat["pbrMetallicRoughness"]["roughnessFactor"], 1.0);
    assert_eq!(granite_mat["pbrMetallicRoughness"]["metallicFactor"], 0.0);
    let t_ext = &granite_mat["extras"]["meshwright"]["toon"];
    assert_eq!(t_ext["version"], TOON_CONTRACT_VERSION);
    assert_eq!(t_ext["bands"], 2);
    assert_eq!(t_ext["shadow_color"], "#2e3c5c");
    assert!((t_ext["shadow_amount"].as_f64().unwrap() - 0.4).abs() < 1e-4);
    assert!((t_ext["rim"].as_f64().unwrap() - 0.25).abs() < 1e-4);
    assert_eq!(t_ext["outline"], false);
    assert_eq!(t_ext["metal"], false);

    let brass_mat = mats
        .iter()
        .find(|m| m["name"].as_str() == Some("brass"))
        .expect("brass material");
    assert!(brass_mat["pbrMetallicRoughness"]["metallicFactor"].as_f64().unwrap() > 0.5);
    assert_eq!(brass_mat["extras"]["meshwright"]["toon"]["metal"], true);
}

#[test]
fn glow_unlit_and_toon_banding_checks_fire_on_bad_cases() {
    // 1. glow_unlit: glowing cube buried completely inside an opaque outer box
    let outer = Part::new_box(0.8, 0.8, 0.8, Color::parse("#667788").unwrap(), None, Some("shell".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let buried_glow = Part::new_box(0.2, 0.2, 0.2, Color::parse("#ffaa33").unwrap(), None, Some("buried_core".into()))
        .unwrap()
        .with_glow(GlowSpec::new(Color::parse("#ffaa33").unwrap(), 2.0).unwrap())
        .place(Anchor::CENTER, outer.at(Anchor::CENTER));
    let asset_buried = Asset::new(
        "buried_glow".into(),
        vec![SceneNode::Part(outer), SceneNode::Part(buried_glow)],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Toon);
    let art_buried = build_asset_with_options(
        &asset_buried,
        None,
        RenderMode::Sheet,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Toon),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        art_buried
            .check
            .warnings
            .iter()
            .any(|w| w.code == "glow_unlit" && w.part.as_deref() == Some("buried_core")),
        "expected glow_unlit warning for buried_core; warnings={:?}",
        art_buried.check.warnings
    );

    // Also verify apply_glow_unlit_check fires in flat style
    let art_flat = build_asset_with_options(
        &asset_buried,
        None,
        RenderMode::Sheet,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Flat),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        art_flat
            .check
            .warnings
            .iter()
            .any(|w| w.code == "glow_unlit" && w.part.as_deref() == Some("buried_core")),
        "expected glow_unlit in flat style too"
    );
    let _ = apply_glow_unlit_check;

    // 2. toon_banding: thin flat vertical badge flush on the shaded back face so only its single
    //    facing normal is ever visible across all 5 views -> lands in 1 cel band -> warns!
    let housing = Part::new_box(0.8, 0.8, 0.8, Color::parse("#446699").unwrap(), None, Some("housing".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let flat_sticker = Part::new_box(
        0.30,
        0.30,
        0.0004,
        Color::parse("#dddddd").unwrap(),
        None,
        Some("flat_badge".into()),
    )
    .unwrap()
    .with_outline(OutlineOverride::Off)
    .place(Anchor::parse("front").unwrap(), housing.at(Anchor::parse("back").unwrap()));
    let asset_flat_band = Asset::new(
        "flat_band_test".into(),
        vec![SceneNode::Part(housing), SceneNode::Part(flat_sticker)],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Toon);
    let art_band = build_asset_with_options(
        &asset_flat_band,
        None,
        RenderMode::Sheet,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Toon),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        art_band
            .check
            .warnings
            .iter()
            .any(|w| w.code == "toon_banding" && w.part.as_deref() == Some("flat_badge")),
        "expected toon_banding warning for flat_badge; warnings={:?}",
        art_band.check.warnings
    );
}

#[test]
fn flat_and_realistic_non_glow_outputs_remain_deterministic_and_free_of_toon_extras() {
    let pal = Palette::new(
        None,
        vec![
            ("wood".into(), "#8c6239".into()),
            ("red".into(), "#a63a2e".into()),
        ],
    )
    .unwrap();
    let mat_wood = MaterialSpec::new(
        BaseMaterial::Oak,
        Some(pal.get("wood").unwrap().clone()),
        None,
        None,
        0.2,
        0.2,
        1.0,
        0,
    )
    .unwrap();
    let mat_paint = MaterialSpec::new(
        BaseMaterial::Steel,
        None,
        Some(CoatingKind::Paint),
        Some(pal.get("red").unwrap().clone()),
        0.3,
        0.1,
        1.0,
        0,
    )
    .unwrap();

    let base = Part::new_box(0.6, 0.4, 0.4, mat_wood.preview_color(), None, Some("base".into()))
        .unwrap()
        .apply_material(mat_wood)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let lid = Part::new_box(0.5, 0.2, 0.35, mat_paint.preview_color(), None, Some("lid".into()))
        .unwrap()
        .apply_material(mat_paint)
        .place(Anchor::parse("bottom").unwrap(), base.at(Anchor::parse("top").unwrap()));
    let grp = Group::new("chest".into(), vec![SceneNode::Part(base), SceneNode::Part(lid)]).unwrap();

    // Flat: no extensionsUsed, no toon extras, byte-identical across repeated runs
    let a_flat = Asset::new("plain_flat".into(), vec![SceneNode::Group(grp.clone())], None, Some(pal.clone()))
        .unwrap()
        .with_style(StyleKind::Flat);
    let f1 = build_asset_with_options(&a_flat, None, RenderMode::Sheet, None, BuildOptions::default()).unwrap();
    let f2 = build_asset_with_options(&a_flat, None, RenderMode::Sheet, None, BuildOptions::default()).unwrap();
    assert_eq!(f1.glb, f2.glb);
    assert_eq!(f1.png, f2.png);
    assert_eq!(f1.sheet_png, f2.sheet_png);
    let (fj, _) = parse_glb(f1.glb.as_ref().unwrap()).unwrap();
    assert!(fj.get("extensionsUsed").is_none());
    for m in fj["materials"].as_array().unwrap() {
        assert!(m.get("extras").is_none());
        assert!(m.get("emissiveFactor").is_none());
    }
    let _ = (export_glb_with_atlas, export_glb_with_pbr);

    // Realistic: single shared PBR material, no extensionsUsed, byte-identical across runs
    let a_real = Asset::new("plain_real".into(), vec![SceneNode::Group(grp)], None, Some(pal))
        .unwrap()
        .with_style(StyleKind::Realistic);
    let r_opts = BuildOptions {
        style_override: Some(StyleKind::Realistic),
        quality: BakeQuality::Draft,
        build_seed: 0,
    };
    let r1 = build_asset_with_options(&a_real, None, RenderMode::View, None, r_opts).unwrap();
    let r2 = build_asset_with_options(&a_real, None, RenderMode::View, None, r_opts).unwrap();
    assert_eq!(r1.glb, r2.glb);
    assert_eq!(r1.png, r2.png);
    let (rj, _) = parse_glb(r1.glb.as_ref().unwrap()).unwrap();
    assert!(rj.get("extensionsUsed").is_none());
    assert_eq!(rj["materials"].as_array().unwrap().len(), 1);
    assert!(rj["materials"][0].get("emissiveFactor").is_none());
}

#[test]
fn smooth_tapered_lathe_has_no_ring_outlines_in_toon_and_no_uv_stretch_in_realistic() {
    use crate::pbr::PbrCameraKind;
    use crate::render::SceneFrame;
    use crate::toon::render_toon_view_with_outlines;

    let profile = vec![
        (0.15, 0.00),
        (0.13, 0.06),
        (0.10, 0.12),
        (0.07, 0.18),
        (0.035, 0.24),
        (0.0, 0.28),
    ];
    let mat = MaterialSpec::new(
        BaseMaterial::Steel,
        None,
        Some(CoatingKind::Paint),
        Some(Color::parse("#d63e34").unwrap()),
        0.2,
        0.1,
        1.0,
        0,
    )
    .unwrap();
    let cone = Part::new_lathe(profile, 24, vec![mat.preview_color()], None, Some("smooth_cone".into()))
        .unwrap()
        .apply_material(mat)
        .smooth(40.0)
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let asset = Asset::new("cone_test".into(), vec![SceneNode::Part(cone)], None, None)
        .unwrap()
        .with_style(StyleKind::Toon);

    // 1. In toon style, front and top views must have zero dark ink pixels across the cone interior
    //    (only around the outer silhouette — never along smooth lathe rings).
    let (scene_toon, _) = asset.build_scene_mesh_for_style(StyleKind::Toon).unwrap();
    let cfg = ToonConfig::default();
    let outlines = build_outline_scene(&scene_toon, &cfg);
    let frame = SceneFrame::from_scene(&scene_toon, 30.0, 1.12);
    let (img_front, _) = render_toon_view_with_outlines(
        &scene_toon,
        &outlines,
        &cfg,
        frame,
        PbrCameraKind::OrthoFront,
        256,
        256,
        1,
        None,
        &[0.0],
        false,
        false,
    );
    // Walk down the exact vertical centreline of the cone (x = 128) inside its interior:
    // every red pixel on the cone interior should have R > 90 (no horizontal dark ring cuts).
    let mut red_rows = Vec::new();
    for y in 0..256 {
        let p = (y * 256 + 128) * 3;
        let (r, g, b) = (img_front.rgb[p], img_front.rgb[p + 1], img_front.rgb[p + 2]);
        if r > g + 35 && r > b + 35 {
            red_rows.push(y);
        }
    }
    assert!(red_rows.len() > 80, "expected tall red cone interior, got {} rows", red_rows.len());
    // Interior must be one contiguous vertical span with zero dark ring gaps!
    let span = red_rows.last().unwrap() - red_rows.first().unwrap() + 1;
    assert_eq!(
        span,
        red_rows.len(),
        "found dark outline ring interrupting smooth lathe cone interior (span={span}, red={})",
        red_rows.len()
    );

    // 2. In realistic style, conical sector unwrap prevents uv_stretch warnings on the single cone.
    let art_real = build_asset_with_options(
        &asset,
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
    assert!(
        !art_real.check.warnings.iter().any(|w| w.code == "uv_stretch"),
        "expected zero uv_stretch warnings on smooth tapered cone; warnings={:?}",
        art_real.check.warnings
    );
}

#[test]
fn soft_cover_and_cover_shells_integrate_with_toon_bands_outlines_and_glb() {
    use crate::cover::{part_cover_ex, CoverOutcome};
    use crate::math::Direction;
    use crate::pbr::PbrCameraKind;
    use crate::render::SceneFrame;
    use crate::toon::{part_triangle_toon_vertex_colors, render_toon_view_with_outlines};

    let wood = MaterialSpec::new(BaseMaterial::Oak, None, None, None, 0.2, 0.1, 1.0, 0).unwrap();
    let snow = Color::parse("#eef3f8").unwrap();
    let roof = Part::new_box(1.2, 0.12, 0.9, wood.preview_color(), None, Some("roof".into()))
        .unwrap()
        .apply_material(wood.clone())
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.8, 0.0));
    let sheltered_bench =
        Part::new_box(0.7, 0.35, 0.35, wood.preview_color(), None, Some("bench".into()))
            .unwrap()
            .apply_material(wood.clone())
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let exposed_crate =
        Part::new_box(0.5, 0.45, 0.5, wood.preview_color(), None, Some("crate".into()))
            .unwrap()
            .apply_material(wood)
            .place(Anchor::parse("bottom").unwrap(), Vec3::new(1.1, 0.0, 0.0));

    let roof_cov = match part_cover_ex(
        &roof,
        snow.clone(),
        Direction::Up,
        35.0,
        1.0,
        0.2,
        0.04,
        0.2,
        true,
        Some(0),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Group(g) => SceneNode::Group(g),
        CoverOutcome::Part(p) => SceneNode::Part(p),
    };
    let bench_cov = match part_cover_ex(
        &sheltered_bench,
        snow.clone(),
        Direction::Up,
        35.0,
        1.0,
        0.25,
        0.0,
        0.2,
        true,
        Some(0),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Part(p) => SceneNode::Part(p),
        CoverOutcome::Group(g) => SceneNode::Group(g),
    };
    let crate_cov = match part_cover_ex(
        &exposed_crate,
        snow,
        Direction::Up,
        35.0,
        1.0,
        0.25,
        0.0,
        0.2,
        true,
        Some(0),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Part(p) => SceneNode::Part(p),
        CoverOutcome::Group(g) => SceneNode::Group(g),
    };

    let asset = Asset::new(
        "toon_snow_test".into(),
        vec![roof_cov, bench_cov, crate_cov],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Toon);

    let (scene, _) = asset.build_scene_mesh_for_style(StyleKind::Toon).unwrap();
    let shell_idx = scene
        .meshes
        .iter()
        .position(|m| m.name == "roof_cover")
        .expect("cover shell must exist in toon style");
    assert!(scene.meshes[shell_idx].cover_shell_meta.is_some());

    // Cover shell gets an inverted-hull outline in toon style
    let cfg = ToonConfig::default();
    let outlines = build_outline_scene(&scene, &cfg);
    assert!(
        outlines.iter().any(|o| o.part_name == "roof_cover" && !o.triangles.is_empty()),
        "cover shell must receive a toon outline hull"
    );

    // Exposed crate has soft cover vertex colours blended from layered wood -> snow,
    // while sheltered bench under the roof remains uncovered.
    let crate_pm = scene.meshes.iter().find(|m| m.name == "crate").unwrap();
    let bench_pm = scene.meshes.iter().find(|m| m.name == "bench").unwrap();
    assert!(
        (0..crate_pm.triangles.len()).any(|ti| part_triangle_toon_vertex_colors(crate_pm, ti).is_some()),
        "exposed soft-covered crate must produce toon vertex colours"
    );
    assert!(
        (0..bench_pm.triangles.len()).all(|ti| part_triangle_toon_vertex_colors(bench_pm, ti).is_none()),
        "sheltered bench under roof must stay uncovered in toon style"
    );

    // Full toon build exports COLOR_0 + toon extras + cover_shells report and renders snow pixels cleanly
    let art = build_asset_with_options(
        &asset,
        None,
        RenderMode::View,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Toon),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(art.check.cover_shells.is_some());
    let (gltf_json, _) = parse_glb(art.glb.as_ref().unwrap()).unwrap();
    let has_toon_vc = gltf_json["materials"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["name"] == "toon_vertex_color" && m["extras"]["meshwright"]["toon"]["version"] == 1);
    assert!(has_toon_vc, "soft-covered toon GLB must export toon_vertex_color material with toon extras");

    // Verify top view renders bright cool-white snow pixels on the roof shell & crate top
    let frame = SceneFrame::from_scene(&scene, 30.0, 1.12);
    let (top_img, _) = render_toon_view_with_outlines(
        &scene,
        &outlines,
        &cfg,
        frame,
        PbrCameraKind::OrthoTop,
        256,
        256,
        1,
        None,
        &[0.0],
        false,
        false,
    );
    let bright_snow_px = top_img
        .rgb
        .chunks_exact(3)
        .filter(|c| c[0] > 215 && c[1] > 220 && c[2] > 225)
        .count();
    assert!(bright_snow_px > 400, "expected bright cel-shaded snow pixels in top view, got {bright_snow_px}");
}

#[test]
fn toon_lineup_views_and_rig_report_work_across_front_front_left_and_top() {
    use crate::render::LineupView;
    use crate::rig::{Bone, Skeleton};
    use crate::toon::render_toon_labeled_lineup_with_view;

    let make_asset = |h: f64| {
        let skel = Skeleton::new(
            "rig".into(),
            vec![
                Bone::new("root".into(), Vec3::new(0.0, 0.2, 0.0), Vec3::new(0.0, 0.6, 0.0), None)
                    .unwrap(),
                Bone::new(
                    "head".into(),
                    Vec3::new(0.0, 0.6, 0.0),
                    Vec3::new(0.0, h, 0.0),
                    Some("root".into()),
                )
                .unwrap(),
            ],
            None,
        )
        .unwrap();
        let body = Part::new_box(0.4, h, 0.4, Color::parse("#4488cc").unwrap(), None, Some("body".into()))
            .unwrap()
            .on_bone("root".into())
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        Asset::new(
            "toon_rig".into(),
            vec![SceneNode::Skeleton(skel), SceneNode::Part(body)],
            None,
            None,
        )
        .unwrap()
        .with_style(StyleKind::Toon)
    };

    let a0 = make_asset(0.8);
    let a1 = make_asset(1.1);
    let art = build_asset_with_options(
        &a0,
        None,
        RenderMode::Sheet,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Toon),
            ..Default::default()
        },
    )
    .unwrap();
    let rig = art.check.rig.as_ref().expect("rigged toon asset must include report['rig']");
    assert_eq!(rig.skeletons[0].bones.len(), 2);
    assert!(art.sheet_png.is_some());

    let (s0, _) = a0.build_scene_mesh_for_style(StyleKind::Toon).unwrap();
    let (s1, _) = a1.build_scene_mesh_for_style(StyleKind::Toon).unwrap();
    let items = vec![("seed 0".to_string(), &s0), ("seed 1".to_string(), &s1)];
    for view in [LineupView::Front, LineupView::FrontLeft, LineupView::Top] {
        let img = render_toon_labeled_lineup_with_view(&items, None, view).unwrap();
        assert_eq!(img.width, 1024);
        assert_eq!(img.height, 556);
        // Dark outline ink pixels must appear in every toon lineup view
        let ink_px = img
            .rgb
            .chunks_exact(3)
            .filter(|c| c[0] < 45 && c[1] < 45 && c[2] < 55)
            .count();
        assert!(ink_px > 50, "expected toon outline pixels in lineup view {view:?}, got {ink_px}");
    }
}

#[test]
fn toon_glass_liquid_and_cutout_keep_see_through_readability_and_open_holes() {
    use crate::pbr::PbrCameraKind;
    use crate::render::SceneFrame;
    use crate::toon::render_toon_view_with_outlines;
    use crate::transparent::CutoutPattern;

    // 1. Glass bottle + ruby liquid inside + bright solid backing behind a cutout="holes" panel.
    let glass_mat = MaterialSpec::new_ex(
        BaseMaterial::Glass,
        Some(Color::parse("#cce8f4").unwrap()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
        Some(0.90),
        None,
    )
    .unwrap();
    let liquid_mat = MaterialSpec::new_ex(
        BaseMaterial::Liquid,
        Some(Color::parse("#cc2233").unwrap()),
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
    let cutout_mat = MaterialSpec::new_ex(
        BaseMaterial::Brass,
        None,
        None,
        None,
        0.1,
        0.0,
        2.5,
        0,
        None,
        Some(CutoutPattern::Grille),
    )
    .unwrap();
    let green_mat = MaterialSpec::new(
        BaseMaterial::GlazedCeramic,
        Some(Color::parse("#22cc55").unwrap()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
    )
    .unwrap();

    // Glass bottle shell around ruby liquid (left side)
    let bottle = Part::new_cylinder(0.14, 0.42, 20, vec![glass_mat.preview_color()], None, Some("glass_jar".into()))
        .unwrap()
        .apply_material(glass_mat)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.30, 0.0, 0.0));
    let liquid = Part::new_cylinder(0.10, 0.28, 20, vec![liquid_mat.preview_color()], None, Some("ruby_liquid".into()))
        .unwrap()
        .apply_material(liquid_mat)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.30, 0.04, 0.0));

    // Cutout brass grille panel in front of a bright green backing block (right side)
    let grille = Part::new_box(0.40, 0.40, 0.010, cutout_mat.preview_color(), None, Some("brass_grille".into()))
        .unwrap()
        .apply_material(cutout_mat)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.30, 0.0, 0.12));
    let green_back = Part::new_box(0.34, 0.34, 0.04, green_mat.preview_color(), None, Some("green_back".into()))
        .unwrap()
        .apply_material(green_mat)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.30, 0.03, -0.05));

    let asset = Asset::new(
        "toon_optics_test".into(),
        vec![
            SceneNode::Part(bottle),
            SceneNode::Part(liquid),
            SceneNode::Part(grille),
            SceneNode::Part(green_back),
        ],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Toon);

    let (scene, _) = asset.build_scene_mesh_for_style(StyleKind::Toon).unwrap();
    let cfg = ToonConfig::default();
    let outlines = build_outline_scene(&scene, &cfg);
    assert!(
        outlines.iter().any(|o| o.part_name == "glass_jar" && !o.triangles.is_empty()),
        "glass jar must get an outline hull in toon style"
    );
    assert!(
        outlines.iter().any(|o| o.part_name == "brass_grille" && !o.triangles.is_empty()),
        "cutout grille must get an outline hull in toon style"
    );

    // Front orthographic render:
    // - Ruby liquid MUST remain visible (red pixels) THROUGH the outlined glass jar (outline must not fill jar interior).
    // - Bright green backing MUST remain visible (green pixels) THROUGH the grille holes (outline must stay out of holes).
    let frame = SceneFrame::from_scene(&scene, 30.0, 1.12);
    let (front_img, _) = render_toon_view_with_outlines(
        &scene,
        &outlines,
        &cfg,
        frame,
        PbrCameraKind::OrthoFront,
        320,
        320,
        1,
        None,
        &[0.0],
        false,
        false,
    );
    let mut red_liquid_px = 0_usize;
    let mut green_hole_px = 0_usize;
    let mut ink_px = 0_usize;
    for rgb in front_img.rgb.chunks_exact(3) {
        let (r, g, b) = (rgb[0] as i32, rgb[1] as i32, rgb[2] as i32);
        if r > 120 && r > g + 40 && r > b + 30 {
            red_liquid_px += 1;
        }
        if g > 110 && g > r + 35 && g > b + 25 {
            green_hole_px += 1;
        }
        if r < 45 && g < 45 && b < 55 {
            ink_px += 1;
        }
    }
    assert!(
        red_liquid_px > 200,
        "expected ruby liquid readable through toon glass jar, got only {red_liquid_px} red px"
    );
    assert!(
        green_hole_px > 150,
        "expected green backing readable through toon cutout grille holes (outline kept out of holes), got only {green_hole_px} green px"
    );
    assert!(ink_px > 100, "expected visible toon outlines on glass and grille, got {ink_px}");

    // Exported toon GLB must include BLEND + transmission for glass/liquid and MASK + alpha-masked outline for cutout
    let art = build_asset_with_options(
        &asset,
        None,
        RenderMode::View,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Toon),
            ..Default::default()
        },
    )
    .unwrap();
    let (gj, _) = parse_glb(art.glb.as_ref().unwrap()).unwrap();
    let mats = gj["materials"].as_array().unwrap();
    assert!(
        mats.iter().any(|m| m["alphaMode"] == "BLEND" && m["extras"]["meshwright"]["toon"]["version"] == 1),
        "expected BLEND toon glass/liquid material in GLB"
    );
    assert!(
        mats.iter().any(|m| m["alphaMode"] == "MASK" && m["doubleSided"] == true && m["extras"]["meshwright"]["toon"]["outline"] == false),
        "expected MASK doubleSided cutout surface material in toon GLB"
    );
    assert!(
        mats.iter().any(|m| m["alphaMode"] == "MASK" && m["extras"]["meshwright"]["toon"]["outline"] == true),
        "expected MASK cutout outline material in toon GLB so outline stays out of holes"
    );
}

#[test]
fn toon_blacking_deposits_mortarless_brick_and_glow_work_cleanly() {
    use crate::deposits::{DepositSpec, DepositTarget};
    use crate::material::CoatingKind;
    use crate::toon::{part_triangle_is_metal, part_triangle_toon_base_linear};

    let blacked_low_wear = MaterialSpec::new(
        BaseMaterial::CastIron,
        None,
        Some(CoatingKind::Blacking),
        None,
        0.10,
        0.0,
        1.0,
        0,
    )
    .unwrap()
    .with_glow(Some(GlowSpec::new(Color::parse("#ffaa33").unwrap(), 2.4).unwrap()));

    let blacked_high_wear = MaterialSpec::new(
        BaseMaterial::CastIron,
        None,
        Some(CoatingKind::Blacking),
        None,
        0.55,
        0.0,
        1.0,
        0,
    )
    .unwrap();

    let brick_mortarless = MaterialSpec::new(
        BaseMaterial::Brick,
        None,
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
    )
    .unwrap()
    .with_mortar(false);

    let brick_wall = MaterialSpec::new(
        BaseMaterial::Brick,
        None,
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
    )
    .unwrap()
    .with_mortar(true);

    let door = Part::new_box(
        0.22,
        0.22,
        0.06,
        blacked_low_wear.preview_color(),
        None,
        Some("blacked_glow_door".into()),
    )
    .unwrap()
    .apply_material(blacked_low_wear.clone())
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.32, 0.0, 0.08));

    let dep_soot = DepositSpec::new(
        DepositTarget::from_part(&door),
        CoatingKind::Soot,
        0.28,
        1.0,
        0.35,
    )
    .unwrap();

    let wall_mat = MaterialSpec::new(
        BaseMaterial::Plaster,
        Some(Color::parse("#ece6da").unwrap()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
    )
    .unwrap()
    .with_deposits(vec![dep_soot.clone()]);

    let glow_dep_mat = MaterialSpec::new(
        BaseMaterial::Plaster,
        Some(Color::parse("#f0eadc").unwrap()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
    )
    .unwrap()
    .with_deposits(vec![dep_soot])
    .with_glow(Some(GlowSpec::new(Color::parse("#ffcf55").unwrap(), 2.2).unwrap()));

    let wall = Part::new_box(1.10, 0.70, 0.06, wall_mat.preview_color(), None, Some("soot_wall".into()))
        .unwrap()
        .apply_material(wall_mat)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.0, 0.0));

    let worn_plate = Part::new_box(
        0.20,
        0.20,
        0.06,
        blacked_high_wear.preview_color(),
        None,
        Some("worn_blacked".into()),
    )
    .unwrap()
    .apply_material(blacked_high_wear)
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.32, 0.0, 0.08));

    let brick_a = Part::new_box(
        0.18,
        0.10,
        0.08,
        brick_mortarless.preview_color(),
        None,
        Some("brick_single".into()),
    )
    .unwrap()
    .apply_material(brick_mortarless)
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.0, 0.14));

    let brick_b = Part::new_box(
        0.18,
        0.10,
        0.08,
        brick_wall.preview_color(),
        None,
        Some("brick_wall".into()),
    )
    .unwrap()
    .apply_material(brick_wall)
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.22, 0.0, 0.14));

    let glow_dep_tile = Part::new_box(
        0.16,
        0.16,
        0.04,
        glow_dep_mat.preview_color(),
        None,
        Some("glow_deposited".into()),
    )
    .unwrap()
    .apply_material(glow_dep_mat)
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.32, 0.24, 0.07));

    let asset = Asset::new(
        "toon_8b_test".into(),
        vec![
            SceneNode::Part(wall),
            SceneNode::Part(door),
            SceneNode::Part(worn_plate),
            SceneNode::Part(brick_a),
            SceneNode::Part(brick_b),
            SceneNode::Part(glow_dep_tile),
        ],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Toon);

    // Inspect toon material helpers directly
    let (raw_scene, _) = asset.build_scene_mesh_for_style(StyleKind::Toon).unwrap();
    let door_pm = raw_scene.meshes.iter().find(|m| m.name == "blacked_glow_door").unwrap();
    let worn_pm = raw_scene.meshes.iter().find(|m| m.name == "worn_blacked").unwrap();
    let b_single_pm = raw_scene.meshes.iter().find(|m| m.name == "brick_single").unwrap();
    let b_wall_pm = raw_scene.meshes.iter().find(|m| m.name == "brick_wall").unwrap();

    assert!(!part_triangle_is_metal(door_pm, 0), "fresh blacking should read as flat dark film, not bare steel");
    assert!(part_triangle_is_metal(worn_pm, 0), "worn blacking (wear=0.55) should catch metallic cartoon glint");
    let b_single_c = part_triangle_toon_base_linear(b_single_pm, 0);
    let b_wall_c = part_triangle_toon_base_linear(b_wall_pm, 0);
    assert!(
        b_wall_c[0] > b_single_c[0] && b_wall_c[1] > b_single_c[1],
        "mortar=True brick wall should carry subtle warm mortar lift over pure mortar=False clay brick"
    );

    // Full toon build: deposits applied as flat toon COLOR_0 bands + glow preserved on both blacked & deposited parts
    let art = build_asset_with_options(
        &asset,
        None,
        RenderMode::View,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Toon),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(art.check.ok);
    assert!(art.bake_stages_ms.is_empty(), "toon style must not bake PBR stages");

    let (gj, _) = parse_glb(art.glb.as_ref().unwrap()).unwrap();
    let mats = gj["materials"].as_array().unwrap();
    let exts = gj["extensionsUsed"].as_array().unwrap();
    assert!(exts.iter().any(|e| e == "KHR_materials_emissive_strength"));
    assert!(
        mats.iter().any(|m| m["name"] == "toon_vertex_color" && m["extras"]["meshwright"]["toon"]["version"] == 1),
        "expected toon_vertex_color material from mw.near deposit bands in toon GLB"
    );
    let glowing_mats: Vec<&serde_json::Value> = mats
        .iter()
        .filter(|m| {
            m.get("extensions")
                .and_then(|e| e.get("KHR_materials_emissive_strength"))
                .is_some()
        })
        .collect();
    assert!(
        glowing_mats.len() >= 2,
        "expected emissive glow on BOTH blacked_glow_door and glow_deposited parts, found {}",
        glowing_mats.len()
    );

    // Also verify flat-style GLB preserves glow on deposited vertex-coloured parts!
    let flat_art = build_asset_with_options(
        &asset,
        None,
        RenderMode::View,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Flat),
            ..Default::default()
        },
    )
    .unwrap();
    let (fgj, _) = parse_glb(flat_art.glb.as_ref().unwrap()).unwrap();
    let fmats = fgj["materials"].as_array().unwrap();
    assert!(
        fmats.iter().any(|m| {
            m["name"] == "vertex_color"
                && m.get("extensions")
                    .and_then(|e| e.get("KHR_materials_emissive_strength"))
                    .is_some()
        }),
        "flat GLB must preserve emissive glow on deposited vertex-color parts"
    );
}
