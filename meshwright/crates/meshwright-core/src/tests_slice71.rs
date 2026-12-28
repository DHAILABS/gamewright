//! Slice 71 (faces F1) unit tests: watertight sockets & mouth cavity, free-standing ears,
//! canonical face map, eyes/teeth/tongue, and face bones.

use std::collections::{BTreeMap, HashMap, VecDeque};

use crate::math::{Color, Vec3};
use crate::person::{finish_person_part, prepare_person, PersonDetail, PersonParams, PersonSex};
use crate::person_head::{head_topo, old_to_new_body_point_map, FaceZone};
use crate::person_rules::{LeverValues, RegionDial, FIELD_WIDTH};
use crate::rig::{Bone, Skeleton};

fn make_head_neck_rig(joints: &HashMap<String, Vec3>) -> Skeleton {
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
    ];
    Skeleton::new("rig".to_string(), bones, Some(root)).unwrap()
}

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

fn connected_components(faces: &[Vec<usize>]) -> usize {
    let mut e2f: std::collections::HashMap<(usize, usize), Vec<usize>> =
        std::collections::HashMap::with_capacity(faces.len() * 2);
    for (fi, f) in faces.iter().enumerate() {
        for k in 0..f.len() {
            let a = f[k];
            let b = f[(k + 1) % f.len()];
            let ek = if a < b { (a, b) } else { (b, a) };
            e2f.entry(ek).or_default().push(fi);
        }
    }
    let mut seen = vec![false; faces.len()];
    let mut comps = 0usize;
    let mut q = VecDeque::new();
    for start in 0..faces.len() {
        if seen[start] {
            continue;
        }
        comps += 1;
        seen[start] = true;
        q.push_back(start);
        while let Some(u) = q.pop_front() {
            let f = &faces[u];
            for k in 0..f.len() {
                let a = f[k];
                let b = f[(k + 1) % f.len()];
                let ek = if a < b { (a, b) } else { (b, a) };
                if let Some(nbs) = e2f.get(&ek) {
                    for &nb in nbs {
                        if !seen[nb] {
                            seen[nb] = true;
                            q.push_back(nb);
                        }
                    }
                }
            }
        }
    }
    comps
}

fn zone_folds(verts: &[Vec3], faces: &[Vec<usize>], zones: &[FaceZone], target: FaceZone) -> (usize, String) {
    let nf = faces.len();
    let mut norms = Vec::with_capacity(nf);
    let mut centers = Vec::with_capacity(nf);
    let mut e2f: std::collections::HashMap<(usize, usize), Vec<usize>> =
        std::collections::HashMap::with_capacity(nf * 2);
    for (fi, f) in faces.iter().enumerate() {
        let p0 = verts[f[0]];
        let mut acc = Vec3::ZERO;
        let mut c = Vec3::ZERO;
        for &v in f {
            c = c.add(verts[v]);
        }
        centers.push(c.scale(1.0 / f.len() as f64));
        for k in 1..(f.len() - 1) {
            acc = acc.add(verts[f[k]].sub(p0).cross(verts[f[k + 1]].sub(p0)));
        }
        let l = acc.length();
        norms.push(acc.scale(1.0 / (l + 1e-15)));
        for k in 0..f.len() {
            let a = f[k];
            let b = f[(k + 1) % f.len()];
            let ek = if a < b { (a, b) } else { (b, a) };
            e2f.entry(ek).or_default().push(fi);
        }
    }
    let mut folded = vec![false; nf];
    let mut diag = String::new();
    let mut dcnt = 0usize;
    for (&(u, v), fs) in &e2f {
        if fs.len() == 2 {
            let (a, b) = (fs[0], fs[1]);
            let d = norms[a].dot(norms[b]);
            if (zones[a] == target || zones[b] == target) && d < -0.2 {
                folded[a] = true;
                folded[b] = true;
                if dcnt < 6 {
                    dcnt += 1;
                    diag.push_str(&format!(
                        "\n  edge({u},{v}) f=({a}:{:?},{b}:{:?}) dot={d:.3} na=({:.2},{:.2},{:.2}) nb=({:.2},{:.2},{:.2}) ca=({:.4},{:.4},{:.4})",
                        zones[a], zones[b],
                        norms[a].x, norms[a].y, norms[a].z,
                        norms[b].x, norms[b].y, norms[b].z,
                        centers[a].x, centers[a].y, centers[a].z
                    ));
                }
            }
        }
    }
    let cnt = folded
        .iter()
        .enumerate()
        .filter(|&(fi, &is_f)| is_f && zones[fi] == target)
        .count();
    (cnt, diag)
}

#[test]
fn slice71_sockets_and_mouth_watertight_one_component_zero_folds() {
    let mut cases: Vec<(&str, PersonParams)> = Vec::new();
    for (sex, slbl) in [(PersonSex::Male, "M"), (PersonSex::Female, "F")] {
        cases.push((if slbl == "M" { "M adult" } else { "F adult" }, make_params(sex, 25.0, true, PersonDetail::Medium)));
        cases.push((if slbl == "M" { "M elderly" } else { "F elderly" }, make_params(sex, 80.0, true, PersonDetail::Medium)));
        let mut wide = make_params(sex, 25.0, true, PersonDetail::Medium);
        wide.regions.insert(
            "head".to_string(),
            RegionDial { width: 1.35, specified_mask: FIELD_WIDTH, ..RegionDial::default() },
        );
        cases.push((if slbl == "M" { "M wide" } else { "F wide" }, wide));
    }

    let ht = head_topo();
    let mut failures: Vec<String> = Vec::new();
    for (lbl, params) in cases {
        let plan = prepare_person(params).expect(lbl);
        assert_eq!(plan.self_check.open_edges, 0, "{lbl}: open_edges");
        assert_eq!(plan.self_check.coincident, 0, "{lbl}: coincident");
        assert_eq!(connected_components(&plan.subdiv_faces), 1, "{lbl}: must be 1 component");
        let (eye_folds, eye_diag) = zone_folds(&plan.subdiv_verts, &plan.subdiv_faces, &plan.subdiv_face_zones, FaceZone::EyeSocket);
        let (mouth_folds, mouth_diag) = zone_folds(&plan.subdiv_verts, &plan.subdiv_faces, &plan.subdiv_face_zones, FaceZone::MouthCavity);
        let (ear_folds, ear_diag) = zone_folds(&plan.subdiv_verts, &plan.subdiv_faces, &plan.subdiv_face_zones, FaceZone::Ear);
        if eye_folds != 0 {
            failures.push(format!("{lbl}: eye socket folds = {eye_folds}{eye_diag}"));
        }
        if mouth_folds != 0 {
            failures.push(format!("{lbl}: mouth cavity folds = {mouth_folds}{mouth_diag}"));
        }
        if ear_folds != 0 {
            failures.push(format!("{lbl}: ear insert folds = {ear_folds}{ear_diag}"));
        }

        // Verify symmetric almond lid rings (L vs R mirror about head midline within 0.5 mm)
        let x_mid = 0.5 * (plan.head_meta.eye_l_center.x + plan.head_meta.eye_r_center.x);
        for k in 0..8 {
            let pl = plan.cage_verts[ht.lid_l[k]];
            let pr = plan.cage_verts[ht.lid_r[(8 - k) % 8]];
            let mir_r = Vec3::new(2.0 * x_mid - pr.x, pr.y, pr.z);
            let mir_err_mm = pl.sub(mir_r).length() * 1000.0;
            assert!(
                mir_err_mm <= 0.5,
                "{lbl}: lid_ring[{k}] L/R mirror err {mir_err_mm:.2} mm > 0.5 mm"
            );
        }
        // Verify lower-inner lid rim has smooth chord balance (no flat polygonal notch at slot 1:lo_in)
        {
            let p0 = plan.subdiv_verts[ht.lid_l[0]];
            let p1 = plan.subdiv_verts[ht.lid_l[1]];
            let p2 = plan.subdiv_verts[ht.lid_l[2]];
            let d01 = p1.sub(p0).length();
            let d12 = p2.sub(p1).length().max(1e-9);
            let ratio = d01 / d12;
            assert!(
                (0.60..=1.65).contains(&ratio),
                "{lbl}: lower-inner lid chord ratio d(0->1)/d(1->2) = {ratio:.2} outside 0.60..1.65 (flat notch)"
            );
            let v01 = p1.sub(p0).normalize();
            let v12 = p2.sub(p1).normalize();
            let turn_deg = v01.dot(v12).clamp(-1.0, 1.0).acos().to_degrees();
            assert!(
                turn_deg < 48.0,
                "{lbl}: lower-inner lid corner bend {turn_deg:.1} deg >= 48 deg (kink)"
            );
        }

        // Verify eyeball-to-lid clearance >= 0.5 mm on subdivided surface!
        let er = plan.head_meta.eye_radius_m;
        for ec in [plan.head_meta.eye_l_center, plan.head_meta.eye_r_center] {
            let mut min_clear_mm = f64::INFINITY;
            for &v in &plan.subdiv_verts {
                let d = v.sub(ec).length();
                if d < er * 1.4 {
                    min_clear_mm = min_clear_mm.min((d - er) * 1000.0);
                }
            }
            assert!(
                min_clear_mm >= 0.5,
                "{lbl}: eyeball clearance {min_clear_mm:.2} mm < 0.5 mm (r={:.2} mm)",
                er * 1000.0
            );
        }
    }
    assert!(
        failures.is_empty(),
        "F1 fold failures:\n{}",
        failures.join("\n")
    );
}

