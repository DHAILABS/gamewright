//! Pure-Rust unit tests for slice 68: shape keys from any `person()` setting,
//! sparse keys & per-key reports, bone offsets per key, and keys following onto fitted parts.

use std::collections::BTreeMap;
use std::time::Instant;

use crate::math::{Color, Vec3};
use crate::morph::MorphSource;
use crate::person::{
    finish_person_part_with_keys, prepare_person, PersonDetail, PersonParams, PersonPlan,
    PersonSex,
};
use crate::person_keys::{PersonKeySpec, RegionDialPatch};
use crate::person_rules::{BustShape, LeverValues, RegionDial};
use crate::rig::{Bone, Skeleton};
use crate::scene::{Part, Primitive};

fn default_params(sex: PersonSex, detail: PersonDetail) -> PersonParams {
    PersonParams {
        sex,
        pregnancy: 0.0,
        nipple_auto: [true; 3],
        levers: LeverValues::default(),
        auto_age: true,
        height_m: None,
        anatomy: true,
        anatomy_default: "on".to_string(),
        areola_size: 0.5,
        nipple_size: 0.5,
        nipple_projection: 0.5,
        nipple_ratio: None,
        areola_color: None,
        nipple_color: None,
        gravity: true,
        detail,
        color: Color::parse("#a67a5b").unwrap(),
        material: None,
        name: "person".to_string(),
        cage_moves: Vec::new(),
        surface_moves: Vec::new(),
        regions: BTreeMap::new(),
        advice: Vec::new(),
    }
}

fn make_skel(plan: &PersonPlan) -> Skeleton {
    let b = |name: &str, h: Vec3, t: Vec3, p: Option<&str>| {
        Bone::new(name.to_string(), h, t, p.map(|s| s.to_string())).unwrap()
    };
    let h = plan.joints["pelvis"];
    let n = plan.joints["neck"];
    let head = plan.joints["head"];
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
        b("LeftUpperArm", plan.joints["l-shoulder"], plan.joints["l-elbow"], Some("UpperChest")),
        b("LeftLowerArm", plan.joints["l-elbow"], plan.joints["l-hand"], Some("LeftUpperArm")),
        b("LeftHand", plan.joints["l-hand"], plan.joints["l-middle-tip"], Some("LeftLowerArm")),
        b("RightUpperArm", plan.joints["r-shoulder"], plan.joints["r-elbow"], Some("UpperChest")),
        b("RightLowerArm", plan.joints["r-elbow"], plan.joints["r-hand"], Some("RightUpperArm")),
        b("RightHand", plan.joints["r-hand"], plan.joints["r-middle-tip"], Some("RightLowerArm")),
        b("LeftUpperLeg", plan.joints["l-upper-leg"], plan.joints["l-knee"], Some("Hips")),
        b("LeftLowerLeg", plan.joints["l-knee"], plan.joints["l-ankle"], Some("LeftUpperLeg")),
        b("LeftFoot", plan.joints["l-ankle"], plan.joints["l-foot-1"], Some("LeftLowerLeg")),
        b("RightUpperLeg", plan.joints["r-upper-leg"], plan.joints["r-knee"], Some("Hips")),
        b("RightLowerLeg", plan.joints["r-knee"], plan.joints["r-ankle"], Some("RightUpperLeg")),
        b("RightFoot", plan.joints["r-ankle"], plan.joints["r-foot-1"], Some("RightLowerLeg")),
    ];
    Skeleton::new("rig".to_string(), bones, Some(root)).expect("skeleton")
}

fn key_verts(body: &Part, name: &str) -> Vec<Vec3> {
    let spec = body
        .game
        .morphs
        .iter()
        .find(|m| m.name == name)
        .unwrap_or_else(|| panic!("missing morph {name:?}"));
    match &spec.source {
        MorphSource::CageVerts(vs) => (**vs).clone(),
        other => panic!("expected CageVerts for {name:?}, got {other:?}"),
    }
}

fn max_diff_mm(a: &[Vec3], b: &[Vec3], dy: f64) -> f64 {
    assert_eq!(a.len(), b.len(), "surface vertex count mismatch");
    let mut worst = 0.0_f64;
    for (pa, pb) in a.iter().zip(b.iter()) {
        let shifted = Vec3::new(pb.x, pb.y + dy, pb.z);
        worst = worst.max(pa.sub(shifted).length() * 1000.0);
    }
    worst
}

