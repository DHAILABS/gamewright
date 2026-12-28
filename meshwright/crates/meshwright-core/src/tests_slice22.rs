//! Slice 22: deformers (push, pull, inflate, pinch, lattice, wrap, band).

use crate::deform::*;
use crate::edit::{select_faces, EditMesh};
use crate::math::{Color, Direction, Vec3};
use crate::scene::{Group, Part, Primitive, SceneNode, Triangle};

fn grey() -> Color {
    Color::parse("#888888").expect("grey")
}

/// A smooth-shaded 48-sided cylinder of radius 0.2 from y = 0 to 0.5.
fn churn() -> Part {
    Part::new_cylinder(0.2, 0.5, 48, vec![grey()], None, Some("body".into()))
        .expect("cylinder")
        .smooth(40.0)
        .expect("smooth")
        .translate(Vec3::new(0.0, 0.25, 0.0))
}

fn world_tris(p: &Part) -> Vec<Triangle> {
    node_world_triangles(&SceneNode::Part(p.clone()))
}

fn world_verts(p: &Part) -> Vec<Vec3> {
    let em = EditMesh::from_part(p).expect("edit mesh");
    em.verts.iter().map(|&v| p.transform.transform_point(v)).collect()
}

fn is_closed(p: &Part) -> bool {
    EditMesh::from_part(p).expect("edit mesh").is_closed()
}

fn face_count(p: &Part) -> usize {
    EditMesh::from_part(p).expect("edit mesh").faces.len()
}

/// Distance from `p` to the nearest of `tris`.
fn dist_to(tris: &[Triangle], p: Vec3) -> f64 {
    tris.iter()
        .map(|t| crate::deform::closest_on_tri(p, t.v[0], t.v[1], t.v[2]).sub(p).length())
        .fold(f64::INFINITY, f64::min)
}

fn face_normal(t: &Triangle) -> Vec3 {
    t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).normalize()
}

/// Inside a convex closed mesh (behind every face plane).
fn inside_convex(tris: &[Triangle], p: Vec3) -> bool {
    tris.iter().all(|t| p.sub(t.v[0]).dot(face_normal(t)) < -1e-9)
}

/// Does the segment `a`-`b` pass through the inside of triangle `t` (touching ends excluded)?
fn segment_hits(a: Vec3, b: Vec3, t: &Triangle) -> bool {
    let d = b.sub(a);
    let e1 = t.v[1].sub(t.v[0]);
    let e2 = t.v[2].sub(t.v[0]);
    let h = d.cross(e2);
    let det = e1.dot(h);
    if det.abs() < 1e-18 {
        return false;
    }
    let s = a.sub(t.v[0]);
    let u = s.dot(h) / det;
    let q = s.cross(e1);
    let v = d.dot(q) / det;
    let w = e2.dot(q) / det;
    let eps = 1e-9;
    u > eps && v > eps && u + v < 1.0 - eps && w > eps && w < 1.0 - eps
}

/// No edge of one triangle set passes through a triangle of the other (both ways round).
fn no_crossing(a: &[Triangle], b: &[Triangle]) -> bool {
    let crosses = |xs: &[Triangle], ys: &[Triangle]| {
        xs.iter().any(|x| {
            (0..3).any(|k| {
                let (p, q) = (x.v[k], x.v[(k + 1) % 3]);
                ys.iter().any(|y| segment_hits(p, q, y))
            })
        })
    };
    !crosses(a, b) && !crosses(b, a)
}

// ---------------------------------------------------------------------------------------------
// Falloff
// ---------------------------------------------------------------------------------------------

#[test]
fn falloffs_run_from_one_at_the_centre_to_zero_at_the_radius() {
    for f in [Falloff::Smooth, Falloff::Sphere, Falloff::Sharp, Falloff::Linear] {
        assert!((f.weight(0.0) - 1.0).abs() < 1e-12, "{f:?}");
        assert_eq!(f.weight(1.0), 0.0, "{f:?}");
        assert_eq!(f.weight(1.5), 0.0, "{f:?}");
        let mut last = 1.0;
        for i in 1..=100 {
            let w = f.weight(i as f64 / 100.0);
            assert!(w <= last + 1e-15, "{f:?} rises at {i}");
            last = w;
        }
    }
    // Smooth is flat at both ends (no crease at the rim or the bottom of a dent).
    let s = |t: f64| Falloff::Smooth.weight(t);
    assert!((s(1e-4) - 1.0).abs() < 1e-7);
    assert!(s(1.0 - 1e-4) < 1e-7);
    assert_eq!(Falloff::parse("Sharp").expect("parse"), Falloff::Sharp);
    let e = Falloff::parse("bumpy").expect_err("unknown falloff");
    assert!(e.contains("smooth") && e.contains("linear"), "{e}");
}

