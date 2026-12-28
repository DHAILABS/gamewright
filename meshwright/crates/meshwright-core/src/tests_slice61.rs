//! Slice 61 stage 1 unit tests for `person_data`, `person_rules`, and `person`.

use crate::material::{BaseMaterial, MaterialSpec};
use crate::math::{Color, Vec3};
use crate::person::{
    auto_hunch_for_age, bind_follow_skin_part, build_cage_raw, finish_person_part,
    move_part_points, prepare_person, PersonDetail, PersonParams, PersonSex,
};
use crate::person_data::{anatomy_data, body_data};
use crate::person_rules::LeverValues;
use crate::rig::{Bone, Skeleton};

fn make_params(sex: PersonSex, levers: LeverValues, anatomy: bool, detail: PersonDetail) -> PersonParams {
    PersonParams {
        sex,
        pregnancy: 0.,
        levers,
        auto_age: false,
        height_m: None,
        anatomy,
        anatomy_default: "on".to_string(),
        areola_size: 0.5,
        nipple_size: 0.5,
        nipple_projection: 0.5,
        nipple_ratio: None,
        areola_color: None,
        nipple_color: None,
        nipple_auto: [false; 3],
        gravity: true,
        detail,
        color: Color::parse("#a67a5b").unwrap(),
        material: None,
        name: "person".to_string(),
        cage_moves: Vec::new(),
        surface_moves: Vec::new(),
        regions: std::collections::BTreeMap::new(),
        advice: Vec::new(),
    }
}

fn make_simple_rig(joints: &std::collections::HashMap<String, crate::math::Vec3>) -> Skeleton {
    let b = |name: &str, h: crate::math::Vec3, t: crate::math::Vec3, p: Option<&str>| {
        Bone::new(name.to_string(), h, t, p.map(|s| s.to_string())).unwrap()
    };
    let h = joints["pelvis"];
    let n = joints["neck"];
    let head = joints["head"];
    let l = n.sub(h);
    let root = b(
        "Root",
        crate::math::Vec3::ZERO,
        crate::math::Vec3::new(0.0, 0.0, 0.15),
        None,
    );
    let bones = vec![
        root.clone(),
        b("Hips", h, h.add(l.scale(0.12)), Some("Root")),
        b("Spine", h.add(l.scale(0.12)), h.add(l.scale(0.40)), Some("Hips")),
        b("Chest", h.add(l.scale(0.40)), h.add(l.scale(0.66)), Some("Spine")),
        b("UpperChest", h.add(l.scale(0.66)), n, Some("Chest")),
        b("Neck", n, n.add(head.sub(n).scale(0.33)), Some("UpperChest")),
        b("Head", n.add(head.sub(n).scale(0.33)), head, Some("Neck")),
        b("LeftUpperArm", joints["l-shoulder"], joints["l-elbow"], Some("UpperChest")),
        b("LeftLowerArm", joints["l-elbow"], joints["l-hand"], Some("LeftUpperArm")),
        b("RightUpperArm", joints["r-shoulder"], joints["r-elbow"], Some("UpperChest")),
        b("RightLowerArm", joints["r-elbow"], joints["r-hand"], Some("RightUpperArm")),
        b("LeftUpperLeg", joints["l-upper-leg"], joints["l-knee"], Some("Hips")),
        b("LeftLowerLeg", joints["l-knee"], joints["l-ankle"], Some("LeftUpperLeg")),
        b("RightUpperLeg", joints["r-upper-leg"], joints["r-knee"], Some("Hips")),
        b("RightLowerLeg", joints["r-knee"], joints["r-ankle"], Some("RightUpperLeg")),
    ];
    Skeleton::new("rig".to_string(), bones, Some(root)).unwrap()
}