#[test]
fn slice68_item1_keys_from_each_setting_match_direct_build() {
    // 1. Male with lever, region, cage_move, and surface_move keys.
    let base_p = default_params(PersonSex::Male, PersonDetail::Medium);
    let base_plan = prepare_person(base_p.clone()).expect("base plan");
    let skel = make_skel(&base_plan);

    let mut lever_lv = base_plan.params.levers;
    lever_lv.hips = 0.8;
    let lever_spec = PersonKeySpec {
        name: "hips_wide".to_string(),
        levers: Some(lever_lv),
        ..PersonKeySpec::default()
    };

    let mut nose_patches = BTreeMap::new();
    nose_patches.insert(
        "nose".to_string(),
        RegionDialPatch {
            width: Some(1.35),
            ..RegionDialPatch::default()
        },
    );
    let region_spec = PersonKeySpec {
        name: "nose_width_high".to_string(),
        region_patches: nose_patches,
        ..PersonKeySpec::default()
    };

    let surf_spec = PersonKeySpec {
        name: "cheek_poke".to_string(),
        extra_surface_moves: vec![(120, Vec3::new(0.004, 0.002, 0.006))],
        ..PersonKeySpec::default()
    };

    let cage_spec = PersonKeySpec {
        name: "cage_nudge".to_string(),
        extra_cage_moves: vec![(10, Vec3::new(0.005, 0.0, 0.003))],
        ..PersonKeySpec::default()
    };

    let body = finish_person_part_with_keys(
        &base_plan,
        &skel,
        &[lever_spec, region_spec, surf_spec, cage_spec],
    )
    .expect("finish with keys");

    // Check lever key vs direct build.
    let mut dir_lever = base_p.clone();
    dir_lever.levers.hips = 0.8;
    let dir_lever_plan = prepare_person(dir_lever).expect("direct lever");
    let err_lever = max_diff_mm(
        &key_verts(&body, "hips_wide"),
        &dir_lever_plan.subdiv_verts,
        base_plan.ground_dy - dir_lever_plan.ground_dy,
    );
    assert!(err_lever < 0.01, "lever key mismatch {err_lever:.6} mm");

    // Check region key vs direct build (dy == 0 for nose!).
    let mut dir_reg = base_p.clone();
    dir_reg.regions.insert(
        "nose".to_string(),
        RegionDial {
            width: 1.35,
            ..RegionDial::default()
        },
    );
    let dir_reg_plan = prepare_person(dir_reg).expect("direct region");
    let err_reg = max_diff_mm(&key_verts(&body, "nose_width_high"), &dir_reg_plan.subdiv_verts, 0.0);
    assert!(err_reg < 0.01, "region key mismatch {err_reg:.6} mm");

    // Check surface_moves key vs direct build.
    let mut dir_surf = base_p.clone();
    dir_surf.surface_moves.push((120, Vec3::new(0.004, 0.002, 0.006)));
    let dir_surf_plan = prepare_person(dir_surf).expect("direct surf");
    let err_surf = max_diff_mm(&key_verts(&body, "cheek_poke"), &dir_surf_plan.subdiv_verts, 0.0);
    assert!(err_surf < 0.01, "surface_moves key mismatch {err_surf:.6} mm");

    // Check cage_moves key vs direct build.
    let mut dir_cage = base_p.clone();
    dir_cage.cage_moves.push((10, Vec3::new(0.005, 0.0, 0.003)));
    let dir_cage_plan = prepare_person(dir_cage).expect("direct cage");
    let err_cage = max_diff_mm(
        &key_verts(&body, "cage_nudge"),
        &dir_cage_plan.subdiv_verts,
        base_plan.ground_dy - dir_cage_plan.ground_dy,
    );
    assert!(err_cage < 0.01, "cage_moves key mismatch {err_cage:.6} mm");

    // Check morph_errors_mm reported for every key; surface_moves is strictly linear (0 mm).
    if let Primitive::Cage(ref cage) = body.primitive {
        let meta = cage.person_meta.as_ref().unwrap();
        assert_eq!(meta.morph_errors_mm.len(), 4);
        assert!(meta.morph_errors_mm["cheek_poke"] < 1e-4);
        assert!(meta.morph_errors_mm["nose_width_high"] >= 0.0);
    } else {
        panic!("expected Cage primitive");
    }

    // 2. Female adult with bust shape dial key vs direct build.
    let mut fem_p = default_params(PersonSex::Female, PersonDetail::Medium);
    fem_p.levers.bust = 1.0;
    let fem_plan = prepare_person(fem_p.clone()).expect("fem plan");
    let fem_skel = make_skel(&fem_plan);
    let mut bs_lv = fem_plan.params.levers;
    bs_lv.bust_shape = [
        BustShape {
            projection: 0.9,
            upper: 0.2,
            ..BustShape::default()
        };
        2
    ];
    let bs_spec = PersonKeySpec {
        name: "bust_proj_high".to_string(),
        levers: Some(bs_lv),
        ..PersonKeySpec::default()
    };
    let fem_body = finish_person_part_with_keys(&fem_plan, &fem_skel, &[bs_spec]).expect("fem keys");

    let mut dir_fem = fem_p.clone();
    dir_fem.levers.bust_shape = bs_lv.bust_shape;
    let dir_fem_plan = prepare_person(dir_fem).expect("direct fem bust");
    let err_bust = max_diff_mm(
        &key_verts(&fem_body, "bust_proj_high"),
        &dir_fem_plan.subdiv_verts,
        fem_plan.ground_dy - dir_fem_plan.ground_dy,
    );
    assert!(err_bust < 0.01, "bust dial key mismatch {err_bust:.6} mm");
}