#[test]
fn slice71_old_to_new_body_point_map_valid() {
    for levels in [0usize, 1, 2] {
        let map = old_to_new_body_point_map(levels);
        assert!(!map.is_empty());
        // Unchanged navel cage vertex 832 (dense id 832 since 832 < 850) must map to itself!
        assert_eq!(map[832], 832, "navel 832 must keep exact _BODY_POINT at level {levels}");
        // Unchanged nipple cage vertex 17 must map to itself!
        assert_eq!(map[17], 17, "nipple 17 must keep exact _BODY_POINT at level {levels}");
    }
}

#[test]
fn slice71_free_standing_ear_metrics_symmetry_and_head_skinning() {
    let ht = head_topo();
    let cases = [
        ("M adult", make_params(PersonSex::Male, 25.0, true, PersonDetail::Medium), 8.0_f64, 4.0_f64),
        ("F adult", make_params(PersonSex::Female, 25.0, true, PersonDetail::Medium), 8.0_f64, 4.0_f64),
        ("F elderly", make_params(PersonSex::Female, 80.0, true, PersonDetail::Medium), 8.0_f64, 4.0_f64),
    ];

    for (lbl, params, min_stand_mm, min_groove_mm) in cases {
        let plan = prepare_person(params).expect(lbl);
        assert_eq!(plan.self_check.open_edges, 0, "{lbl}: open_edges");
        assert_eq!(plan.self_check.coincident, 0, "{lbl}: coincident");
        let (ef, ediag) = zone_folds(&plan.subdiv_verts, &plan.subdiv_faces, &plan.subdiv_face_zones, FaceZone::Ear);
        assert_eq!(ef, 0, "{lbl}: ear folds = {ef}{ediag}");

        // Check actual subdivided ear rim stand-off off skull >= 8 mm on adult,
        // cranioauricular sulcus groove depth >= 4 mm, and hanging earlobe strictly below sulcus attachment!
        let mut skull_x = 0.0_f64;
        for &v in &crate::person_head::LEFT_EAR_LOOP {
            skull_x += plan.subdiv_verts[v].x;
        }
        skull_x /= 14.0;
        let mut max_back_helix_x = f64::NEG_INFINITY;
        let mut min_back_sulc_x = f64::INFINITY;
        for sem_k in [7usize, 8, 9] {
            max_back_helix_x = max_back_helix_x.max(plan.subdiv_verts[ht.ear_l.rim_crest[sem_k]].x);
            min_back_sulc_x = min_back_sulc_x.min(plan.subdiv_verts[ht.ear_l.sulcus[sem_k]].x);
        }
        let subdiv_stand_mm = (max_back_helix_x - skull_x) * 1000.0;
        let subdiv_groove_mm = (plan.subdiv_verts[ht.ear_l.back[8]].x - min_back_sulc_x) * 1000.0;
        let lobe_tip_y = plan.subdiv_verts[ht.ear_l.rim_outer[4]].y;
        let lobe_attach_y = plan.subdiv_verts[ht.ear_l.sulcus[4]].y;
        let lobe_drop_mm = (lobe_attach_y - lobe_tip_y) * 1000.0;

        assert!(
            subdiv_stand_mm >= min_stand_mm,
            "{lbl}: subdivided helix stand-off {subdiv_stand_mm:.2} mm < {min_stand_mm} mm"
        );
        assert!(
            subdiv_groove_mm >= min_groove_mm,
            "{lbl}: subdivided sulcus groove depth {subdiv_groove_mm:.2} mm < {min_groove_mm} mm"
        );
        assert!(
            lobe_drop_mm >= 3.0,
            "{lbl}: hanging earlobe drop {lobe_drop_mm:.2} mm < 3.0 mm (must hang free of cheek!)"
        );

        // Verify L/R ear symmetry <= 0.5 mm on subdivided rim_crest!
        let x_mid = 0.5 * (plan.head_meta.eye_l_center.x + plan.head_meta.eye_r_center.x);
        for k in 0..14 {
            let pl = plan.subdiv_verts[ht.ear_l.rim_crest[k]];
            let pr = plan.subdiv_verts[ht.ear_r.rim_crest[(14 - k) % 14]];
            let mir_r = Vec3::new(2.0 * x_mid - pr.x, pr.y, pr.z);
            let err_mm = pl.sub(mir_r).length() * 1000.0;
            assert!(err_mm <= 0.5, "{lbl}: ear rim_crest[{k}] L/R err {err_mm:.2} mm > 0.5 mm");
        }
    }

    // Verify all 3 detail levels (Low, Medium, High) build watertight (`open_edges == 0`,
    // `coincident == 0`) on adult female, with 0 ear folds at subdivided levels (`Medium`/`High`),
    // AND verify ear vertices are skinned 100% to `Head` (no ear bones, zero `Neck` bleed).
    for det in [PersonDetail::Low, PersonDetail::Medium, PersonDetail::High] {
        let plan = prepare_person(make_params(PersonSex::Female, 25.0, true, det)).unwrap();
        assert_eq!(plan.self_check.open_edges, 0, "F25 {det:?}: open_edges");
        assert_eq!(plan.self_check.coincident, 0, "F25 {det:?}: coincident");
        if det != PersonDetail::Low {
            let (ef, ediag) = zone_folds(&plan.subdiv_verts, &plan.subdiv_faces, &plan.subdiv_face_zones, FaceZone::Ear);
            assert_eq!(ef, 0, "F25 {det:?}: ear folds = {ef}{ediag}");
        }

        if det == PersonDetail::Medium {
            let skel = make_head_neck_rig(&plan.joints);
            let body = finish_person_part(&plan, &skel, &[]).expect("finish_person_part");
            let pc = match &body.primitive {
                crate::scene::Primitive::Cage(c) => c,
                _ => panic!("expected Cage primitive"),
            };
            let cs = pc.cage_skin.as_ref().expect("cage_skin");
            let head_bone_idx = cs
                .bone_names
                .iter()
                .position(|b| b == "Head")
                .expect("Head bone") as u16;
            // Collect interior ear vertices (adjacent ONLY to FaceZone::Ear faces)
            let mut has_ear = vec![false; plan.subdiv_verts.len()];
            let mut has_non_ear = vec![false; plan.subdiv_verts.len()];
            for (fi, f) in plan.subdiv_faces.iter().enumerate() {
                let is_e = plan.subdiv_face_zones[fi] == FaceZone::Ear;
                for &v in f {
                    if is_e {
                        has_ear[v] = true;
                    } else {
                        has_non_ear[v] = true;
                    }
                }
            }
            let mut checked = std::collections::HashSet::new();
            for (ti, &vs) in pc.tri_verts.iter().enumerate() {
                for k in 0..3 {
                    let vi = vs[k];
                    if has_ear[vi] && !has_non_ear[vi] && checked.insert(vi) {
                        let js = cs.tri_joints[ti][k];
                        let ws = cs.tri_weights[ti][k];
                        let head_w: f32 = (0..4)
                            .filter(|&slot| js[slot] == head_bone_idx)
                            .map(|slot| ws[slot])
                            .sum();
                        assert!(
                            head_w >= 0.999,
                            "ear interior vertex {vi} must be 100% skinned to Head (got head_w={head_w:.4}, js={js:?}, ws={ws:?})"
                        );
                    }
                }
            }
            assert!(
                checked.len() >= 200,
                "expected >= 200 interior ear vertices, got {}",
                checked.len()
            );
        }
    }

    // Verify cage ear region dials (`ear_l`/`ear_r` `size` and `width`) scale the new ear insert cleanly.
    let base_plan = prepare_person(make_params(PersonSex::Male, 25.0, true, PersonDetail::Medium)).unwrap();
    let mut big_p = make_params(PersonSex::Male, 25.0, true, PersonDetail::Medium);
    let big_d = RegionDial {
        size: 1.35,
        width: 1.30,
        ..RegionDial::default()
    };
    big_p.regions.insert("ear_l".into(), big_d);
    big_p.regions.insert("ear_r".into(), big_d);
    let big_plan = prepare_person(big_p).unwrap();
    let (ef_big, ediag_big) = zone_folds(
        &big_plan.subdiv_verts,
        &big_plan.subdiv_faces,
        &big_plan.subdiv_face_zones,
        FaceZone::Ear,
    );
    assert_eq!(ef_big, 0, "big ears dial: ear folds = {ef_big}{ediag_big}");
    assert!(
        big_plan.head_meta.ear_height_mm > base_plan.head_meta.ear_height_mm * 1.25,
        "ears.size=1.35 should grow ear height: base={:.1} mm, big={:.1} mm",
        base_plan.head_meta.ear_height_mm,
        big_plan.head_meta.ear_height_mm
    );
    assert!(
        big_plan.head_meta.ear_standoff_mm > base_plan.head_meta.ear_standoff_mm * 1.40,
        "ears.size=1.35 + width=1.30 should grow ear stand-off: base={:.1} mm, big={:.1} mm",
        base_plan.head_meta.ear_standoff_mm,
        big_plan.head_meta.ear_standoff_mm
    );
}

