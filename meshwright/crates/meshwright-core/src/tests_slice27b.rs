//! Slice 27b tests: shape dials (`wobble`, `chunkiness`, `softness`, `faceting`,
//! `detail_scale`): zero changes nothing, the wobble warp keeps contacts exactly and the ground
//! where it was, slicing keeps closed meshes closed, joints and contacts pass the checks at 1,
//! budgets hold, and the same dials give the same result.

use crate::checks::find_contact_clusters;
use crate::look::LookConfig;
use crate::math::{Anchor, Color, Direction, Vec3};
use crate::render::RenderMode;
use crate::scene::{Asset, Group, Part, SceneNode};
use crate::shape_dials::{shape_asset, slice_along_lattice, ShapeDials, WarpField, SHAPE_DIALS};
use crate::{build_asset_with_look, BuildOptions};

fn col() -> Color {
    Color::parse("#7a5c3e").unwrap()
}

fn at(s: &str) -> Anchor {
    Anchor::parse(s).unwrap()
}

/// A small chest: a body of four walls and a floor on two skids, straps and rivets on the
/// front wall, and a lid hinged at the back.
fn chest() -> Asset {
    let c = col();
    let skid_l = Part::new_box(0.08, 0.04, 0.5, c.clone(), None, Some("skid_left".into()))
        .unwrap()
        .place(at("bottom"), Vec3::new(0.3, 0.0, 0.0));
    let skid_r = Part::new_box(0.08, 0.04, 0.5, c.clone(), None, Some("skid_right".into()))
        .unwrap()
        .place(at("bottom"), Vec3::new(-0.3, 0.0, 0.0));
    let floor = Part::new_box(0.8, 0.03, 0.5, c.clone(), None, Some("floor".into()))
        .unwrap()
        .place(at("bottom"), Vec3::new(0.0, 0.04, 0.0));
    let front = Part::new_box(0.8, 0.36, 0.03, c.clone(), None, Some("front".into()))
        .unwrap()
        .place(at("bottom_front"), Vec3::new(0.0, 0.07, 0.25));
    let back = Part::new_box(0.8, 0.36, 0.03, c.clone(), None, Some("back".into()))
        .unwrap()
        .place(at("bottom_back"), Vec3::new(0.0, 0.07, -0.25));
    let left = Part::new_box(0.03, 0.36, 0.44, c.clone(), None, Some("left".into()))
        .unwrap()
        .place(at("bottom_left"), Vec3::new(0.4, 0.07, 0.0));
    let right = Part::new_box(0.03, 0.36, 0.44, c.clone(), None, Some("right".into()))
        .unwrap()
        .place(at("bottom_right"), Vec3::new(-0.4, 0.07, 0.0));
    let strap = Part::new_box(0.05, 0.36, 0.008, c.clone(), None, Some("strap".into()))
        .unwrap()
        .place(at("bottom_back"), Vec3::new(0.2, 0.07, 0.25));
    let rivets: Vec<SceneNode> = (0..3)
        .map(|i| {
            SceneNode::Part(
                Part::new_box(0.012, 0.012, 0.006, c.clone(), None, Some(format!("rivet_{i}")))
                    .unwrap()
                    .place(at("back"), Vec3::new(0.2, 0.13 + 0.12 * i as f64, 0.258)),
            )
        })
        .collect();
    let lid_board = Part::new_box(0.8, 0.04, 0.5, c.clone(), None, Some("lid_board".into()))
        .unwrap()
        .place(at("bottom"), Vec3::new(0.0, 0.43, 0.0));
    let lid = Group::new("lid".into(), vec![SceneNode::Part(lid_board)])
        .unwrap()
        .hinge(Vec3::new(0.0, 0.43, -0.25), Direction::Left, 0.0, 100.0)
        .unwrap();
    let mut body = vec![
        SceneNode::Part(skid_l),
        SceneNode::Part(skid_r),
        SceneNode::Part(floor),
        SceneNode::Part(front),
        SceneNode::Part(back),
        SceneNode::Part(left),
        SceneNode::Part(right),
        SceneNode::Part(strap),
    ];
    body.extend(rivets);
    Asset::new(
        "test_chest".into(),
        vec![SceneNode::Group(Group::new("body".into(), body).unwrap()), SceneNode::Group(lid)],
        Some(20_000),
        None,
    )
    .unwrap()
}

fn dials(w: f64, c: f64, s: f64, f: f64, d: f64) -> ShapeDials {
    ShapeDials {
        wobble: w,
        chunkiness: c,
        softness: s,
        faceting: f,
        detail_scale: d,
    }
}

fn all_tris(asset: &Asset) -> Vec<[Vec3; 3]> {
    asset.build_scene_mesh().meshes.iter().flat_map(|m| m.triangles.iter().map(|t| t.v)).collect()
}

fn look_with(shape: ShapeDials) -> LookConfig {
    let mut look = LookConfig::from_preset_name("flat").unwrap();
    for spec in SHAPE_DIALS {
        look.set_dial(spec.name, shape.get(spec.name).unwrap()).unwrap();
    }
    look
}

