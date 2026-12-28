//! Pure-Rust unit tests for slice 63: apparel fit report, groin rule, and garment layering.

use std::collections::BTreeMap;

use crate::anim::{Clip, Pose};
use crate::apparel_fit::{bind_apparel_part, evaluate_garment_fit};
use crate::checks::run_checks;
use crate::math::{Color, Direction, Vec3};
use crate::person::{
    finish_person_part, prepare_person, PersonDetail, PersonParams, PersonSex,
};
use crate::person_rules::LeverValues;
use crate::rig::{Bone, Skeleton};
use crate::scene::{Asset, Part, SceneNode};
use crate::style::StyleKind;
use crate::subdiv::build_custom_cage;

fn make_test_person(sex: PersonSex, anatomy: bool) -> (Part, Skeleton, Vec<Vec3>, Vec<Vec<usize>>) {
    let params = PersonParams {
        sex,
        pregnancy: 0.0,
        nipple_auto: [false; 3],
        levers: LeverValues::default(),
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
        gravity: true,
        detail: PersonDetail::Medium,
        color: Color::parse("#a67a5b").unwrap(),
        material: None,
        name: "person".to_string(),
        cage_moves: Vec::new(),
        surface_moves: Vec::new(),
        regions: BTreeMap::new(),
        advice: Vec::new(),
    };
    let plan = prepare_person(params).expect("prepare_person");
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
        b("RightUpperArm", plan.joints["r-shoulder"], plan.joints["r-elbow"], Some("UpperChest")),
        b("RightLowerArm", plan.joints["r-elbow"], plan.joints["r-hand"], Some("RightUpperArm")),
        b("LeftUpperLeg", plan.joints["l-upper-leg"], plan.joints["l-knee"], Some("Hips")),
        b("LeftLowerLeg", plan.joints["l-knee"], plan.joints["l-ankle"], Some("LeftUpperLeg")),
        b("RightUpperLeg", plan.joints["r-upper-leg"], plan.joints["r-knee"], Some("Hips")),
        b("RightLowerLeg", plan.joints["r-knee"], plan.joints["r-ankle"], Some("RightUpperLeg")),
    ];
    let skel = Skeleton::new("rig".to_string(), bones, Some(root)).expect("skeleton");
    let body = finish_person_part(&plan, &skel, &[]).expect("finish_person_part");
    let sv = plan.subdiv_verts.clone();
    let sf = plan.subdiv_faces.clone();
    (body, skel, sv, sf)
}

fn build_shell_garment(
    sv: &[Vec3],
    sf: &[Vec<usize>],
    y_min: f64,
    y_max: f64,
    offset_m: f64,
    name: &str,
) -> Part {
    let mut norms = vec![Vec3::ZERO; sv.len()];
    for f in sf {
        if f.len() < 3 {
            continue;
        }
        let n = sv[f[1]].sub(sv[f[0]]).cross(sv[f[2]].sub(sv[f[0]]));
        for &vi in f {
            norms[vi] = norms[vi].add(n);
        }
    }
    for n in &mut norms {
        let l = n.length();
        if l > 1e-12 {
            *n = n.scale(1.0 / l);
        }
    }
    let kept: Vec<&Vec<usize>> = sf
        .iter()
        .filter(|f| {
            f.iter()
                .all(|&vi| sv[vi].y >= y_min && sv[vi].y <= y_max && sv[vi].x.abs() <= 0.28)
        })
        .collect();
    let mut map = BTreeMap::new();
    let mut new_verts = Vec::new();
    for f in &kept {
        for &vi in *f {
            map.entry(vi).or_insert_with(|| {
                let id = new_verts.len();
                new_verts.push(sv[vi].add(norms[vi].scale(offset_m)));
                id
            });
        }
    }
    let new_faces: Vec<Vec<usize>> = kept
        .iter()
        .map(|f| f.iter().map(|vi| map[vi]).collect())
        .collect();
    build_custom_cage(
        new_verts,
        new_faces,
        Color::parse("#385a7c").unwrap(),
        None,
        Some(name.to_string()),
    )
    .expect("build_custom_cage")
}

