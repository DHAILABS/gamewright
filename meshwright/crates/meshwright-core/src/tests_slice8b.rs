use crate::bake::bake_pbr_texture_set_with_timings;
use crate::checks::run_checks;
use crate::deposits::{DepositSpec, DepositTarget};
use crate::material::{
    compose_material_texel, sample_base_material_ex, BaseMaterial, CoatingKind, MaterialSpec,
    TexelMasks,
};
use crate::math::{Anchor, Color, Vec3};
use crate::pbr::eval_studio_env;
use crate::render::RenderMode;
use crate::scene::{Asset, Part, SceneNode, Socket};
use crate::style::{BakeQuality, StyleKind};
use crate::{build_asset, build_asset_with_options, BuildOptions};

#[test]
fn blacking_coating_wears_through_on_edges_and_all_7_coatings_work() {
    assert_eq!(CoatingKind::ALL_COATINGS.len(), 8);
    assert!(CoatingKind::ALL_COATINGS.contains(&CoatingKind::Blacking));
    assert!(CoatingKind::ALL_COATINGS.contains(&CoatingKind::Lacquer));
    assert_eq!(CoatingKind::parse("blacking").unwrap(), CoatingKind::Blacking);
    assert_eq!(CoatingKind::parse("lacquer").unwrap(), CoatingKind::Lacquer);

    let masks_flat = TexelMasks {
        ao: 0.95,
        edge_wear: 0.0,
        cavity: 0.0,
        height_m: 0.5,
        asset_height_m: 1.0,
        up_facing: 0.5,
    };
    let masks_edge = TexelMasks {
        edge_wear: 0.96,
        ..masks_flat
    };

    let mat = MaterialSpec::new(
        BaseMaterial::CastIron,
        None,
        Some(CoatingKind::Blacking),
        Some(Color::parse("#3a3734").unwrap()),
        0.50,
        0.0,
        1.0,
        7,
    )
    .unwrap();

    let flat_s = compose_material_texel(&mat, 0.25, 0.35, [0.1, 0.5, 0.2], false, 2.0, None, masks_flat);
    let edge_s = compose_material_texel(&mat, 0.25, 0.35, [0.1, 0.5, 0.2], false, 2.0, None, masks_edge);

    assert!(
        flat_s.metalness < 0.35,
        "intact blacking film on flat face should have low metalness (got {})",
        flat_s.metalness
    );
    assert!(
        (0.30..=0.68).contains(&flat_s.roughness),
        "intact blacking film should have medium roughness (got {})",
        flat_s.roughness
    );
    assert!(
        edge_s.metalness > 0.70,
        "worn blacking on convex edge must wear through to metallic base (got {})",
        edge_s.metalness
    );
    assert!(
        edge_s.base_color[0] > flat_s.base_color[0] * 1.5,
        "exposed bare iron on worn edge should be brighter than dark blacking film"
    );

    // Baked 3D box check: convex edges have much higher metalness than face center
    let box_part = Part::new_box(0.40, 0.40, 0.40, Color::parse("#3a3734").unwrap(), None, Some("stove_box".into()))
        .unwrap()
        .apply_material(mat)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let asset = Asset::new("blacked_box".into(), vec![SceneNode::Part(box_part)], Some(100), None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let scene = asset.build_scene_mesh();
    let (pbr, _, stages) = bake_pbr_texture_set_with_timings(&scene, BakeQuality::Draft, 0.003, 0).unwrap();
    assert!(stages.iter().any(|(k, _)| k == "atlas"));
    assert!(stages.iter().any(|(k, _)| k == "masks"));
    assert!(stages.iter().any(|(k, _)| k == "compose"));
    assert!(stages.iter().any(|(k, _)| k == "encode"));

    let s = pbr.size as usize;
    let mut edge_m = Vec::new();
    let mut center_m = Vec::new();
    for (ti, tri) in scene.meshes[0].triangles.iter().enumerate() {
        if tri.normal.z < 0.9 {
            continue;
        }
        let uvs = pbr.layout.atlas_uvs[0][ti];
        for i in 0..=20 {
            for j in 0..=(20 - i) {
                let a = i as f64 / 20.0;
                let b = j as f64 / 20.0;
                let c = 1.0 - a - b;
                let wp = Vec3::new(
                    tri.v[0].x * a + tri.v[1].x * b + tri.v[2].x * c,
                    tri.v[0].y * a + tri.v[1].y * b + tri.v[2].y * c,
                    tri.v[0].z * a + tri.v[1].z * b + tri.v[2].z * c,
                );
                let u = uvs[0][0] * a + uvs[1][0] * b + uvs[2][0] * c;
                let v = uvs[0][1] * a + uvs[1][1] * b + uvs[2][1] * c;
                let px = ((u * s as f64).floor() as usize).min(s - 1);
                let py = ((v * s as f64).floor() as usize).min(s - 1);
                let metal = pbr.orm_rgb[(py * s + px) * 3 + 2] as f64 / 255.0;
                if wp.x.abs() < 0.08 && (wp.y - 0.20).abs() < 0.08 {
                    center_m.push(metal);
                } else if (0.20 - wp.x.abs()) < 0.004 || (0.20 - (wp.y - 0.20).abs()) < 0.004 {
                    edge_m.push(metal);
                }
            }
        }
    }
    let mean = |xs: &[f64]| xs.iter().sum::<f64>() / xs.len().max(1) as f64;
    assert!(!edge_m.is_empty() && !center_m.is_empty());
    assert!(
        mean(&edge_m) > mean(&center_m) + 0.30,
        "baked blacking edge metalness ({:.3}) should exceed flat center ({:.3})",
        mean(&edge_m),
        mean(&center_m)
    );
}

#[test]
fn dark_tint_on_metal_base_becomes_blacking_and_stays_metallic_underneath() {
    // 1. Dark stove-iron tint (#3a3734) on cast_iron promotes automatically to blacking:
    //    no metal_tint warning, emits metal_tint_blacking info note, stays metallic on worn edges!
    let dark_iron = MaterialSpec::new(
        BaseMaterial::CastIron,
        Some(Color::parse("#3a3734").unwrap()),
        None,
        None,
        0.55,
        0.0,
        1.0,
        3,
    )
    .unwrap();
    assert!(dark_iron.auto_blacking_color().is_some());
    assert!(!dark_iron.should_warn_metal_tint());

    let p = Part::new_box(0.3, 0.3, 0.3, Color::parse("#3a3734").unwrap(), None, Some("iron_plate".into()))
        .unwrap()
        .apply_material(dark_iron.clone())
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let asset = Asset::new("auto_black".into(), vec![SceneNode::Part(p)], Some(100), None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let chk = run_checks(&asset, &asset.build_scene_mesh(), None);
    assert!(
        !chk.warnings.iter().any(|w| w.code == "metal_tint"),
        "stove-iron tint #3a3734 should promote to blacking instead of warning: {:?}",
        chk.warnings
    );
    let note = chk
        .notes
        .iter()
        .find(|n| n.code == "metal_tint_blacking")
        .expect("expected metal_tint_blacking info note");
    assert_eq!(note.part.as_deref(), Some("iron_plate"));

    let masks_flat = TexelMasks {
        ao: 0.95,
        edge_wear: 0.0,
        cavity: 0.0,
        height_m: 0.2,
        asset_height_m: 0.3,
        up_facing: 0.5,
    };
    let masks_edge = TexelMasks {
        edge_wear: 0.95,
        ..masks_flat
    };
    let s_flat = compose_material_texel(&dark_iron, 0.2, 0.2, [0.05, 0.2, 0.15], false, 2.0, None, masks_flat);
    let s_edge = compose_material_texel(&dark_iron, 0.2, 0.2, [0.05, 0.2, 0.15], false, 2.0, None, masks_edge);
    assert!(s_flat.metalness < 0.35, "flat face should be darkened blacking film");
    assert!(
        s_edge.metalness > 0.70,
        "promoted dark tint must stay metallic underneath on worn edges (got {})",
        s_edge.metalness
    );

    // 2. Dark tint + crevice deposit (rust) ALSO promotes cleanly with no warning
    let dark_iron_rust = MaterialSpec::new(
        BaseMaterial::CastIron,
        Some(Color::parse("#3a3734").unwrap()),
        Some(CoatingKind::Rust),
        None,
        0.50,
        0.2,
        1.0,
        5,
    )
    .unwrap();
    assert!(dark_iron_rust.auto_blacking_color().is_some());
    assert!(!dark_iron_rust.should_warn_metal_tint());

    // 3. Dielectric-looking cases (near-black #050505 or dark tint with conflicting film coating)
    //    warn with metal_tint and name `coating="blacking"` in the message!
    let conflicting = MaterialSpec::new(
        BaseMaterial::Steel,
        Some(Color::parse("#2e2e2e").unwrap()),
        Some(CoatingKind::Paint),
        Some(Color::parse("#9e2b24").unwrap()),
        0.4,
        0.0,
        1.0,
        0,
    )
    .unwrap();
    assert!(conflicting.should_warn_metal_tint());
    let p_bad = Part::new_box(0.2, 0.2, 0.2, Color::parse("#9e2b24").unwrap(), None, Some("bad_panel".into()))
        .unwrap()
        .apply_material(conflicting)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let a_bad = Asset::new("bad_coat".into(), vec![SceneNode::Part(p_bad)], Some(100), None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let chk_bad = run_checks(&a_bad, &a_bad.build_scene_mesh(), None);
    let w = chk_bad
        .warnings
        .iter()
        .find(|w| w.code == "metal_tint")
        .expect("expected metal_tint warning for conflicting film + dark tint");
    assert!(
        w.message.contains("blacking"),
        "metal_tint message should name coating=\"blacking\": {}",
        w.message
    );
}

#[test]
fn near_deposits_place_soot_within_radius_and_above_and_nowhere_else_in_both_styles() {
    // Wall 1.0 m wide x 0.8 m tall x 0.1 m deep; small target door box centered at (0, 0.25, 0.05)
    let door = Part::new_box(0.12, 0.12, 0.04, Color::parse("#5c6066").unwrap(), None, Some("door".into()))
        .unwrap()
        .apply_material(MaterialSpec::new(BaseMaterial::CastIron, None, None, None, 0.0, 0.0, 1.0, 0).unwrap())
        .place(Anchor::parse("back").unwrap(), Vec3::new(0.0, 0.25, 0.05));

    let sock = Socket::new("vent".into(), Vec3::new(0.32, 0.25, 0.05), crate::math::Direction::Front).unwrap();

    let dep_door = DepositSpec::new(
        DepositTarget::from_part(&door),
        CoatingKind::Soot,
        0.08,
        1.0,
        0.14,
    )
    .unwrap();
    let dep_sock = DepositSpec::new(
        DepositTarget::from_socket(&sock),
        CoatingKind::Rust,
        0.06,
        1.0,
        0.0,
    )
    .unwrap();

    let wall_plain_mat = MaterialSpec::new(BaseMaterial::Plaster, Some(Color::parse("#d8d0c2").unwrap()), None, None, 0.0, 0.0, 1.0, 11).unwrap();
    let wall_dep_mat = wall_plain_mat.clone().with_deposits(vec![dep_door, dep_sock]);

    let wall_plain = Part::new_box(1.0, 0.8, 0.1, Color::parse("#d8d0c2").unwrap(), None, Some("wall".into()))
        .unwrap()
        .apply_material(wall_plain_mat)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let wall_dep = Part::new_box(1.0, 0.8, 0.1, Color::parse("#d8d0c2").unwrap(), None, Some("wall".into()))
        .unwrap()
        .apply_material(wall_dep_mat)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);

    let asset_plain = Asset::new(
        "near_plain".into(),
        vec![SceneNode::Part(wall_plain), SceneNode::Part(door.clone()), SceneNode::Socket(sock.clone())],
        Some(500),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);
    let asset_dep = Asset::new(
        "near_dep".into(),
        vec![SceneNode::Part(wall_dep), SceneNode::Part(door), SceneNode::Socket(sock)],
        Some(500),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);

    let sc_plain = asset_plain.build_scene_mesh();
    let sc_dep = asset_dep.build_scene_mesh();
    let (pbr_plain, _, _) = bake_pbr_texture_set_with_timings(&sc_plain, BakeQuality::Draft, 0.003, 0).unwrap();
    let (pbr_dep, _, _) = bake_pbr_texture_set_with_timings(&sc_dep, BakeQuality::Draft, 0.003, 0).unwrap();

    // Sample wall front face (z = +0.05) across 4 zones:
    // 1. Inside door radius (x in [-0.04, 0.04], y in [0.32, 0.36]): must be darkened by soot
    // 2. Above door inside `above` plume (x in [-0.03, 0.03], y in [0.40, 0.46]): must be darkened by rising soot
    // 3. Inside socket radius (x in [0.30, 0.34], y in [0.23, 0.27]): must be shifted by rust
    // 4. Far away on left/right (x < -0.25 or y > 0.65): MUST have ZERO difference from plain!
    let s = pbr_dep.size as usize;
    let mut near_diff = Vec::new();
    let mut plume_diff = Vec::new();
    let mut sock_diff = Vec::new();
    let mut far_max_diff = 0_i32;

    for (ti, tri) in sc_dep.meshes[0].triangles.iter().enumerate() {
        if tri.normal.z < 0.9 {
            continue;
        }
        let uvs_d = pbr_dep.layout.atlas_uvs[0][ti];
        let uvs_p = pbr_plain.layout.atlas_uvs[0][ti];
        for i in 0..=40 {
            for j in 0..=(40 - i) {
                let a = i as f64 / 40.0;
                let b = j as f64 / 40.0;
                let c = 1.0 - a - b;
                let wp = Vec3::new(
                    tri.v[0].x * a + tri.v[1].x * b + tri.v[2].x * c,
                    tri.v[0].y * a + tri.v[1].y * b + tri.v[2].y * c,
                    tri.v[0].z * a + tri.v[1].z * b + tri.v[2].z * c,
                );
                let ud = uvs_d[0][0] * a + uvs_d[1][0] * b + uvs_d[2][0] * c;
                let vd = uvs_d[0][1] * a + uvs_d[1][1] * b + uvs_d[2][1] * c;
                let up = uvs_p[0][0] * a + uvs_p[1][0] * b + uvs_p[2][0] * c;
                let vp = uvs_p[0][1] * a + uvs_p[1][1] * b + uvs_p[2][1] * c;
                let pd = ((vd * s as f64).floor() as usize).min(s - 1) * s
                    + ((ud * s as f64).floor() as usize).min(s - 1);
                let pp = ((vp * s as f64).floor() as usize).min(s - 1) * s
                    + ((up * s as f64).floor() as usize).min(s - 1);
                let luma_d = (pbr_dep.base_color_rgb[pd * 3] as i32
                    + pbr_dep.base_color_rgb[pd * 3 + 1] as i32
                    + pbr_dep.base_color_rgb[pd * 3 + 2] as i32)
                    / 3;
                let luma_p = (pbr_plain.base_color_rgb[pp * 3] as i32
                    + pbr_plain.base_color_rgb[pp * 3 + 1] as i32
                    + pbr_plain.base_color_rgb[pp * 3 + 2] as i32)
                    / 3;
                let delta = luma_p - luma_d;

                if wp.x.abs() < 0.04 && wp.y > 0.32 && wp.y < 0.37 {
                    near_diff.push(delta as f64);
                } else if wp.x.abs() < 0.03 && wp.y > 0.40 && wp.y < 0.46 {
                    plume_diff.push(delta as f64);
                } else if (wp.x - 0.32).abs() < 0.025 && (wp.y - 0.25).abs() < 0.025 {
                    sock_diff.push(delta as f64);
                } else if wp.x < -0.25 || wp.y > 0.65 {
                    far_max_diff = far_max_diff.max(delta.abs());
                }
            }
        }
    }
    let mean = |xs: &[f64]| xs.iter().sum::<f64>() / xs.len().max(1) as f64;
    assert!(!near_diff.is_empty() && !plume_diff.is_empty() && !sock_diff.is_empty());
    assert!(
        mean(&near_diff) > 60.0,
        "soot within radius of door should strongly darken wall (mean delta {:.1})",
        mean(&near_diff)
    );
    assert!(
        mean(&plume_diff) > 25.0,
        "rising soot within `above` plume should darken wall above door (mean delta {:.1})",
        mean(&plume_diff)
    );
    assert!(
        mean(&sock_diff) > 35.0,
        "rust deposit within socket radius should visibly tint wall (mean delta {:.1})",
        mean(&sock_diff)
    );
    assert_eq!(
        far_max_diff, 0,
        "deposits must NOT bleed outside their radius/above reach (got max diff {far_max_diff})"
    );

    // Flat style: mw.near produces vertex-colour tinting, and plain asset is unchanged
    let flat_plain = build_asset_with_options(
        &asset_plain,
        None,
        RenderMode::View,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Flat),
            quality: BakeQuality::Draft,
            build_seed: 0,
        },
    )
    .unwrap();
    let flat_dep = build_asset_with_options(
        &asset_dep,
        None,
        RenderMode::View,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Flat),
            quality: BakeQuality::Draft,
            build_seed: 0,
        },
    )
    .unwrap();
    assert_ne!(
        flat_plain.png, flat_dep.png,
        "mw.near deposits must tint the flat-style render via vertex colours"
    );
    assert_ne!(
        flat_plain.glb, flat_dep.glb,
        "mw.near deposits must export COLOR_0 vertex colours in flat-style GLB"
    );
}

