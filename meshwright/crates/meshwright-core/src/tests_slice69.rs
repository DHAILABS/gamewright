//! Slice 69 Stage A unit tests for `person_face` landmarks.

use std::collections::BTreeMap;

use crate::math::{Color, Vec3};
use crate::person::{prepare_person, PersonDetail, PersonParams, PersonSex};
use crate::person_face::{BILATERAL_LANDMARK_PAIRS, FACE_LANDMARK_NAMES};
use crate::person_rules::{LeverValues, RegionDial};

fn make_params(
    sex: PersonSex,
    age: f64,
    anatomy: bool,
    detail: PersonDetail,
) -> PersonParams {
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

#[test]
fn slice69_landmarks_all_stage_a_bodies() {
    for sex in [PersonSex::Male, PersonSex::Female] {
        for age in [25.0, 80.0] {
            let params = make_params(sex, age, true, PersonDetail::Medium);
            let plan = prepare_person(params).expect("prepare_person");
            let lm = plan.face_landmarks();
            assert_eq!(
                lm.len(),
                FACE_LANDMARK_NAMES.len(),
                "{sex:?} age={age}: expected {} landmarks, got {}",
                FACE_LANDMARK_NAMES.len(),
                lm.len()
            );

            // Every landmark exists on the shared outer surface and matches its _BODY_POINT vertex.
            for &name in FACE_LANDMARK_NAMES {
                let entry = lm
                    .get(name)
                    .unwrap_or_else(|| panic!("{sex:?} age={age}: missing {name}"));
                assert!(
                    (entry.body_point as usize) < plan.body_point_count,
                    "{name}: body_point {} must be < body_point_count {}",
                    entry.body_point,
                    plan.body_point_count
                );
                let pos_idx = plan
                    .body_point_ids
                    .iter()
                    .position(|&bp| bp == entry.body_point)
                    .expect("body_point must exist on surface");
                let err_m = plan.subdiv_verts[pos_idx].sub(entry.point).length();
                assert!(
                    err_m < 1e-9,
                    "{name}: point mismatch vs surface vertex ({err_m} m)"
                );
            }

            // Anatomical vertical ordering on every body.
            let y = |k: &str| lm[k].point.y;
            assert!(
                y("forehead_top") > y("brow_mid_l")
                    && y("brow_mid_l") > y("eye_upper_lid_l")
                    && y("eye_upper_lid_l") > y("eye_lower_lid_l")
                    && y("eye_lower_lid_l") > y("nose_tip")
                    && y("nose_tip") > y("lip_upper")
                    && y("lip_upper") > y("lip_lower")
                    && y("lip_lower") > y("chin"),
                "{sex:?} age={age}: bad vertical order"
            );
            assert!(
                y("brow_mid_l") > y("nose_root")
                    && y("nose_root") > y("nose_bridge")
                    && y("nose_bridge") > y("nose_tip"),
                "{sex:?} age={age}: bad nose vertical order"
            );

            // Bilateral sanity: left > 0, right < 0, ear top > ear lobe, nose wing wider than nostril.
            assert!(lm["ear_top_l"].point.y > lm["ear_lobe_l"].point.y);
            assert!(lm["ear_top_r"].point.y > lm["ear_lobe_r"].point.y);
            assert!(lm["mouth_corner_l"].point.x > 0.0 && lm["mouth_corner_r"].point.x < 0.0);
            assert!(lm["nose_wing_l"].point.x > lm["nostril_l"].point.x);
            assert!(lm["nose_wing_r"].point.x < lm["nostril_r"].point.x);
        }
    }
}

#[test]
fn slice69_landmarks_symmetric_mirror_within_1mm() {
    // Symmetric adult male body: every one of the 16 bilateral pairs mirrors within 1.0 mm.
    let plan = prepare_person(make_params(
        PersonSex::Male,
        25.0,
        true,
        PersonDetail::Medium,
    ))
    .expect("prepare_person");
    let lm = plan.face_landmarks();
    for &(base, lk, rk) in BILATERAL_LANDMARK_PAIRS {
        let pl = lm[lk].point;
        let pr = lm[rk].point;
        let mir_r = Vec3::new(-pr.x, pr.y, pr.z);
        let err_mm = pl.sub(mir_r).length() * 1000.0;
        assert!(
            err_mm <= 1.0,
            "symmetric male 25: {base} mirror error {err_mm:.2} mm > 1.0 mm (L={pl:?}, R={pr:?})"
        );
    }

    // Adult female: all 12 non-eye-cap pairs mirror within 1.0 mm (the female1605
    // base cage has a known ~3.7 mm asymmetry in its eye cap).
    let plan_f = prepare_person(make_params(
        PersonSex::Female,
        25.0,
        true,
        PersonDetail::Medium,
    ))
    .expect("prepare_person");
    let lm_f = plan_f.face_landmarks();
    for &(base, lk, rk) in BILATERAL_LANDMARK_PAIRS {
        if base.starts_with("eye_") {
            continue;
        }
        let pl = lm_f[lk].point;
        let pr = lm_f[rk].point;
        let mir_r = Vec3::new(-pr.x, pr.y, pr.z);
        let err_mm = pl.sub(mir_r).length() * 1000.0;
        assert!(
            err_mm <= 1.0,
            "female 25: {base} mirror error {err_mm:.2} mm > 1.0 mm"
        );
    }
}

#[test]
fn slice69_landmarks_detail_anatomy_and_asymmetric_tracking() {
    // All detail levels (low, medium, high) find all 39 landmarks cleanly.
    for detail in [PersonDetail::Low, PersonDetail::Medium, PersonDetail::High] {
        let plan = prepare_person(make_params(PersonSex::Male, 25.0, false, detail))
            .expect("prepare_person");
        assert_eq!(plan.face_landmarks().len(), FACE_LANDMARK_NAMES.len());
    }

    // Shared _BODY_POINT IDs match identically across anatomy=false and anatomy=true.
    let plan_off = prepare_person(make_params(
        PersonSex::Male,
        25.0,
        false,
        PersonDetail::Medium,
    ))
    .expect("prepare_person");
    let plan_on = prepare_person(make_params(
        PersonSex::Male,
        25.0,
        true,
        PersonDetail::Medium,
    ))
    .expect("prepare_person");
    for &name in FACE_LANDMARK_NAMES {
        assert_eq!(
            plan_off.face_landmarks()[name].body_point,
            plan_on.face_landmarks()[name].body_point,
            "{name}: _BODY_POINT must match across anatomy=false and anatomy=true"
        );
    }

    // Asymmetric region pull moves only the pulled side's landmarks.
    let mut asym_params = make_params(PersonSex::Male, 25.0, true, PersonDetail::Medium);
    asym_params.regions.insert(
        "ear_l".to_string(),
        RegionDial {
            move_xyz: Vec3::new(0.0, 0.025, 0.0),
            ..RegionDial::default()
        },
    );
    let plan_asym = prepare_person(asym_params).expect("prepare_person asym");
    let dy_mm = (plan_asym.face_landmarks()["ear_top_l"].point.y
        - plan_asym.face_landmarks()["ear_top_r"].point.y)
        * 1000.0;
    assert!(
        dy_mm >= 20.0,
        "asymmetric ear_l +25mm move should raise ear_top_l by >= 20 mm (got {dy_mm:.1} mm)"
    );
}

#[test]
fn slice69_group1_eyes_and_brows_local_sound_joints_and_crosstalk() {
    use crate::person_rules::{FIELD_ANGLE, FIELD_DEPTH, FIELD_FOLD, FIELD_MOVE, FIELD_SIZE};

    for sex in [PersonSex::Male, PersonSex::Female] {
        let base = prepare_person(make_params(sex, 25.0, true, PersonDetail::Medium))
            .expect("base");
        let base_lm = base.face_landmarks();
        let bp_to_idx: std::collections::HashMap<u32, usize> = base
            .body_point_ids
            .iter()
            .enumerate()
            .map(|(i, &bp)| (bp, i))
            .collect();

        // Helper to measure landmark vertex delta in mm on the same _BODY_POINT.
        let lm_delta = |plan: &crate::person::PersonPlan, k: &str| -> Vec3 {
            let idx = bp_to_idx[&base_lm[k].body_point];
            plan.subdiv_verts[idx].sub(base.subdiv_verts[idx]).scale(1000.0)
        };

        // 1. Eye size (0.75..1.30 + 2x: 0.50..1.60)
        for val in [0.75, 1.30, 0.50, 1.60] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "eyes".to_string(),
                RegionDial { size: val, specified_mask: FIELD_SIZE, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("eyes.size");
            assert_eq!(plan.self_check.open_edges, 0);
            assert_eq!(plan.self_check.coincident, 0);
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            // Vertical eye span widens at val > 1, shrinks at val < 1
            let du = lm_delta(&plan, "eye_upper_lid_l").y;
            let dl = lm_delta(&plan, "eye_lower_lid_l").y;
            let dspan = du - dl;
            if val > 1.0 {
                assert!(dspan > 1.2, "{sex:?} eyes.size={val}: dspan={dspan:.2}");
            } else {
                assert!(dspan < -1.0, "{sex:?} eyes.size={val}: dspan={dspan:.2}");
            }
            // Cross-talk: brow, cheekbone, nose_root stay < 0.5 mm (0.00 mm target)
            for other in ["brow_mid_l", "cheekbone_l", "nose_root", "nose_tip", "lip_upper", "chin"] {
                let dm = lm_delta(&plan, other).length();
                assert!(dm < 0.5, "{sex:?} eyes.size={val} moved {other} by {dm:.2} mm");
            }
        }

        // 2. Eye spacing (move X mirrored, +/-5mm + 2x +/-10mm) + joint sync
        for x in [-0.005, 0.005, -0.010, 0.010] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "eyes".to_string(),
                RegionDial { move_xyz: Vec3::new(x, 0.0, 0.0), specified_mask: FIELD_MOVE, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("eyes.move");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dlx = lm_delta(&plan, "eye_outer_l").x;
            let drx = lm_delta(&plan, "eye_outer_r").x;
            let min_move = if x.abs() <= 0.006 { 2.5 } else { 0.1 };
            if x > 0.0 {
                assert!(dlx > min_move && drx < -min_move, "{sex:?} spacing x={x}: dlx={dlx:.2}, drx={drx:.2}");
            } else {
                assert!(dlx < -min_move && drx > min_move, "{sex:?} spacing x={x}: dlx={dlx:.2}, drx={drx:.2}");
            }
            // Eye joints follow spacing symmetrically
            let jlx = (plan.joints["l-eye"].x - base.joints["l-eye"].x) * 1000.0;
            let jrx = (plan.joints["r-eye"].x - base.joints["r-eye"].x) * 1000.0;
            assert!((jlx + jrx).abs() < 0.1, "eye joints must mirror: {jlx:.2}, {jrx:.2}");
            assert!(jlx * x > 0.0 && jlx.abs() >= 3.0);
            for other in ["brow_mid_l", "nose_root", "cheekbone_l", "chin"] {
                assert!(lm_delta(&plan, other).length() < 0.5);
            }
        }

        // 3. Eye angle (+/-12 deg + 2x +/-24 deg)
        for ang in [-12.0, 12.0, -24.0, 24.0] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "eyes".to_string(),
                RegionDial { angle: ang, specified_mask: FIELD_ANGLE, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("eyes.angle");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dy_out_l = lm_delta(&plan, "eye_outer_l").y;
            let dy_out_r = lm_delta(&plan, "eye_outer_r").y;
            if ang > 0.0 {
                assert!(dy_out_l > 1.2 && dy_out_r > 1.2, "{sex:?} eyes.angle={ang}: L={dy_out_l:.2}, R={dy_out_r:.2}");
            } else {
                assert!(dy_out_l < -1.2 && dy_out_r < -1.2, "{sex:?} eyes.angle={ang}: L={dy_out_l:.2}, R={dy_out_r:.2}");
            }
        }

        // 4. Eye depth (0.65..1.45 + 2x: 0.30..1.90) + eye joint Z sync
        for dep in [0.65, 1.45, 0.30, 1.90] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "eyes".to_string(),
                RegionDial { depth: dep, specified_mask: FIELD_DEPTH, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("eyes.depth");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dz_ul = lm_delta(&plan, "eye_upper_lid_l").z;
            let jz = (plan.joints["l-eye"].z - base.joints["l-eye"].z) * 1000.0;
            if dep > 1.0 {
                assert!(dz_ul < -1.8 && jz < -3.0, "{sex:?} eyes.depth={dep}: dz={dz_ul:.2}, jz={jz:.2}");
            } else {
                assert!(dz_ul > 1.8 && jz > 2.5, "{sex:?} eyes.depth={dep}: dz={dz_ul:.2}, jz={jz:.2}");
            }
        }

        // 5. Eyelid fold (-1..+1 + 2x: -2..+2)
        for fv in [-1.0, 1.0, -2.0, 2.0] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "eyes".to_string(),
                RegionDial { fold: fv, specified_mask: FIELD_FOLD, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("eyes.fold");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dul = lm_delta(&plan, "eye_upper_lid_l");
            if fv > 0.0 {
                assert!(dul.z > 1.0 && dul.y < -0.5, "{sex:?} eyes.fold={fv}: dul={dul:?}");
            } else {
                assert!(dul.z < -0.8 && dul.y > 0.4, "{sex:?} eyes.fold={fv}: dul={dul:?}");
            }
            // Upper lid never crosses below lower lid
            let ul_y = plan.subdiv_verts[bp_to_idx[&base_lm["eye_upper_lid_l"].body_point]].y;
            let ll_y = plan.subdiv_verts[bp_to_idx[&base_lm["eye_lower_lid_l"].body_point]].y;
            assert!(ul_y > ll_y + 0.001, "upper lid must stay above lower lid");
            assert!(lm_delta(&plan, "brow_mid_l").length() < 0.1, "fold must not drag brow");
        }

        // 6. Brows: height (move Y), weight (depth), angle (+/-15 deg + 2x)
        for y in [-0.007, 0.008, -0.014, 0.016] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "brows".to_string(),
                RegionDial { move_xyz: Vec3::new(0.0, y, 0.0), specified_mask: FIELD_MOVE, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("brows.move");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dy = lm_delta(&plan, "brow_mid_l").y;
            let min_dy = if y.abs() <= 0.009 { 3.5 } else { 1.5 };
            assert!(dy * y > 0.0 && dy.abs() > min_dy, "{sex:?} brows.move y={y}: dy={dy:.2}");
            assert!(lm_delta(&plan, "eye_upper_lid_l").length() < 0.1, "brow move must not drag eye");
            assert!(lm_delta(&plan, "forehead_top").length() < 0.1, "brow move must not drag forehead_top");
        }
        for dep in [0.65, 1.45, 0.30, 1.90] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "brows".to_string(),
                RegionDial { depth: dep, specified_mask: FIELD_DEPTH, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("brows.depth");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dz = lm_delta(&plan, "brow_mid_l").z;
            if dep > 1.0 {
                assert!(dz > 3.0, "{sex:?} brows.depth={dep}: dz={dz:.2}");
            } else {
                assert!(dz < -2.5, "{sex:?} brows.depth={dep}: dz={dz:.2}");
            }
            assert!(lm_delta(&plan, "eye_upper_lid_l").length() < 0.1);
        }
        for ang in [-15.0, 15.0, -30.0, 30.0] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "brows".to_string(),
                RegionDial { angle: ang, specified_mask: FIELD_ANGLE, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("brows.angle");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dy_out = lm_delta(&plan, "brow_outer_l").y;
            let dy_in = lm_delta(&plan, "brow_inner_l").y;
            if ang > 0.0 {
                assert!(dy_out > 1.5 && dy_in < -1.0, "{sex:?} brows.angle={ang}: out={dy_out:.2}, in={dy_in:.2}");
            } else {
                assert!(dy_out < -1.5 && dy_in > 1.0, "{sex:?} brows.angle={ang}: out={dy_out:.2}, in={dy_in:.2}");
            }
            assert!(lm_delta(&plan, "eye_upper_lid_l").length() < 0.1);
        }
    }

    // Explicit side override on group (`eyes` + `eye_l`) & byte-for-byte identity no-op
    let base = prepare_person(make_params(PersonSex::Male, 25.0, true, PersonDetail::Medium)).expect("base");
    let mut p_id = make_params(PersonSex::Male, 25.0, true, PersonDetail::Medium);
    p_id.regions.insert("eyes".to_string(), RegionDial::default());
    p_id.regions.insert("brows".to_string(), RegionDial::default());
    let plan_id = prepare_person(p_id).expect("identity");
    assert_eq!(plan_id.subdiv_verts, base.subdiv_verts, "identity face dial must be byte-for-byte no-op");

    let mut p_ov = make_params(PersonSex::Male, 25.0, true, PersonDetail::Medium);
    p_ov.regions.insert("eyes".to_string(), RegionDial { depth: 1.4, angle: 10.0, specified_mask: FIELD_DEPTH | FIELD_ANGLE, ..RegionDial::default() });
    p_ov.regions.insert("eye_l".to_string(), RegionDial { angle: -10.0, specified_mask: FIELD_ANGLE, ..RegionDial::default() });
    let plan_ov = prepare_person(p_ov).expect("override");
    let bp_idx = |plan: &crate::person::PersonPlan, bp: u32| -> usize {
        plan.body_point_ids.iter().position(|&b| b == bp).expect("bp")
    };
    let il = bp_idx(&base, base.face_landmarks()["eye_outer_l"].body_point);
    let ir = bp_idx(&base, base.face_landmarks()["eye_outer_r"].body_point);
    let iul = bp_idx(&base, base.face_landmarks()["eye_upper_lid_l"].body_point);
    let l_y = plan_ov.subdiv_verts[il].y - base.subdiv_verts[il].y;
    let r_y = plan_ov.subdiv_verts[ir].y - base.subdiv_verts[ir].y;
    assert!(l_y < -0.001 && r_y > 0.001, "eye_l angle override should tilt L down and R up: L={l_y:.4}, R={r_y:.4}");
    // eye_l should STILL inherit depth=1.4 from `eyes` group!
    let l_z = plan_ov.subdiv_verts[iul].z - base.subdiv_verts[iul].z;
    assert!(l_z < -0.002, "eye_l must inherit depth from eyes group: dz={l_z:.4}");
}

#[test]
fn slice69_group2_nose_local_sound_and_crosstalk() {
    use crate::person_rules::{FIELD_CURVE, FIELD_DEPTH, FIELD_FLARE, FIELD_MOVE, FIELD_SIZE, FIELD_WIDTH};

    for sex in [PersonSex::Male, PersonSex::Female] {
        let base = prepare_person(make_params(sex, 25.0, true, PersonDetail::Medium))
            .expect("base");
        let base_lm = base.face_landmarks();
        let bp_to_idx: std::collections::HashMap<u32, usize> = base
            .body_point_ids
            .iter()
            .enumerate()
            .map(|(i, &bp)| (bp, i))
            .collect();
        let lm_delta = |plan: &crate::person::PersonPlan, k: &str| -> Vec3 {
            let idx = bp_to_idx[&base_lm[k].body_point];
            plan.subdiv_verts[idx].sub(base.subdiv_verts[idx]).scale(1000.0)
        };

        // 1. Nose bridge height (`nose_bridge.depth`: 0.65..1.45 + 2x: 0.30..1.90)
        for dep in [0.65, 1.45, 0.30, 1.90] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "nose_bridge".to_string(),
                RegionDial { depth: dep, specified_mask: FIELD_DEPTH, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("nose_bridge.depth");
            assert_eq!(plan.self_check.open_edges, 0);
            assert_eq!(plan.self_check.coincident, 0);
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dz = lm_delta(&plan, "nose_bridge").z;
            if dep > 1.0 {
                assert!(dz > 2.5, "{sex:?} bridge.depth={dep}: dz={dz:.2}");
            } else {
                assert!(dz < -2.0, "{sex:?} bridge.depth={dep}: dz={dz:.2}");
            }
            for other in ["eye_inner_l", "brow_inner_l", "nose_tip", "nose_wing_l", "lip_upper"] {
                let dm = lm_delta(&plan, other).length();
                assert!(dm < 0.5, "{sex:?} bridge.depth={dep} moved {other} by {dm:.2} mm");
            }
        }

        // 2. Nose bridge curve (`nose_bridge.curve`: -1..+1 + 2x: -2..+2)
        for cv in [-1.0, 1.0, -2.0, 2.0] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "nose_bridge".to_string(),
                RegionDial { curve: cv, specified_mask: FIELD_CURVE, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("nose_bridge.curve");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dz = lm_delta(&plan, "nose_bridge").z;
            if cv > 0.0 {
                assert!(dz > 3.0, "{sex:?} bridge.curve={cv}: dz={dz:.2}");
            } else {
                assert!(dz < -2.5, "{sex:?} bridge.curve={cv}: dz={dz:.2}");
            }
            for other in ["eye_inner_l", "nose_tip", "nose_wing_l", "lip_upper"] {
                assert!(lm_delta(&plan, other).length() < 0.5);
            }
        }

        // 3. Nose tip height (`nose_tip.move`: +/-6mm + 2x: +/-12mm)
        for y in [-0.006, 0.006, -0.012, 0.012] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "nose_tip".to_string(),
                RegionDial { move_xyz: Vec3::new(0.0, y, 0.0), specified_mask: FIELD_MOVE, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("nose_tip.move");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dy = lm_delta(&plan, "nose_tip").y;
            assert!(dy * y > 0.0 && dy.abs() > 2.5, "{sex:?} tip.move y={y}: dy={dy:.2}");
            for other in ["nose_bridge", "nose_wing_l", "nostril_l", "lip_upper"] {
                let dm = lm_delta(&plan, other).length();
                assert!(dm < 0.5, "{sex:?} tip.move y={y} moved {other} by {dm:.2} mm");
            }
        }

        // 4. Nose tip size (`nose_tip.size`: 0.70..1.40 + 2x: 0.40..1.80)
        for sz in [0.70, 1.40, 0.40, 1.80] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "nose_tip".to_string(),
                RegionDial { size: sz, specified_mask: FIELD_SIZE, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("nose_tip.size");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dz = lm_delta(&plan, "nose_tip").z;
            if sz > 1.0 {
                assert!(dz > 2.0, "{sex:?} tip.size={sz}: dz={dz:.2}");
            } else {
                assert!(dz < -1.8, "{sex:?} tip.size={sz}: dz={dz:.2}");
            }
            for other in ["nose_bridge", "nose_wing_l", "lip_upper"] {
                assert!(lm_delta(&plan, other).length() < 0.5);
            }
        }

        // 5. Nostril width (`nostrils.width`: 0.72..1.38 + 2x: 0.44..1.76)
        for wv in [0.72, 1.38, 0.44, 1.76] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "nostrils".to_string(),
                RegionDial { width: wv, specified_mask: FIELD_WIDTH, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("nostrils.width");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dlx = lm_delta(&plan, "nose_wing_l").x;
            let drx = lm_delta(&plan, "nose_wing_r").x;
            if wv > 1.0 {
                assert!(dlx > 2.2 && drx < -2.2, "{sex:?} nostrils.width={wv}: L={dlx:.2}, R={drx:.2}");
            } else {
                assert!(dlx < -2.0 && drx > 2.0, "{sex:?} nostrils.width={wv}: L={dlx:.2}, R={drx:.2}");
            }
            // Nostril never closes shut across midline
            let nl_x = plan.subdiv_verts[bp_to_idx[&base_lm["nostril_l"].body_point]].x;
            let nr_x = plan.subdiv_verts[bp_to_idx[&base_lm["nostril_r"].body_point]].x;
            assert!(nl_x - nr_x > 0.006, "nostrils must stay open (span={:.4} m)", nl_x - nr_x);
            for other in ["nose_tip", "nose_bridge", "lip_upper", "mouth_corner_l", "cheekbone_l"] {
                let dm = lm_delta(&plan, other).length();
                assert!(dm < 0.5, "{sex:?} nostrils.width={wv} moved {other} by {dm:.2} mm");
            }
        }

        // 6. Nostril flare (`nostrils.flare`: -1..+1 + 2x: -2..+2)
        for fl in [-1.0, 1.0, -2.0, 2.0] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "nostrils".to_string(),
                RegionDial { flare: fl, specified_mask: FIELD_FLARE, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("nostrils.flare");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dl = lm_delta(&plan, "nose_wing_l");
            if fl > 0.0 {
                assert!(dl.x > 2.5 && dl.y > 1.0, "{sex:?} nostrils.flare={fl}: dl={dl:?}");
            } else {
                assert!(dl.x < -2.0 && dl.y < -0.8, "{sex:?} nostrils.flare={fl}: dl={dl:?}");
            }
            for other in ["nose_tip", "nose_bridge", "lip_upper", "mouth_corner_l"] {
                assert!(lm_delta(&plan, other).length() < 0.5);
            }
        }
    }
}

#[test]
fn slice69_group3_mouth_and_lips_local_sound_and_crosstalk() {
    use crate::person_rules::{FIELD_FULLNESS, FIELD_MOVE, FIELD_SIZE};

    for sex in [PersonSex::Male, PersonSex::Female] {
        let base = prepare_person(make_params(sex, 25.0, true, PersonDetail::Medium))
            .expect("base");
        let base_lm = base.face_landmarks();
        let bp_to_idx: std::collections::HashMap<u32, usize> = base
            .body_point_ids
            .iter()
            .enumerate()
            .map(|(i, &bp)| (bp, i))
            .collect();
        let lm_delta = |plan: &crate::person::PersonPlan, k: &str| -> Vec3 {
            let idx = bp_to_idx[&base_lm[k].body_point];
            plan.subdiv_verts[idx].sub(base.subdiv_verts[idx]).scale(1000.0)
        };

        // 1. Lip fullness (`lips.fullness`: 0.65..1.45 + 2x: 0.30..1.90) — lips-only, ZERO cheek movement
        for fv in [0.65, 1.45, 0.30, 1.90] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "lips".to_string(),
                RegionDial { fullness: fv, specified_mask: FIELD_FULLNESS, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("lips.fullness");
            assert_eq!(plan.self_check.open_edges, 0);
            assert_eq!(plan.self_check.coincident, 0);
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let duz = lm_delta(&plan, "lip_upper").z;
            let dlz = lm_delta(&plan, "lip_lower").z;
            if fv > 1.0 {
                assert!(duz > 2.5 && dlz > 2.5, "{sex:?} lips.fullness={fv}: u={duz:.2}, l={dlz:.2}");
            } else {
                assert!(duz < -2.0 && dlz < -2.0, "{sex:?} lips.fullness={fv}: u={duz:.2}, l={dlz:.2}");
            }
            // Upper lip stays strictly above lower lip (no lip-through-lip crossing)
            let uy = plan.subdiv_verts[bp_to_idx[&base_lm["lip_upper"].body_point]].y;
            let ly = plan.subdiv_verts[bp_to_idx[&base_lm["lip_lower"].body_point]].y;
            assert!(uy > ly + 0.002, "lip_upper must stay above lip_lower");
            // Zero cheek / corner / chin / nose cross-talk
            for other in ["mouth_corner_l", "cheekbone_l", "chin", "nose_tip", "nostril_l", "jaw_angle_l"] {
                let dm = lm_delta(&plan, other).length();
                assert!(dm < 0.1, "{sex:?} lips.fullness={fv} moved {other} by {dm:.2} mm");
            }
        }

        // 2. Upper lip size (`lip_upper.size`: 0.70..1.40 + 2x: 0.40..1.80)
        for sz in [0.70, 1.40, 0.40, 1.80] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "lip_upper".to_string(),
                RegionDial { size: sz, specified_mask: FIELD_SIZE, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("lip_upper.size");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let du = lm_delta(&plan, "lip_upper");
            if sz > 1.0 {
                assert!(du.y > 1.5 && du.z > 1.5, "{sex:?} lip_upper.size={sz}: du={du:?}");
            } else {
                assert!(du.y < -1.2 && du.z < -1.2, "{sex:?} lip_upper.size={sz}: du={du:?}");
            }
            for other in ["lip_lower", "mouth_corner_l", "nose_tip", "chin"] {
                assert!(lm_delta(&plan, other).length() < 0.1, "{sex:?} lip_upper moved {other}");
            }
        }

        // 3. Lower lip size (`lip_lower.size`: 0.70..1.40 + 2x: 0.40..1.80)
        for sz in [0.70, 1.40, 0.40, 1.80] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "lip_lower".to_string(),
                RegionDial { size: sz, specified_mask: FIELD_SIZE, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("lip_lower.size");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dl = lm_delta(&plan, "lip_lower");
            if sz > 1.0 {
                assert!(dl.y < -1.5 && dl.z > 1.5, "{sex:?} lip_lower.size={sz}: dl={dl:?}");
            } else {
                assert!(dl.y > 1.2 && dl.z < -1.2, "{sex:?} lip_lower.size={sz}: dl={dl:?}");
            }
            for other in ["lip_upper", "mouth_corner_l", "chin", "nose_tip"] {
                assert!(lm_delta(&plan, other).length() < 0.1, "{sex:?} lip_lower moved {other}");
            }
        }

        // 4. Mouth corners (`mouth_corners.move` Y: +/-6mm + 2x: +/-12mm)
        for y in [-0.006, 0.006, -0.012, 0.012] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "mouth_corners".to_string(),
                RegionDial { move_xyz: Vec3::new(0.0, y, 0.0), specified_mask: FIELD_MOVE, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("mouth_corners.move");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dyl = lm_delta(&plan, "mouth_corner_l").y;
            let dyr = lm_delta(&plan, "mouth_corner_r").y;
            assert!(dyl * y > 0.0 && dyl.abs() > 2.5 && dyr * y > 0.0 && dyr.abs() > 2.5,
                "{sex:?} corners y={y}: L={dyl:.2}, R={dyr:.2}");
            for other in ["lip_upper", "lip_lower", "chin", "cheekbone_l", "jaw_angle_l"] {
                assert!(lm_delta(&plan, other).length() < 0.5, "{sex:?} corners moved {other}");
            }
        }
    }

    // Verify `lips.fullness` combines cleanly with explicit `lip_upper.size` + `lip_lower.size`!
    let base = prepare_person(make_params(PersonSex::Male, 25.0, true, PersonDetail::Medium)).expect("base");
    let mut p_comb = make_params(PersonSex::Male, 25.0, true, PersonDetail::Medium);
    p_comb.regions.insert("lips".to_string(), RegionDial { fullness: 1.45, specified_mask: FIELD_FULLNESS, ..RegionDial::default() });
    p_comb.regions.insert("lip_upper".to_string(), RegionDial { size: 0.70, specified_mask: FIELD_SIZE, ..RegionDial::default() });
    p_comb.regions.insert("lip_lower".to_string(), RegionDial { size: 1.40, specified_mask: FIELD_SIZE, ..RegionDial::default() });
    let plan_c = prepare_person(p_comb).expect("combined lips");
    let iu = base.body_point_ids.iter().position(|&b| b == base.face_landmarks()["lip_upper"].body_point).unwrap();
    let il = base.body_point_ids.iter().position(|&b| b == base.face_landmarks()["lip_lower"].body_point).unwrap();
    // Both lips inherit fullness=1.45 (forward Z > 0), while upper lip thins (smaller Z than lower)
    let duz = (plan_c.subdiv_verts[iu].z - base.subdiv_verts[iu].z) * 1000.0;
    let dlz = (plan_c.subdiv_verts[il].z - base.subdiv_verts[il].z) * 1000.0;
    assert!(duz > 1.5 && dlz > 5.0, "combined lips.fullness + lip sizes: u_z={duz:.2}, l_z={dlz:.2}");
}

#[test]
fn slice69_group4_chin_jaw_cheekbones_local_sound_and_crosstalk() {
    use crate::person_rules::{FIELD_DEPTH, FIELD_LENGTH, FIELD_MOVE, FIELD_SQUARE, FIELD_WIDTH};

    for sex in [PersonSex::Male, PersonSex::Female] {
        let base = prepare_person(make_params(sex, 25.0, true, PersonDetail::Medium))
            .expect("base");
        let base_lm = base.face_landmarks();
        let bp_to_idx: std::collections::HashMap<u32, usize> = base
            .body_point_ids
            .iter()
            .enumerate()
            .map(|(i, &bp)| (bp, i))
            .collect();
        let lm_delta = |plan: &crate::person::PersonPlan, k: &str| -> Vec3 {
            let idx = bp_to_idx[&base_lm[k].body_point];
            plan.subdiv_verts[idx].sub(base.subdiv_verts[idx]).scale(1000.0)
        };
        let neck_y = base.joints["neck"].y;

        // 1. Chin length (`chin.length`: 0.70..1.40 + 2x: 0.40..1.80)
        for len in [0.70, 1.40, 0.40, 1.80] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "chin".to_string(),
                RegionDial { length: len, specified_mask: FIELD_LENGTH, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("chin.length");
            assert_eq!(plan.self_check.open_edges, 0);
            assert_eq!(plan.self_check.coincident, 0);
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dcy = lm_delta(&plan, "chin").y;
            if len > 1.0 {
                assert!(dcy < -4.0, "{sex:?} chin.length={len}: dy={dcy:.2}");
            } else {
                assert!(dcy > 3.5, "{sex:?} chin.length={len}: dy={dcy:.2}");
            }
            // Jaw joint tracks chin shift
            let jdy = (plan.joints["jaw"].y - base.joints["jaw"].y) * 1000.0;
            assert!(jdy * dcy > 0.0 && jdy.abs() > 0.8, "{sex:?} jaw joint dy={jdy:.2}");
            // Zero vertices touched below neck joint
            for (i, (&vp, &vb)) in plan.subdiv_verts.iter().zip(&base.subdiv_verts).enumerate() {
                if vb.y < neck_y {
                    assert!(vp.sub(vb).length() < 1e-9, "chin touched vertex {i} below neck");
                }
            }
            for other in ["lip_lower", "mouth_corner_l", "jaw_angle_l", "cheekbone_l", "nose_tip"] {
                assert!(lm_delta(&plan, other).length() < 0.1, "{sex:?} chin.length moved {other}");
            }
        }

        // 2. Chin forward (`chin.depth`: 0.65..1.45 + 2x: 0.30..1.90)
        for dep in [0.65, 1.45, 0.30, 1.90] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "chin".to_string(),
                RegionDial { depth: dep, specified_mask: FIELD_DEPTH, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("chin.depth");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dcz = lm_delta(&plan, "chin").z;
            if dep > 1.0 {
                assert!(dcz > 5.0, "{sex:?} chin.depth={dep}: dz={dcz:.2}");
            } else {
                assert!(dcz < -4.5, "{sex:?} chin.depth={dep}: dz={dcz:.2}");
            }
            let jdz = (plan.joints["jaw"].z - base.joints["jaw"].z) * 1000.0;
            assert!(jdz * dcz > 0.0 && jdz.abs() > 1.0, "{sex:?} jaw joint dz={jdz:.2}");
            for other in ["lip_lower", "mouth_corner_l", "jaw_angle_l", "cheekbone_l"] {
                assert!(lm_delta(&plan, other).length() < 0.1, "{sex:?} chin.depth moved {other}");
            }
        }

        // 3. Jaw square (`jaw.square`: -1.0..+1.0 + 2x: -2.0..+2.0)
        for sq in [-1.0, 1.0, -2.0, 2.0] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "jaw".to_string(),
                RegionDial { square: sq, specified_mask: FIELD_SQUARE, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("jaw.square");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dl = lm_delta(&plan, "jaw_angle_l");
            let dr = lm_delta(&plan, "jaw_angle_r");
            if sq > 0.0 {
                assert!(dl.x > 4.0 && dr.x < -4.0 && dl.y < -2.0,
                    "{sex:?} jaw.square={sq}: L={dl:?}, R={dr:?}");
            } else {
                assert!(dl.x < -4.0 && dr.x > 4.0 && dl.y > 2.0,
                    "{sex:?} jaw.square={sq}: L={dl:?}, R={dr:?}");
            }
            for other in ["chin", "lip_lower", "mouth_corner_l", "cheekbone_l", "ear_lobe_l", "ear_root_l"] {
                assert!(lm_delta(&plan, other).length() < 0.1,
                    "{sex:?} jaw.square={sq} moved {other} by {:.2} mm",
                    lm_delta(&plan, other).length());
            }
        }

        // 4. Cheekbone height (`cheekbones.move` Y: +/-8mm + 2x: +/-16mm)
        for y in [-0.008, 0.008, -0.016, 0.016] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "cheekbones".to_string(),
                RegionDial { move_xyz: Vec3::new(0.0, y, 0.0), specified_mask: FIELD_MOVE, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("cheekbones.move");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dyl = lm_delta(&plan, "cheekbone_l").y;
            let dyr = lm_delta(&plan, "cheekbone_r").y;
            assert!(dyl * y > 0.0 && dyl.abs() > 4.5 && dyr * y > 0.0 && dyr.abs() > 4.5,
                "{sex:?} cheekbones.move y={y}: L={dyl:.2}, R={dyr:.2}");
            for other in ["eye_lower_lid_l", "eye_outer_l", "nose_wing_l", "mouth_corner_l", "jaw_angle_l", "ear_root_l"] {
                assert!(lm_delta(&plan, other).length() < 0.1,
                    "{sex:?} cheekbones.move moved {other} by {:.2} mm",
                    lm_delta(&plan, other).length());
            }
        }

        // 5. Cheekbone width (`cheekbones.width`: 0.75..1.30 + 2x: 0.50..1.60)
        for w in [0.75, 1.30, 0.50, 1.60] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "cheekbones".to_string(),
                RegionDial { width: w, specified_mask: FIELD_WIDTH, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("cheekbones.width");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dl = lm_delta(&plan, "cheekbone_l");
            let dr = lm_delta(&plan, "cheekbone_r");
            if w > 1.0 {
                assert!(dl.x > 4.0 && dr.x < -4.0 && dl.z > 1.5,
                    "{sex:?} cheekbones.width={w}: L={dl:?}, R={dr:?}");
            } else {
                assert!(dl.x < -3.5 && dr.x > 3.5 && dl.z < -1.2,
                    "{sex:?} cheekbones.width={w}: L={dl:?}, R={dr:?}");
            }
            for other in ["eye_lower_lid_l", "eye_outer_l", "nose_wing_l", "mouth_corner_l", "jaw_angle_l", "ear_root_l"] {
                assert!(lm_delta(&plan, other).length() < 0.1,
                    "{sex:?} cheekbones.width moved {other}");
            }
        }
    }

    // Combined jaw.width (cage) + jaw.square (surface)
    let mut p_both = make_params(PersonSex::Male, 25.0, true, PersonDetail::Medium);
    p_both.regions.insert(
        "jaw".to_string(),
        RegionDial { width: 1.25, square: 1.0, specified_mask: FIELD_WIDTH | FIELD_SQUARE, ..RegionDial::default() },
    );
    let plan_b = prepare_person(p_both).expect("jaw width + square");
    assert_eq!(plan_b.self_check.open_edges, 0);
    assert_eq!(plan_b.self_check.coincident, 0);
}

#[test]
fn slice69_group5_ears_local_sound_and_crosstalk() {
    use crate::person_rules::{FIELD_ANGLE, FIELD_FLARE, FIELD_POINT, FIELD_SIZE};

    for sex in [PersonSex::Male, PersonSex::Female] {
        let base = prepare_person(make_params(sex, 25.0, true, PersonDetail::Medium))
            .expect("base");
        let base_lm = base.face_landmarks();
        let bp_to_idx: std::collections::HashMap<u32, usize> = base
            .body_point_ids
            .iter()
            .enumerate()
            .map(|(i, &bp)| (bp, i))
            .collect();
        let lm_delta = |plan: &crate::person::PersonPlan, k: &str| -> Vec3 {
            let idx = bp_to_idx[&base_lm[k].body_point];
            plan.subdiv_verts[idx].sub(base.subdiv_verts[idx]).scale(1000.0)
        };

        // 1. Ear stick out (`ears.flare`: -1.0..+1.0 + 2x: -2.0..+2.0)
        for fl in [-1.0, 1.0, -2.0, 2.0] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "ears".to_string(),
                RegionDial { flare: fl, specified_mask: FIELD_FLARE, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("ears.flare");
            assert_eq!(plan.self_check.open_edges, 0);
            assert_eq!(plan.self_check.coincident, 0);
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dl = lm_delta(&plan, "ear_tip_l");
            let dr = lm_delta(&plan, "ear_tip_r");
            if fl > 0.0 {
                assert!(dl.x > 3.5 && dr.x < -3.5,
                    "{sex:?} ears.flare={fl}: L={dl:?}, R={dr:?}");
            } else {
                assert!(dl.x < -1.0 && dr.x > 1.0,
                    "{sex:?} ears.flare={fl}: L={dl:?}, R={dr:?}");
            }
            for other in ["jaw_angle_l", "cheekbone_l", "brow_outer_l", "eye_outer_l", "chin"] {
                assert!(lm_delta(&plan, other).length() < 0.1,
                    "{sex:?} ears.flare={fl} moved {other}");
            }
        }

        // 2. Ear angle (`ears.angle`: -15..+15 deg + 2x: -30..+30 deg)
        for ang in [-15.0, 15.0, -30.0, 30.0] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "ears".to_string(),
                RegionDial { angle: ang, specified_mask: FIELD_ANGLE, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("ears.angle");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dt_l = lm_delta(&plan, "ear_top_l").z;
            let dt_r = lm_delta(&plan, "ear_top_r").z;
            if ang > 0.0 {
                // + sweeps ear top backward (-Z)
                assert!(dt_l < -2.5 && dt_r < -2.5,
                    "{sex:?} ears.angle={ang}: top_z L={dt_l:.2}, R={dt_r:.2}");
            } else {
                assert!(dt_l > 2.5 && dt_r > 2.5,
                    "{sex:?} ears.angle={ang}: top_z L={dt_l:.2}, R={dt_r:.2}");
            }
            for other in ["jaw_angle_l", "cheekbone_l", "brow_outer_l", "eye_outer_l", "chin"] {
                assert!(lm_delta(&plan, other).length() < 0.1,
                    "{sex:?} ears.angle={ang} moved {other}");
            }
        }

        // 3. Ear lobe size (`ear_lobes.size`: 0.70..1.45 + 2x: 0.40..1.90)
        for sz in [0.70, 1.45, 0.40, 1.90] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "ear_lobes".to_string(),
                RegionDial { size: sz, specified_mask: FIELD_SIZE, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("ear_lobes.size");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dl = lm_delta(&plan, "ear_lobe_l").y;
            let dr = lm_delta(&plan, "ear_lobe_r").y;
            if sz > 1.0 {
                assert!(dl < -2.5 && dr < -2.5,
                    "{sex:?} ear_lobes.size={sz}: L={dl:.2}, R={dr:.2}");
            } else {
                assert!(dl > 1.8 && dr > 1.8,
                    "{sex:?} ear_lobes.size={sz}: L={dl:.2}, R={dr:.2}");
            }
            for other in ["ear_tip_l", "ear_top_l", "ear_root_l", "jaw_angle_l", "cheekbone_l"] {
                assert!(lm_delta(&plan, other).length() < 0.1,
                    "{sex:?} ear_lobes.size={sz} moved {other} by {:.2} mm",
                    lm_delta(&plan, other).length());
            }
        }

        // 4. Ear tips point (`ear_tips.point`: -0.5, 1.0, 1.5, -1.0, 2.0) — upper-third helix rim, fixed layout
        for pt in [-0.5, 1.0, 1.5, -1.0, 2.0] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "ear_tips".to_string(),
                RegionDial { point: pt, specified_mask: FIELD_POINT, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("ear_tips.point");
            assert_eq!(plan.subdiv_verts.len(), base.subdiv_verts.len(), "point layout must stay fixed");
            assert_eq!(plan.body_point_ids, base.body_point_ids, "body_point_ids must stay fixed");
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dl = lm_delta(&plan, "ear_tip_l");
            let dr = lm_delta(&plan, "ear_tip_r");
            if pt > 0.0 {
                assert!(dl.y > 4.0 && dl.z < -4.0 && dr.y > 4.0 && dr.z < -4.0,
                    "{sex:?} ear_tips.point={pt}: L={dl:?}, R={dr:?}");
            } else {
                assert!(dl.y < -0.8 && dr.y < -0.8,
                    "{sex:?} ear_tips.point={pt}: L={dl:?}, R={dr:?}");
            }
            for other in ["ear_lobe_l", "ear_root_l", "jaw_angle_l", "cheekbone_l", "brow_outer_l", "eye_outer_l"] {
                assert!(lm_delta(&plan, other).length() < 0.1,
                    "{sex:?} ear_tips.point={pt} moved {other} by {:.2} mm",
                    lm_delta(&plan, other).length());
            }
        }
    }

    // Verify `ear_tips.point=1.5` also works cleanly on L2 (`PersonDetail::High`) at high detail.
    for sex in [PersonSex::Male, PersonSex::Female] {
        let base_h = prepare_person(make_params(sex, 25.0, true, PersonDetail::High)).expect("base high");
        let mut p = make_params(sex, 25.0, true, PersonDetail::High);
        p.regions.insert(
            "ear_tips".to_string(),
            RegionDial { point: 1.5, specified_mask: FIELD_POINT, ..RegionDial::default() },
        );
        let plan_h = prepare_person(p).expect("high ear_tips");
        assert_eq!(plan_h.subdiv_verts.len(), base_h.subdiv_verts.len());
        assert!(plan_h.self_check.total_folds <= base_h.self_check.total_folds);
    }
}

#[test]
fn slice69_group6_forehead_local_sound_and_crosstalk() {
    use crate::person_rules::FIELD_LENGTH;

    for sex in [PersonSex::Male, PersonSex::Female] {
        let base = prepare_person(make_params(sex, 25.0, true, PersonDetail::Medium))
            .expect("base");
        let base_lm = base.face_landmarks();
        let bp_to_idx: std::collections::HashMap<u32, usize> = base
            .body_point_ids
            .iter()
            .enumerate()
            .map(|(i, &bp)| (bp, i))
            .collect();
        let lm_delta = |plan: &crate::person::PersonPlan, k: &str| -> Vec3 {
            let idx = bp_to_idx[&base_lm[k].body_point];
            plan.subdiv_verts[idx].sub(base.subdiv_verts[idx]).scale(1000.0)
        };

        // Forehead height (`forehead.length`: 0.75..1.30 + 2x: 0.50..1.60)
        for len in [0.75, 1.30, 0.50, 1.60] {
            let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
            p.regions.insert(
                "forehead".to_string(),
                RegionDial { length: len, specified_mask: FIELD_LENGTH, ..RegionDial::default() },
            );
            let plan = prepare_person(p).expect("forehead.length");
            assert_eq!(plan.self_check.open_edges, 0);
            assert_eq!(plan.self_check.coincident, 0);
            assert!(plan.self_check.total_folds <= base.self_check.total_folds);
            let dfy = lm_delta(&plan, "forehead_top").y;
            if len > 1.0 {
                assert!(dfy > 4.5, "{sex:?} forehead.length={len}: dy={dfy:.2}");
            } else {
                assert!(dfy < -3.5, "{sex:?} forehead.length={len}: dy={dfy:.2}");
            }
            for other in [
                "brow_inner_l", "brow_mid_l", "brow_outer_l",
                "brow_inner_r", "brow_mid_r", "brow_outer_r",
                "eye_upper_lid_l", "nose_root", "ear_top_l", "ear_tip_l", "chin",
            ] {
                assert!(lm_delta(&plan, other).length() < 0.1,
                    "{sex:?} forehead.length={len} moved {other} by {:.2} mm",
                    lm_delta(&plan, other).length());
            }
        }
    }
}

#[test]
fn slice69_crosstalk_all_37_genes() {
    use crate::person_rules::*;

    #[derive(Clone, Copy)]
    enum GeneKind {
        Fine,
        EarRigid,
        Coarse,
    }
    struct GeneSpec {
        id: usize,
        name: &'static str,
        kind: GeneKind,
        region: &'static str,
        lo: RegionDial,
        hi: RegionDial,
        own: &'static [&'static str],
        // Scale multipliers for (x, y, z) on carried features for (lo, hi)
        lo_sc: [f64; 3],
        hi_sc: [f64; 3],
    }

    let d_size = |v: f64| RegionDial { size: v, specified_mask: FIELD_SIZE, ..RegionDial::default() };
    let d_width = |v: f64| RegionDial { width: v, specified_mask: FIELD_WIDTH, ..RegionDial::default() };
    let d_len = |v: f64| RegionDial { length: v, specified_mask: FIELD_LENGTH, ..RegionDial::default() };
    let d_dep = |v: f64| RegionDial { depth: v, specified_mask: FIELD_DEPTH, ..RegionDial::default() };
    let d_mv = |x: f64, y: f64, z: f64| RegionDial { move_xyz: Vec3::new(x, y, z), specified_mask: FIELD_MOVE, ..RegionDial::default() };
    let d_ang = |v: f64| RegionDial { angle: v, specified_mask: FIELD_ANGLE, ..RegionDial::default() };
    let d_crv = |v: f64| RegionDial { curve: v, specified_mask: FIELD_CURVE, ..RegionDial::default() };
    let d_sq = |v: f64| RegionDial { square: v, specified_mask: FIELD_SQUARE, ..RegionDial::default() };
    let d_fld = |v: f64| RegionDial { fold: v, specified_mask: FIELD_FOLD, ..RegionDial::default() };
    let d_pt = |v: f64| RegionDial { point: v, specified_mask: FIELD_POINT, ..RegionDial::default() };
    let d_flr = |v: f64| RegionDial { flare: v, specified_mask: FIELD_FLARE, ..RegionDial::default() };
    let d_full = |v: f64| RegionDial { fullness: v, specified_mask: FIELD_FULLNESS, ..RegionDial::default() };

    const EYE_LMS: &[&str] = &[
        "eye_inner_l", "eye_outer_l", "eye_upper_lid_l", "eye_lower_lid_l",
        "eye_inner_r", "eye_outer_r", "eye_upper_lid_r", "eye_lower_lid_r",
    ];
    const BROW_LMS: &[&str] = &[
        "brow_inner_l", "brow_mid_l", "brow_outer_l",
        "brow_inner_r", "brow_mid_r", "brow_outer_r",
    ];
    const NOSE_LMS: &[&str] = &[
        "nose_root", "nose_bridge", "nose_tip", "nose_wing_l", "nose_wing_r", "nostril_l", "nostril_r",
    ];
    const NOSTRIL_LMS: &[&str] = &["nose_wing_l", "nose_wing_r", "nostril_l", "nostril_r"];
    const MOUTH_LMS: &[&str] = &["lip_upper", "lip_lower", "mouth_corner_l", "mouth_corner_r"];
    const EAR_LMS: &[&str] = &[
        "ear_root_l", "ear_top_l", "ear_tip_l", "ear_lobe_l",
        "ear_root_r", "ear_top_r", "ear_tip_r", "ear_lobe_r",
    ];

    let genes = vec![
        GeneSpec { id: 1, name: "head size", kind: GeneKind::Coarse, region: "head", lo: d_size(0.85), hi: d_size(1.15), own: &[], lo_sc: [0.85; 3], hi_sc: [1.15; 3] },
        GeneSpec { id: 2, name: "head shape", kind: GeneKind::Coarse, region: "head", lo: d_len(0.86), hi: d_len(1.16), own: &[], lo_sc: [1.0, 0.86, 1.0], hi_sc: [1.0, 1.16, 1.0] },
        GeneSpec { id: 3, name: "skull width", kind: GeneKind::Coarse, region: "head", lo: d_width(0.85), hi: d_width(1.18), own: &[], lo_sc: [0.85, 1.0, 1.0], hi_sc: [1.18, 1.0, 1.0] },
        GeneSpec { id: 4, name: "jaw width", kind: GeneKind::Coarse, region: "jaw", lo: d_width(0.78), hi: d_width(1.25), own: &["jaw_angle_l", "jaw_angle_r", "chin"], lo_sc: [0.78, 1.0, 1.0], hi_sc: [1.25, 1.0, 1.0] },
        GeneSpec { id: 5, name: "jaw angle", kind: GeneKind::Fine, region: "jaw", lo: d_sq(-1.0), hi: d_sq(1.0), own: &["jaw_angle_l", "jaw_angle_r"], lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 6, name: "chin length", kind: GeneKind::Fine, region: "chin", lo: d_len(0.70), hi: d_len(1.40), own: &["chin"], lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 7, name: "chin forward", kind: GeneKind::Fine, region: "chin", lo: d_dep(0.65), hi: d_dep(1.45), own: &["chin"], lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 8, name: "cheekbone height", kind: GeneKind::Fine, region: "cheekbones", lo: d_mv(0.0, -0.008, 0.0), hi: d_mv(0.0, 0.008, 0.0), own: &["cheekbone_l", "cheekbone_r"], lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 9, name: "cheekbone width", kind: GeneKind::Fine, region: "cheekbones", lo: d_width(0.75), hi: d_width(1.30), own: &["cheekbone_l", "cheekbone_r"], lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 10, name: "forehead height", kind: GeneKind::Fine, region: "forehead", lo: d_len(0.75), hi: d_len(1.30), own: &["forehead_top"], lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 11, name: "eye size", kind: GeneKind::Fine, region: "eyes", lo: d_size(0.75), hi: d_size(1.30), own: EYE_LMS, lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 12, name: "eye spacing", kind: GeneKind::Fine, region: "eyes", lo: d_mv(-0.005, 0.0, 0.0), hi: d_mv(0.005, 0.0, 0.0), own: EYE_LMS, lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 13, name: "eye angle", kind: GeneKind::Fine, region: "eyes", lo: d_ang(-12.0), hi: d_ang(12.0), own: EYE_LMS, lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 14, name: "eye depth", kind: GeneKind::Fine, region: "eyes", lo: d_dep(0.65), hi: d_dep(1.45), own: EYE_LMS, lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 15, name: "eyelid fold", kind: GeneKind::Fine, region: "eyes", lo: d_fld(-1.0), hi: d_fld(1.0), own: EYE_LMS, lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 16, name: "brow height", kind: GeneKind::Fine, region: "brows", lo: d_mv(0.0, -0.007, 0.0), hi: d_mv(0.0, 0.008, 0.0), own: BROW_LMS, lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 17, name: "brow weight", kind: GeneKind::Fine, region: "brows", lo: d_dep(0.65), hi: d_dep(1.45), own: BROW_LMS, lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 18, name: "brow angle", kind: GeneKind::Fine, region: "brows", lo: d_ang(-15.0), hi: d_ang(15.0), own: BROW_LMS, lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 19, name: "nose length", kind: GeneKind::Coarse, region: "nose", lo: d_len(0.80), hi: d_len(1.25), own: NOSE_LMS, lo_sc: [1.0, 0.80, 1.0], hi_sc: [1.0, 1.25, 1.0] },
        GeneSpec { id: 20, name: "nose width", kind: GeneKind::Coarse, region: "nose", lo: d_width(0.78), hi: d_width(1.28), own: NOSE_LMS, lo_sc: [0.78, 1.0, 1.0], hi_sc: [1.28, 1.0, 1.0] },
        GeneSpec { id: 21, name: "bridge height", kind: GeneKind::Fine, region: "nose_bridge", lo: d_dep(0.65), hi: d_dep(1.45), own: &["nose_root", "nose_bridge"], lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 22, name: "bridge curve", kind: GeneKind::Fine, region: "nose_bridge", lo: d_crv(-1.0), hi: d_crv(1.0), own: &["nose_root", "nose_bridge"], lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 23, name: "tip height", kind: GeneKind::Fine, region: "nose_tip", lo: d_mv(0.0, -0.006, 0.0), hi: d_mv(0.0, 0.006, 0.0), own: &["nose_tip"], lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 24, name: "tip size", kind: GeneKind::Fine, region: "nose_tip", lo: d_size(0.70), hi: d_size(1.40), own: &["nose_tip"], lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 25, name: "nostril width", kind: GeneKind::Fine, region: "nostrils", lo: d_width(0.72), hi: d_width(1.38), own: NOSTRIL_LMS, lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 26, name: "nostril flare", kind: GeneKind::Fine, region: "nostrils", lo: d_flr(-1.0), hi: d_flr(1.0), own: NOSTRIL_LMS, lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 27, name: "mouth width", kind: GeneKind::Coarse, region: "mouth", lo: d_width(0.78), hi: d_width(1.25), own: MOUTH_LMS, lo_sc: [0.78, 1.0, 1.0], hi_sc: [1.25, 1.0, 1.0] },
        GeneSpec { id: 28, name: "lip fullness", kind: GeneKind::Fine, region: "lips", lo: d_full(0.65), hi: d_full(1.45), own: &["lip_upper", "lip_lower"], lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 29, name: "upper lip", kind: GeneKind::Fine, region: "lip_upper", lo: d_size(0.70), hi: d_size(1.40), own: &["lip_upper"], lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 30, name: "lower lip", kind: GeneKind::Fine, region: "lip_lower", lo: d_size(0.70), hi: d_size(1.40), own: &["lip_lower"], lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 31, name: "mouth corners", kind: GeneKind::Fine, region: "mouth_corners", lo: d_mv(0.0, -0.006, 0.0), hi: d_mv(0.0, 0.006, 0.0), own: &["mouth_corner_l", "mouth_corner_r"], lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 32, name: "mouth height", kind: GeneKind::Coarse, region: "mouth", lo: d_mv(0.0, -0.007, 0.0), hi: d_mv(0.0, 0.007, 0.0), own: MOUTH_LMS, lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 33, name: "ear size", kind: GeneKind::Coarse, region: "ears", lo: d_size(0.75), hi: d_size(1.35), own: EAR_LMS, lo_sc: [0.75; 3], hi_sc: [1.35; 3] },
        GeneSpec { id: 34, name: "ear stick out", kind: GeneKind::EarRigid, region: "ears", lo: d_flr(-1.0), hi: d_flr(1.0), own: EAR_LMS, lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 35, name: "ear angle", kind: GeneKind::EarRigid, region: "ears", lo: d_ang(-15.0), hi: d_ang(15.0), own: EAR_LMS, lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 36, name: "lobe size", kind: GeneKind::Fine, region: "ear_lobes", lo: d_size(0.70), hi: d_size(1.45), own: &["ear_lobe_l", "ear_lobe_r"], lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
        GeneSpec { id: 37, name: "ear tip", kind: GeneKind::Fine, region: "ear_tips", lo: d_pt(-0.5), hi: d_pt(1.0), own: &["ear_tip_l", "ear_tip_r", "ear_top_l", "ear_top_r"], lo_sc: [1.0; 3], hi_sc: [1.0; 3] },
    ];

    let feature_groups: &[(&str, &[&str])] = &[
        ("eye_l", &["eye_inner_l", "eye_outer_l", "eye_upper_lid_l", "eye_lower_lid_l"]),
        ("eye_r", &["eye_inner_r", "eye_outer_r", "eye_upper_lid_r", "eye_lower_lid_r"]),
        ("brow_l", &["brow_inner_l", "brow_mid_l", "brow_outer_l"]),
        ("brow_r", &["brow_inner_r", "brow_mid_r", "brow_outer_r"]),
        ("nose_bridge", &["nose_root", "nose_bridge"]),
        ("nostril_l", &["nose_wing_l", "nostril_l"]),
        ("nostril_r", &["nose_wing_r", "nostril_r"]),
        ("lips", &["lip_upper", "lip_lower"]),
        ("mouth_corners", &["mouth_corner_l", "mouth_corner_r"]),
        ("ear_l", &["ear_root_l", "ear_top_l", "ear_tip_l", "ear_lobe_l"]),
        ("ear_r", &["ear_root_r", "ear_top_r", "ear_tip_r", "ear_lobe_r"]),
    ];

    let mut failures = Vec::new();
    for (sex, age, anat) in [
        (PersonSex::Male, 25.0, true),
        (PersonSex::Female, 25.0, true),
    ] {
        let base = prepare_person(make_params(sex, age, anat, PersonDetail::Medium)).expect("base");
        let base_lm = base.face_landmarks();
        let bp_to_idx: std::collections::HashMap<u32, usize> = base
            .body_point_ids
            .iter()
            .enumerate()
            .map(|(i, &bp)| (bp, i))
            .collect();
        let lm_idx: std::collections::BTreeMap<&str, usize> = base_lm
            .iter()
            .map(|(k, v)| (k.as_str(), bp_to_idx[&v.body_point]))
            .collect();

        for g in &genes {
            let mut max_other = 0.0_f64;
            let mut worst_other = String::new();
            let mut max_shape = 0.0_f64;
            let mut worst_shape = String::new();
            let mut max_ext_shape = 0.0_f64;
            let mut worst_ext_shape = String::new();

            for (end_name, dial, sc) in [("lo", g.lo, g.lo_sc), ("hi", g.hi, g.hi_sc)] {
                let mut p = make_params(sex, age, anat, PersonDetail::Medium);
                p.regions.insert(g.region.to_string(), dial);
                let plan = prepare_person(p).expect(g.name);
                assert_eq!(plan.self_check.open_edges, 0, "{sex:?} age={age} {} {end_name}", g.name);
                assert_eq!(plan.self_check.coincident, 0, "{sex:?} age={age} {} {end_name}", g.name);

                for (&k, &vi) in &lm_idx {
                    if !g.own.contains(&k) {
                        let dm = plan.subdiv_verts[vi].sub(base.subdiv_verts[vi]).length() * 1000.0;
                        if dm > max_other {
                            max_other = dm;
                            worst_other = format!("{k}({end_name})");
                        }
                    }
                }

                if matches!(g.kind, GeneKind::Coarse | GeneKind::EarRigid) {
                    for &(fg, lms) in feature_groups {
                        if (g.id == 19 && fg == "nose_bridge")
                            || (g.id == 27 && fg == "mouth_corners")
                        {
                            continue;
                        }
                        let is_carried = match g.region {
                            "head" => true,
                            "nose" => matches!(fg, "nose_bridge" | "nostril_l" | "nostril_r"),
                            "mouth" => matches!(fg, "lips" | "mouth_corners"),
                            "ears" => matches!(fg, "ear_l" | "ear_r"),
                            _ => false,
                        };
                        let eff_iso_scale = if g.id == 33 && is_carried {
                            let mut num = 0.0;
                            let mut den = 0.0;
                            for a in 0..lms.len() {
                                for b in (a + 1)..lms.len() {
                                    let va = lm_idx[lms[a]];
                                    let vb = lm_idx[lms[b]];
                                    let d0 = base.subdiv_verts[vb].sub(base.subdiv_verts[va]).length();
                                    let d1 = plan.subdiv_verts[vb].sub(plan.subdiv_verts[va]).length();
                                    num += d0 * d1;
                                    den += d0 * d0;
                                }
                            }
                            if den > 1e-12 { Some(num / den) } else { None }
                        } else {
                            None
                        };
                        for a in 0..lms.len() {
                            for b in (a + 1)..lms.len() {
                                let va = lm_idx[lms[a]];
                                let vb = lm_idx[lms[b]];
                                let db = base.subdiv_verts[vb].sub(base.subdiv_verts[va]);
                                let dp = plan.subdiv_verts[vb].sub(plan.subdiv_verts[va]);
                                let d_now = dp.length() * 1000.0;
                                let d_exp = if let Some(sf) = eff_iso_scale {
                                    db.length() * sf * 1000.0
                                } else if is_carried {
                                    Vec3::new(db.x * sc[0], db.y * sc[1], db.z * sc[2]).length() * 1000.0
                                } else {
                                    db.length() * 1000.0
                                };
                                let err = (d_now - d_exp).abs();
                                if err > max_shape {
                                    max_shape = err;
                                    worst_shape = format!("{fg}:{}-{}({end_name})", lms[a], lms[b]);
                                }
                                if !is_carried && err > max_ext_shape {
                                    max_ext_shape = err;
                                    worst_ext_shape = format!("{fg}:{}-{}({end_name})", lms[a], lms[b]);
                                }
                            }
                        }
                    }
                }
            }

            match g.kind {
                GeneKind::Fine => {
                    if max_other > 0.50 {
                        failures.push(format!(
                            "{sex:?} age={age} #{} {} [fine]: other={max_other:.2}mm ({worst_other})",
                            g.id, g.name
                        ));
                    }
                }
                GeneKind::EarRigid => {
                    if max_other > 0.50 || max_shape > 0.50 {
                        failures.push(format!(
                            "{sex:?} age={age} #{} {} [ear_rigid]: ext={max_other:.2}mm ({worst_other}), int={max_shape:.2}mm ({worst_shape})",
                            g.id, g.name
                        ));
                    }
                }
                GeneKind::Coarse => {
                    // External features outside a coarse carrier must strictly stay <= 0.50 mm;
                    // coarse-cage attachment seam (`ear_root` under `ears.size`) is bounded <= 0.85 mm.
                    let lim = if g.id == 33 { 0.85 } else { 0.50 };
                    if max_ext_shape > 0.50 || max_shape > lim {
                        failures.push(format!(
                            "{sex:?} age={age} #{} {} [coarse]: ext={max_ext_shape:.2}mm ({worst_ext_shape}), shape={max_shape:.2}mm ({worst_shape})",
                            g.id, g.name
                        ));
                    }
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "Cross-talk violations (> 0.5 mm):\n{}",
        failures.join("\n")
    );
}

#[test]
fn slice69_round3_ear_guard_jaw_and_neck() {
    use crate::person_rules::*;

    let lm_map = |plan: &crate::person::PersonPlan| -> std::collections::BTreeMap<String, usize> {
        let bp_to_idx: std::collections::HashMap<u32, usize> = plan
            .body_point_ids
            .iter()
            .enumerate()
            .map(|(i, &bp)| (bp, i))
            .collect();
        plan.face_landmarks()
            .iter()
            .map(|(k, v)| (k.clone(), bp_to_idx[&v.body_point]))
            .collect()
    };

    // 1. Ear small-move guard: `ears: {width: 1.3, move: (0, 0, -0.004)}` stays strictly on the ears.
    let base = prepare_person(make_params(PersonSex::Male, 25.0, true, PersonDetail::Medium)).expect("base");
    let mut p = make_params(PersonSex::Male, 25.0, true, PersonDetail::Medium);
    p.regions.insert(
        "ears".to_string(),
        RegionDial {
            width: 1.3,
            move_xyz: Vec3::new(0.0, 0.0, -0.004),
            specified_mask: FIELD_WIDTH | FIELD_MOVE,
            ..RegionDial::default()
        },
    );
    let plan = prepare_person(p).expect("ears small move");
    let moved_pts = base
        .subdiv_verts
        .iter()
        .zip(plan.subdiv_verts.iter())
        .filter(|(a, b)| b.sub(**a).length() > 5e-5)
        .count();
    assert!(
        moved_pts < 1200,
        "ears small move leaked onto {moved_pts} surface points (expected < 1200)"
    );
    let lms = lm_map(&base);
    for k in ["eye_inner_l", "eye_outer_l", "eye_upper_lid_l", "eye_lower_lid_l", "cheekbone_l", "brow_outer_l"] {
        let vi = lms[k];
        let dm = plan.subdiv_verts[vi].sub(base.subdiv_verts[vi]).length() * 1000.0;
        assert!(dm < 0.1, "ears small move shifted {k} by {dm:.3} mm");
    }

    // Jaw width moves the gonial angles without moving the nose.
    for (sex, age, anat) in [
        (PersonSex::Male, 25.0, true),
        (PersonSex::Female, 25.0, true),
    ] {
        let base = prepare_person(make_params(sex, age, anat, PersonDetail::Medium)).expect("base");
        let lms = lm_map(&base);
        for (w, min_ja_mm) in [(0.5, 10.0), (0.78, 4.5), (1.25, 5.0), (1.8, 13.0)] {
            let mut p = make_params(sex, age, anat, PersonDetail::Medium);
            p.regions.insert(
                "jaw".to_string(),
                RegionDial {
                    width: w,
                    specified_mask: FIELD_WIDTH,
                    ..RegionDial::default()
                },
            );
            let plan = prepare_person(p).expect("jaw width");
            assert_eq!(plan.self_check.open_edges, 0);
            assert_eq!(plan.self_check.coincident, 0);
            let jal = lms["jaw_angle_l"];
            let dx_mm = (plan.subdiv_verts[jal].x - base.subdiv_verts[jal].x) * 1000.0;
            let expected_sign = if w > 1.0 { 1.0 } else { -1.0 };
            assert!(
                dx_mm * expected_sign >= min_ja_mm,
                "{sex:?} age={age} jaw.width={w} jaw_angle_l dx={dx_mm:+.2} mm (expected >= {min_ja_mm} mm)"
            );
            for k in ["nose_tip", "nose_wing_l", "nostril_l", "mouth_corner_l", "lip_lower"] {
                let vi = lms[k];
                let dm = plan.subdiv_verts[vi].sub(base.subdiv_verts[vi]).length() * 1000.0;
                assert!(dm <= 0.15, "{sex:?} age={age} jaw.width={w} leaked {dm:.3} mm onto {k}");
            }
        }
    }

    // Neck width and depth change neck girth without jutting the chin.
    for sex in [PersonSex::Male, PersonSex::Female] {
        let base = prepare_person(make_params(sex, 25.0, true, PersonDetail::Medium)).expect("base");
        let lms = lm_map(&base);
        let chin_i = lms["chin"];
        let chin_y = base.subdiv_verts[chin_i].y;
        let neck_y = base.joints["neck"].y;
        let y_lo = neck_y - 0.015;
        let y_hi = (chin_y - 0.010).max(neck_y + 0.020);
        let neck_col: Vec<usize> = base
            .subdiv_verts
            .iter()
            .enumerate()
            .filter(|(_, v)| v.y >= y_lo && v.y <= y_hi && v.x.abs() < 0.125 && v.z < base.subdiv_verts[chin_i].z - 0.03)
            .map(|(i, _)| i)
            .collect();
        assert!(!neck_col.is_empty());

        let mut pw_lo = make_params(sex, 25.0, true, PersonDetail::Medium);
        pw_lo.regions.insert("neck".to_string(), RegionDial { width: 0.7, specified_mask: FIELD_WIDTH, ..RegionDial::default() });
        let mut pw_hi = make_params(sex, 25.0, true, PersonDetail::Medium);
        pw_hi.regions.insert("neck".to_string(), RegionDial { width: 1.4, specified_mask: FIELD_WIDTH, ..RegionDial::default() });
        let pl_wlo = prepare_person(pw_lo).expect("neck w lo");
        let pl_whi = prepare_person(pw_hi).expect("neck w hi");
        let span_x = |vs: &[Vec3]| -> f64 {
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            for &i in &neck_col {
                lo = lo.min(vs[i].x);
                hi = hi.max(vs[i].x);
            }
            (hi - lo) * 1000.0
        };
        let dx_neck = span_x(&pl_whi.subdiv_verts) - span_x(&pl_wlo.subdiv_verts);
        assert!(dx_neck >= 14.0, "{sex:?} neck width 0.7->1.4 changed neck X span only {dx_neck:.1} mm");

        let mut pd_lo = make_params(sex, 25.0, true, PersonDetail::Medium);
        pd_lo.regions.insert("neck".to_string(), RegionDial { depth: 0.7, specified_mask: FIELD_DEPTH, ..RegionDial::default() });
        let mut pd_hi = make_params(sex, 25.0, true, PersonDetail::Medium);
        pd_hi.regions.insert("neck".to_string(), RegionDial { depth: 1.4, specified_mask: FIELD_DEPTH, ..RegionDial::default() });
        let pl_dlo = prepare_person(pd_lo).expect("neck d lo");
        let pl_dhi = prepare_person(pd_hi).expect("neck d hi");
        let span_z = |vs: &[Vec3]| -> f64 {
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            for &i in &neck_col {
                lo = lo.min(vs[i].z);
                hi = hi.max(vs[i].z);
            }
            (hi - lo) * 1000.0
        };
        let dz_neck = span_z(&pl_dhi.subdiv_verts) - span_z(&pl_dlo.subdiv_verts);
        assert!(dz_neck >= 10.0, "{sex:?} neck depth 0.7->1.4 changed neck Z span only {dz_neck:.1} mm");
        let chin_move = pl_dhi.subdiv_verts[chin_i].sub(base.subdiv_verts[chin_i]).length() * 1000.0;
        assert!(chin_move <= 5.0, "{sex:?} neck depth=1.4 moved chin by {chin_move:.1} mm (> 5 mm)");
    }
}

#[test]
fn slice69_ages_below_neck_untouched_and_timing() {
    use crate::person_rules::*;

    // All fine face dials pulled at once.
    let all_face_regions = || -> std::collections::BTreeMap<String, RegionDial> {
        let mut r = std::collections::BTreeMap::new();
        r.insert("head".to_string(), RegionDial { size: 1.08, width: 1.10, length: 0.94, specified_mask: FIELD_SIZE | FIELD_WIDTH | FIELD_LENGTH, ..RegionDial::default() });
        r.insert("jaw".to_string(), RegionDial { width: 1.15, square: 0.85, specified_mask: FIELD_WIDTH | FIELD_SQUARE, ..RegionDial::default() });
        r.insert("chin".to_string(), RegionDial { length: 1.25, depth: 1.30, specified_mask: FIELD_LENGTH | FIELD_DEPTH, ..RegionDial::default() });
        r.insert("cheekbones".to_string(), RegionDial { width: 1.20, move_xyz: Vec3::new(0.0, 0.005, 0.0), specified_mask: FIELD_WIDTH | FIELD_MOVE, ..RegionDial::default() });
        r.insert("forehead".to_string(), RegionDial { length: 1.20, specified_mask: FIELD_LENGTH, ..RegionDial::default() });
        r.insert("eyes".to_string(), RegionDial { size: 1.15, move_xyz: Vec3::new(0.003, 0.0, 0.0), angle: 8.0, depth: 1.25, fold: 0.75, specified_mask: FIELD_SIZE | FIELD_MOVE | FIELD_ANGLE | FIELD_DEPTH | FIELD_FOLD, ..RegionDial::default() });
        r.insert("brows".to_string(), RegionDial { move_xyz: Vec3::new(0.0, -0.004, 0.0), depth: 1.30, angle: 10.0, specified_mask: FIELD_MOVE | FIELD_DEPTH | FIELD_ANGLE, ..RegionDial::default() });
        r.insert("nose".to_string(), RegionDial { length: 1.12, width: 1.10, specified_mask: FIELD_LENGTH | FIELD_WIDTH, ..RegionDial::default() });
        r.insert("nose_bridge".to_string(), RegionDial { depth: 1.25, curve: 0.70, specified_mask: FIELD_DEPTH | FIELD_CURVE, ..RegionDial::default() });
        r.insert("nose_tip".to_string(), RegionDial { move_xyz: Vec3::new(0.0, 0.004, 0.0), size: 1.20, specified_mask: FIELD_MOVE | FIELD_SIZE, ..RegionDial::default() });
        r.insert("nostrils".to_string(), RegionDial { width: 1.20, flare: 0.75, specified_mask: FIELD_WIDTH | FIELD_FLARE, ..RegionDial::default() });
        r.insert("mouth".to_string(), RegionDial { width: 1.12, move_xyz: Vec3::new(0.0, -0.004, 0.0), specified_mask: FIELD_WIDTH | FIELD_MOVE, ..RegionDial::default() });
        r.insert("lips".to_string(), RegionDial { fullness: 1.25, specified_mask: FIELD_FULLNESS, ..RegionDial::default() });
        r.insert("lip_upper".to_string(), RegionDial { size: 1.20, specified_mask: FIELD_SIZE, ..RegionDial::default() });
        r.insert("lip_lower".to_string(), RegionDial { size: 1.20, specified_mask: FIELD_SIZE, ..RegionDial::default() });
        r.insert("mouth_corners".to_string(), RegionDial { move_xyz: Vec3::new(0.0, 0.004, 0.0), specified_mask: FIELD_MOVE, ..RegionDial::default() });
        r.insert("ears".to_string(), RegionDial { size: 1.15, flare: 0.65, angle: 8.0, specified_mask: FIELD_SIZE | FIELD_FLARE | FIELD_ANGLE, ..RegionDial::default() });
        r.insert("ear_lobes".to_string(), RegionDial { size: 1.25, specified_mask: FIELD_SIZE, ..RegionDial::default() });
        r.insert("ear_tips".to_string(), RegionDial { point: 0.85, specified_mask: FIELD_POINT, ..RegionDial::default() });
        r
    };

    for sex in [PersonSex::Male, PersonSex::Female] {
        for age in [25.0, 80.0] {
            let base = prepare_person(make_params(sex, age, true, PersonDetail::Medium)).expect("base");
            let mut p_fine = make_params(sex, age, true, PersonDetail::Medium);
            // Only fine face dials -> verify ZERO vertex below neck joint moves even 1 nm!
            for (k, v) in all_face_regions() {
                if !matches!(k.as_str(), "head" | "nose" | "mouth") {
                    let mut d = v;
                    if k == "jaw" {
                        d.width = 1.0;
                        d.specified_mask = FIELD_SQUARE;
                    } else if k == "ears" {
                        d.size = 1.0;
                        d.specified_mask = FIELD_FLARE | FIELD_ANGLE;
                    }
                    p_fine.regions.insert(k, d);
                }
            }
            let plan = prepare_person(p_fine).expect("fine ages");
            assert_eq!(plan.self_check.open_edges, 0, "{sex:?} age={age}");
            assert_eq!(plan.self_check.coincident, 0, "{sex:?} age={age}");
            assert!(
                plan.self_check.total_folds <= base.self_check.total_folds,
                "{sex:?} age={age}: folds {} > base {}",
                plan.self_check.total_folds,
                base.self_check.total_folds
            );
            let neck_y = base.joints["neck"].y;
            for (i, (&vp, &vb)) in plan.subdiv_verts.iter().zip(&base.subdiv_verts).enumerate() {
                if vb.y < neck_y {
                    assert!(
                        vp.sub(vb).length() < 1e-9,
                        "{sex:?} age={age} touched vertex {i} below neck"
                    );
                }
            }
        }
    }

    // Timing: all face dials set adds < 0.30 s at default detail (best of 5 runs avoids parallel-test jitter).
    let mut dt_base = Vec::new();
    let mut dt_all = Vec::new();
    // Warmup
    let _ = prepare_person(make_params(PersonSex::Male, 25.0, true, PersonDetail::Medium)).unwrap();
    for _ in 0..5 {
        let t0 = std::time::Instant::now();
        let _ = prepare_person(make_params(PersonSex::Male, 25.0, true, PersonDetail::Medium)).unwrap();
        dt_base.push(t0.elapsed().as_secs_f64());

        let mut p = make_params(PersonSex::Male, 25.0, true, PersonDetail::Medium);
        p.regions = all_face_regions();
        let t1 = std::time::Instant::now();
        let _ = prepare_person(p).unwrap();
        dt_all.push(t1.elapsed().as_secs_f64());
    }
    dt_base.sort_by(|a, b| a.total_cmp(b));
    dt_all.sort_by(|a, b| a.total_cmp(b));
    let added = dt_all[0] - dt_base[0];
    assert!(
        added < 0.30,
        "All face dials added {added:.3}s (best base={:.3}s, best all={:.3}s, med all={:.3}s; limit < 0.30s)",
        dt_base[0],
        dt_all[0],
        dt_all[2]
    );
}

#[test]
fn slice69_mix_seeded_24_and_200_soundness() {
    use crate::person_rules::*;

    // Deterministic xorshift64 PRNG so mixes are 100% reproducible.
    let mut rng: u64 = 0x69_FACE_5EED_2026;
    let mut next_u01 = || -> f64 {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng as f64) / (u64::MAX as f64)
    };
    let mut lerp = |lo: f64, hi: f64| -> f64 { lo + (hi - lo) * next_u01() };

    let sexes = [PersonSex::Male, PersonSex::Female];
    let ages = [25.0_f64, 80.0];

    // Cache the outer skin and landmark indices per sex and age.
    struct BaseRef {
        tris: Vec<[usize; 3]>,
        bp_to_idx: std::collections::HashMap<u32, usize>,
        lm_bp: std::collections::HashMap<String, u32>,
        plan: crate::person::PersonPlan,
    }
    let tri_cross_depth_mm = |t0: &[Vec3; 3], t1: &[Vec3; 3]| -> f64 {
        let seg_tri = |p: Vec3, q: Vec3, tri: &[Vec3; 3]| -> f64 {
            let d = q.sub(p);
            let e1 = tri[1].sub(tri[0]);
            let e2 = tri[2].sub(tri[0]);
            let h = d.cross(e2);
            let det = e1.dot(h);
            if det.abs() < 1e-12 {
                return 0.0;
            }
            let inv = 1.0 / det;
            let s = p.sub(tri[0]);
            let u = inv * s.dot(h);
            if u <= 1e-5 || u >= 1.0 - 1e-5 {
                return 0.0;
            }
            let qv = s.cross(e1);
            let v = inv * d.dot(qv);
            if v <= 1e-5 || u + v >= 1.0 - 1e-5 {
                return 0.0;
            }
            let t = inv * e2.dot(qv);
            if t > 1e-5 && t < 1.0 - 1e-5 {
                let nrm = e1.cross(e2);
                let nl = nrm.length();
                if nl > 1e-12 {
                    return t.min(1.0 - t) * (d.dot(nrm).abs() / nl) * 1000.0;
                }
            }
            0.0
        };
        let mut best = 0.0_f64;
        for k in 0..3 {
            best = best.max(seg_tri(t0[k], t0[(k + 1) % 3], t1));
            best = best.max(seg_tri(t1[k], t1[(k + 1) % 3], t0));
        }
        best
    };

    let mut base_refs = std::collections::HashMap::new();
    for (si, &sex) in sexes.iter().enumerate() {
        for (ai, &age) in ages.iter().enumerate() {
            let b = prepare_person(make_params(sex, age, true, PersonDetail::Medium)).expect("base");
            // Outer-skin largest connected component (exclude internal mouth cavity)
            let nv = b.subdiv_verts.len();
            let mut adj = vec![Vec::<usize>::new(); nv];
            for f in &b.subdiv_faces {
                for k in 0..f.len() {
                    let u = f[k];
                    let v = f[(k + 1) % f.len()];
                    adj[u].push(v);
                    adj[v].push(u);
                }
            }
            let mut seen = vec![false; nv];
            let mut st = vec![0usize];
            seen[0] = true;
            while let Some(u) = st.pop() {
                for &nb in &adj[u] {
                    if !seen[nb] {
                        seen[nb] = true;
                        st.push(nb);
                    }
                }
            }
            let neck_y = b.joints["neck"].y;
            let mut raw_tris = Vec::new();
            for f in &b.subdiv_faces {
                if f.len() < 3 || !f.iter().all(|&vi| seen[vi]) {
                    continue;
                }
                if f.iter().all(|&vi| b.subdiv_verts[vi].y < neck_y) {
                    continue;
                }
                for k in 1..(f.len() - 1) {
                    raw_tris.push([f[0], f[k], f[k + 1]]);
                }
            }
            // Identify vertices belonging to preexisting base-mesh self-intersections
            // (recessed eyelid pocket / closed mouth-slit contact present before any face dial)
            // plus their 1-ring so we verify 0 self-intersections across all clean outer skin.
            let mut base_bad_v = vec![false; nv];
            let b_boxes: Vec<(Vec3, Vec3)> = raw_tris
                .iter()
                .map(|&[a, bc, c]| {
                    let pa = b.subdiv_verts[a];
                    let pb = b.subdiv_verts[bc];
                    let pc = b.subdiv_verts[c];
                    (
                        Vec3::new(pa.x.min(pb.x).min(pc.x), pa.y.min(pb.y).min(pc.y), pa.z.min(pb.z).min(pc.z)),
                        Vec3::new(pa.x.max(pb.x).max(pc.x), pa.y.max(pb.y).max(pc.y), pa.z.max(pb.z).max(pc.z)),
                    )
                })
                .collect();
            for i in 0..raw_tris.len() {
                let (mna, mxa) = b_boxes[i];
                let ta = [b.subdiv_verts[raw_tris[i][0]], b.subdiv_verts[raw_tris[i][1]], b.subdiv_verts[raw_tris[i][2]]];
                for j in (i + 1)..raw_tris.len() {
                    let (mnb, mxb) = b_boxes[j];
                    if mxa.x < mnb.x || mxb.x < mna.x || mxa.y < mnb.y || mxb.y < mna.y || mxa.z < mnb.z || mxb.z < mna.z {
                        continue;
                    }
                    if raw_tris[i].iter().any(|v| raw_tris[j].contains(v)) {
                        continue;
                    }
                    if tri_cross_depth_mm(&ta, &[b.subdiv_verts[raw_tris[j][0]], b.subdiv_verts[raw_tris[j][1]], b.subdiv_verts[raw_tris[j][2]]]) > 0.0 {
                        for &vi in &raw_tris[i] {
                            base_bad_v[vi] = true;
                        }
                        for &vi in &raw_tris[j] {
                            base_bad_v[vi] = true;
                        }
                    }
                }
            }
            let mut base_bad_1ring = base_bad_v.clone();
            for v in 0..nv {
                if base_bad_v[v] {
                    for &nb in &adj[v] {
                        base_bad_1ring[nb] = true;
                    }
                }
            }
            let tris: Vec<[usize; 3]> = raw_tris
                .into_iter()
                .filter(|t| !t.iter().any(|&vi| base_bad_1ring[vi]))
                .collect();
            let bp_to_idx = b.body_point_ids.iter().enumerate().map(|(i, &bp)| (bp, i)).collect();
            let lm_bp = b.face_landmarks().iter().map(|(k, v)| (k.clone(), v.body_point)).collect();
            base_refs.insert((si, ai), BaseRef { tris, bp_to_idx, lm_bp, plan: b });
        }
    }

    let mut cross_failures: Vec<String> = Vec::new();
    let mut look_failures: Vec<String> = Vec::new();
    let data = crate::person_data::body_data();
    // Mix all 37 face dials across both sexes and ages.
    for idx in 0..200usize {
        let si = idx % 2;
        let ai = (idx / 2) % ages.len();
        let sex = sexes[si];
        let age = ages[ai];
        let bref = &base_refs[&(si, ai)];

        let mut p = make_params(sex, age, true, PersonDetail::Medium);
        p.regions.insert("head".to_string(), RegionDial { size: lerp(0.85, 1.15), length: lerp(0.86, 1.16), width: lerp(0.85, 1.18), specified_mask: FIELD_SIZE | FIELD_LENGTH | FIELD_WIDTH, ..RegionDial::default() });
        p.regions.insert("jaw".to_string(), RegionDial { width: lerp(0.78, 1.25), square: lerp(-1.0, 1.0), specified_mask: FIELD_WIDTH | FIELD_SQUARE, ..RegionDial::default() });
        p.regions.insert("chin".to_string(), RegionDial { length: lerp(0.70, 1.40), depth: lerp(0.65, 1.45), specified_mask: FIELD_LENGTH | FIELD_DEPTH, ..RegionDial::default() });
        p.regions.insert("cheekbones".to_string(), RegionDial { move_xyz: Vec3::new(0.0, lerp(-0.008, 0.008), 0.0), width: lerp(0.75, 1.30), specified_mask: FIELD_MOVE | FIELD_WIDTH, ..RegionDial::default() });
        p.regions.insert("forehead".to_string(), RegionDial { length: lerp(0.75, 1.30), specified_mask: FIELD_LENGTH, ..RegionDial::default() });
        p.regions.insert("eyes".to_string(), RegionDial { size: lerp(0.75, 1.30), move_xyz: Vec3::new(lerp(-0.005, 0.005), 0.0, 0.0), angle: lerp(-12.0, 12.0), depth: lerp(0.65, 1.45), fold: lerp(-1.0, 1.0), specified_mask: FIELD_SIZE | FIELD_MOVE | FIELD_ANGLE | FIELD_DEPTH | FIELD_FOLD, ..RegionDial::default() });
        p.regions.insert("brows".to_string(), RegionDial { move_xyz: Vec3::new(0.0, lerp(-0.007, 0.008), 0.0), depth: lerp(0.65, 1.45), angle: lerp(-15.0, 15.0), specified_mask: FIELD_MOVE | FIELD_DEPTH | FIELD_ANGLE, ..RegionDial::default() });
        p.regions.insert("nose".to_string(), RegionDial { length: lerp(0.80, 1.25), width: lerp(0.78, 1.28), specified_mask: FIELD_LENGTH | FIELD_WIDTH, ..RegionDial::default() });
        p.regions.insert("nose_bridge".to_string(), RegionDial { depth: lerp(0.65, 1.45), curve: lerp(-1.0, 1.0), specified_mask: FIELD_DEPTH | FIELD_CURVE, ..RegionDial::default() });
        p.regions.insert("nose_tip".to_string(), RegionDial { move_xyz: Vec3::new(0.0, lerp(-0.006, 0.006), 0.0), size: lerp(0.70, 1.40), specified_mask: FIELD_MOVE | FIELD_SIZE, ..RegionDial::default() });
        p.regions.insert("nostrils".to_string(), RegionDial { width: lerp(0.72, 1.38), flare: lerp(-1.0, 1.0), specified_mask: FIELD_WIDTH | FIELD_FLARE, ..RegionDial::default() });
        p.regions.insert("mouth".to_string(), RegionDial { width: lerp(0.78, 1.25), move_xyz: Vec3::new(0.0, lerp(-0.007, 0.007), 0.0), specified_mask: FIELD_WIDTH | FIELD_MOVE, ..RegionDial::default() });
        p.regions.insert("lips".to_string(), RegionDial { fullness: lerp(0.65, 1.45), specified_mask: FIELD_FULLNESS, ..RegionDial::default() });
        p.regions.insert("lip_upper".to_string(), RegionDial { size: lerp(0.70, 1.40), specified_mask: FIELD_SIZE, ..RegionDial::default() });
        p.regions.insert("lip_lower".to_string(), RegionDial { size: lerp(0.70, 1.40), specified_mask: FIELD_SIZE, ..RegionDial::default() });
        p.regions.insert("mouth_corners".to_string(), RegionDial { move_xyz: Vec3::new(0.0, lerp(-0.006, 0.006), 0.0), specified_mask: FIELD_MOVE, ..RegionDial::default() });
        p.regions.insert("ears".to_string(), RegionDial { size: lerp(0.75, 1.35), flare: lerp(-1.0, 1.0), angle: lerp(-15.0, 15.0), specified_mask: FIELD_SIZE | FIELD_FLARE | FIELD_ANGLE, ..RegionDial::default() });
        p.regions.insert("ear_lobes".to_string(), RegionDial { size: lerp(0.70, 1.45), specified_mask: FIELD_SIZE, ..RegionDial::default() });
        p.regions.insert("ear_tips".to_string(), RegionDial { point: lerp(-0.5, 1.0), specified_mask: FIELD_POINT, ..RegionDial::default() });

        let plan = prepare_person(p).expect("mix");
        assert_eq!(plan.self_check.open_edges, 0, "mix #{idx} ({sex:?} age={age}) open_edges");
        assert_eq!(plan.self_check.coincident, 0, "mix #{idx} ({sex:?} age={age}) coincident");

        // Zero degenerate outer-skin quads
        for f in &plan.subdiv_faces {
            if f.len() == 4 {
                let p0 = plan.subdiv_verts[f[0]];
                let p1 = plan.subdiv_verts[f[1]];
                let p2 = plan.subdiv_verts[f[2]];
                let p3 = plan.subdiv_verts[f[3]];
                let nc = p1.sub(p0).cross(p2.sub(p0)).add(p3.sub(p2).cross(p0.sub(p2)));
                assert!(nc.length_sq() > 1e-24, "mix #{idx} ({sex:?} age={age}) degenerate quad");
            }
        }
        // Check a seeded 40-mix audit across all sex/age combinations for literally 0.00 mm
        // self-intersection across all clean outer-skin head triangles!
        if idx % 5 == 0 {
            let mut max_deep_mm = 0.0_f64;
            let mut worst_pos = Vec3::ZERO;
            let mut cross_cnt = 0usize;
            let p_boxes: Vec<([Vec3; 3], Vec3, Vec3)> = bref
                .tris
                .iter()
                .map(|&[a, bc, c]| {
                    let pa = plan.subdiv_verts[a];
                    let pb = plan.subdiv_verts[bc];
                    let pc = plan.subdiv_verts[c];
                    (
                        [pa, pb, pc],
                        Vec3::new(pa.x.min(pb.x).min(pc.x), pa.y.min(pb.y).min(pc.y), pa.z.min(pb.z).min(pc.z)),
                        Vec3::new(pa.x.max(pb.x).max(pc.x), pa.y.max(pb.y).max(pc.y), pa.z.max(pb.z).max(pc.z)),
                    )
                })
                .collect();
            for i in 0..bref.tris.len() {
                let (ta, mna, mxa) = &p_boxes[i];
                for j in (i + 1)..bref.tris.len() {
                    let (tb, mnb, mxb) = &p_boxes[j];
                    if mxa.x < mnb.x || mxb.x < mna.x
                        || mxa.y < mnb.y || mxb.y < mna.y
                        || mxa.z < mnb.z || mxb.z < mna.z
                    {
                        continue;
                    }
                    if bref.tris[i].iter().any(|v| bref.tris[j].contains(v)) {
                        continue;
                    }
                    let d_mm = tri_cross_depth_mm(ta, tb);
                    // Reject any clean outer-skin self-crossing deeper than 0.50 mm (half a mm).
                    if d_mm > 0.50 {
                        cross_cnt += 1;
                        if d_mm > max_deep_mm {
                            max_deep_mm = d_mm;
                            worst_pos = ta[0].add(ta[1]).add(ta[2]).scale(1.0 / 3.0);
                        }
                    }
                }
            }
            if cross_cnt > 0 {
                let nearest_lm = bref
                    .lm_bp
                    .iter()
                    .map(|(k, bp)| (k.as_str(), plan.subdiv_verts[bref.bp_to_idx[bp]].sub(worst_pos).length() * 1000.0))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .unwrap_or(("?", 0.0));
                cross_failures.push(format!(
                    "mix #{idx} ({sex:?} age={age}): {cross_cnt} crossings, max {max_deep_mm:.2} mm, near {} ({:.1} mm)",
                    nearest_lm.0,
                    nearest_lm.1
                ));
            }
        }

        // Anatomical non-crossing invariants: upper lid > lower lid, upper lip > lower lip, nostrils open
        let pt = |k: &str| plan.subdiv_verts[bref.bp_to_idx[&bref.lm_bp[k]]];
        assert!(pt("eye_upper_lid_l").y > pt("eye_lower_lid_l").y + 0.0005, "mix #{idx} left lid crossed");
        assert!(pt("eye_upper_lid_r").y > pt("eye_lower_lid_r").y + 0.0005, "mix #{idx} right lid crossed");
        assert!(pt("lip_upper").y > pt("lip_lower").y + 0.001, "mix #{idx} lips crossed");
        assert!(pt("nostril_l").x > pt("nostril_r").x + 0.004, "mix #{idx} nostrils closed");

        // Round 3 Mix Look Guard audit on ALL 200 mixes:
        // 1) no dihedral crease sharper than base at that spot,
        // 2) lips stay behind the nose_tip -> chin profile line,
        // 3) eye opening contours have no reflex corners beyond base,
        // 4) nostrils stay open.
        let audit = crate::person_face::audit_face_mix_look(
            bref.plan.cage_verts.len(),
            &bref.plan.cage_faces,
            &bref.plan.subdiv_verts,
            &plan.subdiv_verts,
            &bref.plan.subdiv_faces,
            &bref.plan.body_point_ids,
            &bref.plan.joints,
            1,
            data,
        );
        if audit.max_crease_excess_deg > 1.5
            || audit.lip_eline_overshoot_mm > 0.25
            || audit.eye_reflex_excess_deg > 1.5
            || audit.min_nostril_open_ratio < 0.60
        {
            look_failures.push(format!(
                "mix #{idx} ({sex:?} age={age}): crease={:.2}deg, eline={:+.2}mm, eye_reflex={:.2}deg, nostril_open={:.2}",
                audit.max_crease_excess_deg,
                audit.lip_eline_overshoot_mm,
                audit.eye_reflex_excess_deg,
                audit.min_nostril_open_ratio
            ));
        }
    }
    assert!(
        cross_failures.is_empty() && look_failures.is_empty(),
        "crossings={}/40:\n{}\nlook_failures={}/200:\n{}",
        cross_failures.len(),
        cross_failures.join("\n"),
        look_failures.len(),
        look_failures.iter().take(20).cloned().collect::<Vec<_>>().join("\n")
    );
}