#[test]
fn fitted_garment_reports_zero_inside_and_tight_garment_reports_fault() {
    let (body, skel, sv, sf) = make_test_person(PersonSex::Male, true);

    // 1. Properly offset shirt (+8 mm) bound with follow_skin=True -> 0 inside at rest & in motion.
    let shirt_raw = build_shell_garment(&sv, &sf, 0.98, 1.38, 0.008, "shirt");
    let shirt = bind_apparel_part(&body, &skel, &shirt_raw, &[], None, None, None).unwrap();

    let p_rest = Pose::empty();
    let p_bend = Pose::from_turns_and_moves(
        vec![("LeftUpperArm".to_string(), vec![(Direction::Front, 65.0)])],
        vec![],
    )
    .unwrap();
    let clip = Clip::new(
        "arm_raised".to_string(),
        0.5,
        vec![(0.0, p_rest), (0.5, p_bend)],
        false,
    )
    .unwrap();

    let (rep_ok, ms_ok) = evaluate_garment_fit(&body, &skel, &shirt, &[], &[clip]).unwrap();
    assert_eq!(rep_ok.points_inside, 0, "fitted shirt had pokes: {rep_ok:?}");
    assert_eq!(rep_ok.deepest_mm, 0.0);
    assert!(
        rep_ok.clearance_by_region.contains_key("torso")
            || rep_ok.clearance_by_region.contains_key("chest_l")
            || rep_ok.clearance_by_region.contains_key("belly"),
        "expected torso/chest/belly region in {:?}",
        rep_ok.clearance_by_region.keys().collect::<Vec<_>>()
    );
    assert!(ms_ok >= 0.0);

    // 2. Deliberately too-tight shirt (-6 mm inside skin, NOT pushed out) -> detects inside points!
    let tight_raw = build_shell_garment(&sv, &sf, 1.00, 1.36, -0.006, "tight_shirt");
    let (rep_tight, _) = evaluate_garment_fit(&body, &skel, &tight_raw, &[], &[]).unwrap();
    assert!(
        rep_tight.points_inside > 100 && rep_tight.share_inside > 0.80,
        "tight shirt should report most points inside: {rep_tight:?}"
    );
    assert!(rep_tight.deepest_mm >= 4.0, "expected >= 4 mm depth: {rep_tight:?}");
    let dw = rep_tight.deepest_where.as_ref().expect("deepest_where");
    assert_eq!(dw.clip, "rest");
    assert_eq!(dw.against, "body");
}

