//! Slice 21 tests: selections by rule, edit operations (inset, extrude, bevel, loop cut, knife,
//! solidify), rivets along edges and weighted normals.

use crate::edit::{select_edges, select_faces, EditMesh, OnSpec, Selection};
use crate::edit_bevel::bevel;
use crate::edit_ops::{edge_spots, extrude, inset, knife, loop_cut, place_along_edges, solidify};
use crate::math::{Color, Direction, Vec3};
use crate::rock::{is_mesh_watertight, mesh_signed_volume};
use crate::scene::{Part, SceneNode};
use crate::shade::{apply_weighted_normals, part_with_shade, ShadeMode};
use crate::subdiv::build_custom_cage;

fn grey() -> Color {
    Color::parse("#808080").unwrap()
}

fn test_box() -> Part {
    Part::new_box(0.4, 0.3, 0.2, grey(), None, Some("b".into())).unwrap()
}

fn mesh_of(p: &Part) -> EditMesh {
    EditMesh::from_part(p).unwrap()
}

fn tris_of(p: &Part) -> Vec<crate::scene::Triangle> {
    p.build_mesh("t".into(), "t".into()).triangles
}

fn assert_closed(p: &Part) {
    let m = mesh_of(p);
    assert!(m.is_closed(), "open edges: {}", m.open_edge_count());
    let tris = tris_of(p);
    assert!(is_mesh_watertight(&tris), "triangles not watertight");
    assert!(mesh_signed_volume(&tris) > 0.0, "inside out");
    for t in &tris {
        for uv in t.uv {
            assert!(uv[0].is_finite() && uv[1].is_finite());
        }
    }
}

fn faces(p: &Part, name: &str) -> Selection {
    select_faces(p, Some(name), None, 30.0).unwrap()
}

#[test]
fn selections_by_rule() {
    let b = test_box();
    assert_eq!(faces(&b, "top").len(), 1);
    assert_eq!(faces(&b, "front").len(), 1);
    assert_eq!(faces(&b, "sides").len(), 4);
    assert_eq!(faces(&b, "all").len(), 6);
    let up = select_faces(&b, None, Some(Direction::Up), 30.0).unwrap();
    assert_eq!(up.faces, faces(&b, "top").faces);
    // A turned box: "top" follows the world.
    let turned = b.turn(90.0, Direction::Front, None);
    let t_top = faces(&turned, "top");
    let m = mesh_of(&turned);
    let fi = m.faces.iter().position(|f| t_top.faces.contains(&f.id)).unwrap();
    let wn = turned.transform.transform_normal(m.face_normal(fi));
    assert!(wn.y > 0.99);
    // Edges: 12 sharp ones, 4 round the top, 4 vertical.
    assert_eq!(select_edges(&b, Some(30.0), None, None, None).unwrap().len(), 12);
    let rim = select_edges(&b, Some(30.0), Some(&OnSpec::Named("top".into())), None, None).unwrap();
    assert_eq!(rim.len(), 4);
    assert_eq!(select_edges(&b, None, None, Some(Direction::Up), None).unwrap().len(), 4);
    // Combining.
    let both = faces(&b, "top").union(&faces(&b, "front")).unwrap();
    assert_eq!(both.len(), 2);
    assert_eq!(both.difference(&faces(&b, "front")).unwrap().len(), 1);
    assert_eq!(both.intersection(&faces(&b, "top")).unwrap().len(), 1);
    assert!(faces(&b, "top").union(&rim).is_err());
    // Loops on a cylinder: bottom rim, top rim.
    let cyl = Part::new_cylinder(0.1, 0.3, 16, vec![grey()], None, Some("c".into())).unwrap();
    let l0 = select_edges(&cyl, None, None, None, Some(0)).unwrap();
    assert_eq!(l0.len(), 16);
    let lw = l0.world_edges();
    assert!(lw.iter().all(|(a, b, _)| a.y < -0.149 && b.y < -0.149), "loop 0 is the bottom");
    let l1 = select_edges(&cyl, None, None, None, Some(-1)).unwrap();
    assert!(l1.world_edges().iter().all(|(a, _, _)| a.y > 0.149));
    assert!(select_edges(&cyl, None, None, None, Some(5)).is_err());
    // Lathe with three profile rings: loops 0..3.
    let lathe = Part::new_lathe(vec![(0.1, 0.0), (0.12, 0.1), (0.08, 0.2), (0.1, 0.3)], 12, vec![grey()], None, None).unwrap();
    let mid = select_edges(&lathe, None, None, None, Some(1)).unwrap();
    assert_eq!(mid.len(), 12);
    let y = mid.world_edges()[0].0.y;
    assert!((y - (0.1 - 0.15)).abs() < 1e-6, "loop 1 at the second profile ring, got {y}");
    // Errors.
    assert!(select_faces(&b, Some("roof"), None, 30.0).is_err());
    assert!(select_faces(&b, None, Some(Direction::Up), 0.0).is_ok());
}