// ---------------------------------------------------------------------------------------------
// Push and pull
// ---------------------------------------------------------------------------------------------

/// The front facet's plane (z) of the 48-sided churn, and the centre of a push on it.
fn front_facet(c: &Part) -> (f64, Vec3) {
    let z0 = world_tris(c)
        .iter()
        .filter(|t| face_normal(t).z > 0.9999)
        .map(|t| t.v[0].z)
        .fold(f64::NEG_INFINITY, f64::max);
    (z0, Vec3::new(0.0, 0.25, z0))
}

#[test]
fn push_moves_the_centre_exactly_depth_and_follows_the_falloff() {
    let c = churn();
    let (z0, at) = front_facet(&c);
    let (r, depth) = (0.06, 0.012);
    for falloff in [Falloff::Smooth, Falloff::Sharp] {
        let out = push_pull(&c, &Spot::Point(at), r, depth, falloff, None, false).expect("push");
        assert!(is_closed(&out));
        let verts = world_verts(&out);
        let deepest = verts.iter().filter(|v| v.x.abs() < 0.05 && v.z > 0.0).map(|v| v.z).fold(f64::INFINITY, f64::min);
        // The deepest point is on the front facet's line through the centre.
        let centre = verts
            .iter()
            .find(|v| v.x.abs() < 1e-9 && (v.y - 0.25).abs() < 1e-9)
            .expect("a vertex at the centre");
        assert!((centre.z - (z0 - depth)).abs() < 1e-9, "{falloff:?}: centre at {}", centre.z);
        assert!((deepest - (z0 - depth)).abs() < 1e-9, "{falloff:?}: deepest {deepest}");
        // Every vertex of the front facet (it moves straight back) sits at depth * weight.
        let half = 0.2 * (std::f64::consts::PI / 48.0).sin();
        let mut checked = 0;
        for v in &verts {
            if v.x.abs() < half - 1e-6 && v.z > z0 - depth - 1e-9 && v.z <= z0 + 1e-12 {
                let rest = Vec3::new(v.x, v.y, z0);
                let want = depth * falloff.weight(rest.sub(at).length() / r);
                assert!((z0 - v.z - want).abs() < 1e-9, "{falloff:?}: {v:?} moved {} not {want}", z0 - v.z);
                checked += 1;
            }
        }
        assert!(checked > 20, "{falloff:?}: only {checked} front vertices");
    }
}

#[test]
fn push_leaves_everything_beyond_its_radius_where_it_was() {
    let c = churn();
    let before = world_tris(&c);
    let (_, at) = front_facet(&c);
    let r = 0.06;
    let out = push_pull(&c, &Spot::Point(at), r, 0.012, Falloff::Smooth, None, false).expect("push");
    let mut outside = 0;
    for v in world_verts(&out) {
        if v.sub(at).length() > r + 1e-9 {
            outside += 1;
            assert!(dist_to(&before, v) < 1e-9, "{v:?} moved though it lies beyond the radius");
        }
    }
    assert!(outside >= 96, "{outside}");
}

#[test]
fn pull_moves_out_and_a_far_point_is_refused() {
    let c = churn();
    let (z0, at) = front_facet(&c);
    let out = push_pull(&c, &Spot::Point(at), 0.05, 0.01, Falloff::Smooth, None, true).expect("pull");
    let front = world_verts(&out).iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
    assert!((front - (z0 + 0.01)).abs() < 1e-9, "{front}");
    let e = push_pull(&c, &Spot::Point(Vec3::new(0.0, 0.25, 0.5)), 0.05, 0.01, Falloff::Smooth, None, false)
        .expect_err("too far");
    assert!(e.contains("farther than radius"), "{e}");
    assert!(push_pull(&c, &Spot::Point(at), 0.0, 0.01, Falloff::Smooth, None, false).is_err());
    assert!(push_pull(&c, &Spot::Point(at), 0.05, -0.01, Falloff::Smooth, None, false).is_err());
}

