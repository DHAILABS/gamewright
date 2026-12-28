use std::collections::HashMap;

use crate::anim::{
    build_walk_clip, evaluate_clip_pose, pose_scene_at_clip_time, sample_bone_world_position, Clip,
    Leg, Pose, Quat,
};
use crate::gltf::parse_glb;
use crate::math::{Anchor, Color, Direction, Palette, Vec3};
use crate::render::{RenderMode, TileKind};
use crate::rig::{Bone, Section, Skeleton};
use crate::scene::{Asset, Part, SceneNode};
use crate::{build_asset, build_asset_with_far};

fn read_f32s(bin: &[u8], byte_offset: usize, count: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = byte_offset + i * 4;
        out.push(f32::from_le_bytes(bin[off..off + 4].try_into().unwrap()));
    }
    out
}

fn read_u16s(bin: &[u8], byte_offset: usize, count: usize) -> Vec<u16> {
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = byte_offset + i * 2;
        out.push(u16::from_le_bytes(bin[off..off + 2].try_into().unwrap()));
    }
    out
}

#[test]
fn loft_sections_round_caps_triangle_counts_and_ordering_validation() {
    let col = Color::parse("#4e6d7a").unwrap();
    let sections = vec![
        Section::new(Vec3::new(0.0, 0.0, 0.0), 0.4, 0.3, 0.0).unwrap(),
        Section::new(Vec3::new(0.0, 0.0, 0.5), 0.6, 0.5, 0.5).unwrap(),
        Section::new(Vec3::new(0.0, 0.0, 1.0), 0.4, 0.3, 1.0).unwrap(),
    ];

    // With caps: 2*(m-1)*s + 2*(s-2)
    let capped = Part::new_loft(&sections, 8, col.clone(), true, Some("tube".into())).unwrap();
    assert_eq!(capped.triangle_count(), 2 * 2 * 8 + 2 * 6);
    let mesh_capped = capped.build_mesh("tube".into(), "t/tube".into());
    assert_eq!(mesh_capped.triangles.len(), 44);

    // Without caps: 2*(m-1)*s
    let uncapped = Part::new_loft(&sections, 8, col.clone(), false, Some("open".into())).unwrap();
    assert_eq!(uncapped.triangle_count(), 2 * 2 * 8);
    assert_eq!(
        uncapped.build_mesh("open".into(), "t/open".into()).triangles.len(),
        32
    );

    // Verify outward CCW normals on every triangle
    let center = capped.bounds().center();
    for (i, tri) in mesh_capped.triangles.iter().enumerate() {
        let cross = tri.v[1].sub(tri.v[0]).cross(tri.v[2].sub(tri.v[0]));
        assert!(cross.dot(tri.normal) > 0.0, "tri {i} bad winding");
        let centroid = tri.v[0].add(tri.v[1]).add(tri.v[2]).scale(1.0 / 3.0);
        assert!(centroid.sub(center).dot(tri.normal) > 0.0, "tri {i} inward normal");
    }

    // Verify round=0 (chamfered rectangle) has wider diagonal corners than round=1 (ellipse)
    let rect_loft = Part::new_loft(
        &[
            Section::new(Vec3::new(0.0, 0.0, 0.0), 1.0, 1.0, 0.0).unwrap(),
            Section::new(Vec3::new(0.0, 0.0, 1.0), 1.0, 1.0, 0.0).unwrap(),
        ],
        8,
        col.clone(),
        false,
        None,
    )
    .unwrap();
    let ell_loft = Part::new_loft(
        &[
            Section::new(Vec3::new(0.0, 0.0, 0.0), 1.0, 1.0, 1.0).unwrap(),
            Section::new(Vec3::new(0.0, 0.0, 1.0), 1.0, 1.0, 1.0).unwrap(),
        ],
        8,
        col.clone(),
        false,
        None,
    )
    .unwrap();
    let max_sum_xy = |p: &Part| {
        p.build_mesh("m".into(), "t/m".into())
            .triangles
            .iter()
            .flat_map(|t| t.v.iter())
            .map(|v| v.x.abs() + v.y.abs())
            .fold(0.0_f64, f64::max)
    };
    assert!(
        max_sum_xy(&rect_loft) > max_sum_xy(&ell_loft) + 0.15,
        "round=0 corners should sit closer to rectangle corners than round=1 ellipse"
    );

    // Odd sides (e.g. 7) has both a flat bottom edge and a vertex on the top centre line (x=0, y=+h/2)
    let odd_loft = Part::new_loft(
        &[
            Section::new(Vec3::new(0.0, 0.0, 0.0), 1.0, 1.0, 1.0).unwrap(),
            Section::new(Vec3::new(0.0, 0.0, 1.0), 1.0, 1.0, 1.0).unwrap(),
        ],
        7,
        col.clone(),
        false,
        None,
    )
    .unwrap();
    let odd_mesh = odd_loft.build_mesh("odd".into(), "t/odd".into());
    let has_top_center = odd_mesh
        .triangles
        .iter()
        .flat_map(|t| t.v.iter())
        .any(|v| v.x.abs() < 1e-9 && (v.y - 0.5).abs() < 1e-9);
    assert!(has_top_center, "odd-sided loft should have top centre-line vertex");

    // Out-of-order sections (doubling back) must be rejected
    let bad_order = vec![
        Section::new(Vec3::new(0.0, 0.0, 0.0), 0.4, 0.4, 1.0).unwrap(),
        Section::new(Vec3::new(0.0, 0.0, 0.8), 0.4, 0.4, 1.0).unwrap(),
        Section::new(Vec3::new(0.0, 0.0, 0.3), 0.4, 0.4, 1.0).unwrap(),
    ];
    assert!(Part::new_loft(&bad_order, 8, col.clone(), true, None).is_err());

    // Crossing sections on a sharp bend with huge radius must be rejected
    let crossing = vec![
        Section::new(Vec3::new(0.0, 0.0, 0.0), 2.0, 2.0, 1.0).unwrap(),
        Section::new(Vec3::new(0.0, 0.0, 0.2), 2.0, 2.0, 1.0).unwrap(),
        Section::new(Vec3::new(0.0, 0.2, 0.25), 2.0, 2.0, 1.0).unwrap(),
    ];
    assert!(Part::new_loft(&crossing, 8, col, true, None).is_err());
}