#[test]
fn inset_counts_closed_and_new() {
    let b = test_box();
    let top = faces(&b, "top");
    let r = inset(&b, &top, 0.03, 0.01, None).unwrap();
    assert_closed(&r);
    let m = mesh_of(&r);
    // 6 faces + 4 frame faces + 4 straight walls round the recess.
    assert_eq!(m.faces.len(), 14);
    let v0 = mesh_signed_volume(&tris_of(&b));
    let v1 = mesh_signed_volume(&tris_of(&r));
    assert!((v0 - v1 - (0.4 - 0.06) * (0.2 - 0.06) * 0.01).abs() < 1e-9);
    assert_eq!(mesh_of(&inset(&b, &top, 0.03, 0.0, None).unwrap()).faces.len(), 10);
    // The frame is still the top of the part.
    assert_eq!(faces(&r, "top").len(), 4);
    // The inner face keeps the selection and sits 1 cm down.
    let fi = m.faces.iter().position(|f| top.faces.contains(&f.id)).unwrap();
    for &v in &m.faces[fi].verts {
        assert!((m.verts[v].y - (0.15 - 0.01)).abs() < 1e-9);
        assert!(m.verts[v].x.abs() <= 0.2 - 0.03 + 1e-9);
    }
    assert_eq!(faces(&r, "new").faces, top.faces);
    // Too much.
    assert!(inset(&b, &top, 0.15, 0.0, None).is_err());
}

#[test]
fn extrude_out_in_taper_steps() {
    let b = test_box();
    let top = faces(&b, "top");
    let r = extrude(&b, &top, 0.1, 0.0, 1, None).unwrap();
    assert_closed(&r);
    assert!((r.bounds().max.y - 0.25).abs() < 1e-9);
    assert_eq!(mesh_of(&r).faces.len(), 10);
    let r2 = extrude(&b, &top, 0.1, 0.5, 3, None).unwrap();
    assert_closed(&r2);
    assert_eq!(mesh_of(&r2).faces.len(), 6 + 4 * 3);
    let tb = r2.bounds();
    assert!((tb.max.y - 0.25).abs() < 1e-9);
    // Inward pocket after an inset keeps the outside and loses volume.
    let i = inset(&b, &faces(&b, "front"), 0.04, 0.0, None).unwrap();
    let pocket = extrude(&i, &faces(&i, "new"), -0.05, 0.0, 1, None).unwrap();
    assert_closed(&pocket);
    let v0 = mesh_signed_volume(&tris_of(&b));
    let v1 = mesh_signed_volume(&tris_of(&pocket));
    let hole = (0.4 - 0.08) * (0.3 - 0.08) * 0.05;
    assert!((v0 - v1 - hole).abs() < 1e-9, "pocket volume {} vs {}", v0 - v1, hole);
    assert!(extrude(&b, &top, 0.0, 0.0, 1, None).is_err());
}