#[test]
fn a_push_near_a_sharp_edge_leaves_no_slivers() {
    // A centre 0.7 mm from the edge between two facets once left a column of flat slivers whose
    // normals turned 40 degrees (a dark ring in the baked texture). Now no face round the dent
    // leans more than the dent's own slope from the facet it came from.
    let c = churn();
    let a = (37.5_f64 + 0.255).to_radians();
    let at = Vec3::new(0.2 * a.sin(), 0.25, 0.2 * a.cos());
    let (r, depth) = (0.07, 0.016);
    let out = push_pull(&c, &Spot::Point(at), r, depth, Falloff::Smooth, None, false).expect("push");
    assert!(is_closed(&out));
    let max_slope = (1.5 * depth / r).atan() + 0.15;
    for t in world_tris(&out) {
        let n = face_normal(&t);
        let cen = t.v[0].add(t.v[1]).add(t.v[2]).scale(1.0 / 3.0);
        if n.y.abs() > 0.5 {
            continue; // caps
        }
        let radial = Vec3::new(cen.x, 0.0, cen.z).normalize();
        let lean = n.dot(radial).clamp(-1.0, 1.0).acos();
        assert!(lean < max_slope + (3.75_f64).to_radians(), "face at {cen:?} leans {:.1} degrees", lean.to_degrees());
    }
}

#[test]
fn push_on_selected_faces_moves_them_by_depth() {
    let b = Part::new_box(0.4, 0.3, 0.2, grey(), None, Some("crate".into())).expect("box");
    let top = select_faces(&b, Some("top"), None, 0.0).expect("top");
    let out = push_pull(&b, &Spot::Faces(top.clone()), 0.0, 0.02, Falloff::Smooth, None, false).expect("push");
    let bb = node_world_bounds(&SceneNode::Part(out.clone()));
    assert!((bb.max.y - (0.15 - 0.02)).abs() < 1e-9, "{:?}", bb.max);
    assert!(is_closed(&out));
    let out = push_pull(&b, &Spot::Faces(top), 0.0, 0.02, Falloff::Smooth, None, true).expect("pull");
    let bb = node_world_bounds(&SceneNode::Part(out));
    assert!((bb.max.y - 0.17).abs() < 1e-9, "{:?}", bb.max);
}

#[test]
fn a_selection_made_before_a_push_still_finds_its_faces() {
    let c = churn();
    let top = select_faces(&c, Some("top"), None, 0.0).expect("top");
    let (_, at) = front_facet(&c);
    let out = push_pull(&c, &Spot::Point(at), 0.06, 0.012, Falloff::Smooth, None, false).expect("push");
    let em = EditMesh::from_part(&out).expect("edit mesh");
    let faces = em.resolve_faces(&top, "test", "body").expect("resolve");
    assert!(!faces.is_empty());
    for fi in faces {
        assert!(em.face_normal(fi).y > 0.999);
    }
}

#[test]
fn a_dent_keeps_the_parts_own_uvs() {
    // The pushed part keeps the cylinder's own (analytic) UVs, carried through the refinement:
    // no general unwrap, and two side triangles that share an edge agree on its UVs.
    let c = churn();
    let (_, at) = front_facet(&c);
    let out = push_pull(&c, &Spot::Point(at), 0.06, 0.012, Falloff::Smooth, None, false).expect("push");
    assert!(!out.needs_general_unwrap);
    let Primitive::Cage(ref cage) = out.primitive else { panic!("a cage") };
    let key = |p: Vec3| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()];
    let mut seen: std::collections::HashMap<([u64; 3], [u64; 3]), ([f64; 2], [f64; 2])> = Default::default();
    let mut shared = 0;
    for t in &cage.triangles {
        if face_normal(t).y.abs() > 0.5 || t.v.iter().any(|v| v.z < 0.0) {
            continue; // caps and the back (the cylinder's UV seam is there)
        }
        for k in 0..3 {
            let (a, b) = (k, (k + 1) % 3);
            let (ka, kb) = (key(t.v[a]), key(t.v[b]));
            let (e, uv) = if ka < kb { ((ka, kb), (t.uv[a], t.uv[b])) } else { ((kb, ka), (t.uv[b], t.uv[a])) };
            if let Some(prev) = seen.get(&e) {
                shared += 1;
                for (p, q) in [(prev.0, uv.0), (prev.1, uv.1)] {
                    assert!((p[0] - q[0]).abs() < 1e-9 && (p[1] - q[1]).abs() < 1e-9, "UV seam at {:?}: {p:?} vs {q:?}", t.v[a]);
                }
            } else {
                seen.insert(e, uv);
            }
        }
    }
    assert!(shared > 100, "{shared}");
}

