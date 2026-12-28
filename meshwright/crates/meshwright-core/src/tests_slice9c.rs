//! Slice 9c unit tests: `sweep_pinch` tells a real pinch from a tight clean bend, and
//! `uv_stretch` warns on the stretch the eye sees (a correct unwrap passes, a broken one fails).

use crate::curves::{CurvePath, DetailLevel};
use crate::math::{Anchor, Color, Vec3};
use crate::rig::Section;
use crate::scene::{Asset, Part, SceneNode};
use crate::style::StyleKind;
use crate::uv_visible::{compute_visible_stretch, VisibleStretch};

fn bone() -> Color {
    Color::parse("#d8cfb6").unwrap()
}

fn pinches_of(part: Part, detail: DetailLevel) -> usize {
    let asset = Asset::new("p".into(), vec![SceneNode::Part(part.place(Anchor::parse("bottom").unwrap(), Vec3::ZERO))], None, None)
        .unwrap()
        .with_detail(detail);
    let scene = asset.build_scene_mesh();
    scene.meshes.iter().map(|m| m.pinch_points.len()).sum()
}

fn p(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

#[test]
fn tight_clean_bends_are_not_pinches_but_a_folding_tube_is() {
    // The skeleton's hip ring: a closed loop with a tight corner at the front joint.
    let ring = CurvePath::from_points(
        vec![p(0.080, 0.905, -0.022), p(0.066, 0.842, -0.034), p(0.036, 0.832, 0.022), p(0.013, 0.872, 0.064), p(0.052, 0.910, 0.040)],
        true,
        true,
    )
    .unwrap();
    // A rib leaving the backbone at a sharp corner, four-sided.
    let (y, zs, w) = (1.4678, -0.04, 0.062);
    let rib = CurvePath::from_points(
        vec![p(0.024, y, zs - 0.012), p(w * 0.6, y + 0.004, zs - 0.040), p(w * 0.96, y - 0.010, zs - 0.012), p(w, y - 0.03, 0.030), p(w * 0.74, y - 0.05, 0.07), p(0.020, 1.412, 0.084)],
        true,
        false,
    )
    .unwrap();
    for detail in [DetailLevel::Low, DetailLevel::Medium, DetailLevel::High] {
        let hip = Part::new_tube(ring.clone(), 0.013, None, Some(vec![0.013, 0.015, 0.011, 0.011, 0.010]), Some(6), bone(), true, Some("hip".into())).unwrap();
        assert_eq!(pinches_of(hip, detail), 0, "hip ring at {detail:?}");
        let r = Part::new_tube(rib.clone(), 0.0085, None, Some(vec![0.0085, 0.0075, 0.0078, 0.0078, 0.0070, 0.0062]), Some(4), bone(), true, Some("rib".into())).unwrap();
        assert_eq!(pinches_of(r, detail), 0, "rib at {detail:?}");
    }
    // A real pinch: a tube far thicker than its bend folds out past its own volume.
    let tight = CurvePath::new_arc(p(0.05, 0.0, 0.0), p(0.0, 0.05, 0.0), p(-0.05, 0.0, 0.0)).unwrap();
    let kink = Part::new_tube(tight, 0.09, None, None, None, bone(), true, Some("kink".into())).unwrap();
    assert!(pinches_of(kink, DetailLevel::Medium) > 0);
    // And a quarter turn of a pipe twice as thick as its bend radius.
    let quarter = CurvePath::new_arc(p(0.04, 0.0, 0.0), p(0.04 * 0.7071, 0.04 * 0.7071, 0.0), p(0.0, 0.04, 0.0)).unwrap();
    let elbow = Part::new_tube(quarter, 0.08, None, None, Some(12), bone(), true, Some("elbow".into())).unwrap();
    assert!(pinches_of(elbow, DetailLevel::Medium) > 0);
}

#[test]
fn loft_width_runs_left_right_on_steep_paths_and_old_lofts_keep_their_rings() {
    let rings = |secs: &[Section]| crate::rig::build_loft_rings(secs, 8).unwrap();
    let span = |ring: &[Vec3], axis: fn(&Vec3) -> f64| {
        let vals: Vec<f64> = ring.iter().map(axis).collect();
        vals.iter().cloned().fold(f64::MIN, f64::max) - vals.iter().cloned().fold(f64::MAX, f64::min)
    };
    // Steep and leaning sideways: the width (8 mm) runs left-right, the height (34 mm) front-back.
    let lean = [Section::new(p(0.0, 0.0, 0.0), 0.008, 0.034, 1.0).unwrap(), Section::new(p(0.02, 0.3, 0.0), 0.008, 0.034, 1.0).unwrap()];
    let r = rings(&lean);
    assert!(span(&r[0], |v| v.z) > 0.03, "height front-back");
    assert!(span(&r[0], |v| v.x) < 0.01, "width left-right");
    // Paths in the up/front plane and flat lofts: exactly the rings of before (up x tangent).
    let old_rule = |secs: &[Section]| {
        let d = secs[1].at.sub(secs[0].at).normalize();
        let up = Vec3::new(0.0, 1.0, 0.0);
        let u = if d.dot(up).abs() < 0.999 { up.cross(d).normalize() } else { Vec3::new(1.0, 0.0, 0.0) };
        let v = d.cross(u).normalize();
        crate::rig::section_ring_2d(8, secs[0].width, secs[0].height, secs[0].round)
            .into_iter()
            .map(|(a, b)| secs[0].at.add(u.scale(a)).add(v.scale(b)))
            .collect::<Vec<_>>()
    };
    for secs in [
        [Section::new(p(0.0, 0.0, 0.0), 0.1, 0.05, 1.0).unwrap(), Section::new(p(0.0, 0.5, 0.1), 0.1, 0.05, 1.0).unwrap()],
        [Section::new(p(0.0, 0.0, 0.0), 0.1, 0.05, 1.0).unwrap(), Section::new(p(0.0, 0.5, -0.1), 0.1, 0.05, 1.0).unwrap()],
        [Section::new(p(0.0, 0.0, 0.0), 0.1, 0.05, 0.4).unwrap(), Section::new(p(0.0, 0.5, 0.0), 0.1, 0.05, 0.4).unwrap()],
        [Section::new(p(0.0, 0.5, 0.0), 0.1, 0.05, 1.0).unwrap(), Section::new(p(0.4, 0.55, 0.1), 0.1, 0.05, 1.0).unwrap()],
    ] {
        assert_eq!(rings(&secs)[0], old_rule(&secs));
    }
    // Named: w_along="front" turns the leaning upright the other way.
    let named = [lean[0].with_w_along("front").unwrap(), lean[1].with_w_along("front").unwrap()];
    let r = rings(&named);
    assert!(span(&r[0], |v| v.z) < 0.01);
    assert!(Section::new(p(0.0, 0.0, 0.0), 0.1, 0.1, 1.0).unwrap().with_w_along("sideways").is_err());
}

#[test]
fn grain_along_turns_pictures_on_path_parts_and_follows_boards_elsewhere() {
    use crate::image::ImageSpec;
    use crate::material::MaterialSpec;
    // Only the orientation is under test, so the picture's pixels are not needed.
    let mut img = ImageSpec::missing("g".into(), "not loaded in this test".into());
    assert!(!img.is_wood_aligned());
    img.grain_along = true;
    assert!(img.is_wood_aligned(), "on boxes and other parts grain follows the longest side");
    let mat = MaterialSpec::from_plain_color(&bone(), 0).with_image_base(Some(img));
    let path = CurvePath::from_points(vec![p(0.0, 0.0, 0.0), p(0.0, 0.5, 0.02), p(0.0, 1.0, 0.0)], true, false).unwrap();
    let mut tube = Part::new_tube(path, 0.05, None, None, Some(8), bone(), true, Some("t".into())).unwrap();
    tube.material = Some(mat.clone());
    let mut slab = Part::new_box_ex(0.1, 0.8, 0.1, bone(), None, None, false, None, None, Some("b".into())).unwrap();
    slab.material = Some(mat);
    let asset = Asset::new(
        "g".into(),
        vec![SceneNode::Part(tube.place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)), SceneNode::Part(slab.place(Anchor::parse("bottom").unwrap(), p(0.3, 0.0, 0.0)))],
        None,
        None,
    )
    .unwrap();
    let scene = asset.build_scene_mesh();
    let tube_img = scene.meshes[0].materials[0].image_base.as_ref().unwrap();
    assert!((tube_img.rotate_deg - 90.0).abs() < 1e-9, "a tube unrolls u around, so the grain turns a quarter");
    let slab_img = scene.meshes[1].materials[0].image_base.as_ref().unwrap();
    assert!(slab_img.rotate_deg.abs() < 1e-9 && slab_img.is_wood_aligned());
}

