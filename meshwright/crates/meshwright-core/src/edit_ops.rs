//! Slice 21: operations on selected faces and edges (`inset`, `extrude`, `loop_cut`, `knife`,
//! `solidify`, and `along` for placing rivets and bolts along edges). `bevel` is in
//! `edit_bevel.rs`. Every operation keeps the mesh closed (when it was), keeps each face's
//! material, colour and texture, and can paint the faces it makes with `material=`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[path = "knife_curved.rs"]
mod knife_curved;

use crate::edit::{part_label, poly_normal, EFace, EditMesh, SelKind, Selection};
use crate::material::MaterialSpec;
use crate::math::{Anchor, AxisPos, Direction, Mat3, Vec3};
use crate::scene::{Group, Part, SceneNode};

fn check_pos(name: &str, v: f64) -> Result<(), String> {
    if !v.is_finite() || v <= 0.0 {
        return Err(format!("{name}: invalid value {v}; must be a positive number of metres"));
    }
    Ok(())
}

fn check_finite(name: &str, v: f64) -> Result<(), String> {
    if !v.is_finite() {
        return Err(format!("{name}: invalid value {v}; must be a finite number"));
    }
    Ok(())
}

/// Finish an edit: the mesh must still be closed if the input was.
fn finish(em: EditMesh, part: &Part, op: &str, was_closed: bool) -> Result<Part, String> {
    if was_closed && !em.is_closed() {
        return Err(format!(
            "{op}: editing part {:?} left {} open edges (internal error; please report the script)",
            part_label(part),
            em.open_edge_count()
        ));
    }
    em.into_part(part, op)
}

// ---------------------------------------------------------------------------------------------
// inset
// ---------------------------------------------------------------------------------------------

/// Inner polygon of a face inset by `amount` (constant-width frame).
fn inset_points(pts: &[Vec3], n: Vec3, amount: f64) -> Result<Vec<Vec3>, f64> {
    let m = pts.len();
    let mut out = Vec::with_capacity(m);
    for i in 0..m {
        let p_prev = pts[(i + m - 1) % m];
        let p = pts[i];
        let p_next = pts[(i + 1) % m];
        let e1 = p.sub(p_prev).normalize();
        let e2 = p_next.sub(p).normalize();
        let in1 = n.cross(e1);
        let in2 = n.cross(e2);
        let d = 1.0 + in1.dot(in2);
        if d < 0.05 {
            return Err(0.0);
        }
        out.push(p.add(in1.add(in2).scale(amount / d)));
    }
    // Every inner edge must keep its direction, and the polygon its winding.
    let mut narrow = f64::INFINITY;
    for i in 0..m {
        let a = pts[i];
        let b = pts[(i + 1) % m];
        let qa = out[i];
        let qb = out[(i + 1) % m];
        let ob = b.sub(a);
        let ib = qb.sub(qa);
        narrow = narrow.min(ob.length());
        if ib.dot(ob) <= 1e-12 * ob.length_sq().max(1e-12) {
            return Err(narrow);
        }
    }
    if poly_normal(&out).dot(n) <= 0.0 {
        return Err(narrow);
    }
    Ok(out)
}

/// `part.inset(faces, amount, depth=0, material=None)`: shrink each selected face inside a frame
/// of new faces `amount` wide, and push it in by `depth` on straight walls (a recessed panel;
/// negative raises it). `material=` paints the inset faces.
pub fn inset(
    part: &Part,
    sel: &Selection,
    amount: f64,
    depth: f64,
    material: Option<&MaterialSpec>,
) -> Result<Part, String> {
    check_pos("amount", amount)?;
    check_finite("depth", depth)?;
    let label = part_label(part);
    let mut em = EditMesh::from_part(part)?;
    let was_closed = em.is_closed();
    let faces = em.resolve_faces(sel, "inset", &label)?;
    let mat = material.map(|m| em.intern_material(m));
    let mut new_ids = Vec::new();
    for fi in faces {
        let n = em.face_normal(fi);
        let pts = em.face_points(fi);
        let inner = inset_points(&pts, n, amount).map_err(|w| {
            format!(
                "inset: amount {amount} is too large for a face of part {label:?} (its shortest \
                 side is {:.4} m); use an amount under about a third of the face's narrowest width",
                if w.is_finite() { w } else { 0.0 }
            )
        })?;
        let face = em.faces[fi].clone();
        let mut qs = Vec::with_capacity(inner.len());
        for q in inner {
            qs.push(em.add_vert(q));
        }
        let m = face.verts.len();
        for i in 0..m {
            let (a, b) = (face.verts[i], face.verts[(i + 1) % m]);
            let id = em.new_id();
            em.faces.push(EFace {
                verts: vec![a, b, qs[(i + 1) % m], qs[i]],
                color_idx: face.color_idx,
                texture_idx: face.texture_idx,
                material_idx: face.material_idx,
                id,
            });
        }
        em.faces[fi].verts = qs;
        new_ids.push(em.faces[fi].id);
    }
    // Recess (or raise) the inset faces on straight walls.
    let inset_faces: Vec<usize> = (0..em.faces.len())
        .filter(|&i| new_ids.contains(&em.faces[i].id))
        .collect();
    if depth.abs() > 1e-9 {
        for &fi in &inset_faces {
            extrude_regions(&mut em, &[fi], -depth, 0.0, 1, None, false);
        }
    }
    if let Some(mi) = mat {
        for &fi in &inset_faces {
            em.faces[fi].material_idx = Some(mi);
        }
    }
    em.last_new = new_ids;
    finish(em, part, "inset", was_closed)
}

// ---------------------------------------------------------------------------------------------
// extrude
// ---------------------------------------------------------------------------------------------

/// Connected regions (by shared edges) of the given faces.
fn face_regions(em: &EditMesh, faces: &[usize]) -> Vec<Vec<usize>> {
    let set: HashSet<usize> = faces.iter().copied().collect();
    let de = em.directed_edges();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for &f0 in faces {
        if !seen.insert(f0) {
            continue;
        }
        let mut region = vec![f0];
        let mut stack = vec![f0];
        while let Some(f) = stack.pop() {
            let vs = &em.faces[f].verts;
            let n = vs.len();
            for k in 0..n {
                if let Some(&g) = de.get(&(vs[(k + 1) % n], vs[k])) {
                    if set.contains(&g) && seen.insert(g) {
                        region.push(g);
                        stack.push(g);
                    }
                }
            }
        }
        region.sort_unstable();
        out.push(region);
    }
    out
}

