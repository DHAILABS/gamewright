//! Slice 60: morph targets pair point for point by polygon vertex (no diagonal flips or
//! degenerate-triangle shifts on cages, `subdivide_smooth`, `remesh`, box cages, copies, mirrors,
//! transforms, or scales).

use std::collections::BTreeMap;

use crate::curves::DetailLevel;
use crate::math::{Color, Direction, Vec3};
use crate::morph::evaluate_scene_morphs;
use crate::part_scale::scale_part;
use crate::remesh::remesh_part;
use crate::scene::{Asset, Part, PartMesh, Primitive, SceneNode};
use crate::subdiv::{build_box_cage, build_custom_cage, subdivide_smooth_part, PolyCage};

fn grey() -> Color {
    Color::parse("#8a8a8a").unwrap()
}

fn cage_ref(part: &Part) -> &PolyCage {
    match &part.primitive {
        Primitive::Cage(c) => c,
        _ => panic!("expected Primitive::Cage"),
    }
}

/// Assert every corner of every triangle in `pm` for morph `morph_name` equals `expected_vert(v_idx)`
/// to within `1e-9` metres, where `v_idx` is the base polygon vertex index for that corner.
fn assert_morph_pairs_exact(
    pm: &PartMesh,
    morph_name: &str,
    tri_verts: &[[usize; 3]],
    expected_base: &[Vec3],
    expected_target: &[Vec3],
) {
    let mt = pm
        .morph_targets
        .iter()
        .find(|m| m.name == morph_name)
        .unwrap_or_else(|| panic!("missing morph target {morph_name:?}"));
    assert_eq!(pm.triangles.len(), tri_verts.len());
    assert_eq!(mt.tri_pos_deltas.len(), pm.triangles.len());
    assert_eq!(mt.tri_norm_deltas.len(), pm.triangles.len());
    for (ti, (tri, &vs)) in pm.triangles.iter().zip(tri_verts.iter()).enumerate() {
        for k in 0..3 {
            let vi = vs[k];
            let base_err = tri.v[k].sub(expected_base[vi]).length();
            assert!(
                base_err < 1e-9,
                "morph {morph_name:?} tri {ti} corner {k} (vert {vi}): base mismatch {base_err}"
            );
            let morphed = tri.v[k].add(mt.tri_pos_deltas[ti][k]);
            let tgt_err = morphed.sub(expected_target[vi]).length();
            assert!(
                tgt_err < 1e-9,
                "morph {morph_name:?} tri {ti} corner {k} (vert {vi}): target mismatch {tgt_err} (got {:?}, expected {:?})",
                morphed,
                expected_target[vi]
            );
            let dn = mt.tri_norm_deltas[ti][k];
            assert!(
                dn.x.is_finite() && dn.y.is_finite() && dn.z.is_finite(),
                "morph {morph_name:?} tri {ti} corner {k}: non-finite normal delta {:?}",
                dn
            );
        }
    }
}

/// Standard 8-vertex, 6-quad closed box topology (outward CCW faces).
fn cube_faces() -> Vec<Vec<usize>> {
    vec![
        vec![0, 1, 2, 3], // front (+Z)
        vec![5, 4, 7, 6], // back (-Z)
        vec![1, 5, 6, 2], // right (+X)
        vec![4, 0, 3, 7], // left (-X)
        vec![3, 2, 6, 7], // top (+Y)
        vec![4, 5, 1, 0], // bottom (-Y)
    ]
}

fn skewed_cube_verts(shear_x: f64, shear_z: f64) -> Vec<Vec3> {
    vec![
        Vec3::new(-0.5 - shear_x, 0.0, 0.5 + shear_z),  // 0: front-left-bottom
        Vec3::new(0.5 - shear_x, 0.0, 0.5 - shear_z),   // 1: front-right-bottom
        Vec3::new(0.5 + shear_x, 1.0, 0.5 - shear_z),   // 2: front-right-top
        Vec3::new(-0.5 + shear_x, 1.0, 0.5 + shear_z),  // 3: front-left-top
        Vec3::new(-0.5 - shear_x, 0.0, -0.5 + shear_z), // 4: back-left-bottom
        Vec3::new(0.5 - shear_x, 0.0, -0.5 - shear_z),  // 5: back-right-bottom
        Vec3::new(0.5 + shear_x, 1.0, -0.5 - shear_z),  // 6: back-right-top
        Vec3::new(-0.5 + shear_x, 1.0, -0.5 + shear_z), // 7: back-left-top
    ]
}

#[test]
fn cage_morph_diagonal_flip_pairs_exact_polygon_vertices() {
    let faces = cube_faces();
    let base_verts = skewed_cube_verts(-0.35, -0.25);
    let target_verts = skewed_cube_verts(0.35, 0.25);

    let base = build_custom_cage(base_verts.clone(), faces.clone(), grey(), None, Some("c".into()))
        .unwrap();
    let target =
        build_custom_cage(target_verts.clone(), faces, grey(), None, Some("c_t".into())).unwrap();

    // Confirm the bug scenario is actually triggered: independent triangulation flips diagonals!
    let base_tv = cage_ref(&base).tri_verts.clone();
    let target_tv = cage_ref(&target).tri_verts.clone();
    assert_ne!(
        base_tv, target_tv,
        "test setup must flip at least one quad diagonal between base and target"
    );

    let morphed = base.morph_with_part("flip".into(), target).unwrap();
    let pm = morphed.build_mesh("c".into(), "c".into());
    assert_morph_pairs_exact(&pm, "flip", &base_tv, &base_verts, &target_verts);

    // Check intermediate evaluation at weight 0.5 lands on exact midpoint of each polygon vertex.
    let asset = Asset::new("t".into(), vec![SceneNode::Part(morphed)], None, None).unwrap();
    let scene = asset.build_scene_mesh();
    let mut w = BTreeMap::new();
    w.insert("flip".to_string(), 0.5);
    let half = evaluate_scene_morphs(&scene, &w);
    let half_pm = &half.meshes[0];
    for (ti, (tri, &vs)) in half_pm.triangles.iter().zip(base_tv.iter()).enumerate() {
        for k in 0..3 {
            let vi = vs[k];
            let expected = base_verts[vi].add(target_verts[vi]).scale(0.5);
            let err = tri.v[k].sub(expected).length();
            assert!(err < 1e-9, "half-weight tri {ti} corner {k}: err={err}");
        }
    }
}