#[test]
fn brick_mortar_false_has_no_mortar_lines_and_pale_modelled_mortar_stays_pale() {
    let brick_tint = Color::parse("#8a4b38").unwrap();
    // Sample across a 1.0 m x 1.0 m grid comparing mortar=true vs mortar=false
    let mut painted_pale_mortar_hits = 0_usize;
    let mut single_pale_mortar_hits = 0_usize;

    for iy in 0..40 {
        for ix in 0..40 {
            let u = ix as f64 * 0.025;
            let v = iy as f64 * 0.025;
            let s_with = sample_base_material_ex(
                BaseMaterial::Brick,
                Some(&brick_tint),
                u,
                v,
                false,
                2.0,
                1.0,
                0,
                true,
            );
            let s_without = sample_base_material_ex(
                BaseMaterial::Brick,
                Some(&brick_tint),
                u,
                v,
                false,
                2.0,
                1.0,
                0,
                false,
            );
            // Pale mortar in Brick(mortar=true) has high blue channel (neutral grey-cream) relative to red brick
            if s_with.base_color[2] > 0.25 && (s_with.base_color[0] - s_with.base_color[2]).abs() < 0.15 {
                painted_pale_mortar_hits += 1;
            }
            if s_without.base_color[2] > 0.25 && (s_without.base_color[0] - s_without.base_color[2]).abs() < 0.15 {
                single_pale_mortar_hits += 1;
            }
        }
    }
    assert!(
        painted_pale_mortar_hits > 50,
        "brick(mortar=True) should paint pale mortar lines (got {painted_pale_mortar_hits})"
    );
    assert_eq!(
        single_pale_mortar_hits, 0,
        "brick(mortar=False) must have ZERO pale mortar lines (got {single_pale_mortar_hits})"
    );

    // Modelled mortar slab sitting recessed 4 mm beneath two brick(mortar=False) boxes with a 10 mm joint:
    // the exposed mortar in the joint between the bricks must stay pale!
    let mortar_mat = MaterialSpec::new(
        BaseMaterial::Plaster,
        Some(Color::parse("#bdb3a2").unwrap()),
        None,
        None,
        0.0,
        0.25,
        1.0,
        0,
    )
    .unwrap();
    let brick_mat = MaterialSpec::new(
        BaseMaterial::Brick,
        Some(brick_tint.clone()),
        None,
        None,
        0.0,
        0.1,
        1.0,
        0,
    )
    .unwrap()
    .with_mortar(false);

    let mortar_core = Part::new_box(0.50, 0.116, 0.30, Color::parse("#bdb3a2").unwrap(), None, Some("mortar".into()))
        .unwrap()
        .apply_material(mortar_mat)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let b_left = Part::new_box(0.22, 0.05, 0.26, brick_tint.clone(), None, Some("brick_l".into()))
        .unwrap()
        .apply_material(brick_mat.clone())
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.116, 0.070, 0.0));
    let b_right = Part::new_box(0.22, 0.05, 0.26, brick_tint, None, Some("brick_r".into()))
        .unwrap()
        .apply_material(brick_mat)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.116, 0.070, 0.0));

    let hearth = Asset::new(
        "hearth_mortar_test".into(),
        vec![SceneNode::Part(mortar_core), SceneNode::Part(b_left), SceneNode::Part(b_right)],
        Some(200),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);
    let sc = hearth.build_scene_mesh();
    let (pbr, _, _) = bake_pbr_texture_set_with_timings(&sc, BakeQuality::Standard, 0.003, 0).unwrap();
    let s = pbr.size as usize;

    // Sample mortar top face directly inside the 12 mm joint gap (x in [-0.003, 0.003], z in [-0.08, 0.08])
    let mut joint_luma = Vec::new();
    let mut joint_ao = Vec::new();
    for (ti, tri) in sc.meshes[0].triangles.iter().enumerate() {
        if tri.normal.y < 0.9 {
            continue;
        }
        let uvs = pbr.layout.atlas_uvs[0][ti];
        for i in 0..=40 {
            for j in 0..=(40 - i) {
                let a = i as f64 / 40.0;
                let b = j as f64 / 40.0;
                let c = 1.0 - a - b;
                let wp = Vec3::new(
                    tri.v[0].x * a + tri.v[1].x * b + tri.v[2].x * c,
                    tri.v[0].y * a + tri.v[1].y * b + tri.v[2].y * c,
                    tri.v[0].z * a + tri.v[1].z * b + tri.v[2].z * c,
                );
                if wp.x.abs() < 0.003 && wp.z.abs() < 0.08 {
                    let u = uvs[0][0] * a + uvs[1][0] * b + uvs[2][0] * c;
                    let v = uvs[0][1] * a + uvs[1][1] * b + uvs[2][1] * c;
                    let px = ((u * s as f64).floor() as usize).min(s - 1);
                    let py = ((v * s as f64).floor() as usize).min(s - 1);
                    let idx = py * s + px;
                    let luma = (pbr.base_color_rgb[idx * 3] as f64
                        + pbr.base_color_rgb[idx * 3 + 1] as f64
                        + pbr.base_color_rgb[idx * 3 + 2] as f64)
                        / 3.0;
                    joint_luma.push(luma);
                    joint_ao.push(pbr.mask_ao[idx] as f64);
                }
            }
        }
    }
    let mean = |xs: &[f64]| xs.iter().sum::<f64>() / xs.len().max(1) as f64;
    assert!(!joint_luma.is_empty());
    assert!(
        mean(&joint_luma) > 130.0,
        "exposed pale mortar joint should stay pale (got sRGB luma {:.1})",
        mean(&joint_luma)
    );
    assert!(
        mean(&joint_ao) > 0.45,
        "exposed 4mm recessed mortar joint should not be crushed dark by buried under-brick AO (got {:.3})",
        mean(&joint_ao)
    );
}