/// Extrude whole regions of faces; returns the new wall face ids and the cap face ids.
#[allow(clippy::too_many_arguments)]
pub(crate) fn extrude_regions(
    em: &mut EditMesh,
    faces: &[usize],
    distance: f64,
    taper: f64,
    steps: usize,
    mat: Option<usize>,
    paint_caps: bool,
) -> (Vec<u64>, Vec<u64>) {
    let regions = face_regions(em, faces);
    let mut walls = Vec::new();
    let mut caps = Vec::new();
    for region in regions {
        let rset: HashSet<usize> = region.iter().copied().collect();
        // Region normal and centroid (area weighted).
        let mut nsum = Vec3::ZERO;
        let mut csum = Vec3::ZERO;
        let mut asum = 0.0;
        for &f in &region {
            let pts = em.face_points(f);
            let raw = crate::edit::poly_normal_raw(&pts);
            let a = 0.5 * raw.length();
            nsum = nsum.add(raw);
            csum = csum.add(em.face_centroid(f).scale(a));
            asum += a;
        }
        let nrm = nsum.normalize();
        let cen = if asum > 0.0 { csum.scale(1.0 / asum) } else { em.face_centroid(region[0]) };
        let de = em.directed_edges();
        // Boundary directed edges (a -> b as the region's face uses it).
        let mut boundary: Vec<(usize, usize, usize)> = Vec::new();
        for &f in &region {
            let vs = em.faces[f].verts.clone();
            let n = vs.len();
            for k in 0..n {
                let (a, b) = (vs[k], vs[(k + 1) % n]);
                let inner = de.get(&(b, a)).is_some_and(|g| rset.contains(g));
                if !inner {
                    boundary.push((a, b, f));
                }
            }
        }
        let bverts: BTreeSet<usize> = boundary.iter().flat_map(|&(a, b, _)| [a, b]).collect();
        let place = |p: Vec3, t: f64| -> Vec3 {
            let rel = p.sub(cen);
            let h = rel.dot(nrm);
            let flat = rel.sub(nrm.scale(h));
            let s = 1.0 - taper * t;
            cen.add(flat.scale(s)).add(nrm.scale(h + distance * t))
        };
        // Rings of boundary vertices per step (ring 0 is the original).
        let mut rings: Vec<HashMap<usize, usize>> = vec![bverts.iter().map(|&v| (v, v)).collect()];
        for s in 1..=steps {
            let t = s as f64 / steps as f64;
            let mut ring = HashMap::new();
            for &v in &bverts {
                let p = place(em.verts[v], t);
                ring.insert(v, em.add_vert(p));
            }
            rings.push(ring);
        }
        // Interior vertices of the region move with the cap.
        let mut interior: BTreeSet<usize> = BTreeSet::new();
        for &f in &region {
            for &v in &em.faces[f].verts {
                if !bverts.contains(&v) {
                    interior.insert(v);
                }
            }
        }
        for v in interior {
            em.verts[v] = place(em.verts[v], 1.0);
        }
        let top = rings[steps].clone();
        for &f in &region {
            let face = &mut em.faces[f];
            for v in &mut face.verts {
                if let Some(&nv) = top.get(v) {
                    *v = nv;
                }
            }
            if paint_caps {
                if let Some(mi) = mat {
                    face.material_idx = Some(mi);
                }
            }
            caps.push(face.id);
        }
        for &(a, b, f) in &boundary {
            let src = em.faces[f].clone();
            for s in 1..=steps {
                let (r0, r1) = (&rings[s - 1], &rings[s]);
                let id = em.new_id();
                em.faces.push(EFace {
                    verts: vec![r0[&a], r0[&b], r1[&b], r1[&a]],
                    color_idx: src.color_idx,
                    texture_idx: src.texture_idx,
                    material_idx: mat.or(src.material_idx),
                    id,
                });
                walls.push(id);
            }
        }
    }
    (walls, caps)
}

/// `part.extrude(faces, distance, taper=0, steps=1, material=None)`: push each connected region
/// of selected faces out along its normal by `distance` (negative pushes in), building walls.
/// `taper` shrinks the moved faces by that fraction (0.2 = 80 % size); `steps` splits the walls.
pub fn extrude(
    part: &Part,
    sel: &Selection,
    distance: f64,
    taper: f64,
    steps: usize,
    material: Option<&MaterialSpec>,
) -> Result<Part, String> {
    check_finite("distance", distance)?;
    if distance.abs() < 1e-7 {
        return Err("extrude: distance must not be 0 (positive pushes out, negative pushes in)".into());
    }
    check_finite("taper", taper)?;
    if taper >= 1.0 {
        return Err(format!("taper: invalid value {taper}; must be below 1 (1 would shrink the faces to a point)"));
    }
    if steps == 0 || steps > 64 {
        return Err(format!("steps: invalid value {steps}; must be between 1 and 64"));
    }
    let label = part_label(part);
    let mut em = EditMesh::from_part(part)?;
    let was_closed = em.is_closed();
    let faces = em.resolve_faces(sel, "extrude", &label)?;
    let mat = material.map(|m| em.intern_material(m));
    let (_, caps) = extrude_regions(&mut em, &faces, distance, taper, steps, mat, true);
    em.last_new = caps;
    finish(em, part, "extrude", was_closed)
}

// ---------------------------------------------------------------------------------------------
// loop_cut
// ---------------------------------------------------------------------------------------------

/// `part.loop_cut(edges, count=1)`: cut `count` evenly spaced loops across the ring of quads that
/// each selected edge crosses (select a vertical edge of a box to cut round it horizontally).
pub fn loop_cut(part: &Part, sel: &Selection, count: usize) -> Result<Part, String> {
    if count == 0 || count > 64 {
        return Err(format!("count: invalid value {count}; must be between 1 and 64"));
    }
    let label = part_label(part);
    let mut em = EditMesh::from_part(part)?;
    let was_closed = em.is_closed();
    let seeds = em.resolve_edges(sel, "loop_cut", &label)?;
    let seed_pos: Vec<(Vec3, Vec3)> = seeds.iter().map(|&(a, b)| (em.verts[a], em.verts[b])).collect();
    let mut new_ids = Vec::new();
    let mut done: Vec<(Vec3, Vec3)> = Vec::new();
    for (pa, pb) in seed_pos {
        // Edges already cut by an earlier ring are skipped.
        let same = |p: Vec3, q: Vec3| p.sub(q).length() < 1e-9;
        if done.iter().any(|&(x, y)| (same(x, pa) && same(y, pb)) || (same(x, pb) && same(y, pa))) {
            continue;
        }
        let find = |em: &EditMesh, p: Vec3| em.verts.iter().position(|&q| q.sub(p).length() < 1e-9);
        let (Some(a), Some(b)) = (find(&em, pa), find(&em, pb)) else { continue };
        let cut = cut_ring(&mut em, a, b, count)?;
        done.extend(cut.1);
        new_ids.extend(cut.0);
    }
    em.last_new = new_ids;
    finish(em, part, "loop_cut", was_closed)
}

