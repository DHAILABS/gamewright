//! Slice 74 (faces F3 & F4) pure-Rust unit tests:
//! 15 expression & speech shape keys on all 6 bodies, 0 folds, clean blink seam (<= 0.5 mm)
//! with 0 cornea poke-through, gene + expression coexistence, sparse GLB export, and report fields.

use std::collections::{BTreeMap, HashMap};

use crate::math::{Color, Vec3};
use crate::morph::MorphSource;
use crate::person::{
    finish_person_part_with_keys_and_expressions, prepare_person, PersonDetail, PersonParams,
    PersonSex,
};
use crate::person_expr::{
    count_skin_folds, face_expr_data, measure_blink_seam_and_clearance, resolve_expression_names,
    STANDARD_EXPRESSION_NAMES,
};
use crate::person_keys::{PersonKeySpec, RegionDialPatch};
use crate::person_rules::{LeverValues, RegionDial, FIELD_WIDTH};
use crate::render::RenderMode;
use crate::rig::{Bone, Skeleton};
use crate::scene::{Asset, SceneNode};

fn make_params(sex: PersonSex, age: f64, anatomy: bool) -> PersonParams {
    PersonParams {
        sex,
        pregnancy: 0.0,
        levers: LeverValues {
            age,
            ..LeverValues::default()
        },
        auto_age: true,
        height_m: None,
        anatomy,
        anatomy_default: "on".to_string(),
        areola_size: 0.5,
        nipple_size: 0.5,
        nipple_projection: 0.5,
        nipple_ratio: None,
        areola_color: None,
        nipple_color: None,
        nipple_auto: [true; 3],
        gravity: true,
        detail: PersonDetail::Medium,
        color: Color::parse("#a67a5b").unwrap(),
        material: None,
        name: "person".to_string(),
        cage_moves: Vec::new(),
        surface_moves: Vec::new(),
        regions: BTreeMap::new(),
        advice: Vec::new(),
    }
}

fn make_face_rig(joints: &HashMap<String, Vec3>) -> Skeleton {
    let b = |name: &str, h: Vec3, t: Vec3, p: Option<&str>| {
        Bone::new(name.to_string(), h, t, p.map(|s| s.to_string())).unwrap()
    };
    let h = joints["pelvis"];
    let n = joints["neck"];
    let head = joints["head"];
    let l = n.sub(h);
    let root = b("Root", Vec3::ZERO, Vec3::new(0.0, 0.0, 0.15), None);
    let bones = vec![
        root.clone(),
        b("Hips", h, h.add(l.scale(0.12)), Some("Root")),
        b("Spine", h.add(l.scale(0.12)), h.add(l.scale(0.40)), Some("Hips")),
        b("Chest", h.add(l.scale(0.40)), h.add(l.scale(0.66)), Some("Spine")),
        b("UpperChest", h.add(l.scale(0.66)), n, Some("Chest")),
        b("Neck", n, n.add(head.sub(n).scale(0.33)), Some("UpperChest")),
        b("Head", n.add(head.sub(n).scale(0.33)), head, Some("Neck")),
        b("LeftEye", joints["l-eye"], joints["l-eye-tail"], Some("Head")),
        b("RightEye", joints["r-eye"], joints["r-eye-tail"], Some("Head")),
        b("Jaw", joints["jaw-pivot"], joints["jaw"], Some("Head")),
    ];
    Skeleton::new("rig".to_string(), bones, Some(root)).unwrap()
}

#[test]
fn slice74_item1_embedded_expr_table_valid_and_compact() {
    let data = face_expr_data();
    assert_eq!(data.n_cage_verts, 1839);
    assert!(data.units.len() >= 21, "expected >= 21 FACS units, got {}", data.units.len());
    for req in [
        "eyebrows-left-up",
        "eyebrows-right-up",
        "eyebrows-left-inner-up",
        "eyebrows-right-inner-up",
        "eyebrows-left-down",
        "eyebrows-right-down",
        "nose-wrinkle",
        "cheek-raiser",
        "mouth-corner-puller",
        "mouth-depression",
        "mouth-retraction",
        "mouth-upper-raise",
        "mouth-open",
    ] {
        assert!(data.units.contains_key(req), "missing unit {req}");
        assert!(!data.units[req].is_empty(), "empty unit {req}");
    }
}