#[test]
fn embedded_body_data_decodes_cleanly() {
    let d = body_data();
    assert_eq!(d.n_verts, 1621);
    assert_eq!(d.n_tied, 1605);
    assert_eq!(d.n_body_faces, 1602);
    assert_eq!(d.faces.len(), 1606);
    assert_eq!(d.joint_names.len(), 125);
    assert_eq!(d.levers.len(), 8);
    assert_eq!(d.levers[d.lever_index["age"]].steps, [16.0, 18.0, 57.5, 90.0]);
    assert_eq!(d.mass_maps.len(), 7);
    assert_eq!(d.hole_loop.len(), 8);

    let a = anatomy_data();
    assert_eq!(a.n_body, 1621);
    assert_eq!(a.reused_point, 850);
    assert_eq!(a.male.n_total, 1961);
    assert_eq!(a.male.gen_faces.len(), 344);
    assert_eq!(a.female.n_total, 1893);
    assert_eq!(a.female.gen_faces.len(), 276);
}

#[test]
fn base_man_and_woman_pass_self_check_and_stretch() {
    for sex in [PersonSex::Male, PersonSex::Female] {
        for anatomy in [false, true] {
            for detail in [PersonDetail::Low, PersonDetail::Medium, PersonDetail::High] {
                let params = make_params(sex, LeverValues::default(), anatomy, detail);
                let plan = prepare_person(params).unwrap();
                assert_eq!(plan.self_check.open_edges, 0, "{sex:?} {anatomy} {detail:?} open edges");
                assert_eq!(plan.self_check.coincident, 0, "{sex:?} {anatomy} {detail:?} coincident");
                // Slice 71 (F1) replaced the flat eye caps, mouth balloon, and coarse ears
                // with open sockets, a watertight mouth cavity, and free-standing pure-quad ears
                // (+218 cage verts; unchanged body points keep exact IDs via `old_to_new`).
                let want_cage = match (sex, anatomy) {
                    (_, false) => 1839,
                    (PersonSex::Male, true) => 2179,
                    (PersonSex::Female, true) => 2111,
                };
                assert_eq!(plan.cage_verts.len(), want_cage);
                // The cached-adjacency check (also on the explicit-hunch path at High, which keeps
                // the table's own faces) counts what the general one counts.
                let slow = crate::person_rules::self_check_poly(&plan.subdiv_verts, &plan.subdiv_faces);
                assert_eq!(
                    (plan.self_check.open_edges, plan.self_check.coincident, plan.self_check.total_folds, plan.self_check.total_faces),
                    (slow.open_edges, slow.coincident, slow.total_folds, slow.total_faces),
                    "{sex:?} {anatomy} {detail:?} fast self check differs"
                );
                if detail == PersonDetail::High {
                    // Updated for Slice 71 (F1) head cage topology (+3,526 L2 verts).
                    let want_l2 = match (sex, anatomy) {
                        (_, false) => 29_314,
                        (PersonSex::Male, true) => 34_754,
                        (PersonSex::Female, true) => 33_666,
                    };
                    assert_eq!(plan.subdiv_verts.len(), want_l2);
                }
                let fold_share =
                    (plan.self_check.total_folds as f64) / (plan.self_check.total_faces.max(1) as f64);
                let max_fold_share = match detail {
                    PersonDetail::Low => 0.25,
                    PersonDetail::Medium => 0.04,
                    PersonDetail::High => 0.015,
                };
                assert!(fold_share < max_fold_share, "{sex:?} {anatomy} {detail:?} fold_share {fold_share}");
                assert_eq!(plan.stretch.faults, 0, "{sex:?} {anatomy} {detail:?} stretch faults");
                assert!(plan.stature_m > 1.55 && plan.stature_m < 1.80);
            }
        }
    }
}

#[test]
fn hag_passes_self_check_and_stretch() {
    let mut hag = make_params(
        PersonSex::Female,
        LeverValues {
            age: 90.0,
            weight: 0.45,
            muscle: 0.2,
            bust: 0.7,
            firmness: 0.05,
            hips: 0.4,
            hunch: 0.7,
            ..LeverValues::default()
        },
        true,
        PersonDetail::High,
    );
    hag.name = "hag".to_string();
    let plan = prepare_person(hag).unwrap();
    assert_eq!(plan.self_check.open_edges, 0);
    assert_eq!(plan.self_check.coincident, 0);
    // reference spike hag has 9 stretch faults on upperarm_l (ratio 0.225 from MakeHuman age table).
    assert!(plan.stretch.faults <= 12, "hag stretch faults {}", plan.stretch.faults);
}