#[test]
fn slice68_item1_region_merge_and_non_touching_additivity() {
    // Base has nose length=0.9 and ears size=1.1; key overrides only nose width=1.35.
    let mut base_p = default_params(PersonSex::Male, PersonDetail::Medium);
    base_p.regions.insert(
        "nose".to_string(),
        RegionDial {
            length: 0.9,
            ..RegionDial::default()
        },
    );
    let base_plan = prepare_person(base_p.clone()).expect("base plan");
    let skel = make_skel(&base_plan);

    let mut nose_p = BTreeMap::new();
    nose_p.insert(
        "nose".to_string(),
        RegionDialPatch {
            width: Some(1.35),
            ..RegionDialPatch::default()
        },
    );
    let mut ear_p = BTreeMap::new();
    ear_p.insert(
        "ears".to_string(),
        RegionDialPatch {
            size: Some(1.30),
            ..RegionDialPatch::default()
        },
    );

    let body = finish_person_part_with_keys(
        &base_plan,
        &skel,
        &[
            PersonKeySpec {
                name: "nose_w".to_string(),
                region_patches: nose_p,
                ..PersonKeySpec::default()
            },
            PersonKeySpec {
                name: "ears_s".to_string(),
                region_patches: ear_p,
                ..PersonKeySpec::default()
            },
        ],
    )
    .expect("finish");

    // Merged field-by-field check: nose keeps length=0.9 from base + width=1.35 from key.
    let mut dir_merged = base_p.clone();
    dir_merged.regions.insert(
        "nose".to_string(),
        RegionDial {
            width: 1.35,
            length: 0.9,
            ..RegionDial::default()
        },
    );
    let dir_merged_plan = prepare_person(dir_merged).expect("dir merged");
    let merge_err = max_diff_mm(&key_verts(&body, "nose_w"), &dir_merged_plan.subdiv_verts, 0.0);
    assert!(merge_err < 0.01, "region field merge mismatch {merge_err:.6} mm");

    // Additivity check: nose_w + ears_s at weight 1 vs direct body with both dials at once.
    let mut dir_both = base_p.clone();
    dir_both.regions.insert(
        "nose".to_string(),
        RegionDial {
            width: 1.35,
            length: 0.9,
            ..RegionDial::default()
        },
    );
    dir_both.regions.insert(
        "ears".to_string(),
        RegionDial {
            size: 1.30,
            ..RegionDial::default()
        },
    );
    let dir_both_plan = prepare_person(dir_both).expect("dir both");
    let kv_nose = key_verts(&body, "nose_w");
    let kv_ears = key_verts(&body, "ears_s");
    let sum_sv: Vec<Vec3> = base_plan
        .subdiv_verts
        .iter()
        .enumerate()
        .map(|(i, &b)| b.add(kv_nose[i].sub(b)).add(kv_ears[i].sub(b)))
        .collect();
    let add_gap = max_diff_mm(&sum_sv, &dir_both_plan.subdiv_verts, 0.0);
    assert!(
        add_gap < 0.5,
        "non-touching region additivity gap {add_gap:.4} mm >= 0.5 mm"
    );
}

#[test]
fn slice68_item1_refuses_underage_person_and_key() {
    let mut base_p = default_params(PersonSex::Male, PersonDetail::Medium);
    base_p.levers.age = 17.99;
    assert!(prepare_person(base_p.clone()).unwrap_err().contains("age"));
    base_p.levers.age = 18.0;
    let base_plan = prepare_person(base_p).expect("base");
    let skel = make_skel(&base_plan);
    let mut lv = base_plan.params.levers;
    lv.age = 15.0;
    let err = finish_person_part_with_keys(
        &base_plan,
        &skel,
        &[PersonKeySpec {
            name: "invalid_age".to_string(),
            levers: Some(lv),
            ..PersonKeySpec::default()
        }],
    )
    .unwrap_err();
    assert!(err.contains("age"), "expected error naming 'age', got: {err}");
}

#[test]
fn slice68_item1_timings_24_and_100_keys() {
    let base_p = default_params(PersonSex::Male, PersonDetail::Medium);
    let base_plan = prepare_person(base_p).expect("base");
    let skel = make_skel(&base_plan);

    let regions = ["nose", "jaw", "mouth", "ears", "head", "neck", "torso", "hands"];
    let make_specs = |count: usize| -> Vec<PersonKeySpec> {
        (0..count)
            .map(|i| {
                let r = regions[i % regions.len()];
                let f = if i % 2 == 0 { 0.85 } else { 1.15 };
                let mut patches = BTreeMap::new();
                patches.insert(
                    r.to_string(),
                    RegionDialPatch {
                        width: Some(f),
                        ..RegionDialPatch::default()
                    },
                );
                PersonKeySpec {
                    name: format!("gene_{i:03}_{r}"),
                    region_patches: patches,
                    ..PersonKeySpec::default()
                }
            })
            .collect()
    };

    let t24 = Instant::now();
    let specs24 = make_specs(24);
    let b24 = finish_person_part_with_keys(&base_plan, &skel, &specs24).expect("24 keys");
    let dt24 = t24.elapsed().as_secs_f64();
    assert_eq!(b24.game.morphs.len(), 24);
    assert!(
        dt24 / 24.0 < 0.5,
        "24 keys took {dt24:.3}s ({:.3}s/key) >= 0.5s/key",
        dt24 / 24.0
    );

    let t100 = Instant::now();
    let specs100 = make_specs(100);
    let b100 = finish_person_part_with_keys(&base_plan, &skel, &specs100).expect("100 keys");
    let dt100 = t100.elapsed().as_secs_f64();
    assert_eq!(b100.game.morphs.len(), 100);
    assert!(
        dt100 / 100.0 < 0.5,
        "100 keys took {dt100:.3}s ({:.3}s/key) >= 0.5s/key",
        dt100 / 100.0
    );
}