#[test]
fn layered_coat_over_shift_clears_shift_and_unlayered_coat_warns() {
    let (body, skel, sv, sf) = make_test_person(PersonSex::Female, true);

    // Loose shift at +10 mm.
    let shift_raw = build_shell_garment(&sv, &sf, 0.85, 1.28, 0.010, "shift");
    let shift = bind_apparel_part(&body, &skel, &shift_raw, &[], None, None, None).unwrap();

    // Coat built deliberately too close (+6 mm at upper torso, overlapping shift at +10 mm).
    let coat_raw = build_shell_garment(&sv, &sf, 0.82, 1.30, 0.006, "coat");

    // A) Bound WITH `over=[shift]` -> pushed out cleanly over shift, 0 inside shift & body!
    let coat_layered = bind_apparel_part(
        &body,
        &skel,
        &coat_raw,
        std::slice::from_ref(&shift),
        None,
        None,
        Some(0.005),
    )
    .unwrap();
    let p_arm = Pose::from_turns_and_moves(
        vec![("LeftUpperArm".to_string(), vec![(Direction::Front, 70.0)])],
        vec![],
    )
    .unwrap();
    let clip = Clip::new(
        "arm_raised".to_string(),
        0.5,
        vec![(0.0, p_arm.clone()), (0.5, p_arm)],
        false,
    )
    .unwrap();

    let asset_ok = Asset::new(
        "layered_ok".to_string(),
        vec![
            SceneNode::Skeleton(skel.clone()),
            SceneNode::Part(body.clone()),
            SceneNode::Part(shift.clone()),
            SceneNode::Part(coat_layered),
        ],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Neutral)
    .with_clips(vec![clip.clone()])
    .unwrap();
    let scene_ok = asset_ok.build_scene_mesh();
    let chk_ok = run_checks(&asset_ok, &scene_ok, None);
    let apparel = chk_ok.apparel.as_ref().expect("apparel report present");
    assert_eq!(apparel.fit.len(), 2);
    let coat_rep = apparel.fit.iter().find(|r| r.garment == "coat").unwrap();
    assert_eq!(coat_rep.over, vec!["shift".to_string()]);
    assert_eq!(coat_rep.layer_order, vec!["body", "shift", "coat"]);
    assert_eq!(coat_rep.points_inside, 0, "layered coat poked through: {coat_rep:?}");
    assert!(
        !chk_ok.warnings.iter().any(|w| w.code == "garment_pokes_through"),
        "unexpected poke warning: {:?}",
        chk_ok.warnings
    );

    // Determinism check: identical report on second run!
    let chk_ok2 = run_checks(&asset_ok, &scene_ok, None);
    assert_eq!(chk_ok.apparel, chk_ok2.apparel);

    // B) Coat crossing shift bound WITHOUT `over=` -> reports overlap with `garment_pokes_through`!
    let mut cross_verts = Vec::new();
    let mut norms = vec![Vec3::ZERO; sv.len()];
    for f in &sf {
        if f.len() >= 3 {
            let n = sv[f[1]].sub(sv[f[0]]).cross(sv[f[2]].sub(sv[f[0]]));
            for &vi in f {
                norms[vi] = norms[vi].add(n);
            }
        }
    }
    for n in &mut norms {
        let l = n.length();
        if l > 1e-12 {
            *n = n.scale(1.0 / l);
        }
    }
    let kept: Vec<&Vec<usize>> = sf
        .iter()
        .filter(|f| {
            f.iter()
                .all(|&vi| sv[vi].y >= 0.85 && sv[vi].y <= 1.28 && sv[vi].x.abs() <= 0.28)
        })
        .collect();
    let mut map = BTreeMap::new();
    for f in &kept {
        for &vi in *f {
            map.entry(vi).or_insert_with(|| {
                let id = cross_verts.len();
                let off = if sv[vi].y > 1.07 { 0.014 } else { 0.005 };
                cross_verts.push(sv[vi].add(norms[vi].scale(off)));
                id
            });
        }
    }
    let cross_faces: Vec<Vec<usize>> = kept
        .iter()
        .map(|f| f.iter().map(|vi| map[vi]).collect())
        .collect();
    let cross_raw = build_custom_cage(
        cross_verts,
        cross_faces,
        Color::parse("#7c3838").unwrap(),
        None,
        Some("cross_coat".to_string()),
    )
    .unwrap();
    let cross_bound = bind_apparel_part(&body, &skel, &cross_raw, &[], None, None, None).unwrap();

    let asset_bad = Asset::new(
        "layered_bad".to_string(),
        vec![
            SceneNode::Skeleton(skel),
            SceneNode::Part(body),
            SceneNode::Part(shift),
            SceneNode::Part(cross_bound),
        ],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Neutral)
    .with_clips(vec![clip])
    .unwrap();
    let scene_bad = asset_bad.build_scene_mesh();
    let chk_bad = run_checks(&asset_bad, &scene_bad, None);
    let poke_w = chk_bad
        .warnings
        .iter()
        .find(|w| w.code == "garment_pokes_through")
        .expect("expected garment_pokes_through warning for unlayered overlapping coat");
    assert_eq!(poke_w.issue_class.as_deref(), Some("defect"));
    assert_eq!(poke_w.part.as_deref(), Some("cross_coat"));
    assert!(poke_w.depth_mm.unwrap_or(0.0) > 0.5);
}