#[test]
fn material_paints_the_new_faces_and_keeps_the_old() {
    use crate::material::{BaseMaterial, MaterialSpec};
    let iron = MaterialSpec::new(BaseMaterial::parse("cast_iron").unwrap(), None, None, None, 0.0, 0.0, 1.0, 0).unwrap();
    let brass = MaterialSpec::new(BaseMaterial::parse("brass").unwrap(), None, None, None, 0.0, 0.0, 1.0, 0).unwrap();
    let b = test_box().apply_material(iron.clone());
    let top = faces(&b, "top");
    let r = extrude(&b, &top, 0.1, 0.0, 1, Some(&brass)).unwrap();
    assert!(r.material.is_none() && r.baked_materials.len() == 2);
    let pm = r.build_mesh("t".into(), "t".into());
    assert_eq!(pm.materials.len(), 2);
    let mut n_brass = 0;
    for (ti, t) in pm.triangles.iter().enumerate() {
        let m = pm.triangle_material(ti).expect("every triangle has a material");
        let cy = (t.v[0].y + t.v[1].y + t.v[2].y) / 3.0;
        // Colour follows the material (flat and toon export by colour).
        assert!(pm.colors[t.color_idx] == m.preview_color());
        if *m == brass {
            n_brass += 1;
            assert!(cy > 0.15 - 1e-9, "brass only on the extruded walls and cap");
        } else {
            assert!(*m == iron);
        }
    }
    assert_eq!(n_brass, 2 * 5, "four walls and the cap");
    // A second edit keeps both.
    let r2 = inset(&r, &faces(&r, "front"), 0.02, 0.0, None).unwrap();
    assert_eq!(r2.baked_materials.len(), 2);
    // One material for everything again -> a plain part material.
    let r3 = extrude(&b, &top, 0.1, 0.0, 1, Some(&iron)).unwrap();
    assert!(r3.material.as_ref() == Some(&iron) && r3.baked_materials.is_empty());
}

#[test]
fn bevel_edges_cases() {
    let b = test_box();
    let all = select_edges(&b, Some(30.0), None, None, None).unwrap();
    for segs in [1usize, 2, 3] {
        for profile in [0.25, 0.5, 0.8] {
            let r = bevel(&b, &all, 0.02, segs, profile, None).unwrap();
            assert_closed(&r);
            let bb = r.bounds();
            assert!((bb.max.x - 0.2).abs() < 1e-9 && (bb.max.y - 0.15).abs() < 1e-9);
            let v = mesh_signed_volume(&tris_of(&r));
            assert!(v < 0.4 * 0.3 * 0.2 && v > 0.4 * 0.3 * 0.2 * 0.95, "volume {v}");
        }
    }
    // Round bevel (segments 4) is close to the analytic rounded box volume.
    let r = bevel(&b, &all, 0.02, 6, 0.5, None).unwrap();
    let w = 0.02_f64;
    let exact = 0.4 * 0.3 * 0.2
        - (4.0 - std::f64::consts::PI) * w * w * (0.4 + 0.3 + 0.2 - 6.0 * w)
        - 8.0 * (w * w * w - std::f64::consts::PI / 6.0 * w * w * w);
    let v = mesh_signed_volume(&tris_of(&r));
    assert!((v - exact).abs() / exact < 0.002, "rounded volume {v} vs {exact}");
    // Top rim only (mitred corners), one edge only (strip ends in the side faces).
    let rim = select_edges(&b, Some(30.0), Some(&OnSpec::Named("top".into())), None, None).unwrap();
    assert_closed(&bevel(&b, &rim, 0.02, 3, 0.5, None).unwrap());
    let one = select_edges(&b, None, Some(&OnSpec::Named("front".into())), Some(Direction::Left), None).unwrap();
    let one = one.intersection(&rim).unwrap();
    assert_eq!(one.len(), 1);
    assert_closed(&bevel(&b, &one, 0.02, 2, 0.5, None).unwrap());
    // Vertical edges only.
    let vert = select_edges(&b, None, None, Some(Direction::Up), None).unwrap();
    assert_closed(&bevel(&b, &vert, 0.03, 4, 0.5, None).unwrap());
    // Too wide.
    assert!(bevel(&b, &all, 0.12, 2, 0.5, None).is_err());
    // A bevelled part is flagged for the realistic weighted default.
    let r = bevel(&b, &all, 0.02, 2, 0.5, None).unwrap();
    assert!(crate::shade::is_bevelled(&r));
}