#[test]
fn slice71_canonical_face_map_single_island_25pct_and_landmark_uv_lock() {
    use crate::atlas::build_atlas_layout;
    use crate::person_head::canonical_face_map;
    use crate::scene::{Asset, SceneNode};
    use std::collections::HashSet;

    // 1. Verify canonical face map builds cleanly at all 3 levels (0, 1, 2) with zero wrap-around
    //    across the front face and exact `[0, 1]^2` bounds.
    for lv in [0usize, 1, 2] {
        let fm = canonical_face_map(lv);
        assert!(fm.head_face_count > 300, "lv={lv}: head_face_count={}", fm.head_face_count);
        for cuvs in fm.face_corner_uvs.values() {
            let mut umin = f64::INFINITY;
            let mut umax = f64::NEG_INFINITY;
            let mut vmax = f64::NEG_INFINITY;
            for &[u, v] in cuvs {
                assert!(u.is_finite() && (0.0..=1.0).contains(&u), "u out of range: {u}");
                assert!(v.is_finite() && (0.0..=1.0).contains(&v), "v out of range: {v}");
                umin = umin.min(u);
                umax = umax.max(u);
                vmax = vmax.max(v);
            }
            // No face may ever wrap across the rear seam (`u=0` to `u=1`); below the crown
            // pole (`v < 0.85`), every face spans `< 0.30` in U, and at the crown pole `<= 0.52`.
            let max_du = if vmax < 0.85 { 0.30 } else { 0.52 };
            assert!(
                umax - umin <= max_du,
                "lv={lv}: face UV wraps across seam (umin={umin:.3}, umax={umax:.3}, vmax={vmax:.3})"
            );
        }
    }

    // 2. Pack full person assets across diverse bodies and verify:
    //    - ALL head triangles pack into EXACTLY 1 seamless UV island (`head_chart_ids.len() == 1`);
    //    - That single head island occupies ~25% (20%..32%) of the packed atlas area!
    let pack_cases = [
        ("M adult", make_params(PersonSex::Male, 25.0, false, PersonDetail::Medium)),
        ("F adult", make_params(PersonSex::Female, 25.0, true, PersonDetail::Medium)),
    ];
    for (lbl, params) in pack_cases {
        let plan = prepare_person(params).expect(lbl);
        let skel = make_head_neck_rig(&plan.joints);
        let body = finish_person_part(&plan, &skel, &[]).expect(lbl);
        let asset = Asset::new(
            format!("f1_uv_{lbl}"),
            vec![SceneNode::Skeleton(skel), SceneNode::Part(body)],
            None,
            None,
        )
        .expect(lbl);
        let scene = asset.build_scene_mesh();
        let pm = &scene.meshes[0];
        assert_eq!(pm.head_tri_mask.len(), pm.triangles.len(), "{lbl}: head_tri_mask len");
        let head_tri_cnt = pm.head_tri_mask.iter().filter(|&&b| b).count();
        assert!(head_tri_cnt >= 2000, "{lbl}: expected >= 2000 L1 head tris, got {head_tri_cnt}");

        let layout = build_atlas_layout(&scene, 1024, 4).expect(lbl);
        let mut head_chart_ids: HashSet<usize> = HashSet::new();
        for (ti, &is_h) in pm.head_tri_mask.iter().enumerate() {
            if is_h {
                head_chart_ids.insert(layout.tri_chart_id[0][ti]);
            }
        }
        assert_eq!(
            head_chart_ids.len(),
            1,
            "{lbl}: head must pack as ONE single seamless UV island, got {} charts",
            head_chart_ids.len()
        );
        let hcid = *head_chart_ids.iter().next().unwrap();
        let hc = &layout.charts[hcid];
        let head_area_share =
            ((hc.px_w as f64) * (hc.px_h as f64)) / ((layout.atlas_size as f64) * (layout.atlas_size as f64));
        eprintln!(
            "[face_map] {lbl}: 1 head chart ({}x{} px) = {:.1}% of {}x{} atlas (packing_eff={:.1}%)",
            hc.px_w,
            hc.px_h,
            head_area_share * 100.0,
            layout.atlas_size,
            layout.atlas_size,
            layout.packing_efficiency * 100.0
        );
        assert!(
            (0.20..=0.30).contains(&head_area_share),
            "{lbl}: head UV island share {:.1}% outside 20%..30% (~25% target)",
            head_area_share * 100.0
        );
        if lbl == "F adult" {
            // Verify full PBR atlas baking succeeds cleanly on the F1 canonical head map.
            let (baked, _ms) = crate::bake::bake_pbr_texture_set(
                &scene,
                crate::style::BakeQuality::Standard,
                0.0,
                0,
            )
            .expect("bake_pbr_texture_set");
            assert!(baked.size >= 512 && !baked.base_color_rgb.is_empty());
        }
    }

    // 3. Verify all 39 Slice 69 `face_landmarks` lock to the same canonical face-map `(u, v)`
    //    across sex, age, wide-head, and region pulls within a tight stated tolerance!
    let fmap = canonical_face_map(1);
    let mut lm_bodies: Vec<(&str, PersonParams)> = vec![
        ("F25 ref", make_params(PersonSex::Female, 25.0, false, PersonDetail::Medium)),
        ("M25", make_params(PersonSex::Male, 25.0, false, PersonDetail::Medium)),
        ("F80", make_params(PersonSex::Female, 80.0, false, PersonDetail::Medium)),
    ];
    let mut wide_p = make_params(PersonSex::Male, 25.0, false, PersonDetail::Medium);
    wide_p.regions.insert(
        "head".into(),
        RegionDial { width: 1.35, ..RegionDial::default() },
    );
    lm_bodies.push(("M wide", wide_p));
    let mut pull_p = make_params(PersonSex::Female, 25.0, false, PersonDetail::Medium);
    pull_p.regions.insert(
        "nose".into(),
        RegionDial { length: 1.30, width: 1.25, ..RegionDial::default() },
    );
    pull_p.regions.insert(
        "ear_l".into(),
        RegionDial { size: 1.30, ..RegionDial::default() },
    );
    pull_p.regions.insert(
        "ear_r".into(),
        RegionDial { size: 1.30, ..RegionDial::default() },
    );
    pull_p.regions.insert(
        "chin".into(),
        RegionDial { depth: 0.6, length: 0.5, ..RegionDial::default() },
    );
    lm_bodies.push(("F region pull", pull_p));

    let mut ref_uvs: BTreeMap<String, [f64; 2]> = BTreeMap::new();
    let mut worst_per_lm: BTreeMap<String, (f64, String)> = BTreeMap::new();
    for (bi, (lbl, params)) in lm_bodies.into_iter().enumerate() {
        let plan = prepare_person(params).expect(lbl);
        let lms = plan.face_landmarks();
        assert_eq!(lms.len(), 39, "{lbl}: expected 39 Slice 69 face_landmarks");
        for (name, lm) in lms {
            let uv = fmap
                .sample_world_pos(&plan.subdiv_verts, &plan.subdiv_faces, &plan.body_point_ids, lm.point)
                .unwrap_or_else(|| panic!("{lbl}: landmark {name} did not sample onto head face map"));
            if bi == 0 {
                ref_uvs.insert(name.clone(), uv);
                worst_per_lm.insert(name.clone(), (0.0, lbl.to_string()));
            } else {
                let ruv = ref_uvs[name];
                let d = ((uv[0] - ruv[0]).powi(2) + (uv[1] - ruv[1]).powi(2)).sqrt();
                let entry = worst_per_lm.get_mut(name).unwrap();
                if d > entry.0 {
                    *entry = (d, lbl.to_string());
                }
            }
        }
    }

    let mut global_worst = 0.0_f64;
    let mut worst_info = String::new();
    let mut sum_worst = 0.0_f64;
    for (name, (d, who)) in &worst_per_lm {
        sum_worst += *d;
        if *d > global_worst {
            global_worst = *d;
            worst_info = format!("{name} on {who}: {d:.4} UV");
        }
        if *d > 0.03 {
            eprintln!("[face_map drift > 0.03] {name}: {d:.4} UV ({who})");
        }
    }
    let mean_worst = sum_worst / (worst_per_lm.len() as f64);
    eprintln!(
        "[face_map] 39 landmarks across bodies: mean_max_drift={mean_worst:.4} UV, global_worst={worst_info}"
    );
    assert!(
        global_worst <= 0.08,
        "canonical face-map landmark UV drift too large: {worst_info}"
    );
}