#[test]
fn bones_skin_on_and_gltf_export_verify_joints_ibms_weights_and_channels() {
    let col_a = Color::parse("#4e6d7a").unwrap();
    let col_b = Color::parse("#d89228").unwrap();

    let b0 = Bone::new("base_b".into(), Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.5, 0.0), None).unwrap();
    let b1 = Bone::new("mid_b".into(), Vec3::new(0.0, 0.5, 0.0), Vec3::new(0.0, 1.0, 0.0), Some("base_b".into())).unwrap();
    let b2 = Bone::new("top_b".into(), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 1.5, 0.0), Some("mid_b".into())).unwrap();
    assert!((b1.at(0.5).unwrap().y - 0.75).abs() < 1e-12);

    let skel = Skeleton::new("rig".into(), vec![b0.clone(), b1.clone(), b2.clone()], Some(b0.clone())).unwrap();

    let body = Part::new_loft(
        &[
            Section::new(Vec3::new(0.0, 0.0, 0.0), 0.3, 0.3, 1.0).unwrap(),
            Section::new(Vec3::new(0.0, 0.5, 0.0), 0.32, 0.32, 1.0).unwrap(),
            Section::new(Vec3::new(0.0, 1.0, 0.0), 0.3, 0.3, 1.0).unwrap(),
            Section::new(Vec3::new(0.0, 1.5, 0.0), 0.24, 0.24, 1.0).unwrap(),
        ],
        8,
        col_a,
        true,
        Some("body".into()),
    )
    .unwrap()
    .skin(vec!["base_b".into(), "mid_b".into(), "top_b".into()], 0.20)
    .unwrap();

    let cap = Part::new_box(0.2, 0.1, 0.2, col_b, None, Some("cap".into()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 1.48, 0.0))
        .on_bone("top_b".into())
        .unwrap();

    let p0 = Pose::empty();
    let p1 = Pose::from_turns_and_moves(
        vec![("mid_b".into(), vec![(Direction::Left, 30.0)])],
        vec![("base_b".into(), Vec3::new(0.0, 0.05, 0.0))],
    )
    .unwrap();
    // Leave out end key: looping clip should close loop automatically
    let sway = Clip::new("sway".into(), 1.0, vec![(0.0, p0.clone()), (0.5, p1)], true).unwrap();
    assert_eq!(sway.keys.len(), 3);
    assert!((sway.keys[2].0 - 1.0).abs() < 1e-9);

    // Check slerp midpoint at t = 0.25 -> should be 15 degrees about Left
    let (rots_mid, move_mid) = evaluate_clip_pose(&sway, &skel, 0.25);
    let expected_q = Quat::from_axis_angle_deg(Direction::Left.unit_vec(), 15.0);
    assert!(rots_mid[1].angle_deg_to(expected_q) < 1e-6);
    assert!((move_mid.y - 0.025).abs() < 1e-9);

    let asset = Asset::new(
        "column_rig".into(),
        vec![
            SceneNode::Skeleton(skel),
            SceneNode::Part(body),
            SceneNode::Part(cap),
        ],
        None,
        None,
    )
    .unwrap()
    .with_clips(vec![sway])
    .unwrap();

    let art = build_asset(&asset, RenderMode::None).unwrap();
    assert!(art.check.ok);
    assert!(art.check.warnings.is_empty(), "warnings: {:?}", art.check.warnings);

    let (gltf, bin) = parse_glb(art.glb.as_ref().unwrap()).unwrap();
    let skins = gltf["skins"].as_array().unwrap();
    assert_eq!(skins.len(), 1);
    let joints = skins[0]["joints"].as_array().unwrap();
    assert_eq!(joints.len(), 3);

    // Verify inverse bind matrices match -bone.head
    let ibm_acc = &gltf["accessors"][skins[0]["inverseBindMatrices"].as_u64().unwrap() as usize];
    assert_eq!(ibm_acc["type"], "MAT4");
    assert_eq!(ibm_acc["count"], 3);
    let ibm_bv = &gltf["bufferViews"][ibm_acc["bufferView"].as_u64().unwrap() as usize];
    let ibms = read_f32s(&bin, ibm_bv["byteOffset"].as_u64().unwrap() as usize, 3 * 16);
    // Bone 0 head=(0,0,0), Bone 1 head=(0,0.5,0), Bone 2 head=(0,1.0,0)
    assert!((ibms[13] - 0.0).abs() < 1e-5);
    assert!((ibms[16 + 13] - (-0.5)).abs() < 1e-5);
    assert!((ibms[32 + 13] - (-1.0)).abs() < 1e-5);

    // Verify single merged skinned mesh with 2 material primitives, JOINTS_0 & WEIGHTS_0 summing to 1
    let meshes = gltf["meshes"].as_array().unwrap();
    assert_eq!(meshes.len(), 1);
    let prims = meshes[0]["primitives"].as_array().unwrap();
    assert_eq!(prims.len(), 2);
    for prim in prims {
        let j_acc = &gltf["accessors"][prim["attributes"]["JOINTS_0"].as_u64().unwrap() as usize];
        let w_acc = &gltf["accessors"][prim["attributes"]["WEIGHTS_0"].as_u64().unwrap() as usize];
        let vcount = j_acc["count"].as_u64().unwrap() as usize;
        let j_bv = &gltf["bufferViews"][j_acc["bufferView"].as_u64().unwrap() as usize];
        let w_bv = &gltf["bufferViews"][w_acc["bufferView"].as_u64().unwrap() as usize];
        let j_data = read_u16s(&bin, j_bv["byteOffset"].as_u64().unwrap() as usize, vcount * 4);
        let w_data = read_f32s(&bin, w_bv["byteOffset"].as_u64().unwrap() as usize, vcount * 4);
        for v in 0..vcount {
            let mut sum = 0.0_f32;
            for k in 0..4 {
                assert!((j_data[v * 4 + k] as usize) < 3);
                let w = w_data[v * 4 + k];
                assert!(w >= 0.0);
                sum += w;
            }
            assert!((sum - 1.0).abs() < 1e-5, "weights must sum to 1, got {sum}");
        }
    }

    // Verify animation channels in glTF
    let anims = gltf["animations"].as_array().unwrap();
    assert_eq!(anims.len(), 1);
    assert_eq!(anims[0]["name"], "sway");
    let channels = anims[0]["channels"].as_array().unwrap();
    // 3 rotation channels + 1 root translation channel = 4
    assert_eq!(channels.len(), 4);
}

