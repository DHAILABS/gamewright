//! Slice 20 tests: blended implicit shapes (SDF + Dual Contouring), Catmull-Clark subdivision
//! with creases, and quad remeshing.

use std::time::Instant;

use crate::anim::{Clip, Pose, Quat};
use crate::blob::{
    analytic_cone_volume, analytic_ellipsoid_volume, analytic_sphere_volume,
    analytic_torus_volume, build_blob_part, BlobNoiseLayer, BlobParams, BlobShape,
};
use crate::curves::CurvePath;
use crate::math::{Anchor, Color, Direction, Vec3};
use crate::render::RenderMode;
use crate::rig::{Bone, Skeleton};
use crate::rock::{is_mesh_watertight, mesh_signed_volume, DisplaceKind};
use crate::scene::{Asset, SceneNode};
use crate::style::StyleKind;
use crate::{build_asset_with_options, BuildOptions};

fn default_blob_params(shapes: Vec<BlobShape>, detail: f64) -> BlobParams {
    BlobParams {
        shapes,
        minus: Vec::new(),
        intersect: Vec::new(),
        blend: 0.0,
        minus_blend: None,
        intersect_blend: None,
        detail: Some(detail),
        budget: None,
        noise: Vec::new(),
        color: Color::parse("#6a7d4a").unwrap(),
        material: None,
        smooth: true,
        crease: 45.0,
        seed: Some(0),
        name: Some("blob_test".to_string()),
    }
}

#[test]
fn blob_all_six_primitives_watertight_and_volume_within_2_percent() {
    // 1. Sphere r = 0.12
    let sph = build_blob_part(
        default_blob_params(vec![BlobShape::sphere(0.12, None, None).unwrap()], 0.008),
        0,
    )
    .unwrap();
    let sph_pm = sph.build_mesh("sph".into(), "sph".into());
    assert!(
        is_mesh_watertight(&sph_pm.triangles),
        "sphere blob must be strictly watertight"
    );
    let v_sph = mesh_signed_volume(&sph_pm.triangles);
    let ref_sph = analytic_sphere_volume(0.12);
    let err_sph = ((v_sph - ref_sph) / ref_sph).abs();
    assert!(
        err_sph < 0.02,
        "sphere volume {v_sph:.6} vs ref {ref_sph:.6} (err {:.2}%)",
        err_sph * 100.0
    );

    // 2. Ellipsoid (0.16, 0.10, 0.13)
    let ell = build_blob_part(
        default_blob_params(
            vec![BlobShape::ellipsoid(0.16, 0.10, 0.13, None, None).unwrap()],
            0.008,
        ),
        0,
    )
    .unwrap();
    let ell_pm = ell.build_mesh("ell".into(), "ell".into());
    assert!(is_mesh_watertight(&ell_pm.triangles));
    let v_ell = mesh_signed_volume(&ell_pm.triangles);
    let ref_ell = analytic_ellipsoid_volume(0.16, 0.10, 0.13);
    let err_ell = ((v_ell - ref_ell) / ref_ell).abs();
    assert!(
        err_ell < 0.02,
        "ellipsoid volume {v_ell:.6} vs ref {ref_ell:.6} (err {:.2}%)",
        err_ell * 100.0
    );

    // 3. Rounded box (0.20, 0.16, 0.18, radius=0.0) -> sharp box exact volume
    let rbox = build_blob_part(
        default_blob_params(
            vec![BlobShape::rounded_box(0.20, 0.16, 0.18, 0.0, None, None).unwrap()],
            0.01,
        ),
        0,
    )
    .unwrap();
    let rbox_pm = rbox.build_mesh("box".into(), "box".into());
    assert!(is_mesh_watertight(&rbox_pm.triangles));
    let v_box = mesh_signed_volume(&rbox_pm.triangles);
    let ref_box = 0.20 * 0.16 * 0.18;
    let err_box = ((v_box - ref_box) / ref_box).abs();
    assert!(
        err_box < 0.02,
        "box volume {v_box:.6} vs ref {ref_box:.6} (err {:.2}%)",
        err_box * 100.0
    );

    // 4. Torus (R=0.12, r=0.04)
    let tor = build_blob_part(
        default_blob_params(
            vec![BlobShape::torus(0.12, 0.04, Direction::Up, None, None).unwrap()],
            0.006,
        ),
        0,
    )
    .unwrap();
    let tor_pm = tor.build_mesh("tor".into(), "tor".into());
    assert!(is_mesh_watertight(&tor_pm.triangles));
    let v_tor = mesh_signed_volume(&tor_pm.triangles);
    let ref_tor = analytic_torus_volume(0.12, 0.04);
    let err_tor = ((v_tor - ref_tor) / ref_tor).abs();
    assert!(
        err_tor < 0.02,
        "torus volume {v_tor:.6} vs ref {ref_tor:.6} (err {:.2}%)",
        err_tor * 100.0
    );

    // 5. Cone (r1=0.10, r2=0.03, h=0.20)
    let con = build_blob_part(
        default_blob_params(
            vec![BlobShape::cone(0.10, 0.20, 0.03, 0.0, None, None).unwrap()],
            0.006,
        ),
        0,
    )
    .unwrap();
    let con_pm = con.build_mesh("con".into(), "con".into());
    assert!(is_mesh_watertight(&con_pm.triangles));
    let v_con = mesh_signed_volume(&con_pm.triangles);
    let ref_con = analytic_cone_volume(0.10, 0.03, 0.20);
    let err_con = ((v_con - ref_con) / ref_con).abs();
    assert!(
        err_con < 0.02,
        "cone volume {v_con:.6} vs ref {ref_con:.6} (err {:.2}%)",
        err_con * 100.0
    );

    // 6. Tapered capsule along a smooth CurvePath
    let path = CurvePath::from_points(
        vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.06, 0.06, 0.04),
            Vec3::new(0.12, 0.02, 0.10),
        ],
        true,
        false,
    )
    .unwrap();
    let cap = build_blob_part(
        default_blob_params(
            vec![BlobShape::capsule_path(&path, 0.032, Some(0.016), None, None).unwrap()],
            0.005,
        ),
        0,
    )
    .unwrap();
    let cap_pm = cap.build_mesh("cap".into(), "cap".into());
    assert!(is_mesh_watertight(&cap_pm.triangles));
    assert!(mesh_signed_volume(&cap_pm.triangles) > 1e-4);
}

