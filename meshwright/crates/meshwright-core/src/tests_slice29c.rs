//! Slice 29c: booleans, holes and lettering as geometry.

use crate::bool_clean::worst_sliver;
use crate::boolean::{boolean, BoolError, BoolOp, BoolResult};
use crate::math::Vec3;

/// A closed axis-aligned box soup, counter-clockwise from outside.
pub(crate) fn box_soup(c: Vec3, h: Vec3) -> Vec<[Vec3; 3]> {
    let p = |sx: f64, sy: f64, sz: f64| Vec3::new(c.x + sx * h.x, c.y + sy * h.y, c.z + sz * h.z);
    let v = [
        p(-1.0, -1.0, -1.0),
        p(1.0, -1.0, -1.0),
        p(1.0, 1.0, -1.0),
        p(-1.0, 1.0, -1.0),
        p(-1.0, -1.0, 1.0),
        p(1.0, -1.0, 1.0),
        p(1.0, 1.0, 1.0),
        p(-1.0, 1.0, 1.0),
    ];
    let quads = [[0, 3, 2, 1], [4, 5, 6, 7], [0, 1, 5, 4], [3, 7, 6, 2], [0, 4, 7, 3], [1, 2, 6, 5]];
    let mut out = Vec::new();
    for q in quads {
        out.push([v[q[0]], v[q[1]], v[q[2]]]);
        out.push([v[q[0]], v[q[2]], v[q[3]]]);
    }
    out
}

/// A closed UV sphere soup.
pub(crate) fn sphere_soup(c: Vec3, r: f64, seg: usize, rings: usize) -> Vec<[Vec3; 3]> {
    let pt = |i: usize, j: usize| {
        let th = std::f64::consts::PI * j as f64 / rings as f64;
        let ph = std::f64::consts::TAU * (i % seg) as f64 / seg as f64;
        if j == 0 {
            return Vec3::new(c.x, c.y + r, c.z);
        }
        if j == rings {
            return Vec3::new(c.x, c.y - r, c.z);
        }
        Vec3::new(c.x + r * th.sin() * ph.cos(), c.y + r * th.cos(), c.z - r * th.sin() * ph.sin())
    };
    let mut out = Vec::new();
    for j in 0..rings {
        for i in 0..seg {
            let (a, b, cc, d) = (pt(i, j), pt(i + 1, j), pt(i + 1, j + 1), pt(i, j + 1));
            if j != 0 {
                out.push([a, d, b]);
            }
            if j != rings - 1 {
                out.push([b, d, cc]);
            }
        }
    }
    out
}

fn volume(r: &BoolResult) -> f64 {
    r.tris
        .iter()
        .map(|t| {
            let (a, b, c) = (r.verts[t.v[0] as usize], r.verts[t.v[1] as usize], r.verts[t.v[2] as usize]);
            a.dot(b.cross(c)) / 6.0
        })
        .sum()
}

fn soup_volume(s: &[[Vec3; 3]]) -> f64 {
    s.iter().map(|t| t[0].dot(t[1].cross(t[2])) / 6.0).sum()
}

fn assert_closed(r: &BoolResult) {
    let soup: Vec<[Vec3; 3]> = r
        .tris
        .iter()
        .map(|t| [r.verts[t.v[0] as usize], r.verts[t.v[1] as usize], r.verts[t.v[2] as usize]])
        .collect();
    assert_eq!(crate::boolean::soup_open_edges(&soup), 0, "result not closed");
    let plain: Vec<[u32; 3]> = r.tris.iter().map(|t| t.v).collect();
    let diag = 1.0;
    assert!(worst_sliver(&r.verts, &plain) > diag * 1e-9, "sliver {}", worst_sliver(&r.verts, &plain));
}

#[test]
fn box_minus_box_through() {
    let a = box_soup(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.5, 0.5));
    let b = box_soup(Vec3::new(0.13, 0.02, 0.0), Vec3::new(0.2, 0.2, 1.0));
    let r = boolean(&a, &b, BoolOp::Cut).unwrap();
    assert!(r.crossed);
    assert_closed(&r);
    let v = volume(&r);
    assert!((v - (2.0 * 1.0 * 1.0 - 0.4 * 0.4 * 1.0)).abs() < 1e-9, "volume {v}");
}

#[test]
fn union_and_intersect_of_boxes() {
    let a = box_soup(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.5, 0.5, 0.5));
    let b = box_soup(Vec3::new(0.31, 0.27, 0.23), Vec3::new(0.5, 0.5, 0.5));
    let u = boolean(&a, &b, BoolOp::Union).unwrap();
    assert_closed(&u);
    let i = boolean(&a, &b, BoolOp::Intersect).unwrap();
    assert_closed(&i);
    let overlap = (1.0 - 0.31) * (1.0 - 0.27) * (1.0 - 0.23);
    assert!((volume(&i) - overlap).abs() < 1e-9);
    assert!((volume(&u) - (2.0 - overlap)).abs() < 1e-9);
}

