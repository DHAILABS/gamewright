//! Slice 34: `part.knife(...)` across several faces of a curved part (an eye slit through a
//! helmet, a window in a barrel).
//!
//! The flat knife cuts an outline into one face. When the outline does not fit inside one face,
//! the outline is laid on the whole selection instead, projected along the selection's mean
//! normal (as a decal is): every selected face that looks that way and lies under the outline is
//! split into the part inside the outline and the parts outside it. Each face is clipped by the
//! outline's edges in turn (so the outline must be convex; cut an L in two calls). Every new point
//! is made by cutting an existing edge or cut, so it lies exactly on it, and points on an edge
//! that a neighbouring face did not cut are added to that face's ring afterwards: the part stays
//! closed. With `depth > 0` the outline is imprinted twice (half the groove's width out and in)
//! and the ring between is pushed in, like the flat knife's groove; with `depth = 0` the inside
//! faces are `faces("new")`, ready for `extrude(..., -t)` to cut a slot.

use std::collections::BTreeSet;

use super::{area2, cross2, extrude_regions, finish, offset_poly, point_in_poly, region_frame, P2};
use crate::edit::{part_label, EFace, EditMesh, Selection};
use crate::material::MaterialSpec;
use crate::math::Vec3;
use crate::scene::Part;

/// Points closer than this (metres) are one point.
const SAME: f64 = 1e-8;
/// A face must look at least this much along the projection to take the outline.
const FACING: f64 = 0.05;

#[derive(Clone, Copy)]
struct Cp {
    p2: P2,
    p3: Vec3,
    v: Option<usize>,
}

fn is_convex(q: &[P2]) -> bool {
    let n = q.len();
    let scale = q.iter().map(|p| p.0.abs().max(p.1.abs())).fold(1e-6, f64::max);
    (0..n).all(|i| cross2(q[i], q[(i + 1) % n], q[(i + 2) % n]) >= -1e-9 * scale * scale)
}

fn area_cp(poly: &[Cp]) -> f64 {
    let p: Vec<P2> = poly.iter().map(|c| c.p2).collect();
    area2(&p).abs() * 0.5
}

/// Split `poly` by the line `a -> b`: (the part on its left, the part on its right).
fn split(poly: &[Cp], a: P2, b: P2, eps: f64) -> (Vec<Cp>, Vec<Cp>) {
    let mut left = Vec::new();
    let mut right = Vec::new();
    let n = poly.len();
    let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt().max(1e-30);
    let side = |p: P2| cross2(a, b, p) / len;
    for i in 0..n {
        let (s, e) = (poly[i], poly[(i + 1) % n]);
        let (ds, de) = (side(s.p2), side(e.p2));
        if ds >= -eps {
            left.push(s);
        }
        if ds <= eps {
            right.push(s);
        }
        if (ds > eps && de < -eps) || (ds < -eps && de > eps) {
            let t = ds / (ds - de);
            let c = Cp {
                p2: (s.p2.0 + (e.p2.0 - s.p2.0) * t, s.p2.1 + (e.p2.1 - s.p2.1) * t),
                p3: s.p3.add(e.p3.sub(s.p3).scale(t)),
                v: None,
            };
            left.push(c);
            right.push(c);
        }
    }
    (left, right)
}

fn vertex_for(em: &mut EditMesh, made: &mut Vec<usize>, c: Cp) -> usize {
    if let Some(v) = c.v {
        return v;
    }
    for &vi in made.iter() {
        if em.verts[vi].sub(c.p3).length() < SAME {
            return vi;
        }
    }
    let vi = em.add_vert(c.p3);
    made.push(vi);
    vi
}