// ---------------------------------------------------------------------------------------------
// Inflate and pinch
// ---------------------------------------------------------------------------------------------

#[test]
fn inflate_moves_a_round_part_out_along_its_normals() {
    let profile: Vec<(f64, f64)> = (0..=12)
        .map(|i| {
            let a = std::f64::consts::PI * (i as f64 / 12.0 - 0.5);
            (0.2 * a.cos(), 0.2 * a.sin())
        })
        .collect();
    let ball = Part::new_lathe(profile, 24, vec![grey()], None, Some("ball".into())).expect("lathe");
    let before = node_world_bounds(&SceneNode::Part(ball.clone()));
    let out = inflate(&ball, 0.01, None, 0.0, Falloff::Smooth).expect("inflate");
    let after = node_world_bounds(&SceneNode::Part(out.clone()));
    let grow = after.max.sub(after.min).sub(before.max.sub(before.min));
    for g in [grow.x, grow.y, grow.z] {
        assert!((g - 0.02).abs() < 2e-4, "{grow:?}");
    }
    assert!(is_closed(&out));
    let shrunk = inflate(&ball, -0.01, None, 0.0, Falloff::Smooth).expect("shrink");
    let s = node_world_bounds(&SceneNode::Part(shrunk));
    assert!(s.max.x < before.max.x - 0.009);
    assert!(inflate(&ball, f64::NAN, None, 0.0, Falloff::Smooth).is_err());
}

#[test]
fn pinch_draws_a_waist_toward_the_axis() {
    let c = churn();
    let out = pinch(&c, Vec3::new(0.0, 0.25, 0.0), 0.15, 0.3, Falloff::Smooth, Some(Direction::Up.unit_vec()))
        .expect("pinch");
    assert!(is_closed(&out));
    let apothem = 0.2 * (std::f64::consts::PI / 48.0).cos();
    let mut narrowest = f64::INFINITY;
    for v in world_verts(&out) {
        let r = v.x.hypot(v.z);
        narrowest = narrowest.min(r);
        assert!(r >= apothem * 0.7 - 1e-9, "{v:?} drawn in further than the amount");
        if (v.y - 0.25).abs() >= 0.15 + 1e-9 && r > 1e-6 {
            assert!(r >= apothem - 1e-9, "{v:?} moved beyond the radius");
        }
    }
    assert!(narrowest < 0.2 * 0.75, "{narrowest}");
    assert!(pinch(&c, Vec3::new(0.0, 0.25, 0.0), 0.15, 1.0, Falloff::Smooth, None).is_err());
}

// ---------------------------------------------------------------------------------------------
// Lattice
// ---------------------------------------------------------------------------------------------

fn crate_box() -> Part {
    Part::new_box(0.4, 0.3, 0.2, grey(), None, Some("crate".into()))
        .expect("box")
        .translate(Vec3::new(0.0, 0.15, 0.0))
}

#[test]
fn an_unmoved_lattice_changes_nothing() {
    let b = crate_box();
    let lat = Lattice::around(node_world_bounds(&SceneNode::Part(b.clone())), [3, 4, 3]).expect("lattice");
    assert!(lat.is_rest());
    let p = Vec3::new(0.05, 0.1, -0.03);
    assert!(lat.eval(p).sub(p).length() < 1e-12);
    let out = deform_part(&b, &lat).expect("deform");
    assert_eq!(world_tris(&out).len(), world_tris(&b).len());
}

