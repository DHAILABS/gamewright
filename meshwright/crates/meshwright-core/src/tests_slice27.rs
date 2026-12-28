//! Slice 27 (round 3) tests: the dial pipeline and slice 21's weighted normals.

use crate::look::LookConfig;
use crate::math::Color;
use crate::scene::{Asset, Part, SceneNode};
use crate::style::StyleKind;

fn bevelled_asset() -> Asset {
    let grey = Color::parse("#808080").unwrap();
    let bev = Part::new_box_ex(0.4, 0.3, 0.2, grey.clone(), None, Some(0.02), false, None, None, Some("bev".into()))
        .unwrap();
    let plain = Part::new_box(0.2, 0.2, 0.2, grey, None, Some("plain".into()))
        .unwrap()
        .move_by(0.0, 0.0, 1.0, 0.0, 0.0, 0.0);
    Asset::new("t".into(), vec![SceneNode::Part(bev), SceneNode::Part(plain)], None, None).unwrap()
}

fn look_with_detail(detail: f64) -> LookConfig {
    let mut lk = LookConfig::from_preset_name("realistic").unwrap();
    lk.detail = detail;
    lk
}

fn corner_normals(sm: &crate::scene::SceneMesh, i: usize) -> Vec<crate::math::Vec3> {
    let pm = &sm.meshes[i];
    pm.triangles
        .iter()
        .flat_map(|t| if pm.is_smooth { t.v_normals.to_vec() } else { vec![t.normal; 3] })
        .collect()
}

#[test]
fn realistic_dials_give_the_realistic_presets_weighted_normals() {
    let a = bevelled_asset();
    let legacy = a.build_scene_mesh_for_style(StyleKind::Realistic).unwrap().0;
    let (dials, _) = a.build_scene_mesh_for_look(&look_with_detail(1.0)).unwrap();
    assert!(legacy.meshes[0].is_smooth && dials.meshes[0].is_smooth);
    assert_eq!(legacy.meshes[0].crease_deg, dials.meshes[0].crease_deg);
    let (ln, dn) = (corner_normals(&legacy, 0), corner_normals(&dials, 0));
    assert_eq!(ln.len(), dn.len());
    for (x, y) in ln.iter().zip(&dn) {
        assert!(x.sub(*y).length() < 1e-12, "dial normals differ from the realistic preset's");
    }
    // The unbevelled box takes no weighted normals in either.
    assert!(!legacy.meshes[1].is_smooth && !dials.meshes[1].is_smooth);
}

#[test]
fn weighted_normals_blend_in_with_detail_and_never_jump() {
    let a = bevelled_asset();
    let plain = a.build_scene_mesh_for_style(StyleKind::Painted).unwrap().0;
    let weighted = a.build_scene_mesh_for_style(StyleKind::Realistic).unwrap().0;
    let (pn, wn) = (corner_normals(&plain, 0), corner_normals(&weighted, 0));
    let mut prev: Option<Vec<crate::math::Vec3>> = None;
    let mut steps: Vec<f64> = Vec::new();
    for i in 0..=10 {
        let d = 0.5 + 0.05 * i as f64;
        let (sm, _) = a.build_scene_mesh_for_look(&look_with_detail(d)).unwrap();
        let n = corner_normals(&sm, 0);
        if i == 0 {
            for (x, y) in n.iter().zip(&pn) {
                assert!(x.sub(*y).length() < 1e-12, "at detail 0.5 the normals are the plain ones");
            }
        }
        if let Some(p) = prev.as_ref() {
            steps.push(n.iter().zip(p).map(|(x, y)| x.sub(*y).length()).fold(0.0, f64::max));
        }
        prev = Some(n);
    }
    for (x, y) in prev.unwrap().iter().zip(&wn) {
        assert!(x.sub(*y).length() < 1e-12, "at detail 1 the normals are the weighted ones");
    }
    let max = steps.iter().cloned().fold(0.0, f64::max);
    let min = steps.iter().cloned().fold(f64::INFINITY, f64::min);
    assert!(max > 0.0, "detail 0.5 to 1 must change the bevel's normals");
    assert!(max <= 3.0 * min + 1e-9, "a step of {max} against {min}: the blend jumps");
    // Below 0.5 nothing changes.
    let (low, _) = a.build_scene_mesh_for_look(&look_with_detail(0.25)).unwrap();
    assert!(!low.meshes[0].is_smooth);
}