#[test]
fn cage_morph_degenerate_triangle_in_one_shape_only() {
    let faces = cube_faces();
    let normal_verts = skewed_cube_verts(-0.2, 0.1);
    // Collapse vertex 2 onto vertex 1 so one triangle on the front and right quads has zero area.
    let mut collapsed_verts = skewed_cube_verts(0.25, -0.15);
    collapsed_verts[2] = collapsed_verts[1];

    // Case 1: degenerate triangle in target only.
    let base = build_custom_cage(
        normal_verts.clone(),
        faces.clone(),
        grey(),
        None,
        Some("base".into()),
    )
    .unwrap();
    let target = build_custom_cage(
        collapsed_verts.clone(),
        faces.clone(),
        grey(),
        None,
        Some("collapsed".into()),
    )
    .unwrap();
    assert!(
        cage_ref(&target).triangles.len() < cage_ref(&base).triangles.len(),
        "independent triangulation of collapsed target must drop at least one degenerate triangle"
    );
    let base_tv = cage_ref(&base).tri_verts.clone();
    let morphed = base.morph_with_part("collapse".into(), target).unwrap();
    let pm = morphed.build_mesh("base".into(), "base".into());
    assert_morph_pairs_exact(&pm, "collapse", &base_tv, &normal_verts, &collapsed_verts);

    // Case 2: degenerate triangle in base only (base's own kept-triangle set must not change).
    let base_deg = build_custom_cage(
        collapsed_verts.clone(),
        faces.clone(),
        grey(),
        None,
        Some("deg_base".into()),
    )
    .unwrap();
    let target_open = build_custom_cage(
        normal_verts.clone(),
        faces,
        grey(),
        None,
        Some("open_tgt".into()),
    )
    .unwrap();
    let base_deg_tv = cage_ref(&base_deg).tri_verts.clone();
    let base_deg_tri_count = cage_ref(&base_deg).triangles.len();
    assert!(base_deg_tri_count < cage_ref(&target_open).triangles.len());
    let morphed2 = base_deg
        .morph_with_part("expand".into(), target_open)
        .unwrap();
    let pm2 = morphed2.build_mesh("deg_base".into(), "deg_base".into());
    assert_eq!(pm2.triangles.len(), base_deg_tri_count);
    assert_morph_pairs_exact(
        &pm2,
        "expand",
        &base_deg_tv,
        &collapsed_verts,
        &normal_verts,
    );
}

/// Build a closed multi-ring sculpted cage (8 rings x 12 columns + top/bottom caps) with
/// non-trivial curvature so Catmull-Clark level 2 produces ~1,500+ quads and ~3,000+ triangles.
fn sculpted_body_cage(
    radial_twist: f64,
    bulge_x: f64,
    bulge_z: f64,
    wave_y: f64,
) -> (Vec<Vec3>, Vec<Vec<usize>>) {
    let rings = 8_usize;
    let cols = 12_usize;
    let mut verts = Vec::with_capacity(rings * cols + 2);
    for r in 0..rings {
        let t = (r as f64) / ((rings - 1) as f64); // 0..1
        let y = t * 1.6;
        let profile = 0.25 + 0.20 * (std::f64::consts::PI * t).sin();
        for c in 0..cols {
            let base_ang = 2.0 * std::f64::consts::PI * (c as f64) / (cols as f64);
            let ang = base_ang + radial_twist * (t - 0.5) + 0.12 * (2.0 * base_ang).sin();
            let rx = profile * (1.0 + bulge_x * (std::f64::consts::PI * t).sin());
            let rz = profile * (1.0 + bulge_z * (2.0 * std::f64::consts::PI * t).cos());
            let dy = wave_y * (base_ang * 2.0).cos() * (std::f64::consts::PI * t).sin();
            verts.push(Vec3::new(rx * ang.cos(), y + dy, rz * ang.sin()));
        }
    }
    let bot_idx = verts.len();
    verts.push(Vec3::new(0.0, -0.05, 0.0));
    let top_idx = verts.len();
    verts.push(Vec3::new(0.0, 1.65, 0.0));

    let mut faces = Vec::with_capacity((rings - 1) * cols + 2 * cols);
    for r in 0..(rings - 1) {
        for c in 0..cols {
            let c1 = (c + 1) % cols;
            let a = r * cols + c;
            let b = r * cols + c1;
            let d = (r + 1) * cols + c1;
            let e = (r + 1) * cols + c;
            // Outward CCW around +Y: +angle is from +X toward +Z, so a->e->d->b points outward.
            faces.push(vec![a, e, d, b]);
        }
    }
    for c in 0..cols {
        let c1 = (c + 1) % cols;
        // Bottom cap (-Y)
        faces.push(vec![bot_idx, c, c1]);
        // Top cap (+Y)
        let tr = (rings - 1) * cols;
        faces.push(vec![top_idx, tr + c1, tr + c]);
    }
    (verts, faces)
}