#[test]
fn lattice_points_move_the_space_as_bernstein_weights_say() {
    let b = crate_box();
    let bb = node_world_bounds(&SceneNode::Part(b.clone()));
    let lat = Lattice::around(bb, [3, 4, 3]).expect("lattice");
    let up = Vec3::new(0.0, 0.05, 0.0);
    let moved = lat.moved(&PointPick::Index([Some(1), Some(3), Some(1)]), up).expect("move");
    // The top centre: weights 1/2 (middle of 3 across) * 1 (top of 4) * 1/2 (middle of 3 deep).
    let top_centre = Vec3::new(0.0, 0.3, 0.0);
    assert!((moved.eval(top_centre).y - (0.3 + 0.05 * 0.25)).abs() < 1e-12);
    // The bottom does not move; a top corner does not either (its own point did not move).
    assert!(moved.eval(Vec3::new(0.0, 0.0, 0.0)).sub(Vec3::new(0.0, 0.0, 0.0)).length() < 1e-12);
    let corner = Vec3::new(0.2, 0.3, 0.1);
    assert!(moved.eval(corner).sub(corner).length() < 1e-12);
    let out = deform_part(&b, &moved).expect("deform");
    assert!(is_closed(&out));
    let top = node_world_bounds(&SceneNode::Part(out)).max.y;
    assert!((top - 0.3125).abs() < 1e-3, "{top}");
    // Named picks: the whole top row up, on 2 x 2 x 2, is a straight stretch.
    let lat2 = Lattice::around(bb, [2, 2, 2]).expect("lattice").moved(&PointPick::Named("top".into()), up).expect("top");
    let mid = Vec3::new(0.1, 0.15, 0.05);
    assert!((lat2.eval(mid).y - (0.15 + 0.025)).abs() < 1e-12);
    let out = deform_part(&b, &lat2).expect("deform");
    let bb2 = node_world_bounds(&SceneNode::Part(out));
    assert!((bb2.max.y - 0.35).abs() < 1e-9 && bb2.min.y.abs() < 1e-9, "{bb2:?}");
}

#[test]
fn lattice_errors_name_the_problem() {
    let bb = node_world_bounds(&SceneNode::Part(crate_box()));
    assert!(Lattice::around(bb, [1, 3, 3]).expect_err("too few").contains("2 to 12"));
    assert!(Lattice::around(bb, [3, 13, 3]).is_err());
    let lat = Lattice::around(bb, [3, 4, 3]).expect("lattice");
    let e = lat.pick(&PointPick::Index([Some(3), None, None])).expect_err("out of range");
    assert!(e.contains("out of range"), "{e}");
    assert!(lat.pick(&PointPick::Named("top_bottom".into())).is_err());
    assert!(lat.pick(&PointPick::Named("upward".into())).expect_err("unknown").contains("unknown word"));
    assert_eq!(lat.pick(&PointPick::Named("top".into())).expect("top").len(), 9);
    assert_eq!(lat.pick(&PointPick::Index([None, Some(0), None])).expect("bottom").len(), 9);
}

#[test]
fn a_group_deforms_as_one() {
    let base = crate_box();
    let lid = Part::new_box(0.4, 0.05, 0.2, grey(), None, Some("lid".into()))
        .expect("box")
        .translate(Vec3::new(0.0, 0.325, 0.0));
    let g = Group::new("chest".into(), vec![SceneNode::Part(base), SceneNode::Part(lid)]).expect("group");
    let bb = node_world_bounds(&SceneNode::Group(g.clone()));
    let lat = Lattice::around(bb, [2, 2, 2])
        .expect("lattice")
        .moved(&PointPick::Named("top_left".into()), Vec3::new(0.0, 0.1, 0.0))
        .expect("move");
    let out = deform_group(&g, &lat).expect("deform");
    let after = node_world_bounds(&SceneNode::Group(out.clone()));
    assert!((after.max.y - (bb.max.y + 0.1)).abs() < 1e-9, "{after:?}");
    for ch in &out.children {
        let SceneNode::Part(p) = ch else { panic!("part") };
        assert!(is_closed(p));
    }
}

// ---------------------------------------------------------------------------------------------
// Wrap and band
// ---------------------------------------------------------------------------------------------