#[test]
fn pipeline_dials_never_takes_the_old_pipeline_even_at_a_preset() {
    for name in ["flat", "toon", "painted", "realistic"] {
        let auto = LookConfig::from_json_str(&format!("{{\"preset\": \"{name}\"}}")).unwrap();
        assert!(auto.exact_legacy.is_some(), "{name}: exact preset builds as style=");
        let dials =
            LookConfig::from_json_str(&format!("{{\"preset\": \"{name}\", \"pipeline\": \"dials\"}}")).unwrap();
        assert!(dials.exact_legacy.is_none(), "{name}: pipeline=dials stays on the dial pipeline");
        assert_eq!(dials.to_report().pipeline.as_deref(), Some("dials"));
        let back = LookConfig::from_json_str(&dials.to_json_string().unwrap()).unwrap();
        assert!(back.dials_pipeline && back.exact_legacy.is_none(), "{name}: JSON keeps it");
        let mut turned = back.clone();
        turned.set_dial("outline", 0.2).unwrap();
        turned.set_dial("outline", auto.outline).unwrap();
        assert!(turned.exact_legacy.is_none());
    }
    assert!(LookConfig::from_json_str("{\"preset\": \"toon\", \"pipeline\": \"legacy\"}").is_err());
}

// ---- Round 4: slice 28's occlusion rule and per-triangle data in the dial pipeline ----

fn bone(name: &str, h: (f64, f64, f64), t: (f64, f64, f64), parent: Option<&str>) -> crate::rig::Bone {
    crate::rig::Bone::new(
        name.into(),
        crate::math::Vec3::new(h.0, h.1, h.2),
        crate::math::Vec3::new(t.0, t.1, t.2),
        parent.map(|p| p.to_string()),
    )
    .unwrap()
}

/// A hip and a spine, and a loft body skinned across both (a blended skin).
fn skinned_figure() -> (crate::rig::Skeleton, Part) {
    use crate::math::Vec3;
    use crate::rig::{Section, Skeleton};
    let hip = bone("hip", (0.0, 0.5, 0.0), (0.0, 0.9, 0.0), None);
    let spine = bone("spine", (0.0, 0.9, 0.0), (0.0, 1.3, 0.0), Some("hip"));
    let skel = Skeleton::new("rig".into(), vec![hip.clone(), spine], Some(hip)).unwrap();
    let body = Part::new_loft(
        &[
            Section::new(Vec3::new(0.0, 0.1, 0.0), 0.2, 0.2, 1.0).unwrap(),
            Section::new(Vec3::new(0.0, 0.9, 0.0), 0.3, 0.25, 1.0).unwrap(),
            Section::new(Vec3::new(0.0, 1.3, 0.0), 0.2, 0.2, 1.0).unwrap(),
        ],
        16,
        Color::parse("#c8b89a").unwrap(),
        true,
        Some("body".into()),
    )
    .unwrap()
    .skin(vec!["hip".into(), "spine".into()], 0.1)
    .unwrap();
    (skel, body)
}