#[test]
fn slice68_item3_sparse_export_report_and_symmetry() {
    use crate::gltf::parse_glb;
    use crate::scene::{Asset, SceneNode};
    use crate::style::StyleKind;
    use crate::{build_asset_with_options, BuildOptions, RenderMode};

    let base_p = default_params(PersonSex::Male, PersonDetail::Medium);
    let base_plan = prepare_person(base_p).expect("base");
    let skel = make_skel(&base_plan);

    let mut nose_p = BTreeMap::new();
    nose_p.insert(
        "nose".to_string(),
        RegionDialPatch {
            width: Some(1.20),
            ..RegionDialPatch::default()
        },
    );
    let mut ears_p = BTreeMap::new();
    ears_p.insert(
        "ears".to_string(),
        RegionDialPatch {
            size: Some(1.30),
            ..RegionDialPatch::default()
        },
    );
    let mut hands_p = BTreeMap::new();
    hands_p.insert(
        "hands".to_string(),
        RegionDialPatch {
            size: Some(1.30),
            ..RegionDialPatch::default()
        },
    );
    let mut ear_l_p = BTreeMap::new();
    ear_l_p.insert(
        "ear_l".to_string(),
        RegionDialPatch {
            size: Some(1.30),
            ..RegionDialPatch::default()
        },
    );

    let specs = vec![
        PersonKeySpec {
            name: "nose_width".to_string(),
            region_patches: nose_p,
            ..PersonKeySpec::default()
        },
        PersonKeySpec {
            name: "ears_size".to_string(),
            region_patches: ears_p,
            ..PersonKeySpec::default()
        },
        PersonKeySpec {
            name: "hands_size".to_string(),
            region_patches: hands_p,
            ..PersonKeySpec::default()
        },
        PersonKeySpec {
            name: "ear_l_only".to_string(),
            region_patches: ear_l_p,
            ..PersonKeySpec::default()
        },
    ];
    let body = finish_person_part_with_keys(&base_plan, &skel, &specs).expect("finish");

    let build_opts = BuildOptions {
        style_override: Some(StyleKind::Neutral),
        ..BuildOptions::default()
    };

    // 1. Default (sparse) export
    let asset_sparse = Asset::new(
        "man_sparse".to_string(),
        vec![SceneNode::Skeleton(skel.clone()), SceneNode::Part(body.clone())],
        None,
        None,
    )
    .expect("asset");
    let arts_s = build_asset_with_options(&asset_sparse, None, RenderMode::None, None, build_opts.clone())
        .expect("build sparse");
    let glb_s = arts_s.glb.as_ref().expect("sparse glb");
    let (doc_s, _) = parse_glb(glb_s).expect("parse sparse glb");

    // 2. Explicit dense export (`dense_morphs = true`)
    let asset_dense = Asset::new(
        "man_dense".to_string(),
        vec![SceneNode::Skeleton(skel.clone()), SceneNode::Part(body.clone())],
        None,
        None,
    )
    .expect("asset")
    .with_dense_morphs(true);
    let arts_d = build_asset_with_options(&asset_dense, None, RenderMode::None, None, build_opts)
        .expect("build dense");
    let glb_d = arts_d.glb.as_ref().expect("dense glb");
    let (doc_d, _) = parse_glb(glb_d).expect("parse dense glb");

    // Verify sparse GLB accessors use `sparse` without `bufferView`, while dense uses `bufferView`.
    let prim_s = &doc_s["meshes"][0]["primitives"][0];
    let pos_acc_s = &doc_s["accessors"][prim_s["targets"][0]["POSITION"].as_u64().unwrap() as usize];
    assert!(pos_acc_s.get("sparse").is_some(), "expected sparse accessor on nose_width");
    assert!(pos_acc_s.get("bufferView").is_none(), "sparse accessor must have no base bufferView");

    let prim_d = &doc_d["meshes"][0]["primitives"][0];
    let pos_acc_d = &doc_d["accessors"][prim_d["targets"][0]["POSITION"].as_u64().unwrap() as usize];
    assert!(pos_acc_d.get("sparse").is_none(), "dense_morphs=true must emit dense accessor");
    assert!(pos_acc_d.get("bufferView").is_some(), "dense accessor must have bufferView");

    let glb_vert_count = doc_s["accessors"][prim_s["attributes"]["POSITION"].as_u64().unwrap() as usize]
        ["count"]
        .as_u64()
        .unwrap() as usize;

    // Check report["person"]["keys"] and report["morphs"].
    let pr_s = arts_s.check.person.as_ref().expect("person report sparse");
    let pr_d = arts_d.check.person.as_ref().expect("person report dense");
    let nose_s = &pr_s.keys["nose_width"].report;
    let nose_d = &pr_d.keys["nose_width"].report;

    assert_eq!(nose_s.sparse, Some(true));
    assert_eq!(nose_d.sparse, Some(false));
    assert!(nose_s.max_dropped_mm.unwrap() < 0.05, "max_dropped_mm={:?}", nose_s.max_dropped_mm);
    assert_eq!(nose_d.max_dropped_mm, Some(0.0));
    let moved_s = nose_s.moved_vertices.unwrap();
    let bytes_s = nose_s.bytes.unwrap();
    let bytes_d = nose_d.bytes.unwrap();
    assert!(
        (moved_s as f64) < 0.05 * (glb_vert_count as f64),
        "nose moved {} / {} verts ({:.2}%) >= 5%",
        moved_s,
        glb_vert_count,
        100.0 * moved_s as f64 / glb_vert_count as f64
    );
    assert!(
        bytes_s * 10 < bytes_d,
        "sparse nose bytes {} not < 1/10 of dense bytes {}",
        bytes_s,
        bytes_d
    );

    // Check symmetry: group dials (`ears`, `hands`) < 0.1 mm; single-side `ear_l` > 5 mm.
    let ears_asym = pr_s.keys["ears_size"].report.asymmetry_mm.expect("ears asymmetry");
    let hands_asym = pr_s.keys["hands_size"].report.asymmetry_mm.expect("hands asymmetry");
    let earl_asym = pr_s.keys["ear_l_only"].report.asymmetry_mm.expect("ear_l asymmetry");
    assert!(ears_asym < 0.1, "ears group dial asymmetry {ears_asym} mm >= 0.1 mm");
    assert!(hands_asym < 0.1, "hands group dial asymmetry {hands_asym} mm >= 0.1 mm");
    assert!(earl_asym > 5.0, "single-side ear_l asymmetry {earl_asym} mm too small");
}