fn warning_codes(asset: &Asset, shape: ShapeDials) -> Vec<String> {
    let look = look_with(shape);
    let art = build_asset_with_look(asset, None, RenderMode::None, None, BuildOptions::default(), Some(&look)).unwrap();
    assert!(art.check.ok, "errors: {:?}", art.check.errors.iter().map(|e| &e.code).collect::<Vec<_>>());
    art.check.warnings.iter().map(|w| w.code.clone()).collect()
}

#[test]
fn shape_dials_at_zero_change_nothing() {
    assert!(shape_asset(&chest(), &ShapeDials::default()).unwrap().is_none());
    let look = LookConfig::from_preset_name("flat").unwrap();
    assert!(!look.shape.any());
}

#[test]
fn shape_dials_are_listed_and_ranged() {
    let names: Vec<&str> = SHAPE_DIALS.iter().map(|d| d.name).collect();
    assert_eq!(names, ["wobble", "chunkiness", "softness", "faceting", "detail_scale"]);
    let mut look = LookConfig::from_preset_name("painted").unwrap();
    assert!(look.set_dial("wobble", 1.5).is_err());
    assert!(look.set_dial("softness", -0.1).is_err());
    look.set_dial("detail-scale", 0.5).unwrap();
    assert_eq!(look.get_dial("detail_scale"), Some(0.5));
}

#[test]
fn every_shape_dial_is_deterministic() {
    let asset = chest();
    for d in [
        dials(1.0, 0.0, 0.0, 0.0, 0.0),
        dials(0.0, 1.0, 0.0, 0.0, 0.0),
        dials(0.0, 0.0, 1.0, 0.0, 0.0),
        dials(0.0, 0.0, 0.0, 1.0, 0.0),
        dials(0.0, 0.0, 0.0, 0.0, 1.0),
        dials(0.7, 0.6, 0.5, 0.4, 0.3),
    ] {
        let (a, _) = shape_asset(&asset, &d).unwrap().unwrap();
        let (b, _) = shape_asset(&asset, &d).unwrap().unwrap();
        assert_eq!(all_tris(&a), all_tris(&b), "dials {d:?}");
    }
}

#[test]
fn wobble_keeps_every_contact_and_the_ground() {
    let asset = chest();
    let before = find_contact_clusters(&asset.build_scene_mesh()).len();
    let (shaped, summary) = shape_asset(&asset, &dials(1.0, 0.0, 0.0, 0.0, 0.0)).unwrap().unwrap();
    assert!(summary.wobble_cell > 0.0, "the chest fits its budget with the lattice");
    let scene = shaped.build_scene_mesh();
    assert_eq!(find_contact_clusters(&scene).len(), before);
    // Skids stood on the ground and still do; nothing goes below it.
    assert!(scene.bounds.min.y.abs() < 1e-9, "lowest point {}", scene.bounds.min.y);
    // It did move things.
    assert_ne!(all_tris(&shaped), all_tris(&asset));
}

#[test]
fn the_warp_is_continuous_and_keeps_the_ground() {
    let w = WarpField::new(42, 1.0, 1.0, 1.0, 0.34);
    // Continuous across the lattice planes: points either side of a plane map close together.
    for k in -3..=3 {
        let x = k as f64 * 0.34;
        let a = w.apply(Vec3::new(x - 1e-9, 0.5, 0.1));
        let b = w.apply(Vec3::new(x + 1e-9, 0.5, 0.1));
        assert!(a.sub(b).length() < 1e-6);
    }
    for x in [-0.7, -0.2, 0.0, 0.3, 0.9] {
        assert_eq!(w.apply(Vec3::new(x, 0.0, 0.2)).y, 0.0);
        assert!(w.apply(Vec3::new(x, 0.05, 0.2)).y > 0.0);
    }
    // Affine between the planes: a midpoint maps to the midpoint.
    let p = Vec3::new(0.05, 0.1, 0.05);
    let q = Vec3::new(0.3, 0.3, 0.3);
    let m = w.apply(p.add(q).scale(0.5));
    let mm = w.apply(p).add(w.apply(q)).scale(0.5);
    assert!(m.sub(mm).length() < 1e-12);
}

#[test]
fn slicing_keeps_a_closed_mesh_closed() {
    let part = Part::new_box(0.9, 0.5, 0.7, col(), None, Some("b".into()))
        .unwrap()
        .place(at("bottom"), Vec3::new(0.05, 0.0, 0.02));
    let mut pm = part.build_mesh("b".into(), "b".into());
    let n0 = pm.triangles.len();
    slice_along_lattice(&mut pm, 0.34, 2e-4);
    assert!(pm.triangles.len() > n0);
    // Every edge met once each way.
    let q = |v: Vec3| ((v.x * 1e6).round() as i64, (v.y * 1e6).round() as i64, (v.z * 1e6).round() as i64);
    let mut dir = std::collections::HashMap::new();
    for t in &pm.triangles {
        let k = [q(t.v[0]), q(t.v[1]), q(t.v[2])];
        for e in 0..3 {
            *dir.entry((k[e], k[(e + 1) % 3])).or_insert(0i32) += 1;
        }
    }
    for (&(a, b), &n) in &dir {
        assert_eq!(dir.get(&(b, a)).copied().unwrap_or(0), n, "open edge");
    }
    // Same surface area.
    let area = |ts: &[crate::scene::Triangle]| -> f64 {
        ts.iter().map(|t| t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).length() * 0.5).sum()
    };
    let a1 = area(&pm.triangles);
    assert!((a1 - 2.0 * (0.9 * 0.5 + 0.9 * 0.7 + 0.5 * 0.7)).abs() < 1e-9);
}