#[test]
fn bevel_after_inset_and_extrude() {
    let b = test_box();
    let i = inset(&b, &faces(&b, "top"), 0.04, 0.0, None).unwrap();
    let e = extrude(&i, &faces(&i, "new"), 0.05, 0.0, 1, None).unwrap();
    assert_closed(&e);
    let sharp = select_edges(&e, Some(30.0), None, None, None).unwrap();
    let r = bevel(&e, &sharp, 0.008, 2, 0.5, None).unwrap();
    assert_closed(&r);
    // Selections made before the edits still apply (the top face kept its id).
    let top = faces(&b, "top");
    let e2 = extrude(&e, &top, 0.02, 0.0, 1, None).unwrap();
    assert_closed(&e2);
    assert!((e2.bounds().max.y - (0.15 + 0.07)).abs() < 1e-9);
    // Edges removed by a bevel give a clear error.
    let err = bevel(&r, &sharp, 0.004, 2, 0.5, None).unwrap_err();
    assert!(err.contains("no longer exist"), "{err}");
    // A selection from another part is refused.
    let other = Part::new_box(1.0, 1.0, 1.0, grey(), None, None).unwrap();
    assert!(inset(&other, &faces(&b, "top"), 0.01, 0.0, None).unwrap_err().contains("another part"));
}

#[test]
fn loop_cut_box_and_selection_survives() {
    let b = test_box();
    let vert = select_edges(&b, None, Some(&OnSpec::Named("front".into())), Some(Direction::Up), None).unwrap();
    let r = loop_cut(&b, &vert, 2).unwrap();
    assert_closed(&r);
    let m = mesh_of(&r);
    assert_eq!(m.faces.len(), 2 + 4 * 3);
    // "front" now resolves to its three pieces.
    let front = faces(&b, "front");
    let pieces = m.resolve_faces(&front, "t", "b").unwrap();
    assert_eq!(pieces.len(), 3);
    let ins = inset(&r, &front, 0.01, 0.0, None).unwrap();
    assert_closed(&ins);
    // A cut edge resolves to its pieces for bevel.
    let bv = bevel(&r, &vert, 0.01, 2, 0.5, None).unwrap();
    assert_closed(&bv);
    // Cylinder: a vertical edge cuts a ring round the side.
    let cyl = Part::new_cylinder(0.1, 0.3, 12, vec![grey()], None, None).unwrap();
    let side = select_edges(&cyl, None, None, Some(Direction::Up), None).unwrap();
    let c2 = loop_cut(&cyl, &side, 1).unwrap();
    assert_closed(&c2);
    assert_eq!(select_edges(&c2, None, None, None, Some(1)).unwrap().len(), 12);
}