type RingCut = (Vec<u64>, Vec<(Vec3, Vec3)>);

fn cut_ring(em: &mut EditMesh, a: usize, b: usize, count: usize) -> Result<RingCut, String> {
    let ef = em.edge_faces();
    let key = |x: usize, y: usize| if x < y { (x, y) } else { (y, x) };
    // Walk the ring of quads in both directions from edge (a, b).
    let mut ring_edges: Vec<(usize, usize)> = vec![(a, b)];
    let mut quads: Vec<(usize, (usize, usize), (usize, usize))> = Vec::new();
    let mut quad_set: HashSet<usize> = HashSet::new();
    let mut edge_set: HashSet<(usize, usize)> = HashSet::from([key(a, b)]);
    let start_faces = ef.get(&key(a, b)).cloned().unwrap_or_default();
    for &f0 in &start_faces {
        let mut cur_edge = (a, b);
        let mut f = f0;
        loop {
            if quad_set.contains(&f) || em.faces[f].verts.len() != 4 {
                break;
            }
            let vs = &em.faces[f].verts;
            let pos = (0..4).find(|&k| {
                let (x, y) = (vs[k], vs[(k + 1) % 4]);
                key(x, y) == key(cur_edge.0, cur_edge.1)
            });
            let Some(k) = pos else { break };
            let opp = (vs[(k + 2) % 4], vs[(k + 3) % 4]);
            // Orient both ring edges along the same direction (a-side to b-side).
            let e_in = (vs[k], vs[(k + 1) % 4]);
            let e_out = (opp.1, opp.0);
            quads.push((f, e_in, e_out));
            quad_set.insert(f);
            if !edge_set.insert(key(opp.0, opp.1)) {
                break;
            }
            ring_edges.push(e_out);
            let next = ef.get(&key(opp.0, opp.1)).and_then(|fs| fs.iter().copied().find(|&g| g != f));
            match next {
                Some(g) => {
                    f = g;
                    cur_edge = e_out;
                }
                None => break,
            }
        }
    }
    if quads.is_empty() {
        return Err("loop_cut: the selected edge has no four-sided face beside it to cut across \
                    (loop cuts run through quads; cut a box, cage, lathe side or loft)"
            .to_string());
    }
    // New vertices along every ring edge, keyed by the directed edge.
    let mut splits: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    let mut cut_pos = Vec::new();
    for &(x, y) in &ring_edges {
        if splits.contains_key(&(x, y)) || splits.contains_key(&(y, x)) {
            continue;
        }
        let (px, py) = (em.verts[x], em.verts[y]);
        cut_pos.push((px, py));
        let mut vs = Vec::with_capacity(count);
        for j in 1..=count {
            let t = j as f64 / (count + 1) as f64;
            vs.push(em.add_vert(px.add(py.sub(px).scale(t))));
        }
        splits.insert((x, y), vs);
    }
    let along = |x: usize, y: usize, splits: &HashMap<(usize, usize), Vec<usize>>| -> Vec<usize> {
        if let Some(v) = splits.get(&(x, y)) {
            let mut o = vec![x];
            o.extend(v.iter().copied());
            o.push(y);
            o
        } else {
            let v = &splits[&(y, x)];
            let mut o = vec![x];
            o.extend(v.iter().rev().copied());
            o.push(y);
            o
        }
    };
    let mut new_ids = Vec::new();
    let mut remove: BTreeSet<usize> = BTreeSet::new();
    for &(f, e_in, e_out) in &quads {
        // Quad loop: e_in.0 -> e_in.1 -> e_out.1 -> e_out.0 (e_out runs parallel to e_in).
        let side_a = along(e_in.0, e_in.1, &splits);
        let side_d = along(e_out.0, e_out.1, &splits);
        let src = em.faces[f].clone();
        for j in 0..=count {
            let id = em.new_id();
            em.parents.insert(id, src.id);
            em.faces.push(EFace {
                verts: vec![side_a[j], side_a[j + 1], side_d[j + 1], side_d[j]],
                color_idx: src.color_idx,
                texture_idx: src.texture_idx,
                material_idx: src.material_idx,
                id,
            });
            new_ids.push(id);
        }
        remove.insert(f);
    }
    // Other faces on a split edge (the ends of an open ring) get the new vertices inserted.
    for fi in 0..em.faces.len() {
        if remove.contains(&fi) {
            continue;
        }
        let vs = em.faces[fi].verts.clone();
        let n = vs.len();
        let mut out = Vec::with_capacity(n + count);
        let mut changed = false;
        for k in 0..n {
            let (x, y) = (vs[k], vs[(k + 1) % n]);
            out.push(x);
            if splits.contains_key(&(x, y)) || splits.contains_key(&(y, x)) {
                let mid = along(x, y, &splits);
                out.extend(mid[1..mid.len() - 1].iter().copied());
                changed = true;
            }
        }
        if changed {
            em.faces[fi].verts = out;
        }
    }
    let mut idx = 0usize;
    em.faces.retain(|_| {
        let keep = !remove.contains(&idx);
        idx += 1;
        keep
    });
    Ok((new_ids, cut_pos))
}

// ---------------------------------------------------------------------------------------------
// knife
// ---------------------------------------------------------------------------------------------

type P2 = (f64, f64);

fn cross2(o: P2, a: P2, b: P2) -> f64 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

fn area2(poly: &[P2]) -> f64 {
    let n = poly.len();
    (0..n).map(|i| poly[i].0 * poly[(i + 1) % n].1 - poly[(i + 1) % n].0 * poly[i].1).sum()
}

fn seg_cross(p1: P2, p2: P2, q1: P2, q2: P2) -> bool {
    let d1 = cross2(q1, q2, p1);
    let d2 = cross2(q1, q2, p2);
    let d3 = cross2(p1, p2, q1);
    let d4 = cross2(p1, p2, q2);
    ((d1 > 1e-14 && d2 < -1e-14) || (d1 < -1e-14 && d2 > 1e-14))
        && ((d3 > 1e-14 && d4 < -1e-14) || (d3 < -1e-14 && d4 > 1e-14))
}