#[test]
fn subdivide_smooth_level2_pairs_100pct_and_two_morph_blend_equals_sum() {
    let (v_base, faces) = sculpted_body_cage(-0.35, 0.0, 0.0, -0.04);
    let (v_a, _) = sculpted_body_cage(0.40, 0.35, -0.18, 0.07);
    let (v_b, _) = sculpted_body_cage(0.15, -0.22, 0.32, -0.09);

    let c_base = build_custom_cage(v_base, faces.clone(), grey(), None, Some("body".into()))
        .unwrap();
    let c_a = build_custom_cage(v_a, faces.clone(), grey(), None, Some("body_a".into())).unwrap();
    let c_b = build_custom_cage(v_b, faces, grey(), None, Some("body_b".into())).unwrap();

    let s_base = subdivide_smooth_part(&c_base, 2, &[], 40.0).unwrap();
    let s_a = subdivide_smooth_part(&c_a, 2, &[], 40.0).unwrap();
    let s_b = subdivide_smooth_part(&c_b, 2, &[], 40.0).unwrap();

    let base_tv = cage_ref(&s_base).tri_verts.clone();
    let base_poly_verts = cage_ref(&s_base).poly.verts.clone();
    let a_poly_verts = cage_ref(&s_a).poly.verts.clone();
    let b_poly_verts = cage_ref(&s_b).poly.verts.clone();

    // Confirm that without our fix, independent triangulation would have flipped many diagonals!
    let flipped_a = base_tv
        .iter()
        .zip(cage_ref(&s_a).tri_verts.iter())
        .filter(|(x, y)| x != y)
        .count();
    let flipped_b = base_tv
        .iter()
        .zip(cage_ref(&s_b).tri_verts.iter())
        .filter(|(x, y)| x != y)
        .count();
    assert!(
        flipped_a > 50 && flipped_b > 50,
        "expected substantial diagonal flips on level-2 subdiv (got flipped_a={flipped_a}, flipped_b={flipped_b})"
    );

    let morphed = s_base
        .morph_with_part("wide".into(), s_a)
        .unwrap()
        .morph_with_part("tall".into(), s_b)
        .unwrap();
    let pm = morphed.build_mesh("body".into(), "body".into());

    assert_morph_pairs_exact(&pm, "wide", &base_tv, &base_poly_verts, &a_poly_verts);
    assert_morph_pairs_exact(&pm, "tall", &base_tv, &base_poly_verts, &b_poly_verts);

    // Blend two morphs simultaneously and verify exact per-point linear sum.
    let asset = Asset::new("subdiv_blend".into(), vec![SceneNode::Part(morphed)], None, None)
        .unwrap();
    let scene = asset.build_scene_mesh();
    let wa = 0.42;
    let wb = 0.63;
    let mut weights = BTreeMap::new();
    weights.insert("wide".to_string(), wa);
    weights.insert("tall".to_string(), wb);
    let blended = evaluate_scene_morphs(&scene, &weights);
    let bpm = &blended.meshes[0];
    assert_eq!(bpm.triangles.len(), base_tv.len());

    for (ti, (tri, &vs)) in bpm.triangles.iter().zip(base_tv.iter()).enumerate() {
        for k in 0..3 {
            let vi = vs[k];
            let p0 = base_poly_verts[vi];
            let da = a_poly_verts[vi].sub(p0);
            let db = b_poly_verts[vi].sub(p0);
            let expected = p0.add(da.scale(wa)).add(db.scale(wb));
            let err = tri.v[k].sub(expected).length();
            assert!(
                err < 1e-9,
                "blended tri {ti} corner {k} (vert {vi}): err={err}"
            );
        }
    }
}