/// Imprint the convex outline `q` (CCW, in the frame's plane coordinates) on the faces `cand`.
/// Returns the ids of the faces inside the outline.
fn imprint(
    em: &mut EditMesh,
    cand: &[usize],
    q: &[P2],
    frame: (Vec3, Vec3, Vec3, Vec3),
    label: &str,
    which: usize,
) -> Result<Vec<u64>, String> {
    let (c, u, v, n) = frame;
    let to2 = |p: Vec3| -> P2 {
        let r = p.sub(c);
        (r.dot(u), r.dot(v))
    };
    let (qx0, qx1) = q.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |a, p| (a.0.min(p.0), a.1.max(p.0)));
    let (qy0, qy1) = q.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |a, p| (a.0.min(p.1), a.1.max(p.1)));
    let scale = (qx1 - qx0).max(qy1 - qy0).max(1e-6);
    let eps = scale * 1e-9;
    let mut work: Vec<(usize, Vec<P2>)> = Vec::new();
    for &fi in cand {
        if em.face_normal(fi).dot(n) <= FACING {
            continue;
        }
        let poly: Vec<P2> = em.face_points(fi).into_iter().map(to2).collect();
        let (x0, x1) = poly.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |a, p| (a.0.min(p.0), a.1.max(p.0)));
        let (y0, y1) = poly.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |a, p| (a.0.min(p.1), a.1.max(p.1)));
        if x1 < qx0 || x0 > qx1 || y1 < qy0 || y0 > qy1 {
            continue;
        }
        work.push((fi, poly));
    }
    // The outline must lie on the selection: its corners and the middle of each side.
    let m = q.len();
    for i in 0..m {
        let (a, b) = (q[i], q[(i + 1) % m]);
        for s in [a, ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5)] {
            let inside = work.iter().any(|(_, poly)| {
                let mut ccw = poly.clone();
                if area2(&ccw) < 0.0 {
                    ccw.reverse();
                }
                point_in_poly(s, &ccw) || super::dist_to_poly_edges(s, &ccw) < scale * 1e-6
            });
            if !inside {
                return Err(format!(
                    "knife: outline {which} runs off the selected faces of part {label:?} near ({:.4}, {:.4}) from the \
                     selection's centre; select more of the surface (part.faces(facing=..., within=60)) or move `at`",
                    s.0, s.1
                ));
            }
        }
    }
    let mut made: Vec<usize> = Vec::new();
    let mut inside_ids: Vec<u64> = Vec::new();
    let mut replaced: BTreeSet<usize> = BTreeSet::new();
    let mut new_faces: Vec<EFace> = Vec::new();
    for (fi, poly2) in work {
        let face = em.faces[fi].clone();
        let mut current: Vec<Cp> = face
            .verts
            .iter()
            .zip(&poly2)
            .map(|(&vi, &p2)| Cp { p2, p3: em.verts[vi], v: Some(vi) })
            .collect();
        // Clip in the outline's winding (CCW in the frame), whatever the face's own winding.
        let mut outs: Vec<Vec<Cp>> = Vec::new();
        for i in 0..m {
            let (l, r) = split(&current, q[i], q[(i + 1) % m], eps);
            if r.len() >= 3 && area_cp(&r) > eps * scale {
                outs.push(r);
            }
            current = l;
            if current.len() < 3 || area_cp(&current) <= eps * scale {
                current.clear();
                break;
            }
        }
        if current.is_empty() {
            continue; // the face lies outside the outline
        }
        if outs.is_empty() {
            inside_ids.push(face.id); // wholly inside
            continue;
        }
        replaced.insert(fi);
        let mut pieces: Vec<(Vec<Cp>, bool)> = outs.into_iter().map(|o| (o, false)).collect();
        pieces.push((current, true));
        for (piece, inside) in pieces {
            let mut vs: Vec<usize> = piece.iter().map(|&c| vertex_for(em, &mut made, c)).collect();
            vs.dedup();
            while vs.len() >= 2 && vs[0] == *vs.last().unwrap() {
                vs.pop();
            }
            if vs.len() < 3 {
                continue;
            }
            let id = em.new_id();
            em.parents.insert(id, face.id);
            if inside {
                inside_ids.push(id);
            }
            new_faces.push(EFace { verts: vs, id, ..face.clone() });
        }
    }
    let mut idx = 0usize;
    em.faces.retain(|_| {
        let keep = !replaced.contains(&idx);
        idx += 1;
        keep
    });
    em.faces.extend(new_faces);
    // Points made on an edge that a neighbouring face did not cut join that face's ring.
    if !made.is_empty() {
        for f in 0..em.faces.len() {
            let ring = em.faces[f].verts.clone();
            let k = ring.len();
            let mut out: Vec<usize> = Vec::with_capacity(k);
            let mut changed = false;
            for i in 0..k {
                let (x, y) = (ring[i], ring[(i + 1) % k]);
                out.push(x);
                let (px, py) = (em.verts[x], em.verts[y]);
                let d = py.sub(px);
                let l2 = d.length_sq();
                if l2 <= 0.0 {
                    continue;
                }
                let mut on: Vec<(f64, usize)> = Vec::new();
                for &w in &made {
                    if w == x || w == y {
                        continue;
                    }
                    let t = em.verts[w].sub(px).dot(d) / l2;
                    if t <= 1e-9 || t >= 1.0 - 1e-9 {
                        continue;
                    }
                    if px.add(d.scale(t)).sub(em.verts[w]).length() < SAME * 10.0 {
                        on.push((t, w));
                    }
                }
                if !on.is_empty() {
                    on.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                    out.extend(on.into_iter().map(|(_, w)| w));
                    changed = true;
                }
            }
            if changed {
                em.faces[f].verts = out;
            }
        }
    }
    Ok(inside_ids)
}