#[test]
fn slice68_item4_joint_offsets_export_and_report() {
    use crate::gltf::parse_glb;
    use crate::scene::{Asset, SceneNode};
    use crate::style::StyleKind;
    use crate::{build_asset_with_options, BuildOptions, RenderMode};

    let base_p = default_params(PersonSex::Male, PersonDetail::Medium);
    let base_plan = prepare_person(base_p).expect("base");
    // Build a skeleton including finger bones so hands key offsets are verified in Rust too.
    let mut bones = make_skel(&base_plan).bones;
    let root = bones[0].clone();
    for (sname, side) in [("Left", "l"), ("Right", "r")] {
        let p1 = base_plan.joints[&format!("{side}-finger-3-1")];
        let p2 = base_plan.joints[&format!("{side}-finger-3-2")];
        let p3 = base_plan.joints[&format!("{side}-finger-3-3")];
        let p4 = base_plan.joints[&format!("{side}-finger-3-4")];
        bones.push(Bone::new(format!("{sname}MiddleProximal"), p1, p2, Some(format!("{sname}Hand"))).unwrap());
        bones.push(Bone::new(format!("{sname}MiddleIntermediate"), p2, p3, Some(format!("{sname}MiddleProximal"))).unwrap());
        bones.push(Bone::new(format!("{sname}MiddleDistal"), p3, p4, Some(format!("{sname}MiddleIntermediate"))).unwrap());
    }
    let skel = Skeleton::new("rig".to_string(), bones, Some(root)).expect("skel");

    let mut legs_lv = base_plan.params.levers;
    legs_lv.legs = 1.0;
    let mut hands_p = BTreeMap::new();
    hands_p.insert(
        "hands".to_string(),
        RegionDialPatch {
            size: Some(1.3),
            ..RegionDialPatch::default()
        },
    );
    let mut nose_p = BTreeMap::new();
    nose_p.insert(
        "nose".to_string(),
        RegionDialPatch {
            width: Some(1.2),
            ..RegionDialPatch::default()
        },
    );

    let specs = vec![
        PersonKeySpec {
            name: "legs_1".to_string(),
            levers: Some(legs_lv),
            ..PersonKeySpec::default()
        },
        PersonKeySpec {
            name: "hands_big".to_string(),
            region_patches: hands_p,
            ..PersonKeySpec::default()
        },
        PersonKeySpec {
            name: "nose_w".to_string(),
            region_patches: nose_p,
            ..PersonKeySpec::default()
        },
    ];
    let body = finish_person_part_with_keys(&base_plan, &skel, &specs).expect("finish");
    let asset = Asset::new(
        "man_joff".to_string(),
        vec![SceneNode::Skeleton(skel), SceneNode::Part(body)],
        None,
        None,
    )
    .expect("asset");
    let opts = BuildOptions {
        style_override: Some(StyleKind::Neutral),
        ..BuildOptions::default()
    };
    let arts = build_asset_with_options(&asset, None, RenderMode::None, None, opts).expect("build");
    let (doc, _) = parse_glb(arts.glb.as_ref().unwrap()).expect("parse glb");

    let joffs = doc["meshes"][0]["extras"]["joint_offsets"]
        .as_object()
        .expect("extras.joint_offsets missing");
    assert!(joffs.contains_key("legs_1"), "legs_1 missing from joint_offsets");
    assert!(joffs.contains_key("hands_big"), "hands_big missing from joint_offsets");
    assert!(!joffs.contains_key("nose_w"), "nose_w should be omitted (no moved bones)");

    let legs_map = joffs["legs_1"].as_object().unwrap();
    assert!(legs_map.contains_key("Hips"), "legs_1 missing Hips offset");
    assert!(legs_map.contains_key("LeftLowerLeg"), "legs_1 missing LeftLowerLeg offset");
    assert!(legs_map.contains_key("RightLowerLeg"), "legs_1 missing RightLowerLeg offset");

    let hands_map = joffs["hands_big"].as_object().unwrap();
    assert!(hands_map.contains_key("LeftMiddleProximal"));
    assert!(hands_map.contains_key("RightMiddleProximal"));
    assert!(hands_map.contains_key("LeftMiddleDistal"));

    // No bone in joint_offsets moves less than 0.05 mm.
    for (k, bmap) in joffs {
        for (bname, arr) in bmap.as_object().unwrap() {
            let v: Vec<f64> = arr.as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
            let len_mm = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt() * 1000.0;
            assert!(len_mm >= 0.0499, "{k}.{bname} offset {len_mm:.5} mm < 0.05 mm");
        }
    }

    let pr = arts.check.person.as_ref().unwrap();
    assert!(pr.keys["legs_1"].report.max_joint_offset_mm.unwrap() > 10.0);
    assert!(pr.keys["hands_big"].report.max_joint_offset_mm.unwrap() > 5.0);
    assert_eq!(pr.keys["nose_w"].report.max_joint_offset_mm.unwrap(), 0.0);
}