#[test]
fn box_cage_remesh_copies_mirrors_transforms_and_scale_pair_exact() {
    // 1. Box cages with diagonal-flipping taper / dimensions
    let b0 = build_box_cage(
        0.6,
        1.2,
        0.8,
        (2, 2, 2),
        Some((0.7, 1.3)),
        grey(),
        None,
        Some("boxc".into()),
    )
    .unwrap();
    let b1 = build_box_cage(
        1.3,
        0.7,
        1.1,
        (2, 2, 2),
        Some((1.4, 0.6)),
        grey(),
        None,
        Some("boxc_t".into()),
    )
    .unwrap();
    let b0_tv = cage_ref(&b0).tri_verts.clone();
    let b0_verts = cage_ref(&b0).poly.verts.clone();
    let b1_verts = cage_ref(&b1).poly.verts.clone();
    let bm = b0.morph_with_part("stretch".into(), b1).unwrap();
    let bpm = bm.build_mesh("boxc".into(), "boxc".into());
    assert_morph_pairs_exact(&bpm, "stretch", &b0_tv, &b0_verts, &b1_verts);

    // 2. Copy, translate + rotate, mirror (both before and after .morph), and scale
    let faces = cube_faces();
    let v0 = skewed_cube_verts(-0.35, -0.25);
    let v1 = skewed_cube_verts(0.35, 0.25);
    let c0 = build_custom_cage(v0.clone(), faces.clone(), grey(), None, Some("c".into())).unwrap();
    let c1 = build_custom_cage(v1.clone(), faces, grey(), None, Some("c_t".into())).unwrap();
    let c0_tv = cage_ref(&c0).tri_verts.clone();
    let morphed = c0.morph_with_part("flip".into(), c1.clone()).unwrap();

    // 2a. Copy (`with_suffix`)
    let copied = morphed.with_suffix(2);
    let copied_pm = copied.build_mesh("c_2".into(), "c_2".into());
    assert_morph_pairs_exact(&copied_pm, "flip", &c0_tv, &v0, &v1);

    // 2b. Translate + rotate AFTER morph
    let delta = Vec3::new(1.2, -0.4, 0.8);
    let axis = Vec3::new(0.0, 1.0, 0.0);
    let pivot = Vec3::new(0.1, 0.2, -0.3);
    let xformed = morphed.rotate_around(axis, 41.0, pivot).translate(delta);
    let xf = xformed.transform;
    let v0_xf: Vec<Vec3> = v0.iter().map(|&p| xf.transform_point(p)).collect();
    let v1_xf: Vec<Vec3> = v1.iter().map(|&p| xf.transform_point(p)).collect();
    let xformed_pm = xformed.build_mesh("c".into(), "c".into());
    assert_morph_pairs_exact(&xformed_pm, "flip", &c0_tv, &v0_xf, &v1_xf);

    // 2c. Translate + rotate BEFORE morph
    let c0_pre = c0.rotate_around(axis, 41.0, pivot).translate(delta);
    let c1_pre = c1.rotate_around(axis, 41.0, pivot).translate(delta);
    let morphed_pre = c0_pre.morph_with_part("flip".into(), c1_pre).unwrap();
    let pre_pm = morphed_pre.build_mesh("c".into(), "c".into());
    assert_morph_pairs_exact(&pre_pm, "flip", &c0_tv, &v0_xf, &v1_xf);

    // 2d. Mirror AFTER morph (reflection swaps triangle corners 1 <-> 2)
    let mirrored_after = morphed
        .mirrored(Direction::Left, Vec3::new(0.25, 0.0, 0.0), None)
        .unwrap();
    let mxf = mirrored_after.transform;
    let v0_mir: Vec<Vec3> = v0.iter().map(|&p| mxf.transform_point(p)).collect();
    let v1_mir: Vec<Vec3> = v1.iter().map(|&p| mxf.transform_point(p)).collect();
    let tv_mir: Vec<[usize; 3]> = c0_tv.iter().map(|&[a, b, c]| [a, c, b]).collect();
    let mir_after_pm = mirrored_after.build_mesh("c".into(), "c".into());
    assert_morph_pairs_exact(&mir_after_pm, "flip", &tv_mir, &v0_mir, &v1_mir);

    // 2e. Mirror BEFORE morph
    let c0_mir = c0
        .mirrored(Direction::Left, Vec3::new(0.25, 0.0, 0.0), None)
        .unwrap();
    let c1_mir = c1
        .mirrored(Direction::Left, Vec3::new(0.25, 0.0, 0.0), None)
        .unwrap();
    let mirrored_before = c0_mir.morph_with_part("flip".into(), c1_mir).unwrap();
    let mir_before_pm = mirrored_before.build_mesh("c".into(), "c".into());
    assert_morph_pairs_exact(&mir_before_pm, "flip", &tv_mir, &v0_mir, &v1_mir);

    // 2f. Scale AFTER morph (both default build and `detail = High` replay)
    let sc_factors = Vec3::new(1.4, 0.75, 1.25);
    let sc_pivot = Vec3::new(0.0, 0.5, 0.0);
    let scaled = scale_part(&morphed, sc_factors, Some(sc_pivot)).unwrap();
    let v0_sc: Vec<Vec3> = v0
        .iter()
        .map(|&p| crate::part_scale::scale_point(p, sc_factors, sc_pivot))
        .collect();
    let v1_sc: Vec<Vec3> = v1
        .iter()
        .map(|&p| crate::part_scale::scale_point(p, sc_factors, sc_pivot))
        .collect();
    let sc_pm = scaled.build_mesh("c".into(), "c".into());
    assert_morph_pairs_exact(&sc_pm, "flip", &c0_tv, &v0_sc, &v1_sc);

    let sc_asset = Asset::new("sc".into(), vec![SceneNode::Part(scaled)], None, None)
        .unwrap()
        .with_detail(DetailLevel::High);
    let sc_scene = sc_asset.build_scene_mesh();
    assert_morph_pairs_exact(&sc_scene.meshes[0], "flip", &c0_tv, &v0_sc, &v1_sc);

    // 3. Remesh + deformer (EditMesh ear-clipping vs remesh best-diagonal triangulation)
    let raw_box = Part::new_box(0.8, 1.0, 0.7, grey(), None, Some("rem".into())).unwrap();
    let rem = remesh_part(&raw_box, 120, false, 45.0).unwrap();
    let rem_deformed =
        crate::deform::inflate(&rem, 0.08, None, 0.0, crate::deform::Falloff::Smooth).unwrap();
    let rem_tv = cage_ref(&rem).tri_verts.clone();
    let rem_v0 = cage_ref(&rem).poly.verts.clone();
    let rem_v1 = cage_ref(&rem_deformed).poly.verts.clone();
    let rem_morphed = rem.morph_with_part("puff".into(), rem_deformed).unwrap();
    let rem_pm = rem_morphed.build_mesh("rem".into(), "rem".into());
    assert_morph_pairs_exact(&rem_pm, "puff", &rem_tv, &rem_v0, &rem_v1);
}