#[test]
fn slice71_eyes_teeth_tongue_gaze_clamp_and_zero_rest_teeth() {
    use crate::person_head::measure_teeth_rest_visibility;
    use crate::scene::{Asset, SceneNode};

    let mut cases: Vec<(&str, PersonParams)> = vec![
        ("M adult", make_params(PersonSex::Male, 25.0, true, PersonDetail::Medium)),
        ("F adult", make_params(PersonSex::Female, 25.0, true, PersonDetail::Medium)),
        ("M elderly", make_params(PersonSex::Male, 80.0, true, PersonDetail::Medium)),
        ("F elderly", make_params(PersonSex::Female, 80.0, true, PersonDetail::Medium)),
    ];
    for (lbl, sex) in [("M wide", PersonSex::Male), ("F wide", PersonSex::Female)] {
        let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
        p.regions.insert(
            "head".into(),
            RegionDial { width: 1.35, ..RegionDial::default() },
        );
        cases.push((lbl, p));
    }

    for (lbl, params) in cases {
        let plan = prepare_person(params).expect(lbl);
        let spec = plan.face_spec.as_ref().expect("face_spec");
        let skel = make_head_neck_rig(&plan.joints);
        let body = finish_person_part(&plan, &skel, &[]).expect(lbl);
        let asset = Asset::new(
            format!("f1_face_{lbl}"),
            vec![SceneNode::Skeleton(skel), SceneNode::Part(body)],
            None,
            None,
        )
        .expect(lbl);
        let scene = asset.build_scene_mesh();
        let eyes_pm = scene
            .meshes
            .iter()
            .find(|m| m.name.ends_with("_eyes"))
            .unwrap_or_else(|| panic!("{lbl}: missing _eyes mesh"));
        let mouth_pm = scene
            .meshes
            .iter()
            .find(|m| m.name.ends_with("_mouth_parts"))
            .unwrap_or_else(|| panic!("{lbl}: missing _mouth_parts mesh"));
        assert!(eyes_pm.triangles.len() >= 800, "{lbl}: eyes tris {}", eyes_pm.triangles.len());
        assert!(mouth_pm.triangles.len() >= 600, "{lbl}: mouth parts tris {}", mouth_pm.triangles.len());

        let teeth_vis = measure_teeth_rest_visibility(
            &plan.subdiv_verts,
            &plan.subdiv_faces,
            &plan.subdiv_face_zones,
            mouth_pm,
            spec,
        );
        // Measure vertical meridian iris coverage at rest on left eye (top_cov% and bot_cov%)
        let (top_cov_pct, bot_cov_pct) = {
            let ex = spec.head_ex;
            let ey = spec.head_ey;
            let ez = spec.head_ez;
            let ec = spec.eye_l_center;
            let er = spec.eye_radius_m;
            let r_lim2 = (er * 3.0).powi(2);
            let mut tris: Vec<[Vec3; 3]> = Vec::new();
            for (fi, f) in plan.subdiv_faces.iter().enumerate() {
                if plan.subdiv_face_zones.get(fi).copied() != Some(FaceZone::Skin) || f.len() < 3 {
                    continue;
                }
                let p0 = plan.subdiv_verts[f[0]];
                if p0.sub(ec).length_sq() > r_lim2 {
                    continue;
                }
                for k in 1..(f.len() - 1) {
                    tris.push([p0, plan.subdiv_verts[f[k]], plan.subdiv_verts[f[k + 1]]]);
                }
            }
            let blocked = |pt: Vec3| -> bool {
                for t in &tris {
                    let e1 = t[1].sub(t[0]);
                    let e2 = t[2].sub(t[0]);
                    let h = ez.cross(e2);
                    let det = e1.dot(h);
                    if det.abs() < 1e-12 { continue; }
                    let inv = 1.0 / det;
                    let s = pt.sub(t[0]);
                    let u = inv * s.dot(h);
                    if !(-1e-6..=1.0 + 1e-6).contains(&u) { continue; }
                    let q = s.cross(e1);
                    let v = inv * ez.dot(q);
                    if v < -1e-6 || u + v > 1.0 + 1e-6 { continue; }
                    if inv * e2.dot(q) > 1e-5 { return true; }
                }
                false
            };
            let _ = ex;
            let mut lo_deg = 90.0_f64;
            let mut hi_deg = -90.0_f64;
            for d2 in -100..=100 {
                let deg = (d2 as f64) * 0.5;
                let a = deg.to_radians();
                let pt = ec.add(ey.scale(er * a.sin())).add(ez.scale(er * a.cos()));
                if !blocked(pt) {
                    lo_deg = lo_deg.min(deg);
                    hi_deg = hi_deg.max(deg);
                }
            }
            let iris_s = crate::person_head::EYE_IRIS_DEG.to_radians().sin();
            let top_s = hi_deg.to_radians().sin();
            let bot_s = lo_deg.to_radians().sin();
            (
                (iris_s - top_s) / (2.0 * iris_s) * 100.0,
                (bot_s - (-iris_s)) / (2.0 * iris_s) * 100.0,
            )
        };
        eprintln!(
            "[eyes/mouth] {lbl:12}: clr={:.2}mm rest_pup={:.0}% rest_iris={:.0}% top_cov={:+.1}% bot_cov={:+.1}% clamp=(yaw=±{:.0}°, up=+{:.0}°, dn=-{:.0}°) teeth_vis={:.1}%",
            spec.eye_clearance_mm,
            spec.rest_pupil_visible * 100.0,
            spec.rest_iris_visible * 100.0,
            top_cov_pct,
            bot_cov_pct,
            spec.gaze_clamp_yaw_deg,
            spec.gaze_clamp_pitch_up_deg,
            spec.gaze_clamp_pitch_down_deg,
            teeth_vis * 100.0,
        );

        assert!(
            spec.eye_clearance_mm >= 0.50,
            "{lbl}: eyeball clearance {:.2} mm < 0.50 mm",
            spec.eye_clearance_mm
        );
        assert!(
            spec.rest_pupil_visible >= 0.999,
            "{lbl}: rest pupil visibility {:.1}% < 100%",
            spec.rest_pupil_visible * 100.0
        );
        assert!(
            spec.rest_iris_visible >= 0.65,
            "{lbl}: rest iris visibility {:.1}% < 65%",
            spec.rest_iris_visible * 100.0
        );
        assert!(
            spec.gaze_clamp_yaw_deg >= 18.0,
            "{lbl}: yaw gaze clamp {:.0}° < 18°",
            spec.gaze_clamp_yaw_deg
        );
        assert!(
            spec.gaze_clamp_pitch_up_deg >= 6.0,
            "{lbl}: pitch up gaze clamp {:.0}° < 6°",
            spec.gaze_clamp_pitch_up_deg
        );
        assert!(
            (10.0..=20.5).contains(&top_cov_pct),
            "{lbl}: rest upper-lid iris coverage {top_cov_pct:.1}% outside 10..20%"
        );
        assert!(
            bot_cov_pct >= -0.5,
            "{lbl}: rest lower-lid leaves sclera gap below iris (bot_cov={bot_cov_pct:.1}%)"
        );
        assert!(
            spec.gaze_clamp_pitch_up_deg >= 11.0,
            "{lbl}: pitch up gaze clamp {:.0}° < 11° (turn up too small)",
            spec.gaze_clamp_pitch_up_deg
        );
        assert_eq!(
            teeth_vis, 0.0,
            "{lbl}: {:.1}% of teeth visible at rest (must be 0%)",
            teeth_vis * 100.0
        );
    }
}