#[test]
fn slice74_item1_15_keys_zero_folds_and_clean_blink_on_adult_bodies() {
    let mut wide = make_params(PersonSex::Male, 25.0, true);
    wide.regions.insert(
        "head".to_string(),
        RegionDial {
            width: 1.35,
            specified_mask: FIELD_WIDTH,
            ..RegionDial::default()
        },
    );
    let bodies: Vec<(&str, PersonParams)> = vec![
        ("man 25", make_params(PersonSex::Male, 25.0, true)),
        ("woman 25", make_params(PersonSex::Female, 25.0, true)),
        ("elderly 78", make_params(PersonSex::Male, 78.0, true)),
        ("wide head 1.35", wide),
    ];

    let all_names: Vec<String> = STANDARD_EXPRESSION_NAMES.iter().map(|s| (*s).to_string()).collect();
    assert_eq!(all_names.len(), 15);

    let mut failures: Vec<String> = Vec::new();
    for (blbl, params) in bodies {
        let plan = prepare_person(params).expect(blbl);
        let skel = make_face_rig(&plan.joints);
        let body = finish_person_part_with_keys_and_expressions(&plan, &skel, &[], &all_names)
            .expect(blbl);
        assert_eq!(body.game.morphs.len(), 15, "{blbl}: expected 15 morphs");

        let hm = &plan.head_meta;
        for (mi, spec) in body.game.morphs.iter().enumerate() {
            assert_eq!(spec.name, STANDARD_EXPRESSION_NAMES[mi]);
            let verts = match &spec.source {
                MorphSource::CageVerts(vs) => vs.as_slice(),
                other => panic!("{blbl}.{}: unexpected morph source {other:?}", spec.name),
            };
            assert_eq!(verts.len(), plan.subdiv_verts.len());

            // 1. 0 skin folds on every key on all 6 bodies (`aa` included!)
            let folds = count_skin_folds(
                &plan.subdiv_verts,
                verts,
                &plan.subdiv_faces,
                &plan.subdiv_face_zones,
            );
            if folds != 0 {
                failures.push(format!("{blbl} / {}: had {folds} skin folds", spec.name));
            }

            // 2. Non-trivial movement on every key (> 2 mm)
            let max_mm = verts
                .iter()
                .zip(plan.subdiv_verts.iter())
                .map(|(a, b)| a.sub(*b).length() * 1000.0)
                .fold(0.0_f64, f64::max);
            if max_mm < 2.0 {
                failures.push(format!(
                    "{blbl} / {}: max displacement {max_mm:.2} mm too small",
                    spec.name
                ));
            }

            // 3. Blink seam gap <= 0.5 mm and 0 cornea poke-through (clearance >= 0.5 mm)
            if spec.name == "blink" || spec.name == "blinkLeft" {
                let (gap_mm, clr_mm) = measure_blink_seam_and_clearance(
                    &plan.subdiv_verts,
                    verts,
                    &plan.subdiv_faces,
                    &plan.subdiv_face_zones,
                    hm.eye_l_center,
                    hm.eye_radius_m,
                    hm.head_ex,
                    hm.head_ey,
                    hm.head_ez,
                );
                if gap_mm > 0.50 {
                    failures.push(format!(
                        "{blbl} / {} left eye gap {gap_mm:.3} mm > 0.50 mm",
                        spec.name
                    ));
                }
                if clr_mm < 0.50 {
                    failures.push(format!(
                        "{blbl} / {} left eye cornea clearance {clr_mm:.3} mm < 0.50 mm",
                        spec.name
                    ));
                }
                if spec.name == "blink" {
                    eprintln!("[slice74] {blbl} blink: left gap={gap_mm:.3}mm clr={clr_mm:.3}mm");
                }
            }
            if spec.name == "blink" || spec.name == "blinkRight" {
                let (gap_mm, clr_mm) = measure_blink_seam_and_clearance(
                    &plan.subdiv_verts,
                    verts,
                    &plan.subdiv_faces,
                    &plan.subdiv_face_zones,
                    hm.eye_r_center,
                    hm.eye_radius_m,
                    hm.head_ex,
                    hm.head_ey,
                    hm.head_ez,
                );
                if gap_mm > 0.50 {
                    failures.push(format!(
                        "{blbl} / {} right eye gap {gap_mm:.3} mm > 0.50 mm",
                        spec.name
                    ));
                }
                if clr_mm < 0.50 {
                    failures.push(format!(
                        "{blbl} / {} right eye cornea clearance {clr_mm:.3} mm < 0.50 mm",
                        spec.name
                    ));
                }
                if spec.name == "blink" {
                    eprintln!("[slice74] {blbl} blink: right gap={gap_mm:.3}mm clr={clr_mm:.3}mm");
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "Item 1 expression failures ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn slice74_item1_gene_and_expression_keys_coexist_sparse_export_and_report() {
    let plan = prepare_person(make_params(PersonSex::Female, 25.0, true)).unwrap();
    let skel = make_face_rig(&plan.joints);
    let all_exprs = resolve_expression_names(Some("standard"), None).unwrap();

    // Name clash with an expression key must error cleanly.
    let bad_gene = PersonKeySpec {
        name: "happy".to_string(),
        ..PersonKeySpec::default()
    };
    let clash = finish_person_part_with_keys_and_expressions(&plan, &skel, &[bad_gene], &all_exprs);
    assert!(clash.is_err(), "expected name clash error");

    // Distinct gene key + 15 expression keys sit side by side cleanly in one mesh!
    let mut nose_p = BTreeMap::new();
    nose_p.insert(
        "nose".to_string(),
        RegionDialPatch {
            width: Some(1.30),
            ..RegionDialPatch::default()
        },
    );
    let gene_key = PersonKeySpec {
        name: "nose_wide".to_string(),
        region_patches: nose_p,
        ..PersonKeySpec::default()
    };
    let body = finish_person_part_with_keys_and_expressions(&plan, &skel, &[gene_key], &all_exprs)
        .expect("gene + expr coexistence");
    assert_eq!(body.game.morphs.len(), 16);

    let asset = Asset::new(
        "f3_woman".to_string(),
        vec![SceneNode::Skeleton(skel), SceneNode::Part(body)],
        None,
        None,
    )
    .unwrap()
    .with_style(crate::style::StyleKind::Neutral);
    let arts = crate::build_asset(&asset, RenderMode::None).expect("build_asset");
    assert!(arts.check.ok, "errors: {:?}", arts.check.errors);

    let person_rep = arts.check.person.as_ref().expect("report.person");
    let face = person_rep.face.as_ref().expect("report.person.face");
    assert_eq!(face.expressions.len(), 15);
    let mut total_expr_bytes = 0usize;
    for (i, er) in face.expressions.iter().enumerate() {
        assert_eq!(er.name, STANDARD_EXPRESSION_NAMES[i]);
        assert!(er.bytes > 0, "{}: bytes == 0", er.name);
        assert!(er.max_move_mm >= 2.0, "{}: max_move_mm = {}", er.name, er.max_move_mm);
        assert!(er.sparse, "{}: expected sparse export", er.name);
        total_expr_bytes += er.bytes;
    }
    assert!(person_rep.keys.contains_key("nose_wide"));
    assert!(person_rep.keys.contains_key("happy"));
    eprintln!(
        "[slice74] 15 sparse expression keys total GLB bytes = {} B ({:.1} KiB)",
        total_expr_bytes,
        total_expr_bytes as f64 / 1024.0
    );
}

#[test]
fn slice74_item2_eye_limits_face_rig_and_upper_lid_follow() {
    use crate::anim::{
        eye_down_lid_follow_weight, pose_scene_at_clip_time, Clip, Pose, Quat,
        EYE_GAZE_LIMIT_PITCH_DOWN_DEG, EYE_GAZE_LIMIT_PITCH_UP_DEG, EYE_GAZE_LIMIT_YAW_DEG,
    };
    use crate::person::build_face_rig_report;

    let plan = prepare_person(make_params(PersonSex::Female, 25.0, true)).unwrap();
    let fs = plan.face_spec.as_ref().expect("face_spec");
    let mut skel = make_face_rig(&plan.joints);
    // Attach the person's eye gaze clamps onto LeftEye/RightEye just like mw.person does.
    for b in &mut skel.bones {
        if b.name == "LeftEye" || b.name == "RightEye" {
            b.gaze_clamp = Some((
                fs.gaze_clamp_yaw_deg,
                fs.gaze_clamp_pitch_up_deg,
                fs.gaze_clamp_pitch_down_deg,
            ));
        }
    }

    // 1. Documented limits & face_rig geometry in Head bone's local frame
    let rig = build_face_rig_report(&plan, &skel).expect("face_rig");
    assert_eq!(rig.head_bone, "Head");
    assert_eq!(rig.limits.yaw_deg, EYE_GAZE_LIMIT_YAW_DEG);
    assert_eq!(rig.limits.pitch_up_deg, EYE_GAZE_LIMIT_PITCH_UP_DEG);
    assert_eq!(rig.limits.pitch_down_deg, EYE_GAZE_LIMIT_PITCH_DOWN_DEG);
    assert!(rig.safe_clamp.yaw_deg >= 18.0 && rig.safe_clamp.yaw_deg <= 30.0);
    assert!(rig.safe_clamp.pitch_up_deg >= 11.0 && rig.safe_clamp.pitch_up_deg <= 20.0);
    assert!(rig.safe_clamp.pitch_down_deg >= 10.0 && rig.safe_clamp.pitch_down_deg <= 25.0);
    assert!((rig.upper_lid_follow.ratio - 1.0 / 3.0).abs() < 0.01);

    let head_h = skel.bones[skel.bone_index("Head").unwrap()].head;
    let le_h = skel.bones[skel.bone_index("LeftEye").unwrap()].head;
    let re_h = skel.bones[skel.bone_index("RightEye").unwrap()].head;
    let le_recon = head_h.add(Vec3::new(
        rig.left_eye.center[0],
        rig.left_eye.center[1],
        rig.left_eye.center[2],
    ));
    let re_recon = head_h.add(Vec3::new(
        rig.right_eye.center[0],
        rig.right_eye.center[1],
        rig.right_eye.center[2],
    ));
    assert!(le_recon.sub(le_h).length() * 1000.0 < 0.01);
    assert!(re_recon.sub(re_h).length() * 1000.0 < 0.01);
    assert!(rig.left_eye.forward[2] > 0.98 && rig.right_eye.forward[2] > 0.98);
    assert!(rig.left_eye.center[0] > 0.015 && rig.right_eye.center[0] < -0.015);

    // 2. Upper-lid follow function: 0 on straight/up/yaw, ~1/3 on look-down
    let q_straight = Quat::IDENTITY;
    let q_up = Quat::from_axis_angle_deg(Vec3::new(1.0, 0.0, 0.0), -18.0);
    let q_yaw = Quat::from_axis_angle_deg(Vec3::new(0.0, 1.0, 0.0), 25.0);
    let q_down = Quat::from_axis_angle_deg(Vec3::new(1.0, 0.0, 0.0), 25.0);
    let gc = Some((
        fs.gaze_clamp_yaw_deg,
        fs.gaze_clamp_pitch_up_deg,
        fs.gaze_clamp_pitch_down_deg,
    ));
    assert_eq!(eye_down_lid_follow_weight(q_straight, gc), 0.0);
    assert_eq!(eye_down_lid_follow_weight(q_up, gc), 0.0);
    assert_eq!(eye_down_lid_follow_weight(q_yaw, gc), 0.0);
    let fw_down = eye_down_lid_follow_weight(q_down, gc);
    assert!(
        (0.28..=0.45).contains(&fw_down),
        "expected ~1/3 upper-lid follow on look-down, got {fw_down:.4}"
    );

    // 3. Posing a look-down clip lowers upper lid vertices AND exports coupled blinkLeft/blinkRight
    let all_exprs = resolve_expression_names(Some("standard"), None).unwrap();
    let body = finish_person_part_with_keys_and_expressions(&plan, &skel, &[], &all_exprs).unwrap();
    let mut rots = BTreeMap::new();
    rots.insert("LeftEye".to_string(), q_down);
    rots.insert("RightEye".to_string(), q_down);
    let p_down = Pose {
        rotations: rots,
        moves: BTreeMap::new(),
    };
    let clip = Clip::new(
        "look_down".to_string(),
        1.0,
        vec![(0.0, p_down.clone()), (1.0, p_down)],
        false,
    )
    .unwrap();
    let asset = Asset::new(
        "f3_look_down".to_string(),
        vec![SceneNode::Skeleton(skel), SceneNode::Part(body)],
        None,
        None,
    )
    .unwrap()
    .with_style(crate::style::StyleKind::Neutral)
    .with_clips(vec![clip.clone()])
    .unwrap();

    let rest_scene = asset.build_scene_mesh();
    let posed_scene = pose_scene_at_clip_time(&rest_scene, &clip, 0.5);
    // Measure upper-eyelid Y drop near left eye center
    let rest_body = &rest_scene.meshes[0];
    let posed_body = &posed_scene.meshes[0];
    let ec = plan.head_meta.eye_l_center;
    let er = plan.head_meta.eye_radius_m;
    let mut max_lid_drop_mm = 0.0_f64;
    for (tr0, tr1) in rest_body.triangles.iter().zip(posed_body.triangles.iter()) {
        for c in 0..3 {
            let p0 = tr0.v[c];
            let d = p0.sub(ec);
            if d.x.abs() < er * 0.7 && d.y > 0.0 && d.y < er * 0.9 && d.z > 0.0 {
                let drop = (p0.y - tr1.v[c].y) * 1000.0;
                if drop > max_lid_drop_mm {
                    max_lid_drop_mm = drop;
                }
            }
        }
    }
    assert!(
        max_lid_drop_mm >= 1.5,
        "upper lid failed to follow downward gaze (max_lid_drop={max_lid_drop_mm:.2} mm)"
    );

    // Verify report["person"]["face"]["rig"] and glTF weights channel on export
    let arts = crate::build_asset(&asset, RenderMode::None).expect("build_asset");
    assert!(arts.check.ok, "errors: {:?}", arts.check.errors);
    let rep_rig = arts
        .check
        .person
        .as_ref()
        .and_then(|p| p.face.as_ref())
        .and_then(|f| f.rig.as_ref())
        .expect("report.person.face.rig");
    assert_eq!(rep_rig, &rig);

    let (gl, _) = crate::gltf::parse_glb(arts.glb.as_ref().expect("glb")).expect("parse_glb");
    let anim = &gl["animations"][0];
    let has_weights = anim["channels"]
        .as_array()
        .unwrap()
        .iter()
        .any(|ch| ch["target"]["path"] == "weights");
    assert!(
        has_weights,
        "look_down clip must export coupled blinkLeft/blinkRight weights channel"
    );
    eprintln!(
        "[slice74] item2: safe_clamp=({:.0},{:.0},{:.0}) deg, fw_down={:.3}, lid_drop={:.2} mm",
        rig.safe_clamp.yaw_deg,
        rig.safe_clamp.pitch_up_deg,
        rig.safe_clamp.pitch_down_deg,
        fw_down,
        max_lid_drop_mm
    );
}

#[test]
fn slice74_item3_face_layer_disjoint_channels_and_active_morphs() {
    use crate::anim::{Clip, Pose, Quat};

    let plan = prepare_person(make_params(PersonSex::Female, 25.0, true)).unwrap();
    let skel = make_face_rig(&plan.joints);
    let all_exprs = resolve_expression_names(Some("standard"), None).unwrap();
    let body = finish_person_part_with_keys_and_expressions(&plan, &skel, &[], &all_exprs).unwrap();

    // 1. Body clip touching Spine (must NOT emit channels for untouched LeftEye/RightEye/Jaw)
    let mut b_rots = BTreeMap::new();
    b_rots.insert("Spine".to_string(), Quat::from_axis_angle_deg(Vec3::new(0.0, 1.0, 0.0), 8.0));
    let body_clip = Clip::new(
        "body_sway".to_string(),
        1.0,
        vec![
            (0.0, Pose::empty()),
            (0.5, Pose { rotations: b_rots, moves: BTreeMap::new() }),
            (1.0, Pose::empty()),
        ],
        true,
    )
    .unwrap();

    // 2. Face-layer morph-only clip (smile)
    let mut smile_morphs = BTreeMap::new();
    smile_morphs.insert("happy".to_string(), vec![(0.0, 0.0), (0.5, 0.85), (1.0, 0.0)]);
    let mut smile_clip =
        Clip::new_with_morphs("smile".to_string(), 1.0, Vec::new(), smile_morphs, false).unwrap();
    smile_clip.face_layer = true;

    // 3. Face-layer eye clip (look_down) touching ONLY LeftEye/RightEye + coupled lid follow
    let mut eye_rots = BTreeMap::new();
    let q_down = Quat::from_axis_angle_deg(Vec3::new(1.0, 0.0, 0.0), 18.0);
    eye_rots.insert("LeftEye".to_string(), q_down);
    eye_rots.insert("RightEye".to_string(), q_down);
    let mut look_clip = Clip::new(
        "look_down_layer".to_string(),
        1.0,
        vec![
            (0.0, Pose::empty()),
            (0.5, Pose { rotations: eye_rots, moves: BTreeMap::new() }),
            (1.0, Pose::empty()),
        ],
        true,
    )
    .unwrap();
    look_clip.face_layer = true;

    let asset = Asset::new(
        "f4_layers".to_string(),
        vec![SceneNode::Skeleton(skel), SceneNode::Part(body)],
        None,
        None,
    )
    .unwrap()
    .with_style(crate::style::StyleKind::Neutral)
    .with_clips(vec![body_clip, smile_clip, look_clip])
    .unwrap();

    let arts = crate::build_asset(&asset, RenderMode::None).expect("build_asset");
    assert!(arts.check.ok, "errors: {:?}", arts.check.errors);
    let (gl, _) = crate::gltf::parse_glb(arts.glb.as_ref().expect("glb")).expect("parse_glb");
    let anims = gl["animations"].as_array().unwrap();
    assert_eq!(anims.len(), 3);

    let nodes = gl["nodes"].as_array().unwrap();
    let anim_by_name = |name: &str| anims.iter().find(|a| a["name"] == name).unwrap();

    // Body clip has NO weights and NO LeftEye/RightEye/Jaw tracks
    let a_body = anim_by_name("body_sway");
    for ch in a_body["channels"].as_array().unwrap() {
        assert_ne!(ch["target"]["path"], "weights");
        let nname = nodes[ch["target"]["node"].as_u64().unwrap() as usize]["name"]
            .as_str()
            .unwrap_or("");
        assert!(!matches!(nname, "LeftEye" | "RightEye" | "Jaw"), "body clip touched {nname}");
    }

    // Smile face-layer clip has ONLY weights and `extras.meshwright.active_morphs == ["happy"]`
    let a_smile = anim_by_name("smile");
    for ch in a_smile["channels"].as_array().unwrap() {
        assert_eq!(ch["target"]["path"], "weights");
    }
    assert_eq!(
        a_smile["extras"]["meshwright"]["active_morphs"],
        serde_json::json!(["happy"])
    );
    assert_eq!(a_smile["extras"]["meshwright"]["face_layer"], serde_json::json!(true));

    // Look face-layer clip touches ONLY LeftEye/RightEye bones + coupled blinkLeft/blinkRight weights
    let a_look = anim_by_name("look_down_layer");
    for ch in a_look["channels"].as_array().unwrap() {
        let path = ch["target"]["path"].as_str().unwrap();
        if path != "weights" {
            let nname = nodes[ch["target"]["node"].as_u64().unwrap() as usize]["name"]
                .as_str()
                .unwrap_or("");
            assert!(matches!(nname, "LeftEye" | "RightEye"), "look_down_layer touched {nname}");
        }
    }
    assert_eq!(
        a_look["extras"]["meshwright"]["active_morphs"],
        serde_json::json!(["blinkLeft", "blinkRight"])
    );
}