#[test]
fn cage_morph_layout_mismatch_reports_error_with_guidance() {
    let faces = cube_faces();
    let v0 = skewed_cube_verts(-0.2, 0.1);
    let c0 = build_custom_cage(v0.clone(), faces.clone(), grey(), None, Some("c".into())).unwrap();

    // 1. Different face/vertex count
    let b_other = build_box_cage(1.0, 1.0, 1.0, (2, 1, 1), None, grey(), None, None).unwrap();
    let err_counts = c0.morph_with_part("bad".into(), b_other).unwrap_err();
    assert!(
        err_counts.contains("vertices") && err_counts.contains("faces"),
        "expected vertex/face count error, got: {err_counts}"
    );
    assert!(
        err_counts.contains("same faces") || err_counts.contains("deform a copy"),
        "expected actionable guidance, got: {err_counts}"
    );

    // 2. Same vertex count & face count (and same triangle count), but face 0 rotated/different
    let mut bad_faces = faces.clone();
    bad_faces[0] = vec![1, 2, 3, 0];
    let c_perm = build_custom_cage(v0.clone(), bad_faces, grey(), None, None).unwrap();
    let err_face = c0.morph_with_part("perm".into(), c_perm).unwrap_err();
    assert!(
        err_face.contains("face 0"),
        "expected face index in error, got: {err_face}"
    );
    assert!(
        err_face.contains("same faces") || err_face.contains("deform a copy"),
        "expected actionable guidance, got: {err_face}"
    );

    // 3. One mirrored and the other not (opposite world-space winding)
    let c_mir = c0.mirrored(Direction::Left, Vec3::ZERO, None).unwrap();
    let err_mir = c0.morph_with_part("mir".into(), c_mir).unwrap_err();
    assert!(
        err_mir.contains("face 0") && err_mir.contains("winding"),
        "expected winding mismatch error, got: {err_mir}"
    );

    // 4. Non-cage triangle-count mismatch keeps triangle message and tells what to do
    let bx = Part::new_box(1.0, 1.0, 1.0, grey(), None, Some("bx".into())).unwrap();
    let cyl = Part::new_cylinder(0.5, 1.0, 12, vec![grey()], None, Some("cyl".into())).unwrap();
    let err_tri = bx.morph_with_part("mismatch".into(), cyl).unwrap_err();
    assert!(
        err_tri.contains("triangles, expected"),
        "expected triangle-count error, got: {err_tri}"
    );
    assert!(
        err_tri.contains("deform a copy") || err_tri.contains("same faces"),
        "expected actionable guidance, got: {err_tri}"
    );
}

fn bone(n: &str, h: (f64, f64, f64), t: (f64, f64, f64), p: Option<&str>) -> crate::rig::Bone {
    crate::rig::Bone::new(
        n.into(),
        Vec3::new(h.0, h.1, h.2),
        Vec3::new(t.0, t.1, t.2),
        p.map(Into::into),
    )
    .unwrap()
}

/// Humanoid skeleton with A-pose shoulders, arms, spine, and legs (same layout as reference).
fn humanoid_skel_part_b() -> crate::rig::Skeleton {
    crate::rig::Skeleton::new(
        "h".into(),
        vec![
            bone("Root", (0.0, 0.0, 0.0), (0.0, 0.0, 0.1), None),
            bone("Hips", (0.0, 0.94, 0.0), (0.0, 1.01, 0.0), Some("Root")),
            bone("Spine", (0.0, 1.01, 0.0), (0.0, 1.16, 0.0), Some("Hips")),
            bone("Chest", (0.0, 1.16, 0.0), (0.0, 1.31, 0.0), Some("Spine")),
            bone("UpperChest", (0.0, 1.31, 0.0), (0.0, 1.50, 0.0), Some("Chest")),
            bone("LeftShoulder", (0.03, 1.40, 0.0), (0.19, 1.40, 0.0), Some("UpperChest")),
            bone("LeftUpperArm", (0.19, 1.40, 0.0), (0.36, 1.21, 0.0), Some("LeftShoulder")),
            bone("LeftLowerArm", (0.36, 1.21, 0.0), (0.49, 1.08, 0.12), Some("LeftUpperArm")),
            bone("RightShoulder", (-0.03, 1.40, 0.0), (-0.19, 1.40, 0.0), Some("UpperChest")),
            bone("RightUpperArm", (-0.19, 1.40, 0.0), (-0.36, 1.21, 0.0), Some("RightShoulder")),
            bone("RightLowerArm", (-0.36, 1.21, 0.0), (-0.49, 1.08, 0.12), Some("RightUpperArm")),
            bone("LeftUpperLeg", (0.11, 0.93, 0.0), (0.15, 0.51, 0.02), Some("Hips")),
            bone("LeftLowerLeg", (0.15, 0.51, 0.02), (0.19, 0.07, 0.0), Some("LeftUpperLeg")),
            bone("RightUpperLeg", (-0.11, 0.93, 0.0), (-0.15, 0.51, 0.02), Some("Hips")),
            bone("RightLowerLeg", (-0.15, 0.51, 0.02), (-0.19, 0.07, 0.0), Some("RightUpperLeg")),
        ],
        None,
    )
    .unwrap()
}

fn humanoid_blob_part() -> Part {
    use crate::blob::{build_blob_part, BlobParams, BlobShape};

    let shapes = vec![
        BlobShape::capsule_segment(
            Vec3::new(0.0, 0.92, 0.0),
            Vec3::new(0.0, 1.42, 0.0),
            0.145,
            Some(0.155),
            None,
            None,
        )
        .unwrap(),
        BlobShape::capsule_segment(
            Vec3::new(0.11, 0.93, 0.0),
            Vec3::new(0.15, 0.51, 0.02),
            0.085,
            Some(0.060),
            None,
            None,
        )
        .unwrap(),
        BlobShape::capsule_segment(
            Vec3::new(-0.11, 0.93, 0.0),
            Vec3::new(-0.15, 0.51, 0.02),
            0.085,
            Some(0.060),
            None,
            None,
        )
        .unwrap(),
        BlobShape::capsule_segment(
            Vec3::new(0.16, 1.38, 0.0),
            Vec3::new(0.36, 1.21, 0.0),
            0.055,
            Some(0.045),
            None,
            None,
        )
        .unwrap(),
        BlobShape::capsule_segment(
            Vec3::new(-0.16, 1.38, 0.0),
            Vec3::new(-0.36, 1.21, 0.0),
            0.055,
            Some(0.045),
            None,
            None,
        )
        .unwrap(),
    ];
    build_blob_part(
        BlobParams {
            shapes,
            minus: Vec::new(),
            intersect: Vec::new(),
            blend: 0.04,
            minus_blend: None,
            intersect_blend: None,
            detail: Some(0.025),
            budget: Some(4000),
            noise: Vec::new(),
            color: grey(),
            material: None,
            smooth: true,
            crease: 40.0,
            seed: Some(0),
            name: Some("body".into()),
        },
        0,
    )
    .unwrap()
}