#[test]
fn knife_imprint_and_groove() {
    let b = test_box();
    let front = faces(&b, "front");
    let slot = crate::curves::rect_outline(0.2, 0.02, 0.0).unwrap();
    let r = knife(&b, &slot, &front, &[(0.0, 0.05), (0.0, 0.0), (0.0, -0.05)], 0.0, 0.0, None).unwrap();
    assert_closed(&r);
    let slots = faces(&r, "new");
    assert_eq!(slots.len(), 3);
    let vents = extrude(&r, &slots, -0.015, 0.0, 1, None).unwrap();
    assert_closed(&vents);
    let v0 = mesh_signed_volume(&tris_of(&b));
    let v1 = mesh_signed_volume(&tris_of(&vents));
    assert!((v0 - v1 - 3.0 * 0.2 * 0.02 * 0.015).abs() < 1e-9);
    // Panel line groove.
    let panel = crate::curves::rect_outline(0.3, 0.2, 0.0).unwrap();
    let g = knife(&b, &panel, &front, &[(0.0, 0.0)], 0.003, 0.004, None).unwrap();
    assert_closed(&g);
    let gv = mesh_signed_volume(&tris_of(&g));
    let groove = ((0.3 + 0.004) * (0.2 + 0.004) - (0.3 - 0.004) * (0.2 - 0.004)) * 0.003;
    assert!((v0 - gv - groove).abs() < 1e-9, "groove volume {} vs {}", v0 - gv, groove);
    // Keyhole-like circle on the top.
    let circ = crate::curves::circle_outline(0.02, 16).unwrap();
    let k = knife(&b, &circ, &faces(&b, "top"), &[(0.05, 0.02)], 0.0, 0.0, None).unwrap();
    assert_closed(&k);
    // On a top face, x is the asset's left (+X) and y points to the back (-Z).
    let hole = faces(&k, "new");
    let km = mesh_of(&k);
    let hf = km.faces.iter().position(|f| hole.faces.contains(&f.id)).unwrap();
    let c = km.face_centroid(hf);
    assert!((c.x - 0.05).abs() < 1e-3 && (c.z + 0.02).abs() < 1e-3, "hole centre {c:?}");
    // Two opposite faces in one call: each gets every outline.
    let ends = faces(&b, "left").union(&faces(&b, "right")).unwrap();
    let short = crate::curves::rect_outline(0.1, 0.02, 0.0).unwrap();
    let e = knife(&b, &short, &ends, &[(0.0, 0.05), (0.0, -0.05)], 0.0, 0.0, None).unwrap();
    assert_closed(&e);
    let cut = faces(&e, "new");
    assert_eq!(cut.len(), 4);
    let em = mesh_of(&e);
    let xs: Vec<f64> = em.faces.iter().filter(|f| cut.faces.contains(&f.id)).map(|f| em.verts[f.verts[0]].x).collect();
    assert_eq!(xs.iter().filter(|x| **x > 0.0).count(), 2);
    // Too big, or overlapping.
    assert!(knife(&b, &panel, &faces(&b, "top"), &[(0.0, 0.0)], 0.0, 0.0, None).is_err());
    assert!(knife(&b, &slot, &front, &[(0.0, 0.0), (0.01, 0.005)], 0.0, 0.0, None).is_err());
}

#[test]
fn solidify_open_shell() {
    // An open 2x2 grid sheet.
    let mut verts = Vec::new();
    for j in 0..3 {
        for i in 0..3 {
            verts.push(Vec3::new(i as f64 * 0.1, 0.0, j as f64 * -0.1 + 0.05 * ((i == 1) as i32 as f64)));
        }
    }
    let mut fs = Vec::new();
    for j in 0..2 {
        for i in 0..2 {
            let a = j * 3 + i;
            fs.push(vec![a, a + 1, a + 4, a + 3]);
        }
    }
    let sheet = build_custom_cage(verts, fs, grey(), None, None).unwrap();
    assert!(!mesh_of(&sheet).is_closed());
    let s = solidify(&sheet, 0.01, None).unwrap();
    assert_closed(&s);
    let s2 = solidify(&sheet, -0.01, None).unwrap();
    assert_closed(&s2);
    assert!(solidify(&test_box(), 0.01, None).is_err());
}