#[test]
fn slice68_item2_keys_follow_cloth_rigid_over_and_fit_report() {
    use crate::apparel_fit::{bind_apparel_part_with_options, ApparelBindOptions};
    use crate::gltf::parse_glb;
    use crate::math::Color;
    use crate::material::{BaseMaterial, MaterialSpec};
    use crate::scene::{Asset, Part, SceneNode};
    use crate::style::StyleKind;
    use crate::{build_asset_with_options, BuildOptions, RenderMode};

    let mut base_p = default_params(PersonSex::Male, PersonDetail::Medium);
    base_p.levers.weight = 0.0;
    let base_plan = prepare_person(base_p).expect("base");
    let skel = make_skel(&base_plan);

    let mut weight_lv = base_plan.params.levers;
    weight_lv.weight = 1.0;
    let mut torso_p = BTreeMap::new();
    torso_p.insert(
        "torso".to_string(),
        RegionDialPatch {
            width: Some(1.25),
            depth: Some(1.25),
            ..RegionDialPatch::default()
        },
    );
    let mut nose_p = BTreeMap::new();
    nose_p.insert(
        "nose".to_string(),
        RegionDialPatch {
            width: Some(1.25),
            ..RegionDialPatch::default()
        },
    );
    let specs = vec![
        PersonKeySpec {
            name: "weight_1".to_string(),
            levers: Some(weight_lv),
            ..PersonKeySpec::default()
        },
        PersonKeySpec {
            name: "torso_wide".to_string(),
            region_patches: torso_p,
            ..PersonKeySpec::default()
        },
        PersonKeySpec {
            name: "nose_w".to_string(),
            region_patches: nose_p,
            ..PersonKeySpec::default()
        },
    ];
    let body = finish_person_part_with_keys(&base_plan, &skel, &specs).expect("finish");

    // 1. Open cloth torso tunic (multi-ring lathe around torso, no top/bottom caps) bound with follow_skin=True.
    let col_tunic = Color::parse("#446688").unwrap();
    let tunic_prof: Vec<(f64, f64)> = (0..=8).map(|i| (0.175, 0.96 + (i as f64) * 0.05)).collect();
    let mut tunic = Part::new_lathe(
        tunic_prof,
        24,
        vec![col_tunic],
        None,
        Some("tunic".to_string()),
    )
    .expect("tunic");
    tunic.material = Some(MaterialSpec::new(BaseMaterial::Cloth, None, None, None, 0.0, 0.0, 1.0, 0).unwrap());
    let tunic_bound = bind_apparel_part_with_options(
        &body,
        &skel,
        &tunic,
        &[],
        None,
        None,
        None,
        &ApparelBindOptions::default(),
    )
    .expect("bind tunic");

    // 2. Outer coat layered over tunic (`over=[tunic_bound]`).
    let col_coat = Color::parse("#553322").unwrap();
    let coat_prof: Vec<(f64, f64)> = (0..=8).map(|i| (0.186, 0.97 + (i as f64) * 0.048)).collect();
    let mut coat = Part::new_lathe(
        coat_prof,
        24,
        vec![col_coat],
        None,
        Some("coat".to_string()),
    )
    .expect("coat");
    coat.material = Some(MaterialSpec::new(BaseMaterial::Wool, None, None, None, 0.0, 0.0, 1.0, 0).unwrap());
    let coat_bound = bind_apparel_part_with_options(
        &body,
        &skel,
        &coat,
        std::slice::from_ref(&tunic_bound),
        None,
        None,
        None,
        &ApparelBindOptions::default(),
    )
    .expect("bind coat");

    // 3. Rigid brass buckle on front waist (`follow_skin=True` over tunic).
    let col_brass = Color::parse("#c8a848").unwrap();
    let mut buckle = Part::new_box(
        0.055,
        0.040,
        0.014,
        col_brass,
        None,
        Some("belt_buckle".to_string()),
    )
    .expect("buckle")
    .translate(Vec3::new(0.0, 1.05, 0.185));
    buckle.material = Some(MaterialSpec::new(BaseMaterial::Brass, None, None, None, 0.0, 0.0, 1.0, 0).unwrap());
    let buckle_bound = bind_apparel_part_with_options(
        &body,
        &skel,
        &buckle,
        std::slice::from_ref(&tunic_bound),
        None,
        None,
        None,
        &ApparelBindOptions::default(),
    )
    .expect("bind buckle");

    // Check every key arrived on tunic, coat, and buckle.
    for (label, p) in [
        ("tunic", &tunic_bound),
        ("coat", &coat_bound),
        ("belt_buckle", &buckle_bound),
    ] {
        let mnames: Vec<&str> = p.game.morphs.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(
            mnames,
            vec!["weight_1", "torso_wide", "nose_w"],
            "{label}: expected all body keys in order, got {mnames:?}"
        );
    }

    // Check rigid buckle pairwise distances unchanged within 0.01 mm at weight 1 for every key!
    let buckle_pm = buckle_bound.build_mesh("belt_buckle".to_string(), "belt_buckle".to_string());
    let mut b_rest_pts: Vec<Vec3> = Vec::new();
    let mut b_rest_map: BTreeMap<(i64, i64, i64), usize> = BTreeMap::new();
    let mut b_tri_vi: Vec<[usize; 3]> = Vec::new();
    for tri in &buckle_pm.triangles {
        let mut iv = [0usize; 3];
        for c in 0..3 {
            let v = tri.v[c];
            let k = (
                (v.x * 1e5).round() as i64,
                (v.y * 1e5).round() as i64,
                (v.z * 1e5).round() as i64,
            );
            iv[c] = *b_rest_map.entry(k).or_insert_with(|| {
                let id = b_rest_pts.len();
                b_rest_pts.push(v);
                id
            });
        }
        b_tri_vi.push(iv);
    }
    for mt in &buckle_pm.morph_targets {
        let mut v1 = b_rest_pts.clone();
        for (ti, &[a, b, c]) in b_tri_vi.iter().enumerate() {
            let dp = mt.tri_pos_deltas[ti];
            v1[a] = b_rest_pts[a].add(dp[0]);
            v1[b] = b_rest_pts[b].add(dp[1]);
            v1[c] = b_rest_pts[c].add(dp[2]);
        }
        if mt.name == "weight_1" || mt.name == "torso_wide" {
            let move_mm = v1[0].sub(b_rest_pts[0]).length() * 1000.0;
            assert!(
                move_mm > 5.0,
                "buckle should move noticeably for {}, got {move_mm:.3} mm",
                mt.name
            );
        }
        let mut max_pair_diff_mm = 0.0_f64;
        for i in 0..b_rest_pts.len() {
            for j in (i + 1)..b_rest_pts.len() {
                let d0 = b_rest_pts[i].sub(b_rest_pts[j]).length();
                let d1 = v1[i].sub(v1[j]).length();
                max_pair_diff_mm = max_pair_diff_mm.max((d1 - d0).abs() * 1000.0);
            }
        }
        assert!(
            max_pair_diff_mm < 0.01,
            "rigid buckle bent under {}: max pairwise distance change {max_pair_diff_mm:.5} mm >= 0.01 mm",
            mt.name
        );
    }

    // Export full dressed asset and check GLB meshes, `report["apparel"]`, and `report["person"]["keys"]`.
    let asset = Asset::new(
        "man_dressed_keys".to_string(),
        vec![
            SceneNode::Skeleton(skel),
            SceneNode::Part(body),
            SceneNode::Part(tunic_bound),
            SceneNode::Part(coat_bound),
            SceneNode::Part(buckle_bound),
        ],
        None,
        None,
    )
    .expect("asset");
    let opts = BuildOptions {
        style_override: Some(StyleKind::Neutral),
        ..BuildOptions::default()
    };
    let arts = build_asset_with_options(&asset, None, RenderMode::None, None, opts).expect("build");
    let (doc, _) = parse_glb(arts.glb.as_ref().unwrap()).expect("parse glb");

    // Verify GLB has body + 3 garment meshes, each carrying all 3 keys under their names.
    let mesh_map: BTreeMap<String, Vec<String>> = doc["meshes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            let n = m["name"].as_str().unwrap().to_string();
            let ts = m["extras"]["targetNames"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .map(|v| v.as_str().unwrap().to_string())
                        .collect()
                })
                .unwrap_or_default();
            (n, ts)
        })
        .collect();
    for mname in ["body", "tunic", "coat", "belt_buckle"] {
        assert_eq!(
            mesh_map.get(mname).map(Vec::as_slice),
            Some(
                &[
                    "weight_1".to_string(),
                    "torso_wide".to_string(),
                    "nose_w".to_string()
                ][..]
            ),
            "GLB mesh {mname} missing expected targetNames"
        );
    }

    // Verify `report["apparel"]["fit"]` has `by_key` with 0 points inside at weight 1!
    let app = arts.check.apparel.as_ref().expect("apparel report missing");
    for gname in ["tunic", "coat"] {
        let gfit = app
            .fit
            .iter()
            .find(|f| f.garment == gname)
            .unwrap_or_else(|| panic!("missing apparel fit report for {gname}"));
        for kname in ["weight_1", "torso_wide", "nose_w"] {
            let kf = gfit
                .by_key
                .get(kname)
                .unwrap_or_else(|| panic!("{gname}: missing by_key[{kname}]"));
            assert_eq!(
                kf.points_inside, 0,
                "{gname} at {kname}=1 has {} points inside (deepest {:.3} mm at {:?})",
                kf.points_inside, kf.deepest_mm, kf.deepest_where
            );
        }
    }

    // Verify `report["person"]["keys"]` lists bound parts under `"parts"`.
    let pr = arts.check.person.as_ref().unwrap();
    for kname in ["weight_1", "torso_wide", "nose_w"] {
        let parts = &pr.keys[kname].parts;
        assert!(parts.contains_key("tunic"), "person.keys[{kname}].parts missing tunic");
        assert!(parts.contains_key("coat"), "person.keys[{kname}].parts missing coat");
        assert!(
            parts.contains_key("belt_buckle"),
            "person.keys[{kname}].parts missing belt_buckle"
        );
    }
}