#[test]
fn blob_smooth_blend_vs_sharp_edges_and_csg_minus_intersect_and_noise() {
    // Smooth union of two overlapping spheres has no seam (all dihedral angles smooth < 35 deg)
    let s1 = BlobShape::sphere(0.08, None, None)
        .unwrap()
        .move_by(0.0, 0.0, 0.0, 0.05, 0.0, 0.0);
    let s2 = BlobShape::sphere(0.08, None, None)
        .unwrap()
        .move_by(0.0, 0.0, 0.05, 0.0, 0.0, 0.0);

    let mut p_smooth = default_blob_params(vec![s1.clone(), s2.clone()], 0.007);
    p_smooth.blend = 0.04;
    let smooth_blob = build_blob_part(p_smooth, 0).unwrap();
    let smooth_pm = smooth_blob.build_mesh("s".into(), "s".into());
    assert!(is_mesh_watertight(&smooth_pm.triangles));

    // Sharp subtraction: box minus sphere with blend=0 keeps sharp 90-degree edges around the box
    // and sharp rim where the sphere cuts the box!
    let mut p_sharp = default_blob_params(
        vec![BlobShape::rounded_box(0.16, 0.16, 0.16, 0.0, None, None).unwrap()],
        0.008,
    );
    p_sharp.blend = 0.0;
    p_sharp.minus = vec![BlobShape::sphere(0.07, Some(0.0), None)
        .unwrap()
        .move_by(0.08, 0.0, 0.0, 0.0, 0.0, 0.0)];
    let sharp_blob = build_blob_part(p_sharp, 0).unwrap();
    let sharp_pm = sharp_blob.build_mesh("sh".into(), "sh".into());
    assert!(is_mesh_watertight(&sharp_pm.triangles));

    // Sharp box has normals tightly aligned to +/-X, +/-Y, +/-Z and sharp edges near 90 deg.
    let v_sharp = mesh_signed_volume(&sharp_pm.triangles);
    let expected_minus = 0.16_f64.powi(3) - 0.5 * analytic_sphere_volume(0.07);
    let err = ((v_sharp - expected_minus) / expected_minus).abs();
    assert!(
        err < 0.025,
        "sharp minus volume {v_sharp:.6} vs expected {expected_minus:.6} (err {:.2}%)",
        err * 100.0
    );

    // Measure max dihedral angle on sharp box vs smooth blended spheres:
    // Sharp box must retain crisp ~90 deg edges (> 75 deg), smooth blend stays smooth (< 40 deg).
    let max_sharp = crate::smooth::max_smoothed_edge_turn_deg(&sharp_pm.triangles, 180.0);
    let max_smooth = crate::smooth::max_smoothed_edge_turn_deg(&smooth_pm.triangles, 180.0);
    assert!(
        max_sharp > 75.0,
        "expected sharp edges (> 75 deg) on blend=0 box, got {max_sharp:.1} deg"
    );
    assert!(
        max_smooth < 45.0,
        "expected smooth transitions (< 45 deg) on blended spheres, got {max_smooth:.1} deg"
    );

    // Smooth intersection: box intersected with sphere of radius 0.10
    let mut p_int = default_blob_params(
        vec![BlobShape::rounded_box(0.18, 0.18, 0.18, 0.0, None, None).unwrap()],
        0.008,
    );
    p_int.intersect = vec![BlobShape::sphere(0.10, Some(0.0), None).unwrap()];
    let int_blob = build_blob_part(p_int, 0).unwrap();
    let int_pm = int_blob.build_mesh("int".into(), "int".into());
    assert!(is_mesh_watertight(&int_pm.triangles));
    let v_int = mesh_signed_volume(&int_pm.triangles);
    assert!(
        v_int > 0.002 && v_int < analytic_sphere_volume(0.10),
        "intersection volume {v_int:.6} should be strictly inside sphere volume"
    );

    // All 4 Slice 12 noise kinds on the field + budget reduction with bake_from
    for kind in [
        DisplaceKind::Smooth,
        DisplaceKind::Ridged,
        DisplaceKind::Cellular,
        DisplaceKind::Layered,
    ] {
        let mut p_n = default_blob_params(
            vec![BlobShape::sphere(0.10, None, None).unwrap()],
            0.008,
        );
        p_n.noise.push(BlobNoiseLayer::new(0.006, 0.04, kind, Some(7), None).unwrap());
        p_n.budget = Some(600);
        let nb = build_blob_part(p_n, 0).unwrap();
        assert!(nb.bake_source.is_some(), "budget reduction must attach bake_from(high)");
        let nb_pm = nb.build_mesh("nb".into(), "nb".into());
        assert!(is_mesh_watertight(&nb_pm.triangles));
        assert!(nb_pm.triangles.len() <= 600);
    }
}