#[test]
fn slice71_eyeball_strictly_inside_lid_opening_all_clamped_gazes() {
    use crate::anim::Quat;
    use crate::scene::{Asset, SceneNode};

    let mut cases: Vec<(&str, PersonParams)> = vec![
        ("M adult", make_params(PersonSex::Male, 25.0, true, PersonDetail::Medium)),
        ("F adult", make_params(PersonSex::Female, 25.0, true, PersonDetail::Medium)),
        ("M elderly", make_params(PersonSex::Male, 80.0, true, PersonDetail::Medium)),
        ("F elderly", make_params(PersonSex::Female, 80.0, true, PersonDetail::Medium)),
    ];
    for (lbl, sex) in [("M wide", PersonSex::Male), ("F wide", PersonSex::Female)] {
        let mut p = make_params(sex, 25.0, true, PersonDetail::Medium);
        p.regions.insert(
            "head".into(),
            RegionDial { width: 1.35, ..RegionDial::default() },
        );
        cases.push((lbl, p));
    }

    let point_in_poly = |pt: (f64, f64), poly: &[(f64, f64)]| -> bool {
        let (px, py) = pt;
        let mut inside = false;
        let n = poly.len();
        let mut j = n - 1;
        for i in 0..n {
            let (xi, yi) = poly[i];
            let (xj, yj) = poly[j];
            if ((yi > py) != (yj > py)) && (px < (xj - xi) * (py - yi) / (yj - yi) + xi) {
                inside = !inside;
            }
            j = i;
        }
        inside
    };

    for (lbl, params) in cases {
        let plan = prepare_person(params).expect(lbl);
        let spec = plan.face_spec.as_ref().expect("face_spec");
        let skel = make_head_neck_rig(&plan.joints);
        let body = finish_person_part(&plan, &skel, &[]).expect(lbl);
        let asset = Asset::new(
            format!("f1_lid_contain_{lbl}"),
            vec![SceneNode::Skeleton(skel), SceneNode::Part(body)],
            None,
            None,
        )
        .expect(lbl);
        let scene = asset.build_scene_mesh();
        let eyes_pm = scene
            .meshes
            .iter()
            .find(|m| m.name.ends_with("_eyes"))
            .expect("missing _eyes mesh");

        let ex = spec.head_ex;
        let ey = spec.head_ey;
        let ez = spec.head_ez;
        let er = spec.eye_radius_m;

        // Extract directed Skin->EyeSocket boundary edges to reconstruct each eye's exact 2D lid opening ring.
        let mut e2z: HashMap<(usize, usize), Vec<FaceZone>> = HashMap::new();
        for (fi, f) in plan.subdiv_faces.iter().enumerate() {
            let z = plan.subdiv_face_zones[fi];
            let m = f.len();
            for k in 0..m {
                let a = f[k];
                let b = f[(k + 1) % m];
                let ek = if a < b { (a, b) } else { (b, a) };
                e2z.entry(ek).or_default().push(z);
            }
        }
        let mut seam_adj: HashMap<usize, Vec<usize>> = HashMap::new();
        for (&(a, b), zs) in &e2z {
            if zs.contains(&FaceZone::Skin) && zs.contains(&FaceZone::EyeSocket) {
                seam_adj.entry(a).or_default().push(b);
                seam_adj.entry(b).or_default().push(a);
            }
        }

        let gazes: [(&str, f64, f64); 5] = [
            ("rest", 0.0, 0.0),
            ("left", spec.gaze_clamp_yaw_deg, 0.0),
            ("right", -spec.gaze_clamp_yaw_deg, 0.0),
            ("up", 0.0, spec.gaze_clamp_pitch_up_deg),
            ("down", 0.0, -spec.gaze_clamp_pitch_down_deg),
        ];

        for (side_lbl, ec, sgn) in [
            ("L", spec.eye_l_center, 1.0_f64),
            ("R", spec.eye_r_center, -1.0_f64),
        ] {
            let ec_u = ec.dot(ex);
            let ec_v = ec.dot(ey);
            let ec_z = ec.dot(ez);

            // Trace this eye's closed 2D front-projected lid-opening polygon.
            let mut ring_seed = None;
            for &vi in seam_adj.keys() {
                if plan.subdiv_verts[vi].sub(ec).length() < er * 2.5 {
                    ring_seed = Some(vi);
                    break;
                }
            }
            let start = ring_seed.unwrap_or_else(|| panic!("{lbl} {side_lbl}: no lid seam ring"));
            let mut ring_verts = vec![start];
            let mut prev = start;
            let mut cur = seam_adj[&start][0];
            while cur != start && ring_verts.len() < 64 {
                ring_verts.push(cur);
                let next = seam_adj[&cur]
                    .iter()
                    .copied()
                    .find(|&nb| nb != prev)
                    .expect("closed lid seam loop");
                prev = cur;
                cur = next;
            }
            assert!(ring_verts.len() >= 12, "{lbl} {side_lbl}: lid ring len {}", ring_verts.len());
            let lid_poly_2d: Vec<(f64, f64)> = ring_verts
                .iter()
                .map(|&vi| (plan.subdiv_verts[vi].dot(ex), plan.subdiv_verts[vi].dot(ey)))
                .collect();
            let lid_max_outer_u = lid_poly_2d
                .iter()
                .map(|&(u, _)| sgn * (u - ec_u) / er)
                .fold(f64::NEG_INFINITY, f64::max);

            // Collect local Skin triangles for exact front (+ez) occlusion raycasts.
            let r_lim2 = (er * 3.2).powi(2);
            let mut skin_tris: Vec<[Vec3; 3]> = Vec::new();
            for (fi, f) in plan.subdiv_faces.iter().enumerate() {
                if plan.subdiv_face_zones[fi] != FaceZone::Skin || f.len() < 3 {
                    continue;
                }
                let p0 = plan.subdiv_verts[f[0]];
                if p0.sub(ec).length_sq() > r_lim2 {
                    continue;
                }
                for k in 1..(f.len() - 1) {
                    skin_tris.push([p0, plan.subdiv_verts[f[k]], plan.subdiv_verts[f[k + 1]]]);
                }
            }
            let occluded_front = |pt: Vec3| -> bool {
                for t in &skin_tris {
                    let e1 = t[1].sub(t[0]);
                    let e2 = t[2].sub(t[0]);
                    let h = ez.cross(e2);
                    let det = e1.dot(h);
                    if det.abs() < 1e-12 { continue; }
                    let inv = 1.0 / det;
                    let s = pt.sub(t[0]);
                    let u = inv * s.dot(h);
                    if !(-1e-6..=1.0 + 1e-6).contains(&u) { continue; }
                    let q = s.cross(e1);
                    let v = inv * ez.dot(q);
                    if v < -1e-6 || u + v > 1.0 + 1e-6 { continue; }
                    if inv * e2.dot(q) > 1e-5 { return true; }
                }
                false
            };

            // Collect unique vertices belonging to this eye's procedural eyeball mesh.
            let mut eye_pts: Vec<Vec3> = Vec::new();
            for tri in &eyes_pm.triangles {
                for &p in &tri.v {
                    if p.sub(ec).length() <= er * 1.15 {
                        eye_pts.push(p);
                    }
                }
            }
            assert!(eye_pts.len() >= 100, "{lbl} {side_lbl}: missing eyeball verts");

            let mut worst_vis_r = 0.0_f64;
            for (gname, yaw_d, pitch_d) in gazes {
                let q_rot = Quat::from_axis_angle_deg(ey, yaw_d)
                    .mul(Quat::from_axis_angle_deg(ex, -pitch_d));
                let mut outside_cnt = 0usize;
                for &p0 in &eye_pts {
                    let p = ec.add(q_rot.rotate_vec(p0.sub(ec)));
                    let pz = p.dot(ez);
                    if pz < ec_z - 0.05 * er {
                        continue;
                    }
                    if !occluded_front(p) {
                        let pu = p.dot(ex);
                        let pv = p.dot(ey);
                        let r_rel = (((pu - ec_u).powi(2) + (pv - ec_v).powi(2)).sqrt()) / er;
                        worst_vis_r = worst_vis_r.max(r_rel);
                        if !point_in_poly((pu, pv), &lid_poly_2d) {
                            outside_cnt += 1;
                        }
                    }
                }
                assert_eq!(
                    outside_cnt, 0,
                    "{lbl} {side_lbl} gaze={gname}: {outside_cnt} front-visible eyeball vertices lie outside the 2D lid opening (lid_outer={lid_max_outer_u:.3}r)"
                );
            }
            assert!(
                worst_vis_r < 0.975,
                "{lbl} {side_lbl}: eyeball silhouette exposed past lids (max visible radius {worst_vis_r:.3}r >= 0.975r, lid_outer={lid_max_outer_u:.3}r)"
            );
        }
    }
}