#[test]
fn auto_skin_thigh_weight_does_not_reach_lower_chest() {
    use crate::auto_skin::auto_skin_triangles;

    let skel = humanoid_skel_part_b();
    let body = humanoid_blob_part();
    let pm = body.build_mesh("body".into(), "body".into());
    let bound: Vec<usize> = (1..skel.bones.len()).collect(); // exclude Root
    let (tj, tw) = auto_skin_triangles(&skel, &bound, &pm.triangles);

    let left_thigh = skel.bone_index("LeftUpperLeg").unwrap() as u16;
    let right_thigh = skel.bone_index("RightUpperLeg").unwrap() as u16;
    let mut chest_corners = 0usize;
    for (ti, tri) in pm.triangles.iter().enumerate() {
        for k in 0..3 {
            let p = tri.v[k];
            // Lower chest and above: >= 22 cm above the hip joint (0.93 + 0.22 = 1.15 m)
            if p.y >= 1.15 && p.x.abs() <= 0.16 {
                chest_corners += 1;
                for q in 0..4 {
                    let b = tj[ti][k][q];
                    let w = tw[ti][k][q];
                    assert!(
                        (b != left_thigh && b != right_thigh) || w == 0.0,
                        "thigh bone {b} weighted chest vertex ({:.3}, {:.3}, {:.3}) with w={w}",
                        p.x, p.y, p.z
                    );
                }
            }
        }
    }
    assert!(chest_corners > 100, "expected >100 lower-chest corners, got {chest_corners}");
}

#[test]
fn clip_stretch_check_flags_localized_seam_tear_and_stays_clean_on_normal_bend() {
    use crate::anim::{Clip, Pose, Quat};
    use crate::auto_skin::auto_skin_triangles;
    use crate::motion_checks::{run_skin_checks, PEAK_STRETCH_LIMIT};
    use crate::rig::{PartSkinData, SkinBinding};

    let skel = humanoid_skel_part_b();
    let body = humanoid_blob_part();
    let mut pm = body.build_mesh("body".into(), "body".into());
    let bound: Vec<usize> = (1..skel.bones.len()).collect();
    let (tj, tw) = auto_skin_triangles(&skel, &bound, &pm.triangles);
    pm.skin_data = Some(PartSkinData {
        skeleton_index: 0,
        binding: SkinBinding::Auto {
            bones: bound.iter().map(|&i| skel.bones[i].name.clone()).collect(),
            cards: false,
        },
        tri_joints: tj,
        tri_weights: tw,
    });

    // Held pose raising LeftUpperArm by 95 deg forward (same as the reference's arm_raised).
    let mut pose = Pose::default();
    pose.rotations.insert(
        "LeftUpperArm".into(),
        Quat::from_axis_angle_deg(Vec3::new(0.0, 0.0, 1.0), 95.0),
    );
    let clip = Clip::new("arm_raised".into(), 1.0, vec![(0.0, pose.clone()), (1.0, pose)], false)
        .unwrap();

    // 1. Clean auto-skinned body must produce zero skin_stretches warnings.
    let mut clean_scene = Asset::new("clean".into(), vec![SceneNode::Part(body)], None, None)
        .unwrap()
        .build_scene_mesh();
    clean_scene.meshes = vec![pm.clone()];
    clean_scene.skeletons = vec![skel.clone()];
    clean_scene.clips = vec![clip.clone()];
    let mut clean_warns = Vec::new();
    run_skin_checks(&clean_scene, &mut clean_warns);
    assert!(
        !clean_warns.iter().any(|w| w.code == "skin_stretches"),
        "expected clean auto-skinned body to have no skin_stretches warning, got: {clean_warns:?}"
    );

    // 2. Inject a localized mis-weight on a single edge (u, v) on the front chest (< 0.1% of
    //    edges, far below STRETCH_SHARE = 5%): vertex u takes LeftUpperArm (0.8) and vertex v
    //    takes LeftUpperLeg (0.8), rotating in opposite directions so edge (u, v) is strictly the
    //    peak stretched edge (~15x > PEAK_STRETCH_LIMIT).
    let chest_id = skel.bone_index("Chest").unwrap() as u16;
    let arm_id = skel.bone_index("LeftUpperArm").unwrap() as u16;
    let leg_id = skel.bone_index("LeftUpperLeg").unwrap() as u16;
    let mut bad_pm = pm;
    let welded = crate::auto_skin::weld(&bad_pm.triangles);
    let es = crate::auto_skin::edges(&welded);
    // Pick the globally shortest >1mm edge on the front chest so no incident edge of eu or ev
    // can be shorter (guaranteeing (eu, ev) is the peak stretched edge).
    let &(eu, ev) = es
        .iter()
        .filter(|&&(a, b)| {
            let pa = welded.verts[a];
            let pb = welded.verts[b];
            let len = pa.sub(pb).length();
            len > 0.001
                && pa.y > 1.05
                && pa.y < 1.25
                && pb.y > 1.05
                && pb.y < 1.25
                && pa.z > 0.05
                && pb.z > 0.05
        })
        .min_by(|&&(a1, b1), &&(a2, b2)| {
            let l1 = welded.verts[a1].sub(welded.verts[b1]).length();
            let l2 = welded.verts[a2].sub(welded.verts[b2]).length();
            l1.total_cmp(&l2)
        })
        .expect("chest edge");
    let expected_mid = welded.verts[eu].add(welded.verts[ev]).scale(0.5);
    let sd = bad_pm.skin_data.as_mut().unwrap();
    for (ti, c) in welded.corner.iter().enumerate() {
        for k in 0..3 {
            if c[k] == eu {
                sd.tri_joints[ti][k] = [chest_id, arm_id, 0, 0];
                sd.tri_weights[ti][k] = [0.2, 0.8, 0.0, 0.0];
            } else if c[k] == ev {
                sd.tri_joints[ti][k] = [chest_id, leg_id, 0, 0];
                sd.tri_weights[ti][k] = [0.2, 0.8, 0.0, 0.0];
            }
        }
    }

    // Rotate LeftUpperArm and LeftUpperLeg in opposite directions about +X so edge (eu, ev)
    // stretches strictly more than any edge adjacent to stationary Chest.
    let mut bad_pose = Pose::default();
    bad_pose.rotations.insert(
        "LeftUpperArm".into(),
        Quat::from_axis_angle_deg(Vec3::new(1.0, 0.0, 0.0), 95.0),
    );
    bad_pose.rotations.insert(
        "LeftUpperLeg".into(),
        Quat::from_axis_angle_deg(Vec3::new(1.0, 0.0, 0.0), 55.0),
    );
    let bad_clip = Clip::new(
        "arm_raised".into(),
        1.0,
        vec![(0.0, bad_pose.clone()), (1.0, bad_pose)],
        false,
    )
    .unwrap();

    let mut bad_scene = clean_scene;
    bad_scene.meshes = vec![bad_pm];
    bad_scene.clips = vec![bad_clip];
    let mut bad_warns = Vec::new();
    run_skin_checks(&bad_scene, &mut bad_warns);
    let sw = bad_warns
        .iter()
        .find(|w| w.code == "skin_stretches")
        .unwrap_or_else(|| panic!("expected skin_stretches warning, got: {bad_warns:?}"));
    assert_eq!(sw.clip.as_deref(), Some("arm_raised"));
    let bones = sw.bones.as_ref().expect("bones pair on skin_stretches");
    assert!(
        bones.contains(&"LeftUpperArm".to_string()) && bones.contains(&"LeftUpperLeg".to_string()),
        "expected LeftUpperArm / LeftUpperLeg bone pair, got {bones:?}"
    );
    let pt = sw.point_m.expect("point_m place on skin_stretches");
    assert!(
        Vec3::new(pt[0], pt[1], pt[2]).sub(expected_mid).length() < 0.01,
        "expected point_m near {:?}, got {pt:?}",
        expected_mid
    );
    assert!(
        sw.stretch.unwrap_or(0.0) > PEAK_STRETCH_LIMIT,
        "expected stretch > {PEAK_STRETCH_LIMIT}, got {:?}",
        sw.stretch
    );
}