fn point_in_poly(p: P2, poly: &[P2]) -> bool {
    let n = poly.len();
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a.1 > p.1) != (b.1 > p.1) {
            let x = a.0 + (p.1 - a.1) * (b.0 - a.0) / (b.1 - a.1);
            if p.0 < x {
                inside = !inside;
            }
        }
    }
    inside
}

/// Signed distance from a point to a polygon's boundary (2D).
fn dist_to_poly_edges(p: P2, poly: &[P2]) -> f64 {
    let n = poly.len();
    let mut best = f64::INFINITY;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let ab = (b.0 - a.0, b.1 - a.1);
        let l2 = ab.0 * ab.0 + ab.1 * ab.1;
        let t = if l2 > 0.0 { (((p.0 - a.0) * ab.0 + (p.1 - a.1) * ab.1) / l2).clamp(0.0, 1.0) } else { 0.0 };
        let q = (a.0 + ab.0 * t, a.1 + ab.1 * t);
        best = best.min(((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sqrt());
    }
    best
}

/// Offset a CCW polygon outward (positive) or inward (negative) with mitred corners.
fn offset_poly(poly: &[P2], d: f64) -> Vec<P2> {
    let n = poly.len();
    (0..n)
        .map(|i| {
            let (p0, p, p1) = (poly[(i + n - 1) % n], poly[i], poly[(i + 1) % n]);
            let e1 = { let v = (p.0 - p0.0, p.1 - p0.1); let l = (v.0 * v.0 + v.1 * v.1).sqrt(); (v.0 / l, v.1 / l) };
            let e2 = { let v = (p1.0 - p.0, p1.1 - p.1); let l = (v.0 * v.0 + v.1 * v.1).sqrt(); (v.0 / l, v.1 / l) };
            // Outward normals of a CCW polygon are to the right of each edge.
            let o1 = (e1.1, -e1.0);
            let o2 = (e2.1, -e2.0);
            let dd = 1.0 + o1.0 * o2.0 + o1.1 * o2.1;
            let k = if dd > 0.05 { d / dd } else { d / 0.05 };
            (p.0 + (o1.0 + o2.0) * k, p.1 + (o1.1 + o2.1) * k)
        })
        .collect()
}

/// Cut `holes` (CCW, strictly inside) into the face `outer` (CCW). Returns the two simple
/// polygons left around the holes, as index sequences into `outer` (`Ok(i)` = outer index i,
/// `Err((h, j))` = hole h vertex j), joined by bridges running through every hole in turn.
#[allow(clippy::type_complexity)]
fn bridge_holes(outer: &[P2], holes: &[Vec<P2>]) -> Option<[Vec<Result<usize, (usize, usize)>>; 2]> {
    let all_edges = |exclude: &[P2]| -> Vec<(P2, P2)> {
        let mut es = Vec::new();
        let mut push_poly = |poly: &[P2]| {
            let n = poly.len();
            for i in 0..n {
                es.push((poly[i], poly[(i + 1) % n]));
            }
        };
        push_poly(outer);
        for h in holes {
            push_poly(h);
        }
        let _ = exclude;
        es
    };
    let edges = all_edges(&[]);
    let valid = |a: P2, b: P2, extra: &[(P2, P2)]| -> bool {
        let mid = ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
        if !point_in_poly(mid, outer) || holes.iter().any(|h| point_in_poly(mid, h)) {
            return false;
        }
        !edges.iter().chain(extra.iter()).any(|&(p, q)| {
            let shares = p == a || p == b || q == a || q == b;
            !shares && seg_cross(a, b, p, q)
        })
    };
    for axis in 0..2 {
        let key = |p: P2| if axis == 0 { (p.0, p.1) } else { (p.1, p.0) };
        let mut order: Vec<usize> = (0..holes.len()).collect();
        order.sort_by(|&x, &y| {
            let cx = holes[x].iter().map(|&p| key(p).0).sum::<f64>() / holes[x].len() as f64;
            let cy = holes[y].iter().map(|&p| key(p).0).sum::<f64>() / holes[y].len() as f64;
            cx.total_cmp(&cy)
        });
        let lo = |h: usize| -> usize {
            (0..holes[h].len())
                .min_by(|&i, &j| {
                    let (a, b) = (key(holes[h][i]), key(holes[h][j]));
                    a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
                })
                .unwrap()
        };
        let hi = |h: usize| -> usize {
            (0..holes[h].len())
                .max_by(|&i, &j| {
                    let (a, b) = (key(holes[h][i]), key(holes[h][j]));
                    a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
                })
                .unwrap()
        };
        let mut bridges: Vec<(P2, P2)> = Vec::new();
        let mut ok = true;
        for w in order.windows(2) {
            let (a, b) = (holes[w[0]][hi(w[0])], holes[w[1]][lo(w[1])]);
            if !valid(a, b, &bridges) {
                ok = false;
                break;
            }
            bridges.push((a, b));
        }
        if !ok {
            continue;
        }
        let first = order[0];
        let last = *order.last().unwrap();
        let h_first = holes[first][lo(first)];
        let h_last = holes[last][hi(last)];
        let mut cand1: Vec<usize> = (0..outer.len()).collect();
        let d = |a: P2, b: P2| (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2);
        cand1.sort_by(|&i, &j| d(outer[i], h_first).total_cmp(&d(outer[j], h_first)).then(i.cmp(&j)));
        let Some(o1) = cand1.into_iter().find(|&i| valid(outer[i], h_first, &bridges)) else { continue };
        bridges.push((outer[o1], h_first));
        let mut cand2: Vec<usize> = (0..outer.len()).filter(|&i| i != o1).collect();
        cand2.sort_by(|&i, &j| d(outer[i], h_last).total_cmp(&d(outer[j], h_last)).then(i.cmp(&j)));
        let Some(o2) = cand2.into_iter().find(|&i| valid(outer[i], h_last, &bridges)) else { continue };
        // Piece 1: o1 ->(outer fwd)-> o2 -> last hole backward from hi to lo -> ... -> first hole lo -> o1.
        // Piece 2: o2 ->(outer fwd)-> o1 -> first hole backward from lo to hi -> ... -> last hole hi -> o2.
        let n = outer.len();
        let walk_outer = |from: usize, to: usize| -> Vec<Result<usize, (usize, usize)>> {
            let mut v = Vec::new();
            let mut i = from;
            loop {
                v.push(Ok(i));
                if i == to {
                    break;
                }
                i = (i + 1) % n;
            }
            v
        };
        let walk_hole_back = |h: usize, from: usize, to: usize| -> Vec<Result<usize, (usize, usize)>> {
            let m = holes[h].len();
            let mut v = Vec::new();
            let mut i = from;
            loop {
                v.push(Err((h, i)));
                if i == to {
                    break;
                }
                i = (i + m - 1) % m;
            }
            v
        };
        let mut p1 = walk_outer(o1, o2);
        for &h in order.iter().rev() {
            p1.extend(walk_hole_back(h, hi(h), lo(h)));
        }
        let mut p2 = walk_outer(o2, o1);
        for &h in order.iter() {
            p2.extend(walk_hole_back(h, lo(h), hi(h)));
        }
        return Some([p1, p2]);
    }
    None
}

/// Plane frame of a face region as the script sees it: `(origin, across, up, normal)` in the
/// part's own space. `across` and `up` are the face's left and up as seen from outside; on top
/// faces up points to the back, on bottom faces to the front.
fn region_frame(em: &EditMesh, faces: &[usize], t: crate::math::RigidTransform) -> (Vec3, Vec3, Vec3, Vec3) {
    let mut nsum = Vec3::ZERO;
    let mut csum = Vec3::ZERO;
    let mut asum = 0.0;
    for &f in faces {
        let raw = crate::edit::poly_normal_raw(&em.face_points(f));
        let a = 0.5 * raw.length();
        nsum = nsum.add(raw);
        csum = csum.add(em.face_centroid(f).scale(a));
        asum += a;
    }
    let n = nsum.normalize();
    let c = if asum > 0.0 { csum.scale(1.0 / asum) } else { em.face_centroid(faces[0]) };
    let nw = t.transform_normal(n).normalize();
    let upw = if nw.y.abs() < 0.9 {
        Vec3::new(0.0, 1.0, 0.0)
    } else if nw.y > 0.0 {
        Vec3::new(0.0, 0.0, -1.0)
    } else {
        Vec3::new(0.0, 0.0, 1.0)
    };
    let vw = upw.sub(nw.scale(upw.dot(nw))).normalize();
    let inv = t.inverse();
    let v = inv.transform_normal(vw).normalize();
    let v = v.sub(n.scale(v.dot(n))).normalize();
    let u = v.cross(n);
    (c, u, v, n)
}

/// `part.knife(shape, on=faces, at=(0, 0) | [(x, y), ...], depth=0.002, width=0.003,
/// material=None)`: cut a panel line (a groove `width` wide and `depth` deep) along the outline
/// `shape` on the selected face(s), once per `at` position. `depth=0` only imprints the outline,
/// making a face that `part.faces("new")` selects (to extrude a vent or a slot).
#[allow(clippy::too_many_arguments)]
pub fn knife(
    part: &Part,
    shape: &[(f64, f64)],
    on: &Selection,
    at: &[(f64, f64)],
    depth: f64,
    width: f64,
    material: Option<&MaterialSpec>,
) -> Result<Part, String> {
    check_finite("depth", depth)?;
    check_finite("width", width)?;
    if depth < 0.0 {
        return Err(format!("depth: invalid value {depth}; must be >= 0 (0 only imprints the outline)"));
    }
    if depth > 0.0 && width <= 0.0 {
        return Err(format!("width: invalid value {width}; a groove (depth > 0) needs width > 0"));
    }
    if shape.len() < 3 {
        return Err(format!("shape: got {} point(s); an outline needs at least 3 (x, y) points", shape.len()));
    }
    if at.is_empty() {
        return Err("at: give at least one (x, y) position".into());
    }
    let label = part_label(part);
    let mut em = EditMesh::from_part(part)?;
    let was_closed = em.is_closed();
    let all_faces = em.resolve_faces(on, "knife", &label)?;
    // Coplanar groups of the selected faces: each group gets every outline (so `on=` two
    // opposite ends cuts the same slots in both).
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for &fi in &all_faces {
        let nf = em.face_normal(fi);
        let pf = em.verts[em.faces[fi].verts[0]];
        let hit = groups.iter_mut().find(|g| {
            let g0 = g[0];
            let ng = em.face_normal(g0);
            let pg = em.verts[em.faces[g0].verts[0]];
            ng.dot(nf) > 0.9998 && pf.sub(pg).dot(ng).abs() < 1e-6
        });
        match hit {
            Some(g) => g.push(fi),
            None => groups.push(vec![fi]),
        }
    }
    let mut base: Vec<P2> = shape.to_vec();
    if area2(&base) < 0.0 {
        base.reverse();
    }
    if area2(&base).abs() < 1e-14 {
        return Err("shape: the outline has zero area".into());
    }
    let groove = depth > 0.0;
    // Outline actually imprinted (outer edge of the groove when cutting one).
    let cut_shape = if groove { offset_poly(&base, width * 0.5) } else { base.clone() };
    if groove {
        let inner = offset_poly(&base, -width * 0.5);
        if area2(&inner) <= 0.0 {
            return Err(format!("width: groove width {width} is too wide for the outline"));
        }
    }
    // Group outlines by the face that holds them (with the frame of the face's group).
    let mut per_face: BTreeMap<usize, (Vec3, Vec3, Vec<Vec<Vec3>>)> = BTreeMap::new();
    for faces in &groups {
        let (c, u, v, n) = region_frame(&em, faces, part.transform);
        for (k, &(ax, ay)) in at.iter().enumerate() {
            check_finite("at", ax)?;
            check_finite("at", ay)?;
            let pts3: Vec<Vec3> = cut_shape
                .iter()
                .map(|&(x, y)| c.add(u.scale(x + ax)).add(v.scale(y + ay)))
                .collect();
            let mut found = None;
            for &fi in faces {
                let fp = em.face_points(fi);
                let fnrm = em.face_normal(fi);
                if fnrm.dot(n) < 0.999 {
                    continue;
                }
                let (fu, fv) =
                    (u.sub(fnrm.scale(u.dot(fnrm))).normalize(), v.sub(fnrm.scale(v.dot(fnrm))).normalize());
                let o = fp[0];
                let to2 = |p: Vec3| -> P2 { (p.sub(o).dot(fu), p.sub(o).dot(fv)) };
                let poly: Vec<P2> = fp.iter().map(|&p| to2(p)).collect();
                let q: Vec<P2> = pts3.iter().map(|&p| to2(p)).collect();
                let margin = 1e-4;
                if q.iter().all(|&p| point_in_poly(p, &poly) && dist_to_poly_edges(p, &poly) > margin)
                    && !q.iter().enumerate().any(|(i, &a)| {
                        let b = q[(i + 1) % q.len()];
                        (0..poly.len()).any(|j| seg_cross(a, b, poly[j], poly[(j + 1) % poly.len()]))
                    })
                {
                    // Project onto the face plane.
                    let proj: Vec<Vec3> =
                        pts3.iter().map(|&p| p.sub(fnrm.scale(p.sub(o).dot(fnrm)))).collect();
                    found = Some((fi, proj));
                    break;
                }
            }
            let Some((fi, proj)) = found else {
                // Slice 34: an outline across several faces of a curved part.
                if groups.len() > 1 || faces.len() > 1 {
                    return knife_curved::knife_curved(part, &base, on, at, depth, width, material);
                }
                return Err(format!(
                    "knife: outline {} (at {:?}) does not fit inside one face of selection {} on \
                     part {label:?}; keep it 0.1 mm or more inside the face's edges",
                    k + 1,
                    (ax, ay),
                    on.label,
                ));
            };
            per_face.entry(fi).or_insert_with(|| (u, v, Vec::new())).2.push(proj);
        }
    }
    let mat = material.map(|m| em.intern_material(m));
    let mut new_faces_idx: Vec<usize> = Vec::new();
    let mut remove: BTreeSet<usize> = BTreeSet::new();
    for (fi, (u, v, outlines)) in per_face {
        let face = em.faces[fi].clone();
        let fp = em.face_points(fi);
        let fnrm = em.face_normal(fi);
        let (fu, fv) = (u.sub(fnrm.scale(u.dot(fnrm))).normalize(), v.sub(fnrm.scale(v.dot(fnrm))).normalize());
        let o = fp[0];
        let to2 = |p: Vec3| -> P2 { (p.sub(o).dot(fu), p.sub(o).dot(fv)) };
        let outer: Vec<P2> = fp.iter().map(|&p| to2(p)).collect();
        let holes: Vec<Vec<P2>> = outlines.iter().map(|ol| ol.iter().map(|&p| to2(p)).collect()).collect();
        // Holes must not overlap each other.
        for i in 0..holes.len() {
            for j in (i + 1)..holes.len() {
                let overlap = holes[i].iter().any(|&p| point_in_poly(p, &holes[j]))
                    || holes[j].iter().any(|&p| point_in_poly(p, &holes[i]))
                    || (0..holes[i].len()).any(|a| {
                        (0..holes[j].len()).any(|b| {
                            seg_cross(
                                holes[i][a],
                                holes[i][(a + 1) % holes[i].len()],
                                holes[j][b],
                                holes[j][(b + 1) % holes[j].len()],
                            )
                        })
                    });
                if overlap {
                    return Err(format!("knife: two outlines overlap on a face of part {label:?}; space the `at` positions further apart"));
                }
            }
        }
        let Some(pieces) = bridge_holes(&outer, &holes) else {
            return Err(format!(
                "knife: could not fit {} outline(s) into one face of part {label:?}; cut them \
                 with separate knife calls or space them further apart",
                holes.len()
            ));
        };
        let hole_vs: Vec<Vec<usize>> = outlines
            .iter()
            .map(|ol| ol.iter().map(|&p| em.add_vert(p)).collect())
            .collect();
        for piece in pieces {
            let mut vs: Vec<usize> = piece
                .iter()
                .map(|r| match *r {
                    Ok(i) => face.verts[i],
                    Err((h, j)) => hole_vs[h][j],
                })
                .collect();
            vs.dedup();
            if vs.len() >= 2 && vs[0] == *vs.last().unwrap() {
                vs.pop();
            }
            let id = em.new_id();
            em.parents.insert(id, face.id);
            em.faces.push(EFace { verts: vs, color_idx: face.color_idx, texture_idx: face.texture_idx, material_idx: face.material_idx, id });
        }
        for hv in hole_vs {
            let id = em.new_id();
            em.parents.insert(id, face.id);
            em.faces.push(EFace { verts: hv, color_idx: face.color_idx, texture_idx: face.texture_idx, material_idx: face.material_idx, id });
            new_faces_idx.push(em.faces.len() - 1);
        }
        remove.insert(fi);
    }
    // Groove: inset each imprinted face by `width`, then sink the frame by `depth`.
    let mut panel_ids: Vec<u64> = new_faces_idx.iter().map(|&i| em.faces[i].id).collect();
    if groove {
        let mut bands: Vec<usize> = Vec::new();
        for &fi in &new_faces_idx {
            let nrm = em.face_normal(fi);
            let pts = em.face_points(fi);
            let inner = inset_points(&pts, nrm, width).map_err(|_| {
                format!("knife: groove width {width} is too wide for the outline on part {label:?}")
            })?;
            let face = em.faces[fi].clone();
            let qs: Vec<usize> = inner.into_iter().map(|q| em.add_vert(q)).collect();
            let m = face.verts.len();
            for i in 0..m {
                let id = em.new_id();
                em.faces.push(EFace {
                    verts: vec![face.verts[i], face.verts[(i + 1) % m], qs[(i + 1) % m], qs[i]],
                    color_idx: face.color_idx,
                    texture_idx: face.texture_idx,
                    material_idx: face.material_idx,
                    id,
                });
                bands.push(em.faces.len() - 1);
            }
            em.faces[fi].verts = qs;
        }
        // Remove the replaced faces first (indices of new faces are above them).
        let removed: Vec<usize> = remove.iter().copied().collect();
        let shift = |i: usize| i - removed.iter().filter(|&&r| r < i).count();
        let mut idx = 0usize;
        em.faces.retain(|_| {
            let keep = !remove.contains(&idx);
            idx += 1;
            keep
        });
        remove.clear();
        let bands: Vec<usize> = bands.into_iter().map(shift).collect();
        extrude_regions(&mut em, &bands, -depth, 0.0, 1, mat, true);
        panel_ids = new_faces_idx.iter().map(|&i| em.faces[shift(i)].id).collect();
    } else if let Some(mi) = mat {
        for &fi in &new_faces_idx {
            em.faces[fi].material_idx = Some(mi);
        }
    }
    if !remove.is_empty() {
        let mut idx = 0usize;
        em.faces.retain(|_| {
            let keep = !remove.contains(&idx);
            idx += 1;
            keep
        });
    }
    em.last_new = panel_ids;
    finish(em, part, "knife", was_closed)
}

// ---------------------------------------------------------------------------------------------
// solidify
// ---------------------------------------------------------------------------------------------

/// `part.solidify(thickness, material=None)`: give an open shell (a sheet, an uncapped tube or
/// lathe, an open cage) real thickness, inward against its normals (negative goes outward).
pub fn solidify(part: &Part, thickness: f64, material: Option<&MaterialSpec>) -> Result<Part, String> {
    check_finite("thickness", thickness)?;
    if thickness.abs() < 1e-6 {
        return Err("thickness: must not be 0".into());
    }
    let label = part_label(part);
    let mut em = EditMesh::from_part(part)?;
    let de = em.directed_edges();
    let boundary: Vec<(usize, usize, usize)> = de
        .iter()
        .filter(|(&(a, b), _)| !de.contains_key(&(b, a)))
        .map(|(&(a, b), &f)| (a, b, f))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if boundary.is_empty() {
        return Err(format!(
            "solidify: part {label:?} is already closed; solidify is for open shells (a sheet, \
             an uncapped tube or an open cage). Use wall= on box/lathe/extrude for hollow solids"
        ));
    }
    let mat = material.map(|m| em.intern_material(m));
    let nf = em.faces.len();
    let normals: Vec<Vec3> = (0..nf).map(|f| em.face_normal(f)).collect();
    let mut vn: Vec<Vec3> = vec![Vec3::ZERO; em.verts.len()];
    let mut used = vec![false; em.verts.len()];
    for f in 0..nf {
        let vs = &em.faces[f].verts;
        let m = vs.len();
        for k in 0..m {
            let p = em.verts[vs[k]];
            let e1 = em.verts[vs[(k + 1) % m]].sub(p).normalize();
            let e2 = em.verts[vs[(k + m - 1) % m]].sub(p).normalize();
            let ang = e1.dot(e2).clamp(-1.0, 1.0).acos();
            vn[vs[k]] = vn[vs[k]].add(normals[f].scale(ang));
            used[vs[k]] = true;
        }
    }
    let mut inner = vec![usize::MAX; em.verts.len()];
    for vi in 0..em.verts.len() {
        if !used[vi] {
            continue;
        }
        let nrm = vn[vi].normalize();
        // Even thickness: divide by the cosine to the most tilted face around the vertex.
        let mut min_cos: f64 = 1.0;
        for f in 0..nf {
            if em.faces[f].verts.contains(&vi) {
                min_cos = min_cos.min(nrm.dot(normals[f]));
            }
        }
        let k = 1.0 / min_cos.max(0.5);
        let p = em.verts[vi].sub(nrm.scale(thickness * k));
        inner[vi] = em.add_vert(p);
    }
    let mut new_ids = Vec::new();
    for f in 0..nf {
        let src = em.faces[f].clone();
        let mut vs: Vec<usize> = src.verts.iter().map(|&v| inner[v]).collect();
        vs.reverse();
        let id = em.new_id();
        em.faces.push(EFace { verts: vs, color_idx: src.color_idx, texture_idx: src.texture_idx, material_idx: mat.or(src.material_idx), id });
        new_ids.push(id);
    }
    for (a, b, f) in boundary {
        let src = em.faces[f].clone();
        let id = em.new_id();
        em.faces.push(EFace {
            verts: vec![b, a, inner[a], inner[b]],
            color_idx: src.color_idx,
            texture_idx: src.texture_idx,
            material_idx: mat.or(src.material_idx),
            id,
        });
    }
    if thickness < 0.0 {
        // Outward: the copy is the outside, so flip every face to keep normals outward.
        for f in &mut em.faces {
            f.verts.reverse();
        }
    }
    em.last_new = new_ids;
    finish(em, part, "solidify", true)
}

// ---------------------------------------------------------------------------------------------
// along (rivets and bolts on edges)
// ---------------------------------------------------------------------------------------------

/// A world-space place along edges: point, outward normal, edge tangent.
pub type EdgeSpot = (Vec3, Vec3, Vec3);

/// Where `along(edges, ...)` puts copies: `spacing` (or `count` per chain) along each chain of
/// connected selected edges, half a gap in from open ends; `inset` > 0 moves each spot that far
/// onto the face beside the edge (both faces, or only faces in `on`), else it sits on the edge
/// with the average normal of the two faces.
pub fn edge_spots(
    sel: &Selection,
    spacing: Option<f64>,
    count: Option<usize>,
    inset: f64,
    on: Option<&Selection>,
) -> Result<Vec<EdgeSpot>, String> {
    if sel.kind != SelKind::Edges {
        return Err(format!("along: expected an edge selection (part.edges(...)), got {}", sel.label));
    }
    if spacing.is_none() && count.is_none() {
        return Err("along: give spacing= (metres between copies) or count= (copies per run of edges)".into());
    }
    if let Some(s) = spacing {
        check_pos("spacing", s)?;
    }
    check_finite("inset", inset)?;
    if inset < 0.0 {
        return Err(format!("inset: invalid value {inset}; must be >= 0"));
    }
    let m = &sel.source.mesh;
    let on_faces: Option<Vec<bool>> = match on {
        None => None,
        Some(s) => {
            if s.kind != SelKind::Faces || s.lineage != m.lineage {
                return Err(format!(
                    "on: expected a face selection of the same part as the edges, got {}",
                    s.label
                ));
            }
            Some(m.faces.iter().map(|f| m.descends_from(f.id, &s.faces)).collect())
        }
    };
    let t = sel.source.transform;
    let de = m.directed_edges();
    let id_to_v: HashMap<u64, usize> = m.vert_ids.iter().enumerate().map(|(i, &id)| (id, i)).collect();
    let edges: Vec<(usize, usize)> = sel
        .edges
        .iter()
        .filter_map(|&(a, b)| Some((*id_to_v.get(&a)?, *id_to_v.get(&b)?)))
        .collect();
    // Chains: walk through vertices where exactly two selected edges meet.
    let mut vedges: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, &(a, b)) in edges.iter().enumerate() {
        vedges.entry(a).or_default().push(i);
        vedges.entry(b).or_default().push(i);
    }
    let mut used = vec![false; edges.len()];
    let mut chains: Vec<(Vec<usize>, bool)> = Vec::new();
    let walk = |start_v: usize, first: usize, used: &mut Vec<bool>| -> (Vec<usize>, bool) {
        let mut chain = vec![start_v];
        let mut e = first;
        let mut v = start_v;
        loop {
            used[e] = true;
            let (a, b) = edges[e];
            v = if a == v { b } else { a };
            if v == start_v {
                return (chain, true);
            }
            chain.push(v);
            let inc = &vedges[&v];
            if inc.len() != 2 {
                return (chain, false);
            }
            let nx = if inc[0] == e { inc[1] } else { inc[0] };
            if used[nx] {
                return (chain, false);
            }
            e = nx;
        }
    };
    for (&v, inc) in &vedges {
        if inc.len() != 2 {
            for &e in inc {
                if !used[e] {
                    chains.push(walk(v, e, &mut used));
                }
            }
        }
    }
    for e in 0..edges.len() {
        if !used[e] {
            chains.push(walk(edges[e].0, e, &mut used));
        }
    }
    // Longer runs first, so where rows from a short edge meet rows from a long one (the ends of
    // a short face), the long edge's evenly spaced copies are the ones kept.
    let chain_len = |c: &(Vec<usize>, bool)| -> f64 {
        let mut l: f64 = c.0.windows(2).map(|w| m.verts[w[1]].sub(m.verts[w[0]]).length()).sum();
        if c.1 {
            l += m.verts[c.0[0]].sub(m.verts[*c.0.last().unwrap()]).length();
        }
        l
    };
    let mut order: Vec<usize> = (0..chains.len()).collect();
    order.sort_by(|&x, &y| chain_len(&chains[y]).total_cmp(&chain_len(&chains[x])));
    let chains: Vec<(Vec<usize>, bool)> = order.into_iter().map(|i| chains[i].clone()).collect();
    let mut spots: Vec<EdgeSpot> = Vec::new();
    // Copies closer than this to one already placed are dropped (corners of crossing rows).
    let min_gap = spacing.map(|s| s * 0.6).unwrap_or(0.0).max(1e-6);
    let push = |spots: &mut Vec<EdgeSpot>, s: EdgeSpot| {
        if spots.iter().all(|o| o.0.sub(s.0).length() >= min_gap || o.1.dot(s.1) < 0.5) {
            spots.push(s);
        }
    };
    for (chain, closed) in chains {
        let mut segs: Vec<(usize, usize)> = chain.windows(2).map(|w| (w[0], w[1])).collect();
        if closed {
            segs.push((*chain.last().unwrap(), chain[0]));
        }
        let lens: Vec<f64> = segs.iter().map(|&(a, b)| m.verts[b].sub(m.verts[a]).length()).collect();
        let total: f64 = lens.iter().sum();
        if total <= 1e-9 {
            continue;
        }
        let n = match (count, spacing) {
            (Some(c), _) => c.max(1),
            (None, Some(s)) => ((total / s).round() as usize).max(1),
            _ => 1,
        };
        for i in 0..n {
            // Half a gap in from the chain's start, so no copy sits on a corner.
            let s = (i as f64 + 0.5) * total / n as f64;
            let mut acc = 0.0;
            let mut k = 0;
            while k + 1 < segs.len() && acc + lens[k] < s {
                acc += lens[k];
                k += 1;
            }
            let (a, b) = segs[k];
            let f = ((s - acc) / lens[k].max(1e-12)).clamp(0.0, 1.0);
            let p = m.verts[a].add(m.verts[b].sub(m.verts[a]).scale(f));
            let tang = m.verts[b].sub(m.verts[a]).normalize();
            // Faces beside the edge: the one using a->b and the one using b->a.
            let sides: Vec<usize> = [de.get(&(a, b)), de.get(&(b, a))].into_iter().flatten().copied().collect();
            if inset > 0.0 {
                for &fi in &sides {
                    if let Some(ref mask) = on_faces {
                        if !mask[fi] {
                            continue;
                        }
                    }
                    let fnrm = m.face_normal(fi);
                    // Into the face: left of the edge as that face runs it.
                    let runs_ab = de.get(&(a, b)) == Some(&fi);
                    let dir = if runs_ab { tang } else { tang.scale(-1.0) };
                    let into = fnrm.cross(dir).normalize();
                    let q = p.add(into.scale(inset));
                    push(
                        &mut spots,
                        (t.transform_point(q), t.transform_normal(fnrm).normalize(), t.transform_normal(tang).normalize()),
                    );
                }
            } else {
                let mut nrm = Vec3::ZERO;
                for &fi in &sides {
                    nrm = nrm.add(m.face_normal(fi));
                }
                let nrm = if nrm.length() > 1e-9 { nrm.normalize() } else { Vec3::new(0.0, 1.0, 0.0) };
                push(
                    &mut spots,
                    (t.transform_point(p), t.transform_normal(nrm).normalize(), t.transform_normal(tang).normalize()),
                );
            }
        }
    }
    if spots.is_empty() {
        return Err(format!("along: no place found along {} (check on= and inset=)", sel.label));
    }
    Ok(spots)
}