#[test]
fn slice71_face_bones_skinning_dials_and_report() {
    use crate::person::person_report_for_asset;
    use crate::person_rules::{FIELD_DEPTH, FIELD_LENGTH, FIELD_MOVE, FIELD_SQUARE};
    use crate::scene::{Asset, SceneNode};

    let make_face_rig = |joints: &HashMap<String, Vec3>| -> Skeleton {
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
    };

    let plan = prepare_person(make_params(PersonSex::Female, 25.0, true, PersonDetail::Medium)).unwrap();
    let skel = make_face_rig(&plan.joints);
    let body = finish_person_part(&plan, &skel, &[]).unwrap();
    let asset = Asset::new(
        "f1_bones".to_string(),
        vec![SceneNode::Skeleton(skel.clone()), SceneNode::Part(body)],
        None,
        None,
    )
    .unwrap();
    let scene = asset.build_scene_mesh();

    let head_bi = skel.bone_index("Head").unwrap() as u16;
    let le_bi = skel.bone_index("LeftEye").unwrap() as u16;
    let re_bi = skel.bone_index("RightEye").unwrap() as u16;
    let jaw_bi = skel.bone_index("Jaw").unwrap() as u16;

    // 1. Eyeballs 100% rigid to LeftEye & RightEye
    let eyes_pm = scene.meshes.iter().find(|m| m.name.ends_with("_eyes")).unwrap();
    let eyes_sd = eyes_pm.skin_data.as_ref().expect("eyes skin_data");
    let mut le_cnt = 0usize;
    let mut re_cnt = 0usize;
    for (ti, tj) in eyes_sd.tri_joints.iter().enumerate() {
        let tw = eyes_sd.tri_weights[ti];
        for c in 0..3 {
            assert!((tw[c][0] - 1.0).abs() < 1e-5, "eyeball must be 100% rigid");
            if tj[c][0] == le_bi {
                le_cnt += 1;
            } else if tj[c][0] == re_bi {
                re_cnt += 1;
            } else {
                panic!("unexpected eyeball bone {}", tj[c][0]);
            }
        }
    }
    assert!(le_cnt > 100 && le_cnt == re_cnt, "balanced L/R eye skinning: {le_cnt} vs {re_cnt}");

    // 2. Upper teeth 100% rigid to Head; lower teeth + tongue 100% rigid to Jaw
    let mouth_pm = scene.meshes.iter().find(|m| m.name.ends_with("_mouth_parts")).unwrap();
    let mouth_sd = mouth_pm.skin_data.as_ref().expect("mouth skin_data");
    let mut head_m_cnt = 0usize;
    let mut jaw_m_cnt = 0usize;
    for (ti, tj) in mouth_sd.tri_joints.iter().enumerate() {
        let tw = mouth_sd.tri_weights[ti];
        for c in 0..3 {
            assert!((tw[c][0] - 1.0).abs() < 1e-5, "teeth/tongue must be 100% rigid");
            if tj[c][0] == head_bi {
                head_m_cnt += 1;
            } else if tj[c][0] == jaw_bi {
                jaw_m_cnt += 1;
            } else {
                panic!("unexpected mouth-part bone {}", tj[c][0]);
            }
        }
    }
    assert!(head_m_cnt > 400 && jaw_m_cnt > 600, "upper={head_m_cnt}, lower+tongue={jaw_m_cnt}");

    // 3. Smooth Jaw fallback on body skin: ~0.85 at chin, 0.0 at mouth corners & upper lip & ears
    let body_pm = &scene.meshes[0];
    let body_sd = body_pm.skin_data.as_ref().expect("body skin_data");
    let lms = plan.face_landmarks();
    let jaw_weight_near = |target: Vec3| -> f32 {
        let mut best_d2 = f64::INFINITY;
        let mut best_w = 0.0_f32;
        for (ti, tri) in body_pm.triangles.iter().enumerate() {
            for c in 0..3 {
                let d2 = tri.v[c].sub(target).length_sq();
                if d2 < best_d2 {
                    best_d2 = d2;
                    let js = body_sd.tri_joints[ti][c];
                    let ws = body_sd.tri_weights[ti][c];
                    best_w = (0..4)
                        .filter(|&s| js[s] == jaw_bi)
                        .map(|s| ws[s])
                        .sum();
                }
            }
        }
        best_w
    };
    let w_chin = jaw_weight_near(lms["chin"].point);
    let w_corner_l = jaw_weight_near(lms["mouth_corner_l"].point);
    let w_corner_r = jaw_weight_near(lms["mouth_corner_r"].point);
    let w_upper_lip = jaw_weight_near(lms["lip_upper"].point);
    let w_ear_lobe = jaw_weight_near(lms["ear_lobe_l"].point);
    assert!(w_chin >= 0.70 && w_chin <= 0.86, "chin Jaw weight={w_chin:.3} (expected ~0.85)");
    assert!(w_corner_l <= 0.02 && w_corner_r <= 0.02, "mouth corners Jaw weight must be ~0: L={w_corner_l:.3}, R={w_corner_r:.3}");
    assert_eq!(w_upper_lip, 0.0, "upper lip Jaw weight must be 0");
    assert_eq!(w_ear_lobe, 0.0, "ear lobe Jaw weight must be 0");

    // 4. Slice 69 eye and chin/jaw dials move LeftEye, RightEye, and Jaw bone endpoints cleanly
    let mut eye_p = make_params(PersonSex::Female, 25.0, true, PersonDetail::Medium);
    eye_p.regions.insert(
        "eyes".into(),
        RegionDial {
            move_xyz: Vec3::new(0.004, 0.0, 0.0),
            depth: 1.35,
            specified_mask: FIELD_MOVE | FIELD_DEPTH,
            ..RegionDial::default()
        },
    );
    let eye_plan = prepare_person(eye_p).unwrap();
    assert!(
        (eye_plan.joints["l-eye"].x - plan.joints["l-eye"].x).abs() > 0.001,
        "eyes.move.x must move LeftEye bone"
    );
    assert!(
        (eye_plan.joints["l-eye"].z - plan.joints["l-eye"].z) < -0.002,
        "eyes.depth=1.35 must recess LeftEye bone"
    );

    let mut jaw_p = make_params(PersonSex::Female, 25.0, true, PersonDetail::Medium);
    jaw_p.regions.insert(
        "chin".into(),
        RegionDial {
            length: 1.35,
            depth: 1.35,
            specified_mask: FIELD_LENGTH | FIELD_DEPTH,
            ..RegionDial::default()
        },
    );
    jaw_p.regions.insert(
        "jaw".into(),
        RegionDial {
            square: 0.8,
            specified_mask: FIELD_SQUARE,
            ..RegionDial::default()
        },
    );
    let jaw_plan = prepare_person(jaw_p).unwrap();
    assert!(
        jaw_plan.joints["jaw"].sub(plan.joints["jaw"]).length() > 0.002,
        "chin/jaw dials must move Jaw bone tip"
    );

    // 5. Additive `report["person"]["face"]` populated cleanly
    let rep = person_report_for_asset(&asset).expect("person_report");
    let face = rep.face.as_ref().expect("report.person.face");
    assert_eq!(face.face_map_islands, 1);
    assert_eq!(face.bones, vec!["LeftEye", "RightEye", "Jaw"]);
    assert!(face.eye_clearance_mm >= 0.50);
    assert!(face.ear_standoff_mm >= 8.0);
    assert!(face.ear_groove_depth_mm >= 4.0);
    assert_eq!(face.teeth_visible_at_rest, 0.0);

    // 6. Gaze clamp enforced directly on LeftEye / RightEye bones in Pose::rotation_for_bone
    let clamped_eye = Bone::new(
        "LeftEye".into(),
        plan.joints["l-eye"],
        plan.joints["l-eye-tail"],
        Some("Head".into()),
    )
    .unwrap()
    .with_gaze_clamp(
        face.gaze_clamp_yaw_deg,
        face.gaze_clamp_pitch_up_deg,
        face.gaze_clamp_pitch_down_deg,
    )
    .unwrap();
    let test_skel = Skeleton::new(
        "gaze_test".into(),
        vec![
            Bone::new("Root".into(), Vec3::ZERO, Vec3::new(0.0, 0.0, 0.1), None).unwrap(),
            Bone::new("Head".into(), plan.joints["neck"], plan.joints["head"], Some("Root".into())).unwrap(),
            clamped_eye,
        ],
        None,
    )
    .unwrap();
    let mut rots = std::collections::BTreeMap::new();
    // Over-rotate yaw (+60 deg) and pitch up (-40 deg around X) past the safe socket clamp
    rots.insert(
        "LeftEye".into(),
        crate::anim::Quat::from_axis_angle_deg(Vec3::new(0.0, 1.0, 0.0), 60.0)
            .mul(crate::anim::Quat::from_axis_angle_deg(Vec3::new(1.0, 0.0, 0.0), -40.0)),
    );
    let pose = crate::anim::Pose {
        rotations: rots,
        moves: std::collections::BTreeMap::new(),
    };
    let q_out = pose.rotation_for_bone(&test_skel, test_skel.bone_index("LeftEye").unwrap());
    let dir = q_out.rotate_vec(Vec3::new(0.0, 0.0, 1.0)).normalize();
    let out_yaw = dir.x.atan2(dir.z).to_degrees();
    let out_pitch = dir.y.clamp(-1.0, 1.0).asin().to_degrees();
    assert!(
        (out_yaw - face.gaze_clamp_yaw_deg).abs() < 0.05,
        "LeftEye yaw should clamp to {:.2} deg, got {:.2}",
        face.gaze_clamp_yaw_deg,
        out_yaw
    );
    assert!(
        (out_pitch - face.gaze_clamp_pitch_up_deg).abs() < 0.05,
        "LeftEye pitch_up should clamp to {:.2} deg, got {:.2}",
        face.gaze_clamp_pitch_up_deg,
        out_pitch
    );
}