#[test]
fn trigrid_dda_matches_brute_force_ray_triangle_hits() {
    use crate::auto_skin::TriGrid;
    use crate::fit::ray_triangle_hit;

    let part = build_box_cage(
        0.8,
        1.6,
        0.5,
        (4, 6, 3),
        Some((0.7, 1.2)),
        grey(),
        None,
        Some("cage".into()),
    )
    .unwrap();
    let pm = part.build_mesh("cage".into(), "cage".into());
    let tris: Vec<[Vec3; 3]> = pm.triangles.iter().map(|t| t.v).collect();
    let grid = TriGrid::new(&tris);

    let brute = |a: Vec3, b: Vec3, skip: &[u32]| -> bool {
        let d = b.sub(a);
        if d.length_sq() < 1e-18 {
            return false;
        }
        for (ti, &t) in tris.iter().enumerate() {
            if skip.contains(&(ti as u32)) {
                continue;
            }
            if let Some((hit_t, _, _)) = ray_triangle_hit(a, d, t, 1e-6) {
                if hit_t < 1.0 - 1e-6 {
                    return true;
                }
            }
        }
        false
    };

    let mut stamp = vec![0u32; tris.len()];
    let mut tick = 0u32;
    let mut state = 0x51a6_0060_u64;
    let mut next_f = || -> f64 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let bits = (state >> 11) as f64 / ((1u64 << 53) as f64);
        bits * 2.0 - 1.0
    };

    // Deterministic mix of interior, exterior, axis-aligned, diagonal, and vertex-to-center rays.
    let mut rays: Vec<(Vec3, Vec3, Vec<u32>)> = Vec::new();
    for i in 0..400 {
        let a = Vec3::new(next_f() * 0.9, 0.8 + next_f() * 1.1, next_f() * 0.6);
        let b = Vec3::new(next_f() * 0.9, 0.8 + next_f() * 1.1, next_f() * 0.6);
        let skip = if i % 5 == 0 {
            vec![(i % tris.len()) as u32, ((i * 7) % tris.len()) as u32]
        } else {
            Vec::new()
        };
        rays.push((a, b, skip));
    }
    // Axis-aligned rays along exact grid planes and through the centre.
    for k in -4..=4 {
        let off = k as f64 * 0.1;
        rays.push((Vec3::new(-1.0, 0.8 + off, off), Vec3::new(1.0, 0.8 + off, off), vec![]));
        rays.push((Vec3::new(off, -0.5, off), Vec3::new(off, 2.2, off), vec![]));
        rays.push((Vec3::new(off, 0.8 + off, -1.0), Vec3::new(off, 0.8 + off, 1.0), vec![]));
    }
    // Rays starting directly on mesh vertices skipping their incident triangle.
    for (ti, t) in tris.iter().enumerate().step_by(3) {
        let p = t[0];
        let target = Vec3::new(0.0, 0.8, 0.0);
        rays.push((p, target, vec![ti as u32]));
    }

    for (ri, (a, b, skip)) in rays.iter().enumerate() {
        let expected = brute(*a, *b, skip);
        let got_skip = grid.segment_blocked_skip(*a, *b, skip, &mut stamp, &mut tick);
        let skip_fn = |ti: usize| skip.contains(&(ti as u32));
        let got_fn = grid.segment_blocked(*a, *b, &skip_fn, &mut stamp, &mut tick);
        assert_eq!(
            got_skip, expected,
            "DDA segment_blocked_skip mismatch on ray {ri}: a={a:?} b={b:?}"
        );
        assert_eq!(
            got_fn, expected,
            "DDA segment_blocked mismatch on ray {ri}: a={a:?} b={b:?}"
        );
    }
}