/// The knife across several faces; see the module notes. `base` is CCW.
#[allow(clippy::too_many_arguments)]
pub(super) fn knife_curved(
    part: &Part,
    base: &[P2],
    on: &Selection,
    at: &[(f64, f64)],
    depth: f64,
    width: f64,
    material: Option<&MaterialSpec>,
) -> Result<Part, String> {
    let label = part_label(part);
    if !is_convex(base) {
        return Err(format!(
            "knife: the outline does not fit inside one face of selection {} on part {label:?}, and across \
             several faces of a curved part the outline must be convex; cut an L or a cross as two convex outlines",
            on.label
        ));
    }
    let mut em = EditMesh::from_part(part)?;
    let was_closed = em.is_closed();
    let faces0 = em.resolve_faces(on, "knife", &label)?;
    // Across several faces, `at` is measured from the part's own middle (its bounding box's centre)
    // as seen along the selection's mean direction: easy to predict on a helmet or a barrel.
    // The outline is seen along the named direction nearest the selection's mean normal (front,
    // left, top, ...), so it lands where it looks to land from that side; a dome's mean normal
    // tilts up and would carry the outline up the dome.
    let (_, _, _, n_mean) = region_frame(&em, &faces0, part.transform);
    let t = part.transform;
    let nw = t.transform_normal(n_mean);
    let ax = [nw.x.abs(), nw.y.abs(), nw.z.abs()];
    let nw = if ax[0] >= ax[1] && ax[0] >= ax[2] {
        Vec3::new(nw.x.signum(), 0.0, 0.0)
    } else if ax[1] >= ax[2] {
        Vec3::new(0.0, nw.y.signum(), 0.0)
    } else {
        Vec3::new(0.0, 0.0, nw.z.signum())
    };
    let upw = if nw.y.abs() < 0.9 {
        Vec3::new(0.0, 1.0, 0.0)
    } else if nw.y > 0.0 {
        Vec3::new(0.0, 0.0, -1.0)
    } else {
        Vec3::new(0.0, 0.0, 1.0)
    };
    let inv = t.inverse();
    let n = inv.transform_normal(nw).normalize();
    let v = inv.transform_normal(upw).normalize();
    let u = v.cross(n);
    let mut lo = em.verts[0];
    let mut hi = em.verts[0];
    for p in &em.verts {
        lo = Vec3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
        hi = Vec3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
    }
    let frame = (lo.add(hi).scale(0.5), u, v, n);
    let mat = material.map(|m| em.intern_material(m));
    let groove = depth > 0.0;
    let mut panels: Vec<u64> = Vec::new();
    let mut ring: BTreeSet<u64> = BTreeSet::new();
    for (k, &(ax, ay)) in at.iter().enumerate() {
        let shifted: Vec<P2> = base.iter().map(|&(x, y)| (x + ax, y + ay)).collect();
        let cand = em.resolve_faces(on, "knife", &label)?;
        if groove {
            let outer = offset_poly(&shifted, width * 0.5);
            let inner = offset_poly(&shifted, -width * 0.5);
            if area2(&inner) <= 0.0 {
                return Err(format!("knife: groove width {width} is too wide for the outline on part {label:?}"));
            }
            let in_outer: BTreeSet<u64> = imprint(&mut em, &cand, &outer, frame, &label, k + 1)?.into_iter().collect();
            let cand2: Vec<usize> = (0..em.faces.len()).filter(|&f| in_outer.contains(&em.faces[f].id)).collect();
            let in_inner: BTreeSet<u64> = imprint(&mut em, &cand2, &inner, frame, &label, k + 1)?.into_iter().collect();
            for f in &em.faces {
                if !in_inner.contains(&f.id) && em.descends_from(f.id, &in_outer) {
                    ring.insert(f.id);
                }
            }
            panels.extend(in_inner);
        } else {
            panels.extend(imprint(&mut em, &cand, &shifted, frame, &label, k + 1)?);
        }
    }
    if groove {
        let bands: Vec<usize> = (0..em.faces.len()).filter(|&f| ring.contains(&em.faces[f].id)).collect();
        extrude_regions(&mut em, &bands, -depth, 0.0, 1, mat, true);
    } else if let Some(mi) = mat {
        for f in em.faces.iter_mut() {
            if panels.contains(&f.id) {
                f.material_idx = Some(mi);
            }
        }
    }
    em.last_new = panels;
    finish(em, part, "knife", was_closed)
}