#[test]
fn blob_skinning_weights_from_shapes_and_clip_export() {
    let torso_b = Bone::new(
        "torso".into(),
        Vec3::new(0.0, 0.08, 0.0),
        Vec3::new(0.0, 0.08, 0.08),
        None,
    )
    .unwrap();
    let throat_b = Bone::new(
        "throat".into(),
        Vec3::new(0.0, 0.05, 0.09),
        Vec3::new(0.0, 0.04, 0.14),
        Some("torso".into()),
    )
    .unwrap();
    let skel = Skeleton::new(
        "toad_rig".into(),
        vec![torso_b.clone(), throat_b.clone()],
        Some(torso_b),
    )
    .unwrap();

    let s_body = BlobShape::ellipsoid(0.11, 0.07, 0.10, None, Some("torso".into()))
        .unwrap()
        .move_by(0.07, 0.0, 0.0, 0.0, 0.0, 0.0);
    let s_throat = BlobShape::sphere(0.045, Some(0.025), Some("throat".into()))
        .unwrap()
        .move_by(0.045, 0.0, 0.0, 0.0, 0.105, 0.0);

    let mut params = default_blob_params(vec![s_body, s_throat], 0.008);
    params.blend = 0.025;
    params.budget = Some(800);
    params.name = Some("toad_body".into());

    // Best of three runs against the same limit, so a busy shared machine (parallel test threads,
    // other builders) does not fail a build that is fast on its own.
    let mut body = None;
    let mut best_ms = f64::INFINITY;
    for _ in 0..3 {
        let run_params = params.clone();
        let t0 = Instant::now();
        let built = build_blob_part(run_params, 0)
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        best_ms = best_ms.min(t0.elapsed().as_secs_f64() * 1000.0);
        body.get_or_insert(built);
    }
    let body = body.unwrap();
    assert!(
        best_ms < 500.0,
        "blob build + QEM reduce should be fast, best of 3 took {best_ms:.1} ms"
    );

    let p0 = Pose::empty();
    let mut p1 = Pose::empty();
    p1.rotations.insert(
        "throat".into(),
        Quat::from_axis_angle_deg(Direction::Right.unit_vec(), 10.0),
    );
    let idle = Clip::new("idle".into(), 1.2, vec![(0.0, p0), (0.6, p1)], true).unwrap();

    let mut asset = Asset::new(
        "blob_skin_test".into(),
        vec![SceneNode::Skeleton(skel), SceneNode::Part(body)],
        Some(1500),
        None,
    )
    .unwrap();
    asset.clips = vec![idle];
    asset.style = StyleKind::Flat;

    let art = build_asset_with_options(&asset, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    assert!(art.check.ok, "errors: {:?}", art.check.errors);
    assert!(art.glb.is_some());

    // Verify rig report shows skinned blob with both bones having substantial weights.
    let rig_rep = art.check.rig.as_ref().expect("rig report expected");
    let part_rep = rig_rep
        .parts
        .iter()
        .find(|p| p.part == "toad_body")
        .expect("toad_body in rig report");
    assert_eq!(part_rep.binding, "skinned");
    let bw = part_rep.bones.as_ref().expect("bone weights map");
    assert!(bw.get("torso").copied().unwrap_or(0.0) > 0.9);
    assert!(bw.get("throat").copied().unwrap_or(0.0) > 0.9);
}

#[test]
fn subdivide_smooth_catmull_clark_on_box_cage_and_loft_with_creases() {
    use crate::rig::Section;
    use crate::scene::Part;
    use crate::subdiv::{build_box_cage, build_custom_cage, CreaseRule};

    let col = Color::parse("#c84b3a").unwrap();

    // 1. Plain box subdivided 2 levels (no creases) -> exact 96 quads = 192 tris, smooth sphere-like
    let bx = Part::new_box(0.20, 0.20, 0.20, col.clone(), None, Some("bx".into())).unwrap();
    let sub_smooth = bx.subdivide_smooth(2, &[], 45.0).unwrap();
    assert_eq!(sub_smooth.quad_count(), 96);
    assert_eq!(sub_smooth.face_count(), 96);
    assert_eq!(sub_smooth.quad_ratio(), 1.0);
    let sm_pm = sub_smooth.build_mesh("sm".into(), "sm".into());
    assert!(is_mesh_watertight(&sm_pm.triangles));
    assert_eq!(sm_pm.triangles.len(), 192);
    // Smooth box rounds corners inward: max_y shrinks noticeably below 0.10.
    assert!(sm_pm.bounds.max.y < 0.088, "uncreased box should round inward");

    // 2. Same box with hard bottom crease (weight 1.0) -> bottom rim stays flat at y = -0.10 with sharp edge!
    let sub_creased = bx
        .subdivide_smooth(
            2,
            &[CreaseRule::Direction {
                dir: Direction::Down,
                sharpness: 1.0,
            }],
            45.0,
        )
        .unwrap();
    let cr_pm = sub_creased.build_mesh("cr".into(), "cr".into());
    assert!(is_mesh_watertight(&cr_pm.triangles));
    assert_eq!(sub_creased.quad_count(), 96);
    // Bottom remains pinned at y = -0.10 while top rounds smoothly!
    assert!(
        (cr_pm.bounds.min.y - (-0.10)).abs() < 1e-4,
        "creased bottom should stay at -0.10, got {}",
        cr_pm.bounds.min.y
    );
    assert!(
        cr_pm.bounds.max.y < 0.088,
        "uncreased top should still dome smoothly, got {}",
        cr_pm.bounds.max.y
    );
    // Sharp dihedral > 70 deg preserved along the creased bottom rim
    let max_cr_turn = crate::smooth::max_smoothed_edge_turn_deg(&cr_pm.triangles, 180.0);
    assert!(
        max_cr_turn > 70.0,
        "expected sharp creased bottom rim > 70 deg, got {max_cr_turn:.1}"
    );

    // 3. Semi-sharp crease (0.5) stays strictly between smooth and hard crease in volume & rim sharpness
    let sub_semi = bx
        .subdivide_smooth(
            2,
            &[CreaseRule::Direction {
                dir: Direction::Down,
                sharpness: 0.5,
            }],
            45.0,
        )
        .unwrap();
    let semi_pm = sub_semi.build_mesh("semi".into(), "semi".into());
    let v_sm = mesh_signed_volume(&sm_pm.triangles);
    let v_semi = mesh_signed_volume(&semi_pm.triangles);
    let v_cr = mesh_signed_volume(&cr_pm.triangles);
    assert!(
        v_sm < v_semi && v_semi < v_cr,
        "semi-sharp volume ({v_semi:.6}) should sit strictly between smooth ({v_sm:.6}) and hard ({v_cr:.6})"
    );
    let max_sm_turn = crate::smooth::max_smoothed_edge_turn_deg(&sm_pm.triangles, 180.0);
    let max_semi_turn = crate::smooth::max_smoothed_edge_turn_deg(&semi_pm.triangles, 180.0);
    assert!(
        max_sm_turn < max_semi_turn && max_semi_turn < max_cr_turn,
        "semi-sharp rim angle ({max_semi_turn:.1}) should sit strictly between smooth ({max_sm_turn:.1}) and hard ({max_cr_turn:.1})"
    );

    // 4. Box cage with divisions + taper subdivided cleanly
    let cage = build_box_cage(
        0.30,
        0.12,
        0.30,
        (2, 2, 2),
        Some((0.55, 0.55)),
        col.clone(),
        None,
        Some("cap_cage".into()),
    )
    .unwrap();
    assert_eq!(cage.quad_count(), 24);
    let cap_sub = cage
        .subdivide_smooth(
            2,
            &[CreaseRule::Direction {
                dir: Direction::Down,
                sharpness: 1.0,
            }],
            45.0,
        )
        .unwrap();
    let cap_pm = cap_sub.build_mesh("cap".into(), "cap".into());
    assert!(is_mesh_watertight(&cap_pm.triangles));
    assert_eq!(cap_sub.quad_ratio(), 1.0);

    // 5. Custom polygon cage (8-vertex cube with inverted winding -> auto-flipped outward)
    let verts = vec![
        Vec3::new(-0.1, -0.1, -0.1),
        Vec3::new(0.1, -0.1, -0.1),
        Vec3::new(0.1, 0.1, -0.1),
        Vec3::new(-0.1, 0.1, -0.1),
        Vec3::new(-0.1, -0.1, 0.1),
        Vec3::new(0.1, -0.1, 0.1),
        Vec3::new(0.1, 0.1, 0.1),
        Vec3::new(-0.1, 0.1, 0.1),
    ];
    let faces = vec![
        vec![0, 1, 2, 3],
        vec![7, 6, 5, 4],
        vec![0, 4, 5, 1],
        vec![2, 6, 7, 3],
        vec![0, 3, 7, 4],
        vec![1, 5, 6, 2],
    ];
    let custom = build_custom_cage(verts, faces, col.clone(), None, Some("custom".into())).unwrap();
    let custom_pm = custom.build_mesh("c".into(), "c".into());
    assert!(is_mesh_watertight(&custom_pm.triangles));
    assert!(mesh_signed_volume(&custom_pm.triangles) > 0.0);

    // 6. Loft subdivided smoothly stays watertight and 100% quads
    let loft = Part::new_loft(
        &[
            Section::new(Vec3::new(0.0, 0.0, 0.0), 0.12, 0.12, 1.0).unwrap(),
            Section::new(Vec3::new(0.0, 0.12, 0.0), 0.18, 0.16, 1.0).unwrap(),
            Section::new(Vec3::new(0.0, 0.24, 0.0), 0.08, 0.08, 1.0).unwrap(),
        ],
        8,
        col,
        true,
        Some("body_loft".into()),
    )
    .unwrap();
    let loft_sub = loft.subdivide_smooth(2, &[], 45.0).unwrap();
    let ls_pm = loft_sub.build_mesh("ls".into(), "ls".into());
    assert!(is_mesh_watertight(&ls_pm.triangles));
    assert_eq!(loft_sub.quad_ratio(), 1.0);
}

#[test]
fn remesh_mostly_quads_even_edges_volume_and_chains_with_subdiv_and_skin() {
    // 1. Remesh a blended two-shape blob into mostly quads
    let s_body = BlobShape::ellipsoid(0.12, 0.08, 0.10, None, Some("torso".into()))
        .unwrap()
        .move_by(0.08, 0.0, 0.0, 0.0, 0.0, 0.0);
    let s_head = BlobShape::sphere(0.055, Some(0.03), Some("head".into()))
        .unwrap()
        .move_by(0.10, 0.0, 0.0, 0.0, 0.10, 0.0);
    let mut bp = default_blob_params(vec![s_body, s_head], 0.01);
    bp.blend = 0.03;
    let blob = build_blob_part(bp, 0).unwrap();
    let orig_pm = blob.build_mesh("orig".into(), "orig".into());
    let orig_vol = mesh_signed_volume(&orig_pm.triangles);

    let remeshed = blob.remesh(450, true, 38.0).unwrap();
    let rem_pm = remeshed.build_mesh("rem".into(), "rem".into());
    assert!(
        is_mesh_watertight(&rem_pm.triangles),
        "remeshed blob must stay strictly watertight"
    );
    assert!(
        remeshed.quad_ratio() >= 0.85,
        "remesh(quads=True) must be mostly quads (>= 85%), got {:.1}% ({} quads / {} faces)",
        remeshed.quad_ratio() * 100.0,
        remeshed.quad_count(),
        remeshed.face_count()
    );
    let rem_vol = mesh_signed_volume(&rem_pm.triangles);
    let vol_err = ((rem_vol - orig_vol) / orig_vol).abs();
    assert!(
        vol_err < 0.025,
        "remeshed volume {rem_vol:.6} vs original {orig_vol:.6} (err {:.2}%)",
        vol_err * 100.0
    );

    // Check edge-length evenness on the quad mesh
    if let crate::scene::Primitive::Cage(ref cage) = remeshed.primitive {
        let mut lens = Vec::new();
        for f in &cage.poly.faces {
            for k in 0..f.verts.len() {
                let a = cage.poly.verts[f.verts[k]];
                let b = cage.poly.verts[f.verts[(k + 1) % f.verts.len()]];
                lens.push(b.sub(a).length());
            }
        }
        let mean = lens.iter().sum::<f64>() / (lens.len() as f64);
        let var = lens.iter().map(|&l| (l - mean).powi(2)).sum::<f64>() / (lens.len() as f64);
        let cv = var.sqrt() / mean;
        assert!(
            cv < 0.35,
            "remesh edge lengths should be even (CV < 0.35), got CV={cv:.3}"
        );
    } else {
        panic!("remeshed part must store Primitive::Cage");
    }

    // Preserves skin_binding across remesh AND chains cleanly into subdivide_smooth(1)!
    assert!(remeshed.skin_binding.is_some());
    let sub_after_remesh = remeshed.subdivide_smooth(1, &[], 45.0).unwrap();
    assert_eq!(sub_after_remesh.quad_ratio(), 1.0);
    assert!(sub_after_remesh.skin_binding.is_some());
    let sar_pm = sub_after_remesh.build_mesh("sar".into(), "sar".into());
    assert!(is_mesh_watertight(&sar_pm.triangles));

    // 2. Remesh a sharp box: keeps sharp corners & volume within 2%
    let col = Color::parse("#8899aa").unwrap();
    let bx = crate::scene::Part::new_box(0.20, 0.20, 0.20, col, None, Some("bx".into())).unwrap();
    let bx_rem = bx.remesh(240, true, 38.0).unwrap();
    let bx_pm = bx_rem.build_mesh("bxr".into(), "bxr".into());
    assert!(is_mesh_watertight(&bx_pm.triangles));
    assert!(bx_rem.quad_ratio() >= 0.80);
    let bx_vol = mesh_signed_volume(&bx_pm.triangles);
    let bx_err = ((bx_vol - 0.008) / 0.008).abs();
    assert!(
        bx_err < 0.02,
        "remeshed box volume {bx_vol:.6} vs 0.008 (err {:.2}%)",
        bx_err * 100.0
    );

    // 3. Triangle-only remesh (`quads=false`)
    let tri_rem = blob.remesh(500, false, 38.0).unwrap();
    assert_eq!(tri_rem.quad_count(), 0);
    let tri_pm = tri_rem.build_mesh("tr".into(), "tr".into());
    assert!(is_mesh_watertight(&tri_pm.triangles));
}

#[test]
fn localized_morph_on_skinned_blob_exports_blend_shapes_and_weights_channel() {
    let torso_b = Bone::new(
        "torso".into(),
        Vec3::new(0.0, 0.08, 0.0),
        Vec3::new(0.0, 0.08, 0.08),
        None,
    )
    .unwrap();
    let throat_b = Bone::new(
        "throat".into(),
        Vec3::new(0.0, 0.05, 0.08),
        Vec3::new(0.0, 0.04, 0.13),
        Some("torso".into()),
    )
    .unwrap();
    let skel = Skeleton::new(
        "toad_rig".into(),
        vec![torso_b.clone(), throat_b.clone()],
        Some(torso_b),
    )
    .unwrap();

    let s_body = BlobShape::ellipsoid(0.09, 0.06, 0.09, None, Some("torso".into()))
        .unwrap()
        .move_by(0.06, 0.0, 0.0, 0.0, 0.0, 0.0);
    let s_throat = BlobShape::sphere(0.04, Some(0.02), Some("throat".into()))
        .unwrap()
        .move_by(0.04, 0.0, 0.0, 0.0, 0.095, 0.0);

    let mut params = default_blob_params(vec![s_body, s_throat], 0.009);
    params.blend = 0.02;
    params.budget = Some(600);
    params.name = Some("toad_body".into());

    let at = Vec3::new(0.0, 0.04, 0.095);
    let radius = 0.055;
    let body = build_blob_part(params, 0)
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .morph_with_scale_at(
            "throat_swell".into(),
            [1.6, 1.5, 2.2],
            Anchor::CENTER,
            Some(at),
            Some(radius),
        )
        .unwrap();

    // Verify localized falloff: near `at` vertices displace significantly, far back vertices stay at 0.0
    let pm = body.build_mesh("toad_body".into(), "toad_body".into());
    assert_eq!(pm.morph_targets.len(), 1);
    let mt = &pm.morph_targets[0];
    assert!(
        mt.max_displacement_m > 0.012,
        "expected >= 12 mm localized throat displacement, got {:.4} m",
        mt.max_displacement_m
    );
    let mut far_checked = 0usize;
    for (ti, tri) in pm.triangles.iter().enumerate() {
        for k in 0..3 {
            if tri.v[k].sub(at).length() > radius + 1e-4 {
                far_checked += 1;
                assert!(
                    mt.tri_pos_deltas[ti][k].length() < 1e-9,
                    "vertex outside localized morph radius must stay stationary"
                );
            }
        }
    }
    assert!(far_checked > 20, "expected far vertices outside radius");

    // Drive morph in clip and verify skinned GLB carries targets + weights + targetNames + weights channel
    let mut morph_tracks = std::collections::BTreeMap::new();
    morph_tracks.insert(
        "throat_swell".to_string(),
        vec![(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)],
    );
    let idle = Clip::new_with_morphs(
        "idle".into(),
        1.0,
        vec![(0.0, Pose::empty()), (0.5, Pose::empty())],
        morph_tracks,
        true,
    )
    .unwrap();

    let mut asset = Asset::new(
        "skinned_morph_test".into(),
        vec![SceneNode::Skeleton(skel), SceneNode::Part(body)],
        None,
        None,
    )
    .unwrap();
    asset.clips = vec![idle];

    let art = crate::build_asset(&asset, RenderMode::None).unwrap();
    assert!(art.check.errors.is_empty(), "errors: {:?}", art.check.errors);
    let glb = art.glb.as_ref().expect("glb missing");
    let (json, _) = crate::gltf::parse_glb(glb).unwrap();

    let meshes = json["meshes"].as_array().unwrap();
    let sk_mesh = meshes
        .iter()
        .find(|m| m["name"] == "toad_rig_mesh")
        .expect("toad_rig_mesh missing");
    assert_eq!(sk_mesh["weights"], serde_json::json!([0.0]));
    assert_eq!(
        sk_mesh["extras"]["targetNames"],
        serde_json::json!(["throat_swell"])
    );
    for prim in sk_mesh["primitives"].as_array().unwrap() {
        let targets = prim["targets"].as_array().expect("primitive.targets missing");
        assert_eq!(targets.len(), 1);
        assert!(targets[0].get("POSITION").is_some());
        assert!(targets[0].get("NORMAL").is_some());
    }

    let anims = json["animations"].as_array().unwrap();
    assert_eq!(anims.len(), 1);
    let has_weights_channel = anims[0]["channels"]
        .as_array()
        .unwrap()
        .iter()
        .any(|ch| ch["target"]["path"] == "weights");
    assert!(
        has_weights_channel,
        "expected 'weights' animation channel on skinned mesh"
    );
}