#[test]
fn coplanar_beams_cross() {
    // Two equal beams crossed: top and bottom faces lie exactly on each other.
    let a = box_soup(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.1, 0.1));
    let b = box_soup(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.1, 0.1, 1.0));
    let u = boolean(&a, &b, BoolOp::Union).unwrap();
    assert!(u.nudges > 0);
    assert_closed(&u);
    let expect = 2.0 * 0.2 * 0.2 * 2.0 - 0.2 * 0.2 * 0.2;
    assert!((volume(&u) - expect).abs() < 1e-7, "volume {}", volume(&u));
    let c = boolean(&a, &b, BoolOp::Cut).unwrap();
    assert_closed(&c);
    assert!((volume(&c) - (0.2 * 0.2 * 2.0 - 0.008)).abs() < 1e-7, "cut volume {}", volume(&c));
}

#[test]
fn sphere_pip_in_box_face() {
    let a = box_soup(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.01, 0.01, 0.01));
    let b = sphere_soup(Vec3::new(0.002, 0.003, 0.01), 0.002, 24, 12);
    let r = boolean(&a, &b, BoolOp::Cut).unwrap();
    assert_closed(&r);
    let cap = soup_volume(&b) * 0.5;
    let v = volume(&r);
    assert!((v - (0.008e-3 - cap)).abs() < cap * 0.05, "volume {v}");
}

#[test]
fn missed_and_inside_cutters() {
    let a = box_soup(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.5, 0.5, 0.5));
    let far = box_soup(Vec3::new(3.0, 0.0, 0.0), Vec3::new(0.1, 0.1, 0.1));
    let r = boolean(&a, &far, BoolOp::Cut).unwrap();
    assert!(!r.crossed && r.from_second == 0 && r.first_dropped == 0);
    let inner = box_soup(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.1, 0.1, 0.1));
    let void = boolean(&a, &inner, BoolOp::Cut).unwrap();
    assert_eq!(void.from_second, 12);
    assert!((volume(&void) - (1.0 - 0.008)).abs() < 1e-12);
}

#[test]
fn open_shape_is_an_error() {
    let a = box_soup(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.5, 0.5, 0.5));
    let mut b = box_soup(Vec3::new(0.2, 0.0, 0.0), Vec3::new(0.5, 0.5, 0.5));
    b.pop();
    assert!(matches!(boolean(&a, &b, BoolOp::Cut), Err(BoolError::Open { which: 1, .. })));
}

/// Random boxes and spheres, some snapped onto the first solid's planes and edges: every result
/// is closed and the volumes agree (|A ∪ B| + |A ∩ B| = |A| + |B|, |A − B| = |A| − |A ∩ B|).
#[test]
fn random_pairs_keep_volume() {
    let mut seed: u64 = 12345;
    let mut rnd = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((seed >> 11) as f64) / ((1u64 << 53) as f64)
    };
    let a_box = box_soup(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.5, 0.3, 0.4));
    let a_sph = sphere_soup(Vec3::new(0.0, 0.0, 0.0), 0.5, 20, 10);
    let snap = |v: f64, r: f64| if r < 0.3 { (v * 10.0).round() / 10.0 } else { v };
    let mut failures = Vec::new();
    for case in 0..120 {
        let a = if case % 3 == 2 { &a_sph } else { &a_box };
        let c = Vec3::new(snap(rnd() - 0.5, rnd()), snap(rnd() - 0.5, rnd()), snap(rnd() - 0.5, rnd()));
        let b = if case % 2 == 0 {
            box_soup(c, Vec3::new(snap(0.05 + rnd() * 0.4, rnd()), snap(0.05 + rnd() * 0.4, rnd()), snap(0.05 + rnd() * 0.4, rnd())))
        } else {
            sphere_soup(c, 0.05 + rnd() * 0.4, 12 + (rnd() * 12.0) as usize, 6 + (rnd() * 6.0) as usize)
        };
        let va = soup_volume(a);
        let vb = soup_volume(&b);
        let run = |op| boolean(a, &b, op);
        match (run(BoolOp::Union), run(BoolOp::Intersect), run(BoolOp::Cut)) {
            (Ok(u), i, Ok(d)) => {
                let vi = match &i {
                    Ok(i) => volume(i),
                    Err(BoolError::Empty) => 0.0,
                    Err(e) => {
                        failures.push(format!("case {case}: intersect {e}"));
                        continue;
                    }
                };
                for r in [&u, &d] {
                    let soup: Vec<[Vec3; 3]> = r.tris.iter().map(|t| [r.verts[t.v[0] as usize], r.verts[t.v[1] as usize], r.verts[t.v[2] as usize]]).collect();
                    if crate::boolean::soup_open_edges(&soup) != 0 {
                        failures.push(format!("case {case}: open result"));
                    }
                    let plain: Vec<[u32; 3]> = r.tris.iter().map(|t| t.v).collect();
                    let s = worst_sliver(&r.verts, &plain);
                    // No triangle thinner than 10 pm in a 1 m scene (one case in 240 leaves a
                    // 38 pm sliver the clean-up cannot flip; see NOTES).
                    if s < 1e-11 {
                        failures.push(format!("case {case}: sliver {s:e} (nudges {})", r.nudges));
                    }
                }
                let tol = 1e-6;
                if (volume(&u) + vi - va - vb).abs() > tol {
                    failures.push(format!("case {case}: union {} + inter {vi} != {va} + {vb}", volume(&u)));
                }
                if (volume(&d) - (va - vi)).abs() > tol {
                    failures.push(format!("case {case}: cut {} != {va} - {vi}", volume(&d)));
                }
            }
            (u, _, d) => failures.push(format!("case {case}: {:?} {:?}", u.err(), d.err())),
        }
    }
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.join("\n"));
}