#[test]
fn walk_two_and_four_legs_planted_feet_ik_reach_and_knee_direction() {
    // Four-legged mechanical walker frame (no animals) verifying 4-leg IK & planted feet
    let pelvis = Bone::new("pelvis".into(), Vec3::new(0.0, 0.90, 0.0), Vec3::new(0.0, 0.90, 0.40), None).unwrap();

    let make_leg = |prefix: &str, x: f64, z: f64, knee_dz: f64| -> (Bone, Bone, Bone, Leg) {
        let u = Bone::new(
            format!("upper_{prefix}"),
            Vec3::new(x, 0.90, z),
            Vec3::new(x, 0.48, z + knee_dz),
            Some("pelvis".into()),
        )
        .unwrap();
        let l = Bone::new(
            format!("lower_{prefix}"),
            u.tail,
            Vec3::new(x, 0.08, z),
            Some(u.name.clone()),
        )
        .unwrap();
        let f = Bone::new(
            format!("foot_{prefix}"),
            l.tail,
            Vec3::new(x, 0.08, z + 0.16),
            Some(l.name.clone()),
        )
        .unwrap();
        let leg = Leg::new(u.name.clone(), l.name.clone(), f.name.clone(), 0.0).unwrap();
        (u, l, f, leg)
    };

    // Front legs bend backward (-Z), rear legs bend forward (+Z) -> tests both knee directions!
    let (u_fl, l_fl, f_fl, leg_fl) = make_leg("fl", 0.25, 0.40, -0.12);
    let (u_fr, l_fr, f_fr, leg_fr) = make_leg("fr", -0.25, 0.40, -0.12);
    let (u_bl, l_bl, f_bl, leg_bl) = make_leg("bl", 0.25, -0.40, 0.12);
    let (u_br, l_br, f_br, leg_br) = make_leg("br", -0.25, -0.40, 0.12);

    let skel = Skeleton::new(
        "quad_rig".into(),
        vec![
            pelvis.clone(),
            u_fl.clone(),
            l_fl.clone(),
            f_fl.clone(),
            u_fr.clone(),
            l_fr.clone(),
            f_fr.clone(),
            u_bl.clone(),
            l_bl.clone(),
            f_bl.clone(),
            u_br.clone(),
            l_br.clone(),
            f_br.clone(),
        ],
        Some(pelvis.clone()),
    )
    .unwrap();

    let mut lands = HashMap::new();
    lands.insert("upper_fl".into(), 0.0);
    lands.insert("upper_br".into(), 0.25);
    lands.insert("upper_fr".into(), 0.5);
    lands.insert("upper_bl".into(), 0.75);

    let clip = build_walk_clip(
        &skel,
        &[leg_fl, leg_fr, leg_bl, leg_br],
        1.2,
        0.52,
        0.10,
        &lands,
        0.65,
        0.02,
        1.5,
        "walk".into(),
    )
    .unwrap();

    // Verify 24 fps key count (29 intervals -> 30 keys)
    assert_eq!(clip.keys.len(), 30);

    // Check knee bend direction is preserved on BOTH backward-knee (fl) and forward-knee (bl)!
    for k in 0..12 {
        let t = 1.2 * (k as f64) / 12.0;
        let hip_fl = sample_bone_world_position(&skel, &clip, "upper_fl", t).unwrap();
        let knee_fl = sample_bone_world_position(&skel, &clip, "lower_fl", t).unwrap();
        let foot_fl = sample_bone_world_position(&skel, &clip, "foot_fl", t).unwrap();
        let chord_mid_fl = hip_fl.add(foot_fl).scale(0.5);
        assert!(
            knee_fl.z < chord_mid_fl.z,
            "front-left knee should stay bent backward at t={t}"
        );

        let hip_bl = sample_bone_world_position(&skel, &clip, "upper_bl", t).unwrap();
        let knee_bl = sample_bone_world_position(&skel, &clip, "lower_bl", t).unwrap();
        let foot_bl = sample_bone_world_position(&skel, &clip, "foot_bl", t).unwrap();
        let chord_mid_bl = hip_bl.add(foot_bl).scale(0.5);
        assert!(
            knee_bl.z > chord_mid_bl.z,
            "back-left knee should stay bent forward at t={t}"
        );
    }

    // Check foot stays planted (within 2 cm) during down phase for all 4 legs
    let v_fwd = 0.52 / 1.2;
    for (fname, land) in [
        ("foot_fl", 0.0),
        ("foot_br", 0.25),
        ("foot_fr", 0.5),
        ("foot_bl", 0.75),
    ] {
        let mut p0: Option<Vec3> = None;
        for step in 0..=20 {
            let u = step as f64 / 20.0;
            let dt = u * 0.65 * 1.2;
            let t = ((land + u * 0.65) % 1.0) * 1.2;
            let p_local = sample_bone_world_position(&skel, &clip, fname, t).unwrap();
            let p_ground = p_local.add(Vec3::new(0.0, 0.0, v_fwd * dt));
            match p0 {
                None => p0 = Some(p_ground),
                Some(ref start) => {
                    let slide = p_ground.sub(*start).length();
                    assert!(
                        slide <= 0.02,
                        "{fname} slid {slide} m during down phase (> 0.02 m)"
                    );
                }
            }
        }
    }
}