fn stretch_of(part: Part, squash_v: f64) -> VisibleStretch {
    let asset = Asset::new("s".into(), vec![SceneNode::Part(part.place(Anchor::parse("bottom").unwrap(), Vec3::ZERO))], None, None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let scene = asset.build_scene_mesh();
    assert!(!scene.meshes[0].needs_general_unwrap, "analytic UVs expected");
    if squash_v == 1.0 {
        // The unwrap the atlas makes (analytic UVs, with stretched charts re-unwrapped).
        let layout = crate::atlas::build_atlas_layout(&scene, 1024, 6).unwrap();
        return layout.visible_stretch[0];
    }
    // The part's own analytic (world-metre) UVs, squashed by `squash_v`: broken on purpose.
    let uvs: Vec<Vec<[[f64; 2]; 3]>> = scene
        .meshes
        .iter()
        .map(|m| m.triangles.iter().map(|t| t.uv.map(|[u, v]| [u, v * squash_v])).collect())
        .collect();
    compute_visible_stretch(&scene, &uvs)[0]
}

#[test]
fn uv_stretch_measure_passes_correct_unwraps_and_fails_broken_ones() {
    let s = |at: (f64, f64, f64), w: f64, h: f64, r: f64| Section::new(p(at.0, at.1, at.2), w, h, r).unwrap();
    // A loft closing towards both ends (the skeleton's braincase).
    let braincase = || {
        Part::new_loft(
            &[s((0.0, 1.690, -0.100), 0.030, 0.030, 1.0), s((0.0, 1.694, -0.088), 0.092, 0.086, 1.0), s((0.0, 1.702, -0.052), 0.136, 0.124, 1.0),
              s((0.0, 1.706, -0.004), 0.150, 0.136, 1.0), s((0.0, 1.710, 0.042), 0.138, 0.120, 1.0), s((0.0, 1.714, 0.074), 0.116, 0.100, 1.0),
              s((0.0, 1.716, 0.092), 0.080, 0.060, 1.0)],
            16,
            bone(),
            true,
            Some("braincase".into()),
        )
        .unwrap()
    };
    // A loft mixing square and rounded sections (the skeleton's shin top).
    let shin = || {
        Part::new_loft(
            &[s((0.085, 0.496, 0.031), 0.066, 0.046, 1.0), s((0.085, 0.488, 0.031), 0.078, 0.054, 1.0), s((0.085, 0.466, 0.033), 0.054, 0.042, 0.8),
              s((0.083, 0.425, 0.039), 0.032, 0.036, 0.5), s((0.0805, 0.2875, 0.0215), 0.026, 0.030, 0.4), s((0.08, 0.15, 0.002), 0.025, 0.026, 0.7),
              s((0.08, 0.105, 0.0), 0.036, 0.032, 0.9), s((0.077, 0.081, 0.0), 0.050, 0.038, 0.9), s((0.076, 0.073, 0.0), 0.040, 0.030, 1.0)],
            8,
            bone(),
            true,
            Some("shin".into()),
        )
        .unwrap()
    };
    let tube = || {
        let path = CurvePath::from_points(vec![p(0.14, 0.89, -0.006), p(0.13, 0.75, 0.022), p(0.09, 0.61, 0.04), p(0.085, 0.54, 0.033)], true, false).unwrap();
        Part::new_tube(path, 0.021, None, Some(vec![0.021, 0.0165, 0.018, 0.027]), Some(8), bone(), true, Some("tube".into())).unwrap()
    };
    let bevel_box = || {
        Part::new_box_ex(0.7, 0.09, 0.5, bone(), None, Some(0.014), false, None, None, Some("slab".into())).unwrap()
    };
    let heel = || Part::new_box_ex(0.036, 0.05, 0.078, bone(), None, Some(0.014), false, None, None, Some("heel".into())).unwrap();
    for (name, make) in [
        ("braincase", &braincase as &dyn Fn() -> Part),
        ("shin", &shin),
        ("tapered tube", &tube),
        ("bevelled box", &bevel_box),
        ("small bevelled box", &heel),
    ] {
        let good = stretch_of(make(), 1.0);
        assert!(!good.warns(), "{name}: a correct unwrap warned: {good:?}");
        let broken = stretch_of(make(), 2.5);
        assert!(broken.warns(), "{name}: a broken unwrap (squashed 2.5x) passed: {broken:?}");
    }
}