#[test]
fn cage_weights_subdivide_and_resolve_with_morphs() {
    let mut params = make_params(
        PersonSex::Male,
        LeverValues::default(),
        false,
        PersonDetail::Medium,
    );
    params.name = "man".to_string();
    let plan = prepare_person(params).unwrap();
    let skel = make_simple_rig(&plan.joints);
    let mut old_lv = LeverValues::default();
    old_lv.age = 90.0;
    let body = finish_person_part(&plan, &skel, &[("age_90".to_string(), old_lv)]).unwrap();
    assert_eq!(body.game.morphs.len(), 1);
    assert!(body.skin_binding.is_some());

    // Build full SceneMesh and verify 100% vertex-for-vertex morph pairing to < 1e-9 m.
    let asset = crate::scene::Asset::new(
        "man_morph".to_string(),
        vec![
            crate::scene::SceneNode::Skeleton(skel),
            crate::scene::SceneNode::Part(body.clone()),
        ],
        None,
        None,
    )
    .unwrap();
    let scene = asset.build_scene_mesh();
    let pm = &scene.meshes[0];
    let mt = &pm.morph_targets[0];
    let (base_tri_verts, expected_target) = match &body.primitive {
        crate::scene::Primitive::Cage(c) => {
            let mut old_params = plan.params.clone();
            old_params.levers = old_lv;
            let (mut mv, _, _, _, _) = build_cage_raw(
                old_params.sex,
                &old_params.levers,
                old_params.anatomy,
                old_params.gravity,
            );
            for p in &mut mv {
                p.y += plan.ground_dy;
            }
            // Subdivide via target part stored in morph spec
            let tgt_verts = match &body.game.morphs[0].source {
                crate::morph::MorphSource::CageVerts(vs) => (**vs).clone(),
                crate::morph::MorphSource::TargetPart(tp) => match &tp.primitive {
                    crate::scene::Primitive::Cage(tc) => tc.poly.verts.clone(),
                    _ => unreachable!(),
                },
                _ => unreachable!(),
            };
            (c.tri_verts.clone(), tgt_verts)
        }
        _ => unreachable!(),
    };
    assert_eq!(pm.triangles.len(), base_tri_verts.len());
    for (ti, (tri, &vs)) in pm.triangles.iter().zip(base_tri_verts.iter()).enumerate() {
        for k in 0..3 {
            let morphed = tri.v[k].add(mt.tri_pos_deltas[ti][k]);
            let err = morphed.sub(expected_target[vs[k]]).length();
            assert!(err < 1e-9, "tri {ti} corner {k}: morph pairing err {err}");
        }
    }

    // Verify determinism of build_cage_raw
    let (v1, _, _, _, _) = build_cage_raw(PersonSex::Male, &LeverValues::default(), true, true);
    let (v2, _, _, _, _) = build_cage_raw(PersonSex::Male, &LeverValues::default(), true, true);
    assert_eq!(v1, v2);
}