#[test]
fn rivets_along_edges() {
    let b = test_box();
    let rim = select_edges(&b, Some(30.0), Some(&OnSpec::Named("top".into())), None, None).unwrap();
    // On the edges: the rim is one closed chain of 1.2 m -> 24 rivets at 5 cm.
    let spots = edge_spots(&rim, Some(0.05), None, 0.0, None).unwrap();
    assert_eq!(spots.len(), 24);
    for (p, n, _) in &spots {
        assert!((p.y - 0.15).abs() < 1e-9);
        assert!(n.y > 0.5, "normal points up and out");
    }
    // Inset onto the top face only: rivets lie on the top, 2 cm in.
    let on = faces(&b, "top");
    let spots = edge_spots(&rim, Some(0.05), None, 0.02, Some(&on)).unwrap();
    // 24 less one at each corner, where the rows of two edges meet 7 mm apart.
    assert_eq!(spots.len(), 20);
    for (p, n, _) in &spots {
        assert!((p.y - 0.15).abs() < 1e-9 && n.y > 0.999);
        assert!(p.x.abs() <= 0.18 + 1e-9 && p.z.abs() <= 0.08 + 1e-9);
    }
    // Every edge of the box, both sides.
    let all = select_edges(&b, Some(30.0), None, None, None).unwrap();
    let spots = edge_spots(&all, Some(0.1), None, 0.015, None).unwrap();
    // 4 edges of 0.4 (4 each), 4 of 0.3 (3 each), 4 of 0.2 (2 each), two rows each, less the
    // copies where rows cross near a face's corners (closer than 0.6 x spacing to a kept one).
    let full = 2 * (4 * 4 + 4 * 3 + 4 * 2);
    assert!(spots.len() < full && spots.len() >= full - 24, "{} spots", spots.len());
    for (i, a) in spots.iter().enumerate() {
        for b in &spots[..i] {
            assert!(a.0.sub(b.0).length() >= 0.06 - 1e-9 || a.1.dot(b.1) < 0.5, "rivets overlap at {:?}", a.0);
        }
    }
    // The long edges keep their full, even rows: the 0.4 m top-front edge still has 4 on the front.
    let front_top: Vec<_> = spots.iter().filter(|s| s.1.z > 0.99 && (s.0.y - 0.135).abs() < 1e-9).collect();
    assert_eq!(front_top.len(), 4);
    let rivet = Part::new_cylinder(0.006, 0.004, 8, vec![grey()], None, Some("rivet".into())).unwrap();
    let g = place_along_edges(&SceneNode::Part(rivet), &spots, None).unwrap();
    assert_eq!(g.children.len(), spots.len());
    // Each rivet touches the box from outside: its bounds meet the box's with no overlap.
    let half = [0.2, 0.15, 0.1];
    for c in &g.children {
        let bb = c.bounds();
        let lo = [bb.min.x, bb.min.y, bb.min.z];
        let hi = [bb.max.x, bb.max.y, bb.max.z];
        let overlap: Vec<f64> = (0..3).map(|k| hi[k].min(half[k]) - lo[k].max(-half[k])).collect();
        let pen = overlap.iter().cloned().fold(f64::INFINITY, f64::min);
        assert!(pen.abs() < 1e-6, "rivet bounds {bb:?} should touch the box (overlap {pen})");
    }
}

#[test]
fn weighted_normals_flat_on_faces() {
    for p in [
        Part::new_box_ex(0.4, 0.3, 0.2, grey(), None, Some(0.02), false, None, None, None).unwrap(),
        Part::new_box_ex(0.4, 0.3, 0.2, grey(), None, Some(0.02), true, None, None, None).unwrap(),
        bevel(&test_box(), &select_edges(&test_box(), Some(30.0), None, None, None).unwrap(), 0.02, 3, 0.5, None).unwrap(),
    ] {
        let w = part_with_shade(&p, ShadeMode::parse("weighted", None).unwrap());
        let pm = w.build_mesh("w".into(), "w".into());
        assert!(pm.is_smooth);
        let mut flat_checked = 0;
        let mut bent = 0;
        for t in &pm.triangles {
            let area = 0.5 * t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).length();
            // Triangles of the big flat faces (axis aligned normals).
            let axis = t.normal.x.abs().max(t.normal.y.abs()).max(t.normal.z.abs()) > 0.99999;
            if axis && area > 1e-3 {
                for vn in t.v_normals {
                    let ang = vn.dot(t.normal).clamp(-1.0, 1.0).acos().to_degrees();
                    assert!(ang < 1.0, "flat face normal off by {ang} degrees");
                }
                flat_checked += 1;
            } else if !axis {
                // Bevel faces shade smoothly (vertex normals differ from the facet).
                if t.v_normals.iter().any(|vn| vn.dot(t.normal) < 0.999) {
                    bent += 1;
                }
            }
        }
        assert!(flat_checked >= 6);
        assert!(bent > 0, "bevel faces should take blended normals");
    }
    // Plain apply on triangles of a box: corners stay hard (crease 60).
    let mut tris = tris_of(&test_box());
    apply_weighted_normals(&mut tris, 60.0);
    for t in &tris {
        for vn in t.v_normals {
            assert!(vn.dot(t.normal) > 0.9999);
        }
    }
}