#[test]
fn slice71_closed_lips_sealed_zero_interior_visible_at_rest() {
    use crate::scene::{Asset, SceneNode};
    let cases = [
        ("M25", make_params(PersonSex::Male, 25.0, true, PersonDetail::Medium)),
        ("F25", make_params(PersonSex::Female, 25.0, true, PersonDetail::Medium)),
        ("F80", make_params(PersonSex::Female, 80.0, true, PersonDetail::Medium)),
    ];
    let ray_tri = |orig: Vec3, dir: Vec3, a: Vec3, b: Vec3, c: Vec3| -> Option<f64> {
        let e1 = b.sub(a);
        let e2 = c.sub(a);
        let p = dir.cross(e2);
        let det = e1.dot(p);
        if det.abs() < 1e-12 {
            return None;
        }
        let inv = 1.0 / det;
        let tv = orig.sub(a);
        let u = tv.dot(p) * inv;
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        let q = tv.cross(e1);
        let v = dir.dot(q) * inv;
        if v < 0.0 || u + v > 1.0 {
            return None;
        }
        let t = e2.dot(q) * inv;
        (t > 1e-6).then_some(t)
    };

    for (lbl, params) in cases {
        let plan = prepare_person(params).expect(lbl);
        let spec = plan.face_spec.as_ref().expect("face_spec");
        let skel = make_head_neck_rig(&plan.joints);
        let body = finish_person_part(&plan, &skel, &[]).expect(lbl);
        let asset = Asset::new(
            format!("f1_lip_seal_{lbl}"),
            vec![SceneNode::Skeleton(skel), SceneNode::Part(body)],
            None,
            None,
        )
        .expect(lbl);
        let scene = asset.build_scene_mesh();
        let mouth_pm = scene
            .meshes
            .iter()
            .find(|m| m.name.ends_with("_mouth_parts"))
            .unwrap_or_else(|| panic!("{lbl}: missing _mouth_parts mesh"));

        let mc = spec.mouth_origin;
        let ex = spec.head_ex;
        let ey = spec.head_ey;
        let ez = spec.head_ez;

        // Collect all body triangles (with zone) and mouth_parts triangles near the mouth.
        // Tag: 0 = Skin, 1 = MouthCavity, 2 = mouth_parts (teeth/gums/tongue)
        let mut tris: Vec<([Vec3; 3], u8)> = Vec::new();
        for (fi, f) in plan.subdiv_faces.iter().enumerate() {
            if f.len() < 3 {
                continue;
            }
            let p0 = plan.subdiv_verts[f[0]];
            if p0.sub(mc).length_sq() > 0.045 * 0.045 {
                continue;
            }
            let tag = if plan.subdiv_face_zones.get(fi).copied() == Some(FaceZone::MouthCavity) { 1 } else { 0 };
            for k in 1..(f.len() - 1) {
                tris.push(([p0, plan.subdiv_verts[f[k]], plan.subdiv_verts[f[k + 1]]], tag));
            }
        }
        for tri in &mouth_pm.triangles {
            tris.push((tri.v, 2));
        }

        // Cast dense grid across the mouth from straight-on, ±8° pitch, and ±25° yaw cameras.
        let mut cav_hits = 0usize;
        let mut part_hits = 0usize;
        let mut sample_hit = String::new();
        for &(yaw_deg, pitch_deg) in &[(0.0_f64, 0.0_f64), (0.0, -8.0), (0.0, 8.0), (25.0, -6.0), (-25.0, -6.0)] {
            let yr = yaw_deg.to_radians();
            let pr = pitch_deg.to_radians();
            let cam_dir = ex.scale(yr.sin() * pr.cos())
                .add(ey.scale(pr.sin()))
                .add(ez.scale(yr.cos() * pr.cos()))
                .normalize();
            let ray_dir = cam_dir.scale(-1.0);
            for ix in -16..=16 {
                for iy in -12..=12 {
                    let tgt = mc
                        .add(ex.scale((ix as f64) * 0.0014))
                        .add(ey.scale((iy as f64) * 0.00045));
                    let orig = tgt.add(cam_dir.scale(0.18));
                    let mut best_t = f64::INFINITY;
                    let mut best_tag = 0u8;
                    for &(tv, tag) in &tris {
                        if let Some(t) = ray_tri(orig, ray_dir, tv[0], tv[1], tv[2]) {
                            if t < best_t {
                                best_t = t;
                                best_tag = tag;
                            }
                        }
                    }
                    if best_t.is_finite() && best_tag != 0 {
                        if best_tag == 1 { cav_hits += 1; } else { part_hits += 1; }
                        if sample_hit.is_empty() {
                            let hp = orig.add(ray_dir.scale(best_t)).sub(mc);
                            sample_hit = format!(
                                "tag={best_tag} yaw={yaw_deg} pitch={pitch_deg} ix={ix} iy={iy} hit_rel=({:.2},{:.2},{:.2})mm",
                                hp.dot(ex) * 1000.0, hp.dot(ey) * 1000.0, hp.dot(ez) * 1000.0
                            );
                        }
                    }
                }
            }
        }
        let interior_hits = cav_hits + part_hits;
        assert_eq!(
            interior_hits, 0,
            "{lbl}: cav_hits={cav_hits}, part_hits={part_hits} (first: {sample_hit}) through closed lips at rest!"
        );
    }
}