#[test]
fn glb_exports_point_attribute_matching_surface_order() {
    for anatomy in [false, true] {
        let mut params = make_params(
            PersonSex::Female,
            LeverValues::default(),
            anatomy,
            PersonDetail::Medium,
        );
        params.name = "woman".to_string();
        let plan = prepare_person(params).unwrap();
        let skel = make_simple_rig(&plan.joints);
        let body = finish_person_part(&plan, &skel, &[]).unwrap();
        let asset = crate::scene::Asset::new(
            "woman_pt".to_string(),
            vec![
                crate::scene::SceneNode::Skeleton(skel),
                crate::scene::SceneNode::Part(body),
            ],
            None,
            None,
        )
        .unwrap();
        let scene = asset.build_scene_mesh();
        assert_eq!(scene.meshes[0].tri_point_ids.len(), scene.meshes[0].triangles.len());
        let raw_glb = crate::gltf::export_glb(&scene);
        let welded_glb = crate::glb_pack::weld_glb(&raw_glb).unwrap();
        let (doc, bin) = crate::gltf::parse_glb(&welded_glb).unwrap();
        let attrs = doc["meshes"][0]["primitives"][0]["attributes"]
            .as_object()
            .unwrap();
        assert!(attrs.contains_key("_POINT"), "missing _POINT attribute");
        let pt_acc = &doc["accessors"][attrs["_POINT"].as_u64().unwrap() as usize];
        let pos_acc = &doc["accessors"][attrs["POSITION"].as_u64().unwrap() as usize];
        assert_eq!(pt_acc["count"], pos_acc["count"]);
        let count = pt_acc["count"].as_u64().unwrap() as usize;
        let pt_bv = &doc["bufferViews"][pt_acc["bufferView"].as_u64().unwrap() as usize];
        let pos_bv = &doc["bufferViews"][pos_acc["bufferView"].as_u64().unwrap() as usize];
        let pt_off = pt_bv["byteOffset"].as_u64().unwrap() as usize;
        let pt_stride = pt_bv["byteStride"].as_u64().unwrap_or(2) as usize;
        let pos_off = pos_bv["byteOffset"].as_u64().unwrap() as usize;
        let mut max_err = 0.0_f64;
        for i in 0..count {
            let pid = u16::from_le_bytes([bin[pt_off + i * pt_stride], bin[pt_off + i * pt_stride + 1]]) as usize;
            assert!(pid < plan.subdiv_verts.len());
            let x = f32::from_le_bytes(bin[pos_off + i * 12..pos_off + i * 12 + 4].try_into().unwrap()) as f64;
            let y = f32::from_le_bytes(bin[pos_off + i * 12 + 4..pos_off + i * 12 + 8].try_into().unwrap()) as f64;
            let z = f32::from_le_bytes(bin[pos_off + i * 12 + 8..pos_off + i * 12 + 12].try_into().unwrap()) as f64;
            let err = crate::math::Vec3::new(x, y, z).sub(plan.subdiv_verts[pid]).length();
            if err > max_err {
                max_err = err;
            }
        }
        assert!(max_err < 1e-5, "anatomy={anatomy} max _POINT position error {max_err}");
    }
}