#[test]
fn studio_ibl_has_horizon_contrast_and_flat_style_unchanged() {
    // Horizon contrast: just above horizon is markedly brighter than studio floor below horizon
    let above_h = eval_studio_env([0.0, 0.05, 1.0]);
    let below_h = eval_studio_env([0.0, -0.30, 1.0]);
    let bright_strip = eval_studio_env([0.08, 0.20, 0.975]);
    assert!(
        above_h[0] > below_h[0] * 3.0,
        "studio IBL should have strong soft horizon contrast (above={:.2}, below={:.2})",
        above_h[0],
        below_h[0]
    );
    assert!(
        bright_strip[0] > 3.0,
        "studio IBL should have a bright front studio highlight strip (got {:.2})",
        bright_strip[0]
    );

    // Flat style without deposits remains strictly deterministic and byte-identical
    let part = Part::new_box(0.5, 0.4, 0.3, Color::parse("#778899").unwrap(), None, Some("b".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let asset = Asset::new("flat_unchanged".into(), vec![SceneNode::Part(part)], Some(100), None).unwrap();
    let r1 = build_asset(&asset, RenderMode::Sheet).unwrap();
    let r2 = build_asset_with_options(
        &asset,
        None,
        RenderMode::Sheet,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Flat),
            quality: BakeQuality::Standard,
            build_seed: 0,
        },
    )
    .unwrap();
    assert_eq!(r1.glb, r2.glb);
    assert_eq!(r1.png, r2.png);
    assert_eq!(r1.sheet_png, r2.sheet_png);
    assert!(r1.bake_stages_ms.is_empty());
}