#[test]
fn slice71_ear_anatomical_shape_rim_antihelix_tragus_lobe() {
    let ht = head_topo();
    let plan = prepare_person(make_params(PersonSex::Male, 25.0, true, PersonDetail::Medium)).unwrap();
    let sv = &plan.subdiv_verts;
    let ear = &ht.ear_l;

    // 1. Rolled helix rim thickness on subdivided adult ear: 3 to 5 mm (`rim_crest` vs `rim_outer`/`back`).
    let mut rim_thick_sum = 0.0_f64;
    for k in [8usize, 9, 10] {
        let p_rc = sv[ear.rim_crest[k]];
        let p_ro = sv[ear.rim_outer[k]];
        let p_bk = sv[ear.back[k]];
        let thick_mm = (p_rc.x - 0.5 * (p_ro.x + p_bk.x)) * 1000.0;
        rim_thick_sum += thick_mm;
    }
    let avg_rim_thick_mm = rim_thick_sum / 3.0;
    assert!(
        (3.0..=5.0).contains(&avg_rim_thick_mm),
        "adult rolled helix rim thickness {avg_rim_thick_mm:.2} mm outside 3.0..5.0 mm"
    );

    // 2. Outline wider at the top than at the lobe (`upper Z span / lobe Z span >= 1.5`).
    let top_z_span = (sv[ear.rim_outer[12]].z - sv[ear.rim_outer[8]].z) * 1000.0;
    let lobe_z_span = (sv[ear.rim_outer[3]].z - sv[ear.rim_outer[5]].z) * 1000.0;
    assert!(
        top_z_span >= lobe_z_span * 1.50,
        "ear outline must be wider at top ({top_z_span:.1} mm) than lobe ({lobe_z_span:.1} mm)"
    );

    // 3. Clear Y-shaped antihelix: main stem + superior crus stand proud of scapha & triangular fossa,
    //    and inferior crus (`concha_mid[0]`) rises clearly between triangular fossa (`cw[10]`) & concha (`mid[2]`).
    let stem_x = sv[ear.antihelix[8]].x * 1000.0;
    let scapha_x = sv[ear.rim_inner[8]].x * 1000.0;
    let sup_crus_x = sv[ear.antihelix[9]].x * 1000.0;
    let tri_fossa_x = sv[ear.concha_wall[10]].x * 1000.0;
    let inf_crus_x = sv[ear.concha_mid[0]].x * 1000.0;
    let canal_x = sv[ear.concha_mid[2]].x * 1000.0;
    assert!(
        stem_x > scapha_x + 1.0,
        "antihelix stem ({stem_x:.1}) must rise > 1 mm above scapha ({scapha_x:.1})"
    );
    assert!(
        sup_crus_x > tri_fossa_x + 3.0,
        "antihelix superior crus ({sup_crus_x:.1}) must rise > 3 mm above triangular fossa ({tri_fossa_x:.1})"
    );
    assert!(
        inf_crus_x > tri_fossa_x + 1.5 && inf_crus_x > canal_x + 3.0,
        "antihelix inferior crus ({inf_crus_x:.1}) must bridge cleanly between tri_fossa ({tri_fossa_x:.1}) and canal ({canal_x:.1})"
    );

    // 4. Tragus flap (`antihelix[0]`) projects clearly laterally in front of the ear canal (`concha_mid[2]`)
    //    and above the intertragic notch (`antihelix[1]`).
    let tragus_x = sv[ear.antihelix[0]].x * 1000.0;
    let notch_x = sv[ear.antihelix[1]].x * 1000.0;
    assert!(
        tragus_x > canal_x + 4.0 && tragus_x > notch_x + 2.5,
        "tragus ({tragus_x:.1}) must project as a flap ahead of canal ({canal_x:.1}) and notch ({notch_x:.1})"
    );

    // 5. Soft distinct lobe pad (`rim_inner[4]` convex / plump relative to `rim_outer[4]` >= 2.5 mm thick).
    let lobe_thick_mm = (sv[ear.rim_inner[4]].x - sv[ear.rim_outer[4]].x) * 1000.0;
    assert!(
        lobe_thick_mm >= 2.5,
        "earlobe pad thickness {lobe_thick_mm:.2} mm < 2.5 mm"
    );
}

#[test]
fn slice71_ear_jaw_transition_smooth_no_crease() {
    use crate::person_head::{LEFT_EAR_LOOP, RIGHT_EAR_LOOP};

    let ht = head_topo();
    let lower_loop_verts: std::collections::HashSet<usize> = [
        LEFT_EAR_LOOP[1], LEFT_EAR_LOOP[2], LEFT_EAR_LOOP[3], LEFT_EAR_LOOP[4], LEFT_EAR_LOOP[5], LEFT_EAR_LOOP[6],
        RIGHT_EAR_LOOP[13], RIGHT_EAR_LOOP[12], RIGHT_EAR_LOOP[11], RIGHT_EAR_LOOP[10], RIGHT_EAR_LOOP[9], RIGHT_EAR_LOOP[8],
    ]
    .into_iter()
    .collect();
    let crease_verts: std::collections::HashSet<usize> = [
        LEFT_EAR_LOOP[4], LEFT_EAR_LOOP[5],
        RIGHT_EAR_LOOP[10], RIGHT_EAR_LOOP[9],
    ]
    .into_iter()
    .collect();
    let mut sulcus_set: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for k in 0..14 {
        sulcus_set.insert(ht.ear_l.sulcus[k]);
        sulcus_set.insert(ht.ear_r.sulcus[k]);
    }

    let fnorm = |verts: &[Vec3], f: &[usize]| -> Vec3 {
        let p0 = verts[f[0]];
        let mut acc = Vec3::ZERO;
        for k in 1..(f.len() - 1) {
            acc = acc.add(verts[f[k]].sub(p0).cross(verts[f[k + 1]].sub(p0)));
        }
        let l = acc.length();
        if l > 1e-12 { acc.scale(1.0 / l) } else { Vec3::new(0.0, 1.0, 0.0) }
    };

    let lbl = "M25";
    let plan = prepare_person(make_params(PersonSex::Male, 25.0, true, PersonDetail::Medium)).unwrap();
    assert_eq!(plan.self_check.open_edges, 0, "{lbl}: open_edges");
    assert_eq!(plan.self_check.coincident, 0, "{lbl}: coincident");
    let (ef, ediag) = zone_folds(&plan.subdiv_verts, &plan.subdiv_faces, &plan.subdiv_face_zones, FaceZone::Ear);
    assert_eq!(ef, 0, "{lbl}: ear folds = {ef}{ediag}");

    // L/R symmetry on the relaxed lower ear-jaw boundary corner (`228` vs `1035`).
    let pl = plan.subdiv_verts[LEFT_EAR_LOOP[5]];
    let pr = plan.subdiv_verts[RIGHT_EAR_LOOP[9]];
    let sym_mm = Vec3::new(pl.x + pr.x, pl.y - pr.y, pl.z - pr.z).length() * 1000.0;
    assert!(sym_mm <= 0.5, "{lbl}: L/R lower ear-jaw mirror err {sym_mm:.2} mm > 0.5 mm");

    // 1. Cage dihedral across `229-228` / `1036-1035` ear-to-jaw transition.
    let cv = &plan.cage_verts;
    let cf = &plan.cage_faces;
    let cnorms: Vec<Vec3> = cf.iter().map(|f| fnorm(cv, f)).collect();
    let mut ce2f: std::collections::HashMap<(usize, usize), Vec<usize>> = std::collections::HashMap::new();
    for (fi, f) in cf.iter().enumerate() {
        for k in 0..f.len() {
            let a = f[k];
            let b = f[(k + 1) % f.len()];
            let ek = if a < b { (a, b) } else { (b, a) };
            ce2f.entry(ek).or_default().push(fi);
        }
    }
    let mut max_cage_deg = 0.0_f64;
    for (&(u, v), fs) in &ce2f {
        if fs.len() == 2 && (crease_verts.contains(&u) || crease_verts.contains(&v)) {
            let f0 = &cf[fs[0]];
            let f1 = &cf[fs[1]];
            // Only inspect exterior skull/jaw & EAR_LOOP->sulcus seam quads (not deep pinna)
            let ok_face = |f: &[usize]| f.iter().all(|&x| x < 1607 || sulcus_set.contains(&x));
            if ok_face(f0) && ok_face(f1) {
                let ang = cnorms[fs[0]].dot(cnorms[fs[1]]).clamp(-1.0, 1.0).acos().to_degrees();
                max_cage_deg = max_cage_deg.max(ang);
            }
        }
    }
    assert!(
        max_cage_deg < 48.0,
        "{lbl}: cage lower ear-jaw dihedral {max_cage_deg:.1} deg >= 48 deg (crease)"
    );

    // 2. Subdivided surface dihedral around the lower ear-jaw boundary.
    let sv = &plan.subdiv_verts;
    let sf = &plan.subdiv_faces;
    let snorms: Vec<Vec3> = sf.iter().map(|f| fnorm(sv, f)).collect();
    let mut se2f: std::collections::HashMap<(usize, usize), Vec<usize>> = std::collections::HashMap::new();
    for (fi, f) in sf.iter().enumerate() {
        for k in 0..f.len() {
            let a = f[k];
            let b = f[(k + 1) % f.len()];
            let ek = if a < b { (a, b) } else { (b, a) };
            se2f.entry(ek).or_default().push(fi);
        }
    }
    let mut max_sub_deg = 0.0_f64;
    for (&(u, v), fs) in &se2f {
        if fs.len() == 2 && (lower_loop_verts.contains(&u) || lower_loop_verts.contains(&v)) {
            let ang = snorms[fs[0]].dot(snorms[fs[1]]).clamp(-1.0, 1.0).acos().to_degrees();
            max_sub_deg = max_sub_deg.max(ang);
        }
    }
    assert!(
        max_sub_deg < 38.0,
        "{lbl}: subdivided lower ear-jaw dihedral {max_sub_deg:.1} deg >= 38 deg (dark crease)"
    );
}