#[test]
fn fast_clip_checks_match_full_posed_scene_with_morphs_and_multiparts() {
    use crate::anim::{
        pose_scene_at_clip_time, run_clip_checks, Clip, Pose, Quat, CLIP_FLOATING_SAMPLES,
        CLIP_GROUND_SAMPLES,
    };
    use crate::checks::find_contact_clusters;
    use crate::rig::{PartSkinData, Skeleton, SkinBinding};

    // Two-part scene: a morphed + skinned torso box touching a static floor block.
    let base_box = build_box_cage(
        0.4,
        0.5,
        0.4,
        (2, 2, 2),
        None,
        grey(),
        None,
        Some("body".into()),
    )
    .unwrap()
    .translate(Vec3::new(0.0, 0.25, 0.0));
    let tall_box = build_box_cage(
        0.4,
        0.7,
        0.4,
        (2, 2, 2),
        None,
        grey(),
        None,
        Some("body_tall".into()),
    )
    .unwrap()
    .translate(Vec3::new(0.0, 0.20, 0.0));
    let morphed_body = base_box.morph_with_part("dip".into(), tall_box).unwrap();

    let cap = build_box_cage(
        0.3,
        0.2,
        0.3,
        (1, 1, 1),
        None,
        grey(),
        None,
        Some("cap".into()),
    )
    .unwrap()
    .translate(Vec3::new(0.0, 0.60, 0.0));

    let skel = Skeleton::new(
        "rig".into(),
        vec![bone("Root", (0.0, 0.0, 0.0), (0.0, 0.5, 0.0), None)],
        None,
    )
    .unwrap();

    let mut body_pm = morphed_body.build_mesh("body".into(), "body".into());
    let cap_pm = cap.build_mesh("cap".into(), "cap".into());
    let (tj, tw) = crate::auto_skin::auto_skin_triangles(&skel, &[0], &body_pm.triangles);
    body_pm.skin_data = Some(PartSkinData {
        skeleton_index: 0,
        tri_joints: tj,
        tri_weights: tw,
        binding: SkinBinding::Auto {
            bones: vec!["Root".into()],
            cards: false,
        },
    });

    // Clip 1: rotates Root so body tilts below ground AND detaches from static cap.
    let mut p_mid = Pose::default();
    p_mid.rotations.insert(
        "Root".into(),
        Quat::from_axis_angle_deg(Vec3::new(0.0, 0.0, 1.0), 45.0),
    );
    let mut clip1 = Clip::new(
        "tilt".into(),
        1.0,
        vec![(0.0, Pose::default()), (0.5, p_mid), (1.0, Pose::default())],
        true,
    )
    .unwrap();
    clip1.morphs.insert("dip".into(), vec![(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)]);

    let mut scene = Asset::new(
        "test_fast_clip".into(),
        vec![SceneNode::Part(morphed_body), SceneNode::Part(cap)],
        None,
        None,
    )
    .unwrap()
    .build_scene_mesh();
    scene.bounds = body_pm.bounds.union(cap_pm.bounds);
    scene.meshes = vec![body_pm, cap_pm];
    scene.skeletons = vec![skel];
    scene.clips = vec![clip1.clone()];

    let rest_clusters = find_contact_clusters(&scene);
    assert_eq!(rest_clusters.len(), 1, "parts should touch at rest");

    let (reports, errors, warnings) = run_clip_checks(&scene, rest_clusters.len());
    assert!(errors.is_empty());
    assert_eq!(reports.len(), 1);

    // Reference check using full pose_scene_at_clip_time:
    let mut ref_min_y = 0.0_f64;
    for s in 0..CLIP_GROUND_SAMPLES {
        let t = clip1.seconds * (s as f64) / (CLIP_GROUND_SAMPLES as f64);
        let posed = pose_scene_at_clip_time(&scene, &clip1, t);
        if posed.bounds.min.y < ref_min_y {
            ref_min_y = posed.bounds.min.y;
        }
    }
    let mut ref_max_clusters = rest_clusters.len();
    for s in 0..CLIP_FLOATING_SAMPLES {
        let t = clip1.seconds * (s as f64) / (CLIP_FLOATING_SAMPLES as f64);
        let posed = pose_scene_at_clip_time(&scene, &clip1, t);
        ref_max_clusters = ref_max_clusters.max(find_contact_clusters(&posed).len());
    }

    assert_eq!(reports[0].below_ground_m, crate::math::round4((-ref_min_y).max(0.0)));
    assert_eq!(reports[0].floating_clusters, ref_max_clusters);
    assert!(ref_max_clusters > 1, "expected tilt clip to detach cap");
    assert!(warnings.iter().any(|w| w.code == "clip_below_ground"));
    assert!(warnings.iter().any(|w| w.code == "floating_when_moved"));
}