/// Checks a strap wrapped onto `target`: its underside lies within 0.5 mm of `offset` from the
/// surface (vertices, edge midpoints and face centres), its top `thickness` higher, and no edge
/// of either passes through the other. Returns how many underside points were checked.
fn check_strap(strap: &Part, target: &[Triangle], offset: f64, thickness: f64) -> usize {
    assert!(is_closed(strap), "the strap is not closed");
    let s = world_tris(strap);
    let bb = node_world_bounds(&SceneNode::Part(strap.clone()));
    let near: Vec<Triangle> = target
        .iter()
        .filter(|t| {
            let lo = t.v.iter().fold(Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY), |m, v| {
                Vec3::new(m.x.min(v.x), m.y.min(v.y), m.z.min(v.z))
            });
            let hi = t.v.iter().fold(Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY), |m, v| {
                Vec3::new(m.x.max(v.x), m.y.max(v.y), m.z.max(v.z))
            });
            let pad = 0.01;
            lo.x < bb.max.x + pad
                && hi.x > bb.min.x - pad
                && lo.y < bb.max.y + pad
                && hi.y > bb.min.y - pad
                && lo.z < bb.max.z + pad
                && hi.z > bb.min.z - pad
        })
        .cloned()
        .collect();
    let mut under = 0;
    let closest = |p: Vec3| {
        near.iter()
            .map(|t| crate::deform::closest_on_tri(p, t.v[0], t.v[1], t.v[2]))
            .fold((f64::INFINITY, p), |m, q| if q.sub(p).length() < m.0 { (q.sub(p).length(), q) } else { m })
            .1
    };
    for t in &s {
        let dv = t.v.map(|v| dist_to(&near, v));
        // Underside faces look at the target, top faces away from it; the rims run between.
        let cen = t.v[0].add(t.v[1]).add(t.v[2]).scale(1.0 / 3.0);
        let facing = face_normal(t).dot(cen.sub(closest(cen)).normalize());
        if facing < -0.7 {
            // Underside: corners, edge midpoints and the centre.
            let pts = [
                t.v[0],
                t.v[1],
                t.v[2],
                t.v[0].add(t.v[1]).scale(0.5),
                t.v[1].add(t.v[2]).scale(0.5),
                t.v[2].add(t.v[0]).scale(0.5),
                t.v[0].add(t.v[1]).add(t.v[2]).scale(1.0 / 3.0),
            ];
            for p in pts {
                let d = dist_to(&near, p);
                under += 1;
                assert!((d - offset).abs() <= 5e-4, "underside point {p:?} is {d:.5} m off the surface, not {offset}");
            }
        } else if facing > 0.7 {
            for (p, d) in t.v.iter().zip(dv) {
                assert!((d - offset - thickness).abs() <= 5e-4, "top point {p:?} is {d:.5} m off, not {}", offset + thickness);
            }
        }
    }
    assert!(no_crossing(&s, &near), "the strap passes through the target");
    under
}

#[test]
fn a_band_round_a_smooth_body_hugs_it_within_half_a_millimetre() {
    let c = churn();
    let node = SceneNode::Part(c.clone());
    let (offset, thickness) = (0.002, 0.004);
    let band = band_around(&node, 0.25, 0.04, thickness, offset, Direction::Up, grey(), None, Some("strap".into()), 96)
        .expect("band");
    let target = world_tris(&c);
    let under = check_strap(&band, &target, offset, thickness);
    assert!(under > 200, "{under}");
    for v in world_verts(&band) {
        assert!(!inside_convex(&target, v), "{v:?} inside the body");
    }
    let bb = node_world_bounds(&SceneNode::Part(band.clone()));
    assert!((bb.max.y - bb.min.y - 0.04).abs() < 1e-6, "{bb:?}");
    assert!(face_count(&band) < 1500, "{}", face_count(&band));
}

#[test]
fn a_band_follows_a_dent_under_it() {
    let c = churn();
    let (_, at) = front_facet(&c);
    let dented = push_pull(&c, &Spot::Point(at), 0.07, 0.016, Falloff::Smooth, None, false).expect("push");
    let node = SceneNode::Part(dented.clone());
    let band = band_around(&node, 0.25, 0.04, 0.004, 0.002, Direction::Up, grey(), None, None, 96).expect("band");
    check_strap(&band, &world_tris(&dented), 0.002, 0.004);
    // The front of the band dips into the dent.
    let front = world_verts(&band).iter().filter(|v| v.x.abs() < 0.005).map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
    assert!(front < 0.2 + 0.006 - 0.012, "{front}");
}