#[test]
fn slice68_r2_item1_hide_mask_export_and_invariants() {
    use crate::apparel_fit::{
        bind_apparel_part_with_options, tag_hide_mask_part, tag_wearable_part, ApparelBindOptions,
        HideMaskSpec,
    };
    use crate::gltf::parse_glb;
    use crate::material::{BaseMaterial, MaterialSpec};
    use crate::math::{Color, Vec3};
    use crate::scene::{Asset, Part, SceneNode};
    use crate::style::StyleKind;
    use crate::{build_asset_with_options, BuildOptions, RenderMode};
    use std::collections::{BTreeMap, HashSet};

    let base_p = default_params(PersonSex::Male, PersonDetail::Medium);
    let base_plan = prepare_person(base_p).expect("man");
    let skel = make_skel(&base_plan);

    let mut ears_sz = BTreeMap::new();
    ears_sz.insert(
        "ears".to_string(),
        RegionDialPatch {
            size: Some(1.35),
            ..RegionDialPatch::default()
        },
    );
    let mut ears_w = BTreeMap::new();
    ears_w.insert(
        "ears".to_string(),
        RegionDialPatch {
            width: Some(1.55),
            ..RegionDialPatch::default()
        },
    );
    let specs = vec![
        PersonKeySpec {
            name: "ears_size".to_string(),
            region_patches: ears_sz,
            ..PersonKeySpec::default()
        },
        PersonKeySpec {
            name: "ears_width".to_string(),
            region_patches: ears_w,
            ..PersonKeySpec::default()
        },
    ];
    let body = finish_person_part_with_keys(&base_plan, &skel, &specs).expect("finish");

    // Compute head bounds above the Head bone.
    let head_y_lo = skel.bones.iter().find(|b| b.name == "Head").unwrap().head.y;
    let mut cx_min = f64::INFINITY;
    let mut cx_max = f64::NEG_INFINITY;
    let mut cz_min = f64::INFINITY;
    let mut cz_max = f64::NEG_INFINITY;
    let mut top_y = f64::NEG_INFINITY;
    for v in &base_plan.subdiv_verts {
        if v.y >= head_y_lo {
            cx_min = cx_min.min(v.x);
            cx_max = cx_max.max(v.x);
            cz_min = cz_min.min(v.z);
            cz_max = cz_max.max(v.z);
            top_y = top_y.max(v.y);
        }
    }
    let cx = 0.5 * (cx_min + cx_max);
    let cz = 0.5 * (cz_min + cz_max);
    let head_r = (0.5 * (cx_max - cx_min)).max(0.5 * (cz_max - cz_min)) + 0.012;
    let rim_y = head_y_lo + 0.01;
    let helm_h = (top_y + 0.022) - rim_y;

    // Closed rigid steel shell enclosing cranium & ears.
    let mut helm_raw = Part::new_cylinder(
        head_r,
        helm_h,
        28,
        vec![Color::parse("#b8bec4").unwrap()],
        None,
        Some("great_helm".to_string()),
    )
    .expect("helm cyl")
    .translate(Vec3::new(cx, rim_y + 0.5 * helm_h, cz));
    helm_raw.material =
        Some(MaterialSpec::new(BaseMaterial::Steel, None, None, None, 0.0, 0.0, 1.0, 0).unwrap());

    let helm = bind_apparel_part_with_options(
        &body,
        &skel,
        &helm_raw,
        &[],
        None,
        None,
        Some(0.004),
        &ApparelBindOptions::default(),
    )
    .expect("bind helm");

    // Inner cloth hood sitting slightly inside the helmet: default hides NOTHING, while the
    // rigid steel helm above it covers BOTH "body" and "hood" (emits 2-entry list!).
    let mut hood_raw = Part::new_cylinder(
        head_r - 0.008,
        helm_h - 0.008,
        28,
        vec![Color::parse("#42505d").unwrap()],
        None,
        Some("hood".to_string()),
    )
    .expect("hood cyl")
    .translate(Vec3::new(cx, rim_y + 0.5 * helm_h, cz));
    hood_raw.material =
        Some(MaterialSpec::new(BaseMaterial::Cloth, None, None, None, 0.0, 0.0, 1.0, 0).unwrap());
    let hood_default = bind_apparel_part_with_options(
        &body,
        &skel,
        &hood_raw,
        &[],
        None,
        None,
        Some(0.004),
        &ApparelBindOptions::default(),
    )
    .expect("bind hood");
    let hood_ears = tag_hide_mask_part(
        &hood_default,
        HideMaskSpec::Regions(vec!["ears".to_string()]),
    );

    // Build asset with rigid helm + default cloth hood.
    let asset = Asset::new(
        "r2_item1_helm".to_string(),
        vec![
            SceneNode::Skeleton(skel.clone()),
            SceneNode::Part(body.clone()),
            SceneNode::Part(helm),
            SceneNode::Part(tag_wearable_part(&hood_default, "hood")),
        ],
        None,
        None,
    )
    .expect("asset");
    let arts = build_asset_with_options(
        &asset,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Neutral),
            ..BuildOptions::default()
        },
    )
    .expect("build");
    let (doc, _) = parse_glb(arts.glb.as_deref().unwrap()).expect("parse glb");
    let meshes = doc["meshes"].as_array().unwrap();
    let mut seen = HashSet::new();
    let mut by_name = BTreeMap::new();
    for m in meshes {
        let n = m["name"].as_str().expect("mesh name");
        assert!(!n.is_empty());
        assert!(seen.insert(n.to_string()), "duplicate mesh name {n}");
        by_name.insert(n.to_string(), m);
    }
    // Rigid helm covers BOTH "body" and "hood" -> 2-entry array; cloth hood emits none.
    let helm_hides = by_name["great_helm"]["extras"]["hides"]
        .as_array()
        .expect("helm covering body + hood should emit hides array");
    assert_eq!(helm_hides.len(), 2);
    let body_entry = helm_hides
        .iter()
        .find(|e| e["mesh"].as_str() == Some("body"))
        .expect("body hide entry");
    let hood_entry = helm_hides
        .iter()
        .find(|e| e["mesh"].as_str() == Some("hood"))
        .expect("hood hide entry");
    let h_tris: Vec<usize> = body_entry["triangles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as usize)
        .collect();
    let hood_h_tris: Vec<usize> = hood_entry["triangles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as usize)
        .collect();
    let body_total_tris = doc["accessors"]
        [by_name["body"]["primitives"][0]["indices"].as_u64().unwrap() as usize]["count"]
        .as_u64()
        .unwrap() as usize
        / 3;
    let hood_total_tris = doc["accessors"]
        [by_name["hood"]["primitives"][0]["indices"].as_u64().unwrap() as usize]["count"]
        .as_u64()
        .unwrap() as usize
        / 3;
    assert!(h_tris.len() > 100);
    assert!(h_tris.iter().all(|&t| t < body_total_tris));
    assert!(!hood_h_tris.is_empty());
    assert!(hood_h_tris.iter().all(|&t| t < hood_total_tris));
    assert!(
        by_name["hood"]
            .get("extras")
            .and_then(|e| e.get("hides"))
            .is_none(),
        "default cloth hood must hide nothing"
    );

    // Explicit `hides=["ears"]` on cloth hood hides ear triangles only.
    let asset_ears = Asset::new(
        "r2_item1_hood_ears".to_string(),
        vec![
            SceneNode::Skeleton(skel),
            SceneNode::Part(body),
            SceneNode::Part(hood_ears),
        ],
        None,
        None,
    )
    .expect("asset_ears");
    let arts_e = build_asset_with_options(
        &asset_ears,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Neutral),
            ..BuildOptions::default()
        },
    )
    .expect("build_ears");
    let (doc_e, _) = parse_glb(arts_e.glb.as_deref().unwrap()).expect("parse glb ears");
    let hood_m = doc_e["meshes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"].as_str() == Some("hood"))
        .unwrap();
    let ear_h_tris = hood_m["extras"]["hides"]["triangles"].as_array().unwrap();
    assert!(
        ear_h_tris.len() > 30 && ear_h_tris.len() < h_tris.len(),
        "ears-only hood hid {} vs full helm {}",
        ear_h_tris.len(),
        h_tris.len()
    );
}