#[test]
fn joints_and_contacts_pass_the_checks_at_one() {
    let asset = chest();
    let plain = warning_codes(&asset, ShapeDials::default());
    for d in [
        dials(1.0, 0.0, 0.0, 0.0, 0.0),
        dials(0.0, 1.0, 0.0, 0.0, 0.0),
        dials(0.0, 0.0, 1.0, 0.0, 0.0),
        dials(0.0, 0.0, 0.0, 1.0, 0.0),
        dials(0.0, 0.0, 0.0, 0.0, 1.0),
        dials(1.0, 1.0, 1.0, 1.0, 1.0),
    ] {
        let codes = warning_codes(&asset, d);
        for bad in [
            "floating_parts",
            "floating_when_moved",
            "hinge_off_part",
            "not_grounded",
            "sunk_too_deep",
            "inside_out",
            "coplanar_overlap",
        ] {
            assert!(
                !codes.iter().any(|c| c == bad) || plain.iter().any(|c| c == bad),
                "{bad} at {d:?}: {codes:?}"
            );
        }
    }
}

#[test]
fn thickened_supports_carry_what_rests_on_them() {
    let asset = chest();
    let (shaped, summary) = shape_asset(&asset, &dials(0.0, 1.0, 0.0, 0.0, 0.0)).unwrap().unwrap();
    assert!(summary.thickened > 0);
    assert!(summary.kept.is_empty(), "kept {:?}", summary.kept);
    let before = find_contact_clusters(&asset.build_scene_mesh()).len();
    assert_eq!(find_contact_clusters(&shaped.build_scene_mesh()).len(), before);
    let strap = |a: &Asset| a.parts.iter().find(|p| p.name.as_deref() == Some("strap")).unwrap().bounds();
    // The strap is thicker, and stands further out.
    assert!(strap(&shaped).max.z > strap(&asset).max.z + 1e-3);
}

#[test]
fn chunkiness_grows_thinner_parts_more_and_keeps_order() {
    // Strictly increasing: two thicknesses never meet.
    let mut prev = 0.0;
    for i in 1..200 {
        let d = i as f64 * 0.0005;
        let a = crate::shape_dials::grow_for_tests(d, 1.0, 0.06);
        assert!(a > prev, "not increasing at {d}");
        assert!(a >= d);
        prev = a;
    }
}

#[test]
fn detail_scale_counts_down_continuously() {
    for n in 3..9 {
        let mut prev: Option<f64> = None;
        for i in 0..=100 {
            let d = i as f64 / 100.0;
            let w = crate::shape_dials::row_weights_for_tests(n, d);
            let total: f64 = w.iter().sum();
            assert!(total <= n as f64 + 1e-9 && total >= (n as f64 / 2.0).ceil() - 1e-9);
            if let Some(p) = prev {
                assert!((total - p).abs() <= 0.1 * n as f64, "jump at n={n}, d={d}");
            }
            prev = Some(total);
        }
    }
}

#[test]
fn budgets_hold() {
    let mut asset = chest();
    let base = asset.build_scene_mesh().total_triangles();
    asset.budget = Some(base + 40);
    for d in [dials(1.0, 0.0, 0.0, 0.0, 0.0), dials(1.0, 1.0, 1.0, 1.0, 1.0), dials(0.0, 0.0, 1.0, 0.0, 0.0)] {
        let (shaped, _) = shape_asset(&asset, &d).unwrap().unwrap();
        let n = shaped.build_scene_mesh().total_triangles();
        assert!(n <= base + 40, "{n} over {} at {d:?}", base + 40);
    }
}

#[test]
fn shape_report_says_what_was_done() {
    let look = look_with(dials(0.5, 0.5, 0.5, 0.5, 0.5));
    let art = build_asset_with_look(&chest(), None, RenderMode::None, None, BuildOptions::default(), Some(&look)).unwrap();
    let shape = art.check.shape.as_ref().expect("report shape");
    assert_eq!(shape.dials.len(), 5);
    assert!(shape.warped_parts > 0 && shape.thickened_parts > 0 && shape.softened_parts > 0);
    let lr = art.check.look.as_ref().unwrap();
    assert_eq!(lr.shape.as_ref().unwrap().get("wobble"), Some(&0.5));
    // A plain build has neither.
    let plain = build_asset_with_look(&chest(), None, RenderMode::None, None, BuildOptions::default(), None).unwrap();
    assert!(plain.check.shape.is_none());
}