#[test]
fn realistic_default_marks_bevelled_parts_only() {
    use crate::scene::Asset;
    use crate::style::StyleKind;
    let bev = Part::new_box_ex(0.4, 0.3, 0.2, grey(), None, Some(0.02), false, None, None, Some("bev".into())).unwrap();
    let plain = test_box().move_by(0.0, 0.0, 1.0, 0.0, 0.0, 0.0);
    let flat = part_with_shade(&bev, ShadeMode::Flat).named("flat".into()).unwrap().move_by(0.0, 0.0, 0.0, 1.0, 0.0, 0.0);
    let a = Asset::new("t".into(), vec![SceneNode::Part(bev), SceneNode::Part(plain), SceneNode::Part(flat)], None, None).unwrap();
    assert!(crate::shade::realistic_defaults(&a, StyleKind::Painted).is_none());
    let m = crate::shade::realistic_defaults(&a, StyleKind::Realistic).unwrap();
    let shades: Vec<_> = m.parts.iter().map(|p| p.game.shade).collect();
    assert!(matches!(shades[0], Some(ShadeMode::Weighted { auto: true, .. })));
    assert_eq!(shades[1], None);
    assert_eq!(shades[2], Some(ShadeMode::Flat));
    assert!(crate::shade::realistic_defaults(&m, StyleKind::Realistic).is_none());
    let sm = a.build_scene_mesh_for_style(StyleKind::Realistic).unwrap().0;
    assert!(sm.meshes[0].is_smooth);
    assert!(!sm.meshes[1].is_smooth);
    assert!(!sm.meshes[2].is_smooth);
    let sm_p = a.build_scene_mesh_for_style(StyleKind::Painted).unwrap().0;
    assert!(!sm_p.meshes[0].is_smooth);
}

#[test]
fn loft_loops_through_triangulated_sides() {
    // Loft sides come out as triangle pairs; edges(loop=) reads them as quads.
    use crate::rig::Section;
    let s = |y: f64, w: f64, h: f64| Section::new(Vec3::new(0.0, y, 0.0), w, h, 1.0).unwrap();
    let lo = Part::new_loft(&[s(0.0, 0.1, 0.1), s(0.2, 0.15, 0.1), s(0.4, 0.08, 0.08)], 12, grey(), true, Some("lo".into())).unwrap();
    let mut ys = Vec::new();
    for i in [0i64, 1, -1] {
        let l = select_edges(&lo, None, None, None, Some(i)).unwrap();
        assert_eq!(l.len(), 12, "loop {i} has one edge per side");
        let we = l.world_edges();
        let y = we[0].0.y;
        assert!(we.iter().all(|(a, b, _)| (a.y - y).abs() < 1e-6 && (b.y - y).abs() < 1e-6), "loop {i} is flat");
        ys.push(y);
    }
    assert!(ys[0] < ys[1] && ys[1] < ys[2], "loops ordered bottom to top: {ys:?}");
    assert!(select_edges(&lo, None, None, None, Some(3)).is_err());
    // A plain box has no loops, before and after the quad reading.
    assert!(select_edges(&test_box(), None, None, None, Some(0)).is_err());
}