#[test]
fn a_band_round_a_box_turns_its_corners() {
    let b = crate_box();
    let node = SceneNode::Part(b.clone());
    let band = band_around(&node, 0.15, 0.05, 0.004, 0.001, Direction::Up, grey(), None, None, 96).expect("band");
    check_strap(&band, &world_tris(&b), 0.001, 0.004);
    let bb = node_world_bounds(&SceneNode::Part(band));
    assert!((bb.max.x - bb.min.x - (0.4 + 2.0 * 0.005)).abs() < 1e-3, "{bb:?}");
    assert!((bb.max.z - bb.min.z - (0.2 + 2.0 * 0.005)).abs() < 1e-3, "{bb:?}");
}

#[test]
fn a_flat_strap_wraps_onto_a_body() {
    let c = churn();
    let strap = Part::new_box(0.24, 0.03, 0.004, grey(), None, Some("strap".into()))
        .expect("box")
        .translate(Vec3::new(0.0, 0.3, 0.215));
    let target = world_tris(&c);
    let (out, stats) = wrap_onto_stats(&strap, &target, 0.002).expect("wrap");
    check_strap(&out, &target, 0.002, 0.004);
    assert!(stats.faces < 1000, "{}", stats.faces);
    assert!(wrap_onto(&strap, &target, -0.001).is_err());
    let band = band_around(&SceneNode::Part(c.clone()), 0.49, 0.04, 0.004, 0.0, Direction::Up, grey(), None, None, 96);
    assert!(band.expect_err("does not fit").contains("does not fit"));
}

// ---------------------------------------------------------------------------------------------
// Every deformer: closed in, closed out; the same input gives the same output
// ---------------------------------------------------------------------------------------------

#[test]
fn every_deformer_is_deterministic_and_keeps_a_closed_part_closed() {
    let c = churn();
    let (_, at) = front_facet(&c);
    let top = select_faces(&c, Some("top"), None, 0.0).expect("top");
    let lat = Lattice::around(node_world_bounds(&SceneNode::Part(c.clone())), [3, 3, 3])
        .expect("lattice")
        .moved(&PointPick::Named("top".into()), Vec3::new(0.05, 0.0, 0.0))
        .expect("move");
    let target = world_tris(&c);
    let strap = Part::new_box(0.24, 0.03, 0.004, grey(), None, None).expect("box").translate(Vec3::new(0.0, 0.3, 0.215));
    let runs: Vec<(&str, Box<dyn Fn() -> Part>)> = vec![
        ("push", Box::new(|| push_pull(&c, &Spot::Point(at), 0.06, 0.012, Falloff::Smooth, None, false).expect("push"))),
        ("pull faces", Box::new(|| push_pull(&c, &Spot::Faces(top.clone()), 0.05, 0.01, Falloff::Smooth, None, true).expect("pull"))),
        ("inflate", Box::new(|| inflate(&c, 0.01, Some(&top), 0.03, Falloff::Smooth).expect("inflate"))),
        ("pinch", Box::new(|| pinch(&c, Vec3::new(0.0, 0.25, 0.0), 0.1, 0.2, Falloff::Smooth, Some(Vec3::new(0.0, 1.0, 0.0))).expect("pinch"))),
        ("lattice", Box::new(|| deform_part(&c, &lat).expect("deform"))),
        ("wrap", Box::new(|| wrap_onto(&strap, &target, 0.002).expect("wrap"))),
    ];
    for (name, run) in runs {
        let a = run();
        let b = run();
        assert!(is_closed(&a), "{name} opened the part");
        let (ta, tb) = (world_tris(&a), world_tris(&b));
        assert_eq!(ta.len(), tb.len(), "{name}");
        for (x, y) in ta.iter().zip(&tb) {
            assert_eq!(x.v, y.v, "{name} is not deterministic");
            assert_eq!(x.uv, y.uv, "{name} is not deterministic");
        }
        assert!(face_count(&a) < 5000, "{name}: {} faces", face_count(&a));
    }
}