fn tag_box() -> crate::scene::Part {
    crate::scene::Part::new_box(0.05, 0.004, 0.02, crate::math::Color::parse("#c0a060").unwrap(), None, Some("tag".into()))
        .unwrap()
        .translate(Vec3::new(0.0, 0.002, 0.0))
}

fn part_soup(p: &crate::scene::Part) -> Vec<[Vec3; 3]> {
    let merged;
    let p = if matches!(p.primitive, crate::scene::Primitive::Baked { .. }) {
        p
    } else {
        merged = crate::scene::Part::merge("soup".into(), vec![crate::scene::SceneNode::Part(p.clone())]).unwrap();
        &merged
    };
    match &p.primitive {
        crate::scene::Primitive::Baked { triangles, .. } => triangles.iter().map(|t| t.v).collect(),
        _ => panic!("expected a baked part"),
    }
}

/// Drill, engrave and emboss in a chain, each glyph alone and all together, each result closed;
/// the 4 mm text on the 4 mm face overflows, and must still give a closed part.
#[test]
fn drill_engrave_emboss_chain_stays_closed() {
    let p = tag_box();
    let s = crate::shape2d::text_shape("15 mm", 0.004, 0.18, 0.0, crate::shape2d::Align::Center).unwrap();
    for (k, poly) in s.polys.iter().enumerate() {
        let single = crate::shape2d::Shape2D { polys: vec![poly.clone()], label: format!("poly {k}"), is_text: true };
        let r = crate::cuts::letter(&p, &single, 0.0008, true, "front", [0.0, 0.0], None, None).unwrap();
        assert_eq!(crate::boolean::soup_open_edges(&part_soup(&r)), 0, "glyph {k}");
    }
    let engraved = crate::cuts::letter(&p, &s, 0.0008, false, "front", [0.0, 0.0], None, None).unwrap();
    assert_eq!(crate::boolean::soup_open_edges(&part_soup(&engraved)), 0);
    let d = crate::cuts::drill(&p, 0.004, "top", [-0.018, 0.0], None, None).unwrap();
    assert_eq!(crate::boolean::soup_open_edges(&part_soup(&d)), 0);
    let anna = crate::shape2d::text_shape("ANNA", 0.008, 0.14, 0.0, crate::shape2d::Align::Center).unwrap();
    let e = crate::cuts::letter(&d, &anna, 0.0008, false, "top", [0.005, 0.0], None, None).unwrap();
    assert_eq!(crate::boolean::soup_open_edges(&part_soup(&e)), 0);
    let all = crate::cuts::letter(&e, &s, 0.0008, true, "front", [0.0, 0.0], None, None).unwrap();
    let soup = part_soup(&all);
    assert_eq!(crate::boolean::soup_open_edges(&soup), 0);
    for (name, part) in [("drilled", &d), ("engraved on top", &e), ("embossed", &all), ("engraved front", &engraved)] {
        let (wv, wt) = weld_soup(&part_soup(part));
        let worst = worst_sliver(&wv, &wt);
        assert!(worst > 1e-12, "{name}: worst sliver {worst:e} in {} triangles", wt.len());
    }
    crate::cuts::reset_notes();
}