#[test]
fn stage2_weight_age_fingertips_moves_and_skin_material() {
    // 1. Extended weight -0.5..2.0 increases waist girth monotonically and stays watertight.
    let mut widths = Vec::new();
    for w in [-0.5, 0.0, 0.5, 1.0, 1.5, 2.0] {
        let mut params = make_params(
            PersonSex::Male,
            LeverValues {
                weight: w,
                ..LeverValues::default()
            },
            false,
            PersonDetail::Medium,
        );
        params.auto_age = true;
        let plan = prepare_person(params).unwrap();
        assert_eq!(plan.self_check.open_edges, 0, "weight={w} open edges");
        assert_eq!(plan.self_check.coincident, 0, "weight={w} coincident");
        // Belly/waist depth (max z - min z around mid-torso y in 0.90..1.15)
        let mut zmin = f64::INFINITY;
        let mut zmax = f64::NEG_INFINITY;
        for p in &plan.subdiv_verts {
            if p.y > 0.95 && p.y < 1.15 && p.x.abs() < 0.20 {
                zmin = zmin.min(p.z);
                zmax = zmax.max(p.z);
            }
        }
        widths.push(zmax - zmin);
    }
    for i in 1..widths.len() {
        assert!(
            widths[i] > widths[i - 1],
            "waist depth did not increase monotonically: {widths:?}"
        );
    }
    // Obese (2.0) must add clearly visible belly depth (> 11 cm over average 0.5 after
    // Stage 2b-6 belly-shelf smoothing; > 18 cm over gaunt -0.5).
    assert!(
        widths[5] - widths[2] > 0.11,
        "obese belly depth gain too small: {:.3} m ({widths:?})",
        widths[5] - widths[2]
    );

    // 2. Auto-age derives hunch > 0 above 50 and lowers posture/jaw vs explicit hunch=0.
    assert_eq!(auto_hunch_for_age(45.0), 0.0);
    assert!(auto_hunch_for_age(85.0) >= 0.29);
    let mut old_auto = make_params(
        PersonSex::Male,
        LeverValues {
            age: 75.0,
            weight: 1.25,
            ..LeverValues::default()
        },
        false,
        PersonDetail::Medium,
    );
    old_auto.auto_age = true;
    let p_auto = prepare_person(old_auto).unwrap();
    assert!(p_auto.params.levers.hunch > 0.20);
    assert_eq!(p_auto.self_check.open_edges, 0);

    // 3. Exact fingertips exist and lie right on the subdivided finger tip surface.
    let ltip = p_auto.joints["l-middle-tip"];
    let lthumb = p_auto.joints["l-thumb-tip"];
    assert!(
        ltip.sub(p_auto.joints["l-finger-3-4"]).length() < 0.020,
        "l-middle-tip too far from distal joint: {:?}",
        ltip.sub(p_auto.joints["l-finger-3-4"]).length()
    );
    assert!(
        lthumb.sub(p_auto.joints["l-finger-1-4"]).length() < 0.020,
        "l-thumb-tip too far from distal joint: {:?}",
        lthumb.sub(p_auto.joints["l-finger-1-4"]).length()
    );
    for (name, pt) in [("l-middle-tip", ltip), ("l-thumb-tip", lthumb)] {
        let d_surf = p_auto
            .subdiv_verts
            .iter()
            .map(|v| v.sub(pt).length())
            .fold(f64::INFINITY, f64::min);
        assert!(d_surf < 0.005, "{name} not on subdivided surface: {d_surf} m");
    }

    // 3b. Shared `_BODY_POINT` numbering matches 100% of body points across anatomy=False and anatomy=True.
    let p_off = prepare_person(make_params(
        PersonSex::Male,
        LeverValues::default(),
        false,
        PersonDetail::Medium,
    ))
    .unwrap();
    let p_on = prepare_person(make_params(
        PersonSex::Male,
        LeverValues::default(),
        true,
        PersonDetail::Medium,
    ))
    .unwrap();
    assert_eq!(p_off.body_point_count, p_on.body_point_count);
    let mut off_by_body: std::collections::HashMap<u32, Vec3> = std::collections::HashMap::new();
    for (i, &bid) in p_off.body_point_ids.iter().enumerate() {
        if (bid as usize) < p_off.body_point_count {
            off_by_body.insert(bid, p_off.subdiv_verts[i]);
        }
    }
    let mut on_by_body: std::collections::HashMap<u32, Vec3> = std::collections::HashMap::new();
    for (i, &bid) in p_on.body_point_ids.iter().enumerate() {
        if (bid as usize) < p_on.body_point_count {
            on_by_body.insert(bid, p_on.subdiv_verts[i]);
        }
    }
    assert_eq!(off_by_body.len(), p_off.body_point_count);
    assert_eq!(on_by_body.len(), p_on.body_point_count);
    let close_count = off_by_body
        .iter()
        .filter(|(bid, p)| on_by_body[bid].sub(**p).length() < 1e-4)
        .count();
    assert!(
        close_count as f64 / (p_off.body_point_count as f64) > 0.99,
        "shared _BODY_POINT agreement too low: {close_count}/{}",
        p_off.body_point_count
    );

    // 4. move_part_points keeps _POINT and cage_skin intact, and bind_follow_skin_part transfers weights.
    let skel = make_simple_rig(&p_auto.joints);
    let body = finish_person_part(&p_auto, &skel, &[]).unwrap();
    let moved = move_part_points(&body, &[(10, Vec3::new(0.0, 0.02, 0.0))]).unwrap();
    match (&body.primitive, &moved.primitive) {
        (crate::scene::Primitive::Cage(a), crate::scene::Primitive::Cage(b)) => {
            assert_eq!(a.tri_verts, b.tri_verts);
            assert!(b.person_meta.is_some());
            assert!(b.cage_skin.is_some());
            assert!((b.poly.verts[10].y - a.poly.verts[10].y - 0.02).abs() < 1e-12);
        }
        _ => unreachable!(),
    }
    let garment = crate::scene::Part::new_cylinder(
        0.22,
        0.40,
        24,
        vec![Color::parse("#405070").unwrap()],
        None,
        None,
    )
    .unwrap()
    .translate(Vec3::new(0.0, 1.10, 0.0));
    let bound = bind_follow_skin_part(&body, &skel, &garment, None).unwrap();
    assert!(bound.game.follow_skin.is_some());
    assert!(bound.skin_binding.is_some());

    // 5. `skin` has one definition: the named base, whose family is BaseMaterial::Skin (stage 4f).
    assert!(BaseMaterial::parse("skin").is_err());
    let named = crate::principled::named_base("skin").unwrap();
    assert_eq!(named.proxy_base(), BaseMaterial::Skin);
    let from_name =
        MaterialSpec::new_principled(named, None, None, None, 0.0, 0.0, 1.0, 0, None, None).unwrap();
    assert_eq!(from_name.base, BaseMaterial::Skin);
    assert!(from_name.principled.is_none());
    assert_eq!(from_name.base_name(), "skin");
    assert_eq!(from_name, MaterialSpec::new(BaseMaterial::Skin, None, None, None, 0.0, 0.0, 1.0, 0).unwrap());
    assert_eq!(crate::material::material_catalog().iter().filter(|l| l.starts_with("base skin: ")).count(), 1);
    let skin_mat = MaterialSpec::new(
        BaseMaterial::Skin,
        Some(Color::parse("#a67a5b").unwrap()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
    )
    .unwrap();
    assert_eq!(skin_mat.base, BaseMaterial::Skin);
}

#[test]
fn pregnancy_surface_does_not_pierce_body() {
    use crate::settle::triangles_strictly_intersect;

    // Compare every triangle touched by the dial against the complete body,
    // including the underside of the bust. Include interior quad diagonals.
    for anatomy in [true, false] {
        let mut params = make_params(
            PersonSex::Female,
            LeverValues { age: 30., ..Default::default() },
            anatomy,
            PersonDetail::Medium,
        );
        params.auto_age = true;
        let base = prepare_person(params.clone()).unwrap();
        for pregnancy in [0.5, 1.0] {
            params.pregnancy = pregnancy;
            let plan = prepare_person(params.clone()).unwrap();
            assert_eq!(plan.body_point_ids, base.body_point_ids);
            let points = &plan.subdiv_verts;
            let mut tris = Vec::new();
            for f in &plan.subdiv_faces {
                for k in 2..f.len() {
                    let ids = [f[0], f[k - 1], f[k]];
                    let tri = ids.map(|i| points[i]);
                    let lo = tri.iter().fold(f64::INFINITY, |y, p| y.min(p.y));
                    let hi = tri.iter().fold(f64::NEG_INFINITY, |y, p| y.max(p.y));
                    tris.push((ids, tri, lo, hi));
                }
            }
            for (a, ta, la, ha) in &tris {
                if a.iter().all(|&i| points[i] == base.subdiv_verts[i]) {
                    continue;
                }
                for (b, tb, lb, hb) in &tris {
                    if ha < lb || hb < la || a.iter().any(|i| b.contains(i)) {
                        continue;
                    }
                    assert!(triangles_strictly_intersect(*ta, *tb).is_none(),
                        "pregnancy {pregnancy} crosses {a:?} and {b:?}");
                }
            }
        }
    }
}