/// Slice 28's test scene (`tests_slice28::floor_ao`), baked through the dial pipeline's mask
/// cache: mean occlusion over the floor's upward texels (1 = open sky).
fn look_floor_ao(look: &LookConfig, figure_skinned: bool, onto_static: bool, with_figure: bool) -> f64 {
    use crate::math::{Anchor, Vec3};
    let grey = Color::parse("#777777").unwrap();
    let floor = Part::new_box(1.2, 0.05, 1.2, grey.clone(), None, Some("floor".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let mut nodes = vec![SceneNode::Part(floor)];
    if with_figure {
        let foot = Part::new_box(0.5, 0.1, 0.5, grey, None, Some("foot".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.05, 0.0));
        if figure_skinned {
            let (skel, body) = skinned_figure();
            nodes.push(SceneNode::Skeleton(skel));
            nodes.push(SceneNode::Part(body));
            nodes.push(SceneNode::Part(foot.on_bone("hip".into()).unwrap()));
        } else {
            nodes.push(SceneNode::Part(foot));
        }
    }
    let asset = Asset::new("ao".into(), nodes, None, None)
        .unwrap()
        .with_bake_onto_static(onto_static);
    let (scene, _) = asset.build_scene_mesh_for_look(look).unwrap();
    let (masks, _) = crate::look_bake::get_or_bake_look_masks(&scene, 256, 4, 0.003, 0).unwrap();
    let floor_idx = scene.meshes.iter().position(|m| m.name == "floor").unwrap() as u32;
    let (mut sum, mut n) = (0.0_f64, 0usize);
    for (i, t) in masks.gbuf.iter().enumerate() {
        if t.chart_id >= 0 && t.mesh_idx == floor_idx {
            let tri = &scene.meshes[floor_idx as usize].triangles[t.tri_idx as usize];
            if tri.normal.y > 0.9 {
                sum += masks.mask_ao[i] as f64;
                n += 1;
            }
        }
    }
    sum / n as f64
}

#[test]
fn dial_pipeline_bakes_no_occlusion_from_moving_parts_onto_static_parts() {
    // Slice 28's rule as the presets have it, on the dial pipeline: at the realistic and painted
    // dial points, and with `simplify` past its switch (the toon geometry path).
    let mut simplified = LookConfig::from_json_str("{\"preset\": \"painted\", \"pipeline\": \"dials\"}").unwrap();
    simplified.set_dial("simplify", 0.7).unwrap();
    let looks = [
        LookConfig::from_json_str("{\"preset\": \"realistic\", \"pipeline\": \"dials\"}").unwrap(),
        LookConfig::from_json_str("{\"preset\": \"painted\", \"pipeline\": \"dials\"}").unwrap(),
        simplified,
    ];
    for look in &looks {
        let bare = look_floor_ao(look, false, false, false);
        let rigid = look_floor_ao(look, false, false, true);
        let skinned = look_floor_ao(look, true, false, true);
        let skinned_on = look_floor_ao(look, true, true, true);
        let tag = format!("{} simplify {}", look.preset, look.simplify);
        assert!(rigid < bare - 0.01, "{tag}: a static block occludes: {rigid} vs {bare}");
        assert!((skinned - bare).abs() < 1e-6, "{tag}: moving parts leave the floor alone: {skinned} vs {bare}");
        assert!(skinned_on < bare - 0.01, "{tag}: bake_onto_static=True occludes: {skinned_on} vs {bare}");
    }
}

#[test]
fn simplify_keeps_skins_morphs_and_bindings_matched_to_their_triangles() {
    use crate::math::{Anchor, Vec3};
    let grey = Color::parse("#808080").unwrap();
    let (skel, body) = skinned_figure();
    // A smooth tube carried rigidly by one bone, a body blended over two bones and a morphing
    // drum: all reduced, their per-triangle data following their triangles.
    let arm = Part::new_cylinder(0.05, 0.5, 32, vec![grey.clone()], None, Some("arm".into()))
        .unwrap()
        .smooth(60.0)
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.4, 0.9, 0.0))
        .on_bone("spine".into())
        .unwrap();
    let drum = Part::new_cylinder(0.2, 0.3, 32, vec![grey], None, Some("drum".into()))
        .unwrap()
        .smooth(60.0)
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.6, 0.0, 0.0))
        .morph_with_scale("swell".into(), [1.2, 1.0, 1.2], Anchor::parse("bottom").unwrap())
        .unwrap();
    let asset = Asset::new(
        "s".into(),
        vec![SceneNode::Skeleton(skel), SceneNode::Part(body), SceneNode::Part(arm), SceneNode::Part(drum)],
        None,
        None,
    )
    .unwrap();
    let mut plain = LookConfig::from_json_str("{\"preset\": \"painted\", \"pipeline\": \"dials\"}").unwrap();
    plain.set_dial("simplify", 0.0).unwrap();
    let mut thin = plain.clone();
    thin.set_dial("simplify", 0.45).unwrap();
    let (full, _) = asset.build_scene_mesh_for_look(&plain).unwrap();
    let (reduced, _) = asset.build_scene_mesh_for_look(&thin).unwrap();
    let count = |sm: &crate::scene::SceneMesh, name: &str| {
        sm.meshes.iter().find(|m| m.name == name).unwrap().triangles.len()
    };
    for name in ["arm", "body", "drum"] {
        assert!(count(&reduced, name) < count(&full, name), "{name} is reduced");
    }
    let key = |p: Vec3| ((p.x * 1e5).round() as i64, (p.y * 1e5).round() as i64, (p.z * 1e5).round() as i64);
    for sm in [&reduced, &asset.build_moved_scene_mesh_for_look(&thin).unwrap()] {
        for pm in &sm.meshes {
            // Corners that meet carry the same weights and deltas, so no crack opens when the
            // part bends or morphs.
            let mut seen: std::collections::HashMap<(i64, i64, i64), (usize, usize)> = Default::default();
            for (ti, tri) in pm.triangles.iter().enumerate() {
                for k in 0..3 {
                    let (t0, k0) = *seen.entry(key(tri.v[k])).or_insert((ti, k));
                    if let Some(sd) = pm.skin_data.as_ref() {
                        assert_eq!(sd.tri_joints[ti][k], sd.tri_joints[t0][k0], "{}: joints meet", pm.name);
                        assert_eq!(sd.tri_weights[ti][k], sd.tri_weights[t0][k0], "{}: weights meet", pm.name);
                    }
                    for mt in &pm.morph_targets {
                        assert_eq!(mt.tri_pos_deltas[ti][k], mt.tri_pos_deltas[t0][k0], "{}: deltas meet", pm.name);
                    }
                }
            }
            if let Some(sd) = pm.skin_data.as_ref() {
                assert_eq!(sd.tri_joints.len(), pm.triangles.len(), "{}: joints per triangle", pm.name);
                assert_eq!(sd.tri_weights.len(), pm.triangles.len(), "{}: weights per triangle", pm.name);
                for w in sd.tri_weights.iter().flatten() {
                    assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-4, "{}: weights sum to 1", pm.name);
                }
            }
            for mt in &pm.morph_targets {
                assert_eq!(mt.tri_pos_deltas.len(), pm.triangles.len(), "{}: morph deltas", pm.name);
                assert_eq!(mt.tri_norm_deltas.len(), pm.triangles.len(), "{}: normal deltas", pm.name);
            }
        }
    }
    // The drum swells 1.2 times about its axis (x -0.6, z 0): each corner's delta is that of
    // a corner near it, so within a step of the true 0.2 x its distance from the axis.
    let drum = reduced.meshes.iter().find(|m| m.name == "drum").unwrap();
    let swell = &drum.morph_targets[0];
    for (tri, d) in drum.triangles.iter().zip(swell.tri_pos_deltas.iter()) {
        for k in 0..3 {
            let want = Vec3::new(0.2 * (tri.v[k].x + 0.6), 0.0, 0.2 * tri.v[k].z);
            assert!(d[k].sub(want).length() < 0.01, "drum delta {:?} vs {:?} at {:?}", d[k], want, tri.v[k]);
        }
    }
}