#[test]
fn clip_checks_fire_on_bad_cases_and_filmstrip_renders_deterministically() {
    let col = Color::parse("#7a5230").unwrap();
    let root = Bone::new("root".into(), Vec3::new(0.0, 0.5, 0.0), Vec3::new(0.0, 1.0, 0.0), None).unwrap();
    let arm = Bone::new("arm".into(), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 1.5, 0.0), Some("root".into())).unwrap();
    let skel = Skeleton::new("sk".into(), vec![root.clone(), arm.clone()], Some(root.clone())).unwrap();

    let base_box = Part::new_box(0.4, 1.0, 0.4, col.clone(), None, Some("base".into()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .on_bone("root".into())
        .unwrap();
    let top_box = Part::new_box(0.2, 0.5, 0.2, col.clone(), None, Some("top".into()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 1.0, 0.0))
        .on_bone("arm".into())
        .unwrap();

    // 1. clip_loop error when end key differs from start key
    let bad_loop = Clip::new(
        "bad_loop".into(),
        1.0,
        vec![
            (0.0, Pose::empty()),
            (
                1.0,
                Pose::from_turns_and_moves(vec![("arm".into(), vec![(Direction::Left, 45.0)])], vec![])
                    .unwrap(),
            ),
        ],
        true,
    )
    .unwrap();
    let asset_loop = Asset::new(
        "bad_loop_asset".into(),
        vec![
            SceneNode::Skeleton(skel.clone()),
            SceneNode::Part(base_box.clone()),
            SceneNode::Part(top_box.clone()),
        ],
        None,
        None,
    )
    .unwrap()
    .with_clips(vec![bad_loop])
    .unwrap();
    let art_loop = build_asset(&asset_loop, RenderMode::None).unwrap();
    assert!(!art_loop.check.ok);
    let loop_err = art_loop
        .check
        .errors
        .iter()
        .find(|e| e.code == "clip_loop")
        .expect("expected clip_loop error");
    assert!(loop_err.message.contains("arm"));

    // 2. clip_below_ground warning when root drops 5 cm below ground
    let dip_clip = Clip::new(
        "dip".into(),
        1.0,
        vec![
            (0.0, Pose::empty()),
            (
                0.5,
                Pose::from_turns_and_moves(vec![], vec![("root".into(), Vec3::new(0.0, -0.05, 0.0))])
                    .unwrap(),
            ),
        ],
        true,
    )
    .unwrap();
    let asset_dip = Asset::new(
        "dip_asset".into(),
        vec![
            SceneNode::Skeleton(skel.clone()),
            SceneNode::Part(base_box.clone()),
            SceneNode::Part(top_box.clone()),
        ],
        None,
        None,
    )
    .unwrap()
    .with_clips(vec![dip_clip])
    .unwrap();
    let art_dip = build_asset(&asset_dip, RenderMode::Film("dip".into())).unwrap();
    assert!(art_dip.check.ok);
    assert!(art_dip
        .check
        .warnings
        .iter()
        .any(|w| w.code == "clip_below_ground"));
    assert_eq!(art_dip.filmstrips.len(), 1);
    assert_eq!(art_dip.filmstrips[0].0, "dip");

    // Filmstrip determinism
    let art_dip2 = build_asset(&asset_dip, RenderMode::Film("dip".into())).unwrap();
    assert_eq!(art_dip.filmstrips[0].1, art_dip2.filmstrips[0].1);

    // 3. floating_when_moved on a clip when unskinned part detaches from moving root
    let static_base = Part::new_box(0.4, 0.5, 0.4, col.clone(), None, Some("static_base".into()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let flying_top = Part::new_box(0.3, 0.3, 0.3, col, None, Some("flying_top".into()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.5, 0.0))
        .on_bone("root".into())
        .unwrap();
    let lift_clip = Clip::new(
        "lift".into(),
        1.0,
        vec![
            (0.0, Pose::empty()),
            (
                0.5,
                Pose::from_turns_and_moves(vec![], vec![("root".into(), Vec3::new(0.0, 0.40, 0.0))])
                    .unwrap(),
            ),
        ],
        true,
    )
    .unwrap();
    let asset_float = Asset::new(
        "float_clip".into(),
        vec![
            SceneNode::Skeleton(skel),
            SceneNode::Part(static_base),
            SceneNode::Part(flying_top),
        ],
        None,
        None,
    )
    .unwrap()
    .with_clips(vec![lift_clip])
    .unwrap();
    let art_float = build_asset(&asset_float, RenderMode::None).unwrap();
    assert!(art_float
        .check
        .warnings
        .iter()
        .any(|w| w.code == "floating_when_moved"));
}

#[test]
fn intersection_gradient_cover_on_skinned_loft_and_merge_bone_rules() {
    let base_col = Color::parse_named("steel".into(), "#687078").unwrap();
    let top_col = Color::parse_named("brass".into(), "#c8a048").unwrap();
    let cap_col = Color::parse_named("slate".into(), "#3d4650").unwrap();
    let off_col = Color::parse("#ff00ff").unwrap();

    let pal = Palette::new(
        Some("mech".into()),
        vec![
            ("steel".into(), "#687078".into()),
            ("brass".into(), "#c8a048".into()),
            ("slate".into(), "#3d4650".into()),
        ],
    )
    .unwrap();

    let b0 = Bone::new("lower".into(), Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.5, 0.0), None)
        .unwrap();
    let b1 = Bone::new(
        "upper".into(),
        Vec3::new(0.0, 0.5, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Some("lower".into()),
    )
    .unwrap();
    let skel = Skeleton::new("rig".into(), vec![b0.clone(), b1], Some(b0)).unwrap();

    let sections = vec![
        Section::new(Vec3::new(0.0, 0.0, 0.0), 0.36, 0.36, 0.8).unwrap(),
        Section::new(Vec3::new(0.0, 0.5, 0.0), 0.32, 0.32, 0.8).unwrap(),
        Section::new(Vec3::new(0.0, 1.0, 0.0), 0.28, 0.28, 0.8).unwrap(),
    ];

    // Order A: loft -> skin -> gradient -> cover
    let loft_a = Part::new_loft(&sections, 8, base_col.clone(), true, Some("hull_a".into()))
        .unwrap()
        .skin(vec!["lower".into(), "upper".into()], 0.15)
        .unwrap()
        .gradient(base_col.clone(), top_col.clone(), Direction::Up, 0.0, 1.0)
        .unwrap()
        .cover(cap_col.clone(), Direction::Up, 30.0, 1.0, Some(42), 0)
        .unwrap();

    // Order B: loft -> gradient -> cover -> skin
    let loft_b = Part::new_loft(&sections, 8, base_col.clone(), true, Some("hull_b".into()))
        .unwrap()
        .gradient(base_col.clone(), top_col.clone(), Direction::Up, 0.0, 1.0)
        .unwrap()
        .cover(cap_col.clone(), Direction::Up, 30.0, 1.0, Some(42), 0)
        .unwrap()
        .skin(vec!["lower".into(), "upper".into()], 0.15)
        .unwrap();

    // Same-bone merge allowed and stays bound to "upper"
    let p1 = Part::new_box(0.24, 0.14, 0.24, base_col.clone(), None, Some("cap_a".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.96, 0.0))
        .on_bone("upper".into())
        .unwrap();
    let p2 = Part::new_box(0.10, 0.10, 0.10, top_col.clone(), None, Some("cap_b".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 1.10, 0.0))
        .on_bone("upper".into())
        .unwrap();
    let merged_same = Part::merge(
        "merged_cap".into(),
        vec![SceneNode::Part(p1.clone()), SceneNode::Part(p2.clone())],
    )
    .unwrap();

    // Mismatched-bone merge refused (naming parts and bones)
    let p_lower = Part::new_box(0.2, 0.2, 0.2, base_col.clone(), None, Some("foot_pad".into()))
        .unwrap()
        .on_bone("lower".into())
        .unwrap();
    let err_diff = Part::merge(
        "bad_diff".into(),
        vec![SceneNode::Part(p1.clone()), SceneNode::Part(p_lower.clone())],
    )
    .unwrap_err();
    assert!(err_diff.contains("cap_a") && err_diff.contains("foot_pad"));
    assert!(err_diff.contains("upper") && err_diff.contains("lower"));

    // Mixed bound + unbound merge refused
    let p_free = Part::new_box(0.2, 0.2, 0.2, base_col.clone(), None, Some("loose_plate".into()))
        .unwrap();
    let err_mix = Part::merge(
        "bad_mix".into(),
        vec![SceneNode::Part(p1.clone()), SceneNode::Part(p_free)],
    )
    .unwrap_err();
    assert!(err_mix.contains("cap_a") && err_mix.contains("loose_plate") && err_mix.contains("upper"));

    // Merging a .skin() chain refused
    let err_skin = Part::merge(
        "bad_skin".into(),
        vec![SceneNode::Part(loft_a.clone()), SceneNode::Part(p1)],
    )
    .unwrap_err();
    assert!(err_skin.contains("hull_a"));

    let sway = Clip::new(
        "sway".into(),
        1.0,
        vec![
            (0.0, Pose::empty()),
            (
                0.5,
                Pose::from_turns_and_moves(
                    vec![("upper".into(), vec![(Direction::Front, 12.0)])],
                    vec![],
                )
                .unwrap(),
            ),
        ],
        true,
    )
    .unwrap();

    for loft in [loft_a, loft_b] {
        let asset = Asset::new(
            "skinned_vc".into(),
            vec![
                SceneNode::Skeleton(skel.clone()),
                SceneNode::Part(loft),
                SceneNode::Part(merged_same.clone()),
            ],
            Some(500),
            Some(pal.clone()),
        )
        .unwrap()
        .with_clips(vec![sway.clone()])
        .unwrap();

        let art = build_asset(&asset, RenderMode::Sheet).unwrap();
        assert!(art.check.ok, "errors: {:?}", art.check.errors);
        assert!(art.check.warnings.is_empty(), "warnings: {:?}", art.check.warnings);
        assert_eq!(art.filmstrips.len(), 1);

        // Verify vertex colours survived deform_scene_mesh during animation
        let sm = asset.build_scene_mesh();
        let deformed = pose_scene_at_clip_time(&sm, &sway, 0.25);
        let vc_tris: usize = deformed
            .meshes
            .iter()
            .flat_map(|m| m.triangles.iter())
            .filter(|t| t.vertex_colors.is_some())
            .count();
        assert!(vc_tris > 0, "deformed mesh should preserve vertex colours");

        // Verify exported glTF skinned mesh has BOTH a COLOR_0+JOINTS_0+WEIGHTS_0 primitive and flat primitives
        let (gltf, bin) = parse_glb(art.glb.as_ref().unwrap()).unwrap();
        let meshes = gltf["meshes"].as_array().unwrap();
        assert_eq!(meshes.len(), 1, "all bound parts merge into one skinned glTF mesh");
        let prims = meshes[0]["primitives"].as_array().unwrap();
        let vc_prim = prims
            .iter()
            .find(|p| p["attributes"].get("COLOR_0").is_some())
            .expect("skinned mesh must contain a COLOR_0 primitive");
        assert!(vc_prim["attributes"].get("JOINTS_0").is_some());
        assert!(vc_prim["attributes"].get("WEIGHTS_0").is_some());
        let vc_mat_idx = vc_prim["material"].as_u64().unwrap() as usize;
        assert_eq!(gltf["materials"][vc_mat_idx]["name"], "vertex_color");

        // Confirm COLOR_0 data is valid linear RGB in [0, 1]
        let col_acc = &gltf["accessors"][vc_prim["attributes"]["COLOR_0"].as_u64().unwrap() as usize];
        let col_bv = &gltf["bufferViews"][col_acc["bufferView"].as_u64().unwrap() as usize];
        let col_count = col_acc["count"].as_u64().unwrap() as usize;
        let col_vals = read_f32s(&bin, col_bv["byteOffset"].as_u64().unwrap() as usize, col_count * 3);
        assert!(col_vals.iter().all(|&v| (0.0..=1.0).contains(&v)));
        let min_r = col_vals.iter().step_by(3).copied().fold(f32::INFINITY, f32::min);
        let max_r = col_vals.iter().step_by(3).copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(max_r > min_r + 0.1, "gradient COLOR_0 should span endpoints");

        // Flat-coloured skinned primitives (cover + merged_cap) must also carry JOINTS_0 & WEIGHTS_0
        let flat_prims: Vec<_> = prims
            .iter()
            .filter(|p| p["attributes"].get("COLOR_0").is_none())
            .collect();
        assert!(!flat_prims.is_empty(), "cover + merged_cap should emit flat skinned primitives");
        for fp in flat_prims {
            assert!(fp["attributes"].get("JOINTS_0").is_some());
            assert!(fp["attributes"].get("WEIGHTS_0").is_some());
        }
    }

    // Off-palette warning fires on skinned loft gradient/cover
    let bad_loft = Part::new_loft(&sections, 8, base_col.clone(), true, Some("bad_hull".into()))
        .unwrap()
        .skin(vec!["lower".into(), "upper".into()], 0.15)
        .unwrap()
        .gradient(base_col, off_col, Direction::Up, 0.0, 1.0)
        .unwrap();
    let bad_asset = Asset::new(
        "bad_pal".into(),
        vec![SceneNode::Skeleton(skel), SceneNode::Part(bad_loft)],
        None,
        Some(pal),
    )
    .unwrap();
    let bad_art = build_asset(&bad_asset, RenderMode::None).unwrap();
    assert!(bad_art.check.warnings.iter().any(|w| w.code == "off_palette"));
}

#[test]
fn intersection_rigged_asset_with_far_form_and_clips() {
    let col_body = Color::parse_named("hull".into(), "#5c7080").unwrap();
    let col_foot = Color::parse_named("foot".into(), "#363c42").unwrap();

    let b0 = Bone::new("root".into(), Vec3::new(0.0, 0.5, 0.0), Vec3::new(0.0, 1.1, 0.0), None)
        .unwrap();
    let skel = Skeleton::new("rig".into(), vec![b0.clone()], Some(b0)).unwrap();

    let base = Part::new_box(0.6, 0.5, 0.6, col_foot.clone(), None, Some("base".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .on_bone("root".into())
        .unwrap();
    let upper = Part::new_box(0.5, 0.7, 0.5, col_body.clone(), None, Some("upper".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.5, 0.0))
        .on_bone("root".into())
        .unwrap();
    let idle = Clip::new(
        "idle".into(),
        1.0,
        vec![
            (0.0, Pose::empty()),
            (
                0.5,
                Pose::from_turns_and_moves(vec![], vec![("root".into(), Vec3::new(0.0, 0.04, 0.0))])
                    .unwrap(),
            ),
        ],
        true,
    )
    .unwrap();

    let near = Asset::new(
        "hopper".into(),
        vec![
            SceneNode::Skeleton(skel),
            SceneNode::Part(base),
            SceneNode::Part(upper),
        ],
        Some(100),
        None,
    )
    .unwrap()
    .with_clips(vec![idle])
    .unwrap();

    let far_base = Part::new_box(0.6, 0.5, 0.6, col_foot, None, Some("far_base".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let far_upper = Part::new_box(0.5, 0.7, 0.5, col_body, None, Some("far_upper".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.5, 0.0));
    let far = Asset::new(
        "hopper_far".into(),
        vec![SceneNode::Part(far_base), SceneNode::Part(far_upper)],
        Some(50),
        None,
    )
    .unwrap();

    let art_sheet = build_asset_with_far(&near, Some(&far), RenderMode::Sheet).unwrap();
    assert!(art_sheet.check.ok, "errors: {:?}", art_sheet.check.errors);
    assert!(
        art_sheet.check.warnings.is_empty(),
        "warnings: {:?}",
        art_sheet.check.warnings
    );
    assert!(art_sheet.far_glb.is_some());
    assert_eq!(art_sheet.filmstrips.len(), 1);
    assert_eq!(art_sheet.filmstrips[0].0, "idle");
    let far_info = art_sheet.check.far.as_ref().unwrap();
    assert!(far_info.outline_iou_front >= 0.95);
    assert!(far_info.outline_iou_left >= 0.95);
    assert!(far_info.colour_diff < 0.05);
    assert_eq!(art_sheet.check.clips.len(), 1);

    // Sheet has 4 columns (2048x1024) because of far()
    let sheet_png = art_sheet.sheet_png.as_ref().unwrap();
    let w = u32::from_be_bytes(sheet_png[16..20].try_into().unwrap());
    let h = u32::from_be_bytes(sheet_png[20..24].try_into().unwrap());
    assert_eq!((w, h), (2048, 1024));

    // RenderMode::Film still works with far() present
    let art_film = build_asset_with_far(&near, Some(&far), RenderMode::Film("idle".into())).unwrap();
    assert!(art_film.far_glb.is_some());
    assert_eq!(art_film.filmstrips.len(), 1);
    assert!(art_film.sheet_png.is_none());

    // RenderMode::Tile(TileKind::Far) renders 1024x1024 while keeping clip checks
    let art_far = build_asset_with_far(&near, Some(&far), RenderMode::Tile(TileKind::Far)).unwrap();
    assert_eq!(art_far.check.clips.len(), 1);
    let far_png = art_far.png.as_ref().unwrap();
    let fw = u32::from_be_bytes(far_png[16..20].try_into().unwrap());
    let fh = u32::from_be_bytes(far_png[20..24].try_into().unwrap());
    assert_eq!((fw, fh), (1024, 1024));
}