#[test]
fn merge_slice8b_slice11_glass_horizon_deposits_lacquer_and_slice7b() {
    use crate::pbr::StudioIbl;
    use crate::transparent::{shade_transparent_linear, OpticalMaterialProps};

    // 1. Glass reflects the new studio horizon (horizon band reflection > dark floor reflection)
    let ibl = StudioIbl::global();
    let glass_mat = MaterialSpec::new(BaseMaterial::Glass, None, None, None, 0.0, 0.0, 1.0, 0).unwrap();
    let props = OpticalMaterialProps::from_material(&glass_mat, 0.008);
    let bg = [0.05, 0.05, 0.05];
    let shadow = [1.0, 1.0, 1.0];

    // View from slightly below looking up at grazing angle -> reflection points into horizon band (+Y slightly)
    let v_up = Vec3::new(0.0, -0.10, 0.995).normalize();
    let n_flat = [0.0_f32, 0.0, 1.0];
    let refl_horizon = shade_transparent_linear(
        [0.95, 0.97, 0.96],
        0.04,
        props,
        n_flat,
        [v_up.x as f32, v_up.y as f32, v_up.z as f32],
        bg,
        shadow,
        false,
        ibl,
    );
    // View from above looking down -> reflection points into dark studio floor (-Y)
    let v_down = Vec3::new(0.0, 0.55, 0.835).normalize();
    let refl_floor = shade_transparent_linear(
        [0.95, 0.97, 0.96],
        0.04,
        props,
        n_flat,
        [v_down.x as f32, v_down.y as f32, v_down.z as f32],
        bg,
        shadow,
        false,
        ibl,
    );
    assert!(
        refl_horizon[0] > refl_floor[0] * 1.4,
        "glass reflection of studio horizon ({:.3}) should exceed dark floor reflection ({:.3})",
        refl_horizon[0],
        refl_floor[0]
    );

    // 2. Deposits never land on glass unless explicitly asked
    let burner = Part::new_box(
        0.10,
        0.08,
        0.10,
        Color::parse("#484a4e").unwrap(),
        None,
        Some("burner".into()),
    )
    .unwrap()
    .apply_material(
        MaterialSpec::new(
            BaseMaterial::CastIron,
            None,
            Some(CoatingKind::Blacking),
            None,
            0.4,
            0.0,
            1.0,
            1,
        )
        .unwrap(),
    )
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);

    let soot_dep = DepositSpec::new(
        DepositTarget::from_part(&burner),
        CoatingKind::Soot,
        0.16,
        0.95,
        0.22,
    )
    .unwrap();

    // Case A: glass pane right beside/above burner with NO deposits; neighbouring iron backplate HAS soot deposit
    let back_with_dep = Part::new_box(
        0.34,
        0.40,
        0.04,
        Color::parse("#505256").unwrap(),
        None,
        Some("backplate".into()),
    )
    .unwrap()
    .apply_material(
        MaterialSpec::new(
            BaseMaterial::CastIron,
            None,
            Some(CoatingKind::Blacking),
            None,
            0.45,
            0.0,
            1.0,
            2,
        )
        .unwrap()
        .with_deposits(vec![soot_dep.clone()]),
    )
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.0, -0.07));

    let back_no_dep = Part::new_box(
        0.34,
        0.40,
        0.04,
        Color::parse("#505256").unwrap(),
        None,
        Some("backplate".into()),
    )
    .unwrap()
    .apply_material(
        MaterialSpec::new(
            BaseMaterial::CastIron,
            None,
            Some(CoatingKind::Blacking),
            None,
            0.45,
            0.0,
            1.0,
            2,
        )
        .unwrap(),
    )
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.0, -0.07));

    let glass_clean = Part::new_box(
        0.26,
        0.32,
        0.014,
        Color::parse("#dce8e4").unwrap(),
        None,
        Some("pane".into()),
    )
    .unwrap()
    .apply_material(glass_mat.clone())
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.02, 0.06));

    let glass_sooty = Part::new_box(
        0.26,
        0.32,
        0.014,
        Color::parse("#dce8e4").unwrap(),
        None,
        Some("pane".into()),
    )
    .unwrap()
    .apply_material(glass_mat.clone().with_deposits(vec![soot_dep.clone()]))
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.02, 0.06));

    let a_dep_other = Asset::new(
        "glass_clean_near_soot".into(),
        vec![
            SceneNode::Part(burner.clone()),
            SceneNode::Part(back_with_dep.clone()),
            SceneNode::Part(glass_clean.clone()),
        ],
        Some(500),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);

    let a_no_dep = Asset::new(
        "glass_clean_plain".into(),
        vec![
            SceneNode::Part(burner.clone()),
            SceneNode::Part(back_no_dep),
            SceneNode::Part(glass_clean),
        ],
        Some(500),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);

    let a_glass_asked = Asset::new(
        "glass_asked_soot".into(),
        vec![
            SceneNode::Part(burner),
            SceneNode::Part(back_with_dep),
            SceneNode::Part(glass_sooty),
        ],
        Some(500),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);

    let sc_other = a_dep_other.build_scene_mesh();
    let sc_plain = a_no_dep.build_scene_mesh();
    let sc_asked = a_glass_asked.build_scene_mesh();

    let (pbr_other, _, _) = bake_pbr_texture_set_with_timings(&sc_other, BakeQuality::Draft, 0.003, 0).unwrap();
    let (pbr_plain, _, _) = bake_pbr_texture_set_with_timings(&sc_plain, BakeQuality::Draft, 0.003, 0).unwrap();
    let (pbr_asked, _, _) = bake_pbr_texture_set_with_timings(&sc_asked, BakeQuality::Draft, 0.003, 0).unwrap();

    // Sample the glass pane (mesh index 2) near the burner plume (x=0, y=0.14)
    let sample_glass_luma = |sc: &crate::scene::SceneMesh, pbr: &crate::bake::PbrTextureSet| -> f64 {
        let s = pbr.size as usize;
        let mut vals = Vec::new();
        for (ti, tri) in sc.meshes[2].triangles.iter().enumerate() {
            if tri.normal.z < 0.9 {
                continue;
            }
            let uvs = pbr.layout.atlas_uvs[2][ti];
            for i in 0..=20 {
                for j in 0..=(20 - i) {
                    let a = i as f64 / 20.0;
                    let b = j as f64 / 20.0;
                    let c = 1.0 - a - b;
                    let wp = Vec3::new(
                        tri.v[0].x * a + tri.v[1].x * b + tri.v[2].x * c,
                        tri.v[0].y * a + tri.v[1].y * b + tri.v[2].y * c,
                        tri.v[0].z * a + tri.v[1].z * b + tri.v[2].z * c,
                    );
                    if wp.x.abs() < 0.05 && wp.y > 0.08 && wp.y < 0.20 {
                        let u = uvs[0][0] * a + uvs[1][0] * b + uvs[2][0] * c;
                        let v = uvs[0][1] * a + uvs[1][1] * b + uvs[2][1] * c;
                        let px = ((u * s as f64).floor() as usize).min(s - 1);
                        let py = ((v * s as f64).floor() as usize).min(s - 1);
                        let o = (py * s + px) * 3;
                        vals.push(
                            (pbr.base_color_rgb[o] as f64
                                + pbr.base_color_rgb[o + 1] as f64
                                + pbr.base_color_rgb[o + 2] as f64)
                                / 3.0,
                        );
                    }
                }
            }
        }
        vals.iter().sum::<f64>() / vals.len().max(1) as f64
    };

    let luma_other = sample_glass_luma(&sc_other, &pbr_other);
    let luma_plain = sample_glass_luma(&sc_plain, &pbr_plain);
    let luma_asked = sample_glass_luma(&sc_asked, &pbr_asked);
    assert!(
        (luma_other - luma_plain).abs() < 2.0,
        "glass without deposits must stay clean even beside deposited parts (other={:.1}, plain={:.1})",
        luma_other,
        luma_plain
    );
    assert!(
        luma_plain - luma_asked > 45.0,
        "glass explicitly asking for soot deposit must darken near burner (plain={:.1}, asked={:.1})",
        luma_plain,
        luma_asked
    );

    // 3. Lacquered dark metal auto-promotes to blacking + KHR_materials_clearcoat + builds clean
    let lacq_iron = MaterialSpec::new(
        BaseMaterial::CastIron,
        Some(Color::parse("#3a3734").unwrap()),
        Some(CoatingKind::Lacquer),
        None,
        0.3,
        0.0,
        1.0,
        3,
    )
    .unwrap();
    assert!(lacq_iron.auto_blacking_color().is_some());
    assert!(!lacq_iron.should_warn_metal_tint());
    assert!(lacq_iron.has_clearcoat());

    let p_lacq = Part::new_box(0.24, 0.24, 0.24, Color::parse("#3a3734").unwrap(), None, Some("lacq_iron".into()))
        .unwrap()
        .apply_material(lacq_iron)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let a_lacq = Asset::new("lacq_blacked".into(), vec![SceneNode::Part(p_lacq)], Some(200), None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let built = build_asset_with_options(
        &a_lacq,
        None,
        RenderMode::View,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Realistic),
            quality: BakeQuality::Draft,
            build_seed: 0,
        },
    )
    .unwrap();
    assert!(built.check.ok);
    assert!(built.check.warnings.is_empty());
    assert!(built.check.notes.iter().any(|n| n.code == "metal_tint_blacking"));
    let glb_str = String::from_utf8_lossy(built.glb.as_ref().unwrap());
    assert!(glb_str.contains("KHR_materials_clearcoat"));
}