/// Rotation taking +Y to `up` and +Z toward `tangent` (kept perpendicular).
fn frame_rot(up: Vec3, tangent: Vec3) -> Mat3 {
    let y = up.normalize();
    let mut z = tangent.sub(y.scale(tangent.dot(y)));
    if z.length() < 1e-9 {
        let h = if y.x.abs() < 0.9 { Vec3::new(1.0, 0.0, 0.0) } else { Vec3::new(0.0, 0.0, 1.0) };
        z = h.sub(y.scale(h.dot(y)));
    }
    let z = z.normalize();
    let x = y.cross(z);
    Mat3::from_columns(x, y, z)
}

/// `item.along(edges, spacing=..., inset=0, on=None)` / `mw.along(edges, item, spacing)`: copies
/// of `item` with its bottom on each spot and its up along the surface normal.
pub fn place_along_edges(
    item: &SceneNode,
    spots: &[EdgeSpot],
    name: Option<String>,
) -> Result<Group, String> {
    let bounds = item.bounds();
    let bottom = bounds.at(Anchor { x: AxisPos::Mid, y: AxisPos::Min, z: AxisPos::Mid });
    let base = match item {
        SceneNode::Part(p) => part_label(p),
        SceneNode::Group(g) => g.name.clone(),
        _ => "item".to_string(),
    };
    let group_name = match name {
        Some(n) => n,
        None => format!("{base}_along"),
    };
    let mut children = Vec::with_capacity(spots.len());
    for (i, &(p, nrm, tang)) in spots.iter().enumerate() {
        let rot = frame_rot(nrm, tang);
        let placed = item.apply_rigid(rot, bottom, p.sub(bottom));
        children.push(placed.with_suffix(i + 1));
    }
    Group::new(group_name, children)
}

/// Direction helper for tests and bindings.
pub fn dir_vec(d: Direction) -> Vec3 {
    d.unit_vec()
}