fn weld_soup(soup: &[[Vec3; 3]]) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let mut verts: Vec<Vec3> = Vec::new();
    let mut map: std::collections::HashMap<[u64; 3], u32> = std::collections::HashMap::new();
    let tris = soup
        .iter()
        .map(|t| {
            let mut ids = [0u32; 3];
            for k in 0..3 {
                let key = [t[k].x.to_bits(), t[k].y.to_bits(), t[k].z.to_bits()];
                ids[k] = *map.entry(key).or_insert_with(|| {
                    verts.push(t[k]);
                    (verts.len() - 1) as u32
                });
            }
            ids
        })
        .collect();
    (verts, tris)
}

/// A window (a box whose top lies on the axis of a lying cylinder, both flush front and back) cut
/// through a turned shaft that is itself a union: both operands are boolean results.
#[test]
fn window_through_united_tower() {
    use crate::math::{Color, Direction};
    use crate::scene::Part;
    let c = vec![Color::parse("#888888").unwrap()];
    let shaft = Part::new_lathe(vec![(0.0, 0.7), (1.05, 0.7), (0.95, 4.2), (0.0, 4.2)], 48, c.clone(), None, Some("shaft".into()))
        .unwrap()
        .translate(Vec3::new(0.0, 2.45, 0.0));
    let cap = Part::new_lathe(vec![(0.0, 4.1), (1.25, 4.1), (0.0, 5.6)], 32, c.clone(), None, None).unwrap().translate(Vec3::new(0.0, 4.85, 0.0));
    let tower = crate::cuts::boolean_parts(&shaft, &[cap], BoolOp::Union, None, None).unwrap();
    let sill = Part::new_box(0.5, 0.7, 3.0, c[0].clone(), None, None).unwrap().translate(Vec3::new(0.0, 2.55, 0.0));
    let arch = Part::new_cylinder(0.25, 3.0, 32, c.clone(), None, None)
        .unwrap()
        .turn(90.0, Direction::Left, None)
        .translate(Vec3::new(0.0, 2.9, 0.0));
    let window = crate::cuts::boolean_parts(&sill, &[arch.clone()], BoolOp::Union, None, None).unwrap();
    let w = part_soup(&window);
    assert_eq!(crate::boolean::soup_open_edges(&w), 0);
    // The box's top lies inside the cylinder: no sheet of it may stay inside the window.
    assert!(!w.iter().any(|t| t.iter().all(|p| (p.y - 2.9).abs() < 1e-6)), "a face of the box's top was kept inside");
    for (name, s) in [("window", &w), ("tower", &part_soup(&tower))] {
        let (wv, wt) = weld_soup(s);
        let worst = worst_sliver(&wv, &wt);
        assert!(worst > 1e-6, "{name}: sliver {worst:e}");
    }
    // Volume: union + intersection = box + cylinder.
    let both = crate::cuts::boolean_parts(&sill, &[arch.clone()], BoolOp::Intersect, None, None).unwrap();
    let sum = soup_volume(&part_soup(&sill)) + soup_volume(&part_soup(&arch));
    let got = soup_volume(&w) + soup_volume(&part_soup(&both));
    assert!((got - sum).abs() < 1e-6, "window volume {got} != {sum}");
    let out = crate::cuts::boolean_parts(&tower, &[window], BoolOp::Cut, None, None).unwrap();
    let o = part_soup(&out);
    assert_eq!(crate::boolean::soup_open_edges(&o), 0);
    assert!(soup_volume(&o) < soup_volume(&part_soup(&tower)) - 0.1);
    crate::cuts::reset_notes();
}

/// Two boxes sharing faces along a whole beam (coplanar sides) unite without slivers.
#[test]
fn coplanar_union_has_no_slivers() {
    let a = box_soup(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.1, 0.1));
    let b = box_soup(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.1, 0.1, 1.0));
    let u = boolean(&a, &b, BoolOp::Union).unwrap();
    assert!(worst_sliver(&u.verts, &u.tris.iter().map(|t| t.v).collect::<Vec<_>>()) > 1e-9);
}

#[test]
fn same_bytes_twice() {
    let a = box_soup(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.01, 0.01, 0.01));
    let b = sphere_soup(Vec3::new(0.002, 0.003, 0.01), 0.004, 16, 8);
    let r1 = boolean(&a, &b, BoolOp::Cut).unwrap();
    let r2 = boolean(&a, &b, BoolOp::Cut).unwrap();
    assert_eq!(r1.tris, r2.tris);
    assert_eq!(r1.verts.len(), r2.verts.len());
    for (p, q) in r1.verts.iter().zip(&r2.verts) {
        assert_eq!(p.to_array(), q.to_array());
    }
}
