//! Slice 22: deformers. Local push and pull (`push`, `pull`, `inflate`, `pinch`), lattice deforms
//! (`mw.lattice(...)` with `part.deform(...)` / `group.deform(...)`), and shrinkwrap
//! (`part.wrap_onto(target, offset=)`, with `mw.band_around(...)` as the one-call form).
//!
//! Every deformer works on slice 21's [`EditMesh`] (a part's polygons in its own space, with
//! stable face and vertex ids), so a selection made before a deform still finds its faces after it.
//! Before moving anything, the mesh is refined where the deformation bends it: an edge is split
//! while the deformed edge strays from the straight line between its deformed ends by more than a
//! tolerance (and, for a push, while it crosses the dent and is longer than a third of the radius).
//! Splits are local edge bisections, longest edge first: only the two faces on an edge change, so
//! refinement stays where it is needed and a closed part stays closed. All arithmetic runs in a
//! fixed order, so results are deterministic. The deformed part keeps the UVs the part had before
//! (carried from each vertex's rest position), so a dent leaves no texture seam.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[path = "band_radial.rs"]
mod band_radial;

use crate::edit::{part_label, poly_normal, triangulate_polygon, EFace, EditMesh, Selection};
use crate::material::MaterialSpec;
use crate::math::{Aabb, Color, Direction, RigidTransform, Vec3};
use crate::scene::{Group, Part, SceneNode, Triangle};

/// Faces a refinement may make before it stops refining (a guard against runaway splitting).
const MAX_FACES: usize = 120_000;
/// Refinement passes (each pass splits a set of edges that share no face).
const MAX_PASSES: usize = 96;
/// How far a wrap lifts the closest point on a smooth-shaded target toward the curved surface
/// its normals describe (Phong tessellation, Boubekeur and Alexa 2008). One half puts the lifted
/// point of a regular polygon's edge midpoint exactly on its circumscribed circle.
const PHONG_LIFT: f64 = 0.5;

// ---------------------------------------------------------------------------------------------
// Falloff
// ---------------------------------------------------------------------------------------------

/// How a push, pull, inflate or pinch fades from its centre (`t = 0`) to its radius (`t = 1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Falloff {
    /// `1 - smoothstep(t)`: flat at the centre and at the rim (a round-bottomed dent).
    Smooth,
    /// `sqrt(1 - t^2)`: a spherical cap (a ball-peen dent, a dome).
    Sphere,
    /// `(1 - t)^2`: pointed at the centre (a dent from a corner, a poke).
    Sharp,
    /// `1 - t`: a cone.
    Linear,
}

impl Falloff {
    pub const NAMES: [&'static str; 4] = ["smooth", "sphere", "sharp", "linear"];

    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "smooth" => Ok(Self::Smooth),
            "sphere" | "round" | "dome" => Ok(Self::Sphere),
            "sharp" => Ok(Self::Sharp),
            "linear" => Ok(Self::Linear),
            other => Err(format!(
                "falloff: invalid value {other:?}; expected one of 'smooth', 'sphere', 'sharp', 'linear'"
            )),
        }
    }

    /// Weight at `t = distance / radius` (0 at and beyond the radius).
    pub fn weight(self, t: f64) -> f64 {
        if !(t < 1.0) {
            return 0.0;
        }
        let t = t.max(0.0);
        match self {
            Self::Smooth => 1.0 - t * t * (3.0 - 2.0 * t),
            Self::Sphere => (1.0 - t * t).max(0.0).sqrt(),
            Self::Sharp => (1.0 - t) * (1.0 - t),
            Self::Linear => 1.0 - t,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Small geometry helpers
// ---------------------------------------------------------------------------------------------

fn check_pos(name: &str, v: f64) -> Result<(), String> {
    if !v.is_finite() || v <= 0.0 {
        return Err(format!("{name}: invalid value {v}; must be a positive number of metres"));
    }
    Ok(())
}

fn check_nonneg(name: &str, v: f64) -> Result<(), String> {
    if !v.is_finite() || v < 0.0 {
        return Err(format!("{name}: invalid value {v}; must be zero or a positive number of metres"));
    }
    Ok(())
}

/// Closest point on triangle `abc` to `p` (Ericson, Real-Time Collision Detection 5.1.5).
pub(crate) fn closest_on_tri(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let ab = b.sub(a);
    let ac = c.sub(a);
    let ap = p.sub(a);
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p.sub(b);
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return a.add(ab.scale(v));
    }
    let cp = p.sub(c);
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return a.add(ac.scale(w));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return b.add(c.sub(b).scale(w));
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    a.add(ab.scale(v)).add(ac.scale(w))
}

/// Barycentric weights of `p` (in the triangle's plane) for `a`, `b`, `c`.
fn barycentric(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (f64, f64, f64) {
    let v0 = b.sub(a);
    let v1 = c.sub(a);
    let v2 = p.sub(a);
    let d00 = v0.dot(v0);
    let d01 = v0.dot(v1);
    let d11 = v1.dot(v1);
    let d20 = v2.dot(v0);
    let d21 = v2.dot(v1);
    let den = d00 * d11 - d01 * d01;
    if den.abs() < 1e-30 {
        return (1.0, 0.0, 0.0);
    }
    let v = (d11 * d20 - d01 * d21) / den;
    let w = (d00 * d21 - d01 * d20) / den;
    (1.0 - v - w, v, w)
}

/// Distance from `p` to the segment `ab`.
fn seg_dist(p: Vec3, a: Vec3, b: Vec3) -> f64 {
    let ab = b.sub(a);
    let l2 = ab.length_sq();
    if l2 <= 1e-30 {
        return p.sub(a).length();
    }
    let t = (p.sub(a).dot(ab) / l2).clamp(0.0, 1.0);
    p.sub(a.add(ab.scale(t))).length()
}

fn lerp(a: Vec3, b: Vec3, t: f64) -> Vec3 {
    a.add(b.sub(a).scale(t))
}

fn aabb_of(points: impl Iterator<Item = Vec3>) -> Aabb {
    let mut min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut max = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for p in points {
        min = Vec3::new(min.x.min(p.x), min.y.min(p.y), min.z.min(p.z));
        max = Vec3::new(max.x.max(p.x), max.y.max(p.y), max.z.max(p.z));
    }
    if !min.x.is_finite() {
        return Aabb { min: Vec3::ZERO, max: Vec3::ZERO };
    }
    Aabb { min, max }
}

/// World triangles of a part or group (as built for checks: cover shells and soft covers included).
pub fn node_world_triangles(node: &SceneNode) -> Vec<Triangle> {
    match node {
        SceneNode::Part(p) => crate::fit::collect_part_triangles(p).0,
        SceneNode::Group(g) => crate::fit::collect_group_triangles(g).0,
        _ => Vec::new(),
    }
}

/// Exact bounds of a part's or group's triangles.
pub fn node_world_bounds(node: &SceneNode) -> Aabb {
    let tris = node_world_triangles(node);
    aabb_of(tris.iter().flat_map(|t| t.v.iter().copied()))
}

// ---------------------------------------------------------------------------------------------
// A small triangle BVH (closest point, surface projection and ray hits), deterministic
// ---------------------------------------------------------------------------------------------

pub(crate) struct Bvh {
    tris: Vec<[Vec3; 3]>,
    normals: Vec<Vec3>,
    /// Shading normals at the corners (pointing to the same side as the face normal).
    vnormals: Vec<[Vec3; 3]>,
    /// The corner normals the lift uses: on a sliver (a lathe's tall side), the part of each
    /// normal that tilts along the sliver's length is removed. That tilt comes from smoothing
    /// across a soft crease at the sliver's end (a lathe's foot or shoulder), not from curvature
    /// along it, and Phong tessellation would spread it into a bulge over the whole length.
    lnormals: Vec<[Vec3; 3]>,
    /// True when the triangle shades flat (its corner normals are its face normal).
    flat: Vec<bool>,
    order: Vec<usize>,
    nodes: Vec<BvhNode>,
}

#[derive(Clone, Copy)]
struct BvhNode {
    min: Vec3,
    max: Vec3,
    /// Leaf: `count > 0`, triangles `order[start..start + count]`; inner: children `left`, `right`.
    start: usize,
    count: usize,
    left: usize,
    right: usize,
}

fn box_dist_sq(min: Vec3, max: Vec3, p: Vec3) -> f64 {
    let dx = (min.x - p.x).max(0.0).max(p.x - max.x);
    let dy = (min.y - p.y).max(0.0).max(p.y - max.y);
    let dz = (min.z - p.z).max(0.0).max(p.z - max.z);
    dx * dx + dy * dy + dz * dz
}

fn ray_box(min: Vec3, max: Vec3, o: Vec3, d: Vec3, tmax: f64) -> bool {
    let mut t0 = 0.0_f64;
    let mut t1 = tmax;
    for (mn, mx, oo, dd) in [(min.x, max.x, o.x, d.x), (min.y, max.y, o.y, d.y), (min.z, max.z, o.z, d.z)] {
        if dd.abs() < 1e-15 {
            if oo < mn - 1e-9 || oo > mx + 1e-9 {
                return false;
            }
            continue;
        }
        let inv = 1.0 / dd;
        let mut ta = (mn - oo) * inv;
        let mut tb = (mx - oo) * inv;
        if ta > tb {
            std::mem::swap(&mut ta, &mut tb);
        }
        t0 = t0.max(ta - 1e-9);
        t1 = t1.min(tb + 1e-9);
        if t0 > t1 {
            return false;
        }
    }
    true
}

/// Möller–Trumbore; `t` of the hit along `d` (any sign of facing).
fn ray_tri(o: Vec3, d: Vec3, v: &[Vec3; 3]) -> Option<f64> {
    let e1 = v[1].sub(v[0]);
    let e2 = v[2].sub(v[0]);
    let h = d.cross(e2);
    let a = e1.dot(h);
    if a.abs() < 1e-15 {
        return None;
    }
    let f = 1.0 / a;
    let s = o.sub(v[0]);
    let u = f * s.dot(h);
    if !(-1e-9..=1.0 + 1e-9).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let w = f * d.dot(q);
    if w < -1e-9 || u + w > 1.0 + 1e-9 {
        return None;
    }
    Some(f * e2.dot(q))
}

impl Bvh {
    pub(crate) fn new(tris_in: &[Triangle]) -> Self {
        let mut tris = Vec::with_capacity(tris_in.len());
        let mut normals = Vec::with_capacity(tris_in.len());
        let mut vnormals = Vec::with_capacity(tris_in.len());
        let mut lnormals = Vec::with_capacity(tris_in.len());
        let mut flat = Vec::with_capacity(tris_in.len());
        for t in tris_in {
            let n = t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0]));
            if n.length() <= 1e-18 {
                continue;
            }
            let n = n.normalize();
            let mut vn = [n; 3];
            let mut is_flat = true;
            for k in 0..3 {
                let m = t.v_normals[k];
                let l = m.length();
                if !(l > 1e-12) || !l.is_finite() {
                    continue;
                }
                let mut m = m.scale(1.0 / l);
                if m.dot(n) < 0.0 {
                    m = m.scale(-1.0);
                }
                if m.dot(n) < 0.999_96 {
                    is_flat = false;
                }
                vn[k] = m;
            }
            let mut ln = vn;
            if !is_flat {
                let mut long = t.v[1].sub(t.v[0]);
                for (i, j) in [(1, 2), (2, 0)] {
                    let e = t.v[j].sub(t.v[i]);
                    if e.length_sq() > long.length_sq() {
                        long = e;
                    }
                }
                let area2 = t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).length();
                let aspect = long.length_sq() / area2.max(1e-30);
                let s = ((aspect - 2.0) / 2.0).clamp(0.0, 1.0);
                if s > 0.0 {
                    let dir = long.normalize();
                    for m in &mut ln {
                        let d = m.sub(dir.scale(m.dot(dir) * s));
                        if d.length() > 1e-9 && d.dot(n) > 0.0 {
                            *m = d.normalize();
                        }
                    }
                }
            }
            tris.push(t.v);
            normals.push(n);
            vnormals.push(if is_flat { [n; 3] } else { vn });
            lnormals.push(if is_flat { [n; 3] } else { ln });
            flat.push(is_flat);
        }
        let mut order: Vec<usize> = (0..tris.len()).collect();
        let mut nodes = Vec::new();
        if !tris.is_empty() {
            let n = tris.len();
            Self::build(&tris, &mut order, &mut nodes, 0, n);
        }
        Self { tris, normals, vnormals, lnormals, flat, order, nodes }
    }

    fn build(tris: &[[Vec3; 3]], order: &mut [usize], nodes: &mut Vec<BvhNode>, start: usize, count: usize) -> usize {
        let bb = aabb_of(order[start..start + count].iter().flat_map(|&i| tris[i].iter().copied()));
        let id = nodes.len();
        nodes.push(BvhNode { min: bb.min, max: bb.max, start, count, left: 0, right: 0 });
        if count <= 6 {
            return id;
        }
        let cen = |i: usize| tris[i][0].add(tris[i][1]).add(tris[i][2]).scale(1.0 / 3.0);
        let cb = aabb_of(order[start..start + count].iter().map(|&i| cen(i)));
        let ext = cb.max.sub(cb.min);
        let axis = if ext.x >= ext.y && ext.x >= ext.z { 0 } else if ext.y >= ext.z { 1 } else { 2 };
        let key = |i: usize| {
            let c = cen(i);
            match axis {
                0 => c.x,
                1 => c.y,
                _ => c.z,
            }
        };
        order[start..start + count].sort_by(|&a, &b| key(a).total_cmp(&key(b)).then(a.cmp(&b)));
        let half = count / 2;
        let l = Self::build(tris, order, nodes, start, half);
        let r = Self::build(tris, order, nodes, start + half, count - half);
        nodes[id].count = 0;
        nodes[id].left = l;
        nodes[id].right = r;
        id
    }

    fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }

    /// Closest point on the surface and the index of its triangle.
    fn closest(&self, p: Vec3) -> (Vec3, usize) {
        let mut best = (f64::INFINITY, p, 0usize);
        if self.nodes.is_empty() {
            return (p, 0);
        }
        let mut stack = vec![0usize];
        while let Some(ni) = stack.pop() {
            let n = self.nodes[ni];
            if box_dist_sq(n.min, n.max, p) > best.0 {
                continue;
            }
            if n.count > 0 {
                for &ti in &self.order[n.start..n.start + n.count] {
                    let t = &self.tris[ti];
                    let q = closest_on_tri(p, t[0], t[1], t[2]);
                    let d2 = q.sub(p).length_sq();
                    if d2 < best.0 || (d2 == best.0 && ti < best.2) {
                        best = (d2, q, ti);
                    }
                }
            } else {
                let a = self.nodes[n.left];
                let b = self.nodes[n.right];
                let da = box_dist_sq(a.min, a.max, p);
                let db = box_dist_sq(b.min, b.max, p);
                if da <= db {
                    stack.push(n.right);
                    stack.push(n.left);
                } else {
                    stack.push(n.left);
                    stack.push(n.right);
                }
            }
        }
        (best.1, best.2)
    }

    /// Slice 35: nearest hit (as `nearest_hit`) among triangles facing along the ray (`back`) or
    /// against it (`!back`), skipping triangles in the plane `skip` (`n·x = d`, facing `n`).
    pub(crate) fn nearest_hit_facing(&self, o: Vec3, d: Vec3, back: bool, skip: (Vec3, f64)) -> Option<f64> {
        if self.nodes.is_empty() {
            return None;
        }
        let mut best: Option<f64> = None;
        let mut stack = vec![0usize];
        while let Some(ni) = stack.pop() {
            let n = self.nodes[ni];
            if !ray_box(n.min, n.max, o, d, best.unwrap_or(1.0e6)) {
                continue;
            }
            if n.count > 0 {
                for &ti in &self.order[n.start..n.start + n.count] {
                    if (self.normals[ti].dot(d) > 0.0) != back {
                        continue;
                    }
                    if self.normals[ti].dot(skip.0) > 0.9999 && (self.tris[ti][0].dot(skip.0) - skip.1).abs() < 2e-5 {
                        continue;
                    }
                    if let Some(t) = ray_tri(o, d, &self.tris[ti]) {
                        if t > 1e-7 && best.is_none_or(|b| t < b) {
                            best = Some(t);
                        }
                    }
                }
            } else {
                stack.push(n.left);
                stack.push(n.right);
            }
        }
        best
    }

    /// Smallest `t` in `(t_min, t_max]` where the ray `o + t d` crosses a triangle, and the
    /// triangle.
    pub(crate) fn nearest_hit(&self, o: Vec3, d: Vec3, t_min: f64, t_max: f64) -> Option<(f64, usize)> {
        if self.nodes.is_empty() {
            return None;
        }
        let mut best: Option<(f64, usize)> = None;
        let mut stack = vec![0usize];
        while let Some(ni) = stack.pop() {
            let n = self.nodes[ni];
            if !ray_box(n.min, n.max, o, d, best.map_or(t_max, |b| b.0)) {
                continue;
            }
            if n.count > 0 {
                for &ti in &self.order[n.start..n.start + n.count] {
                    if let Some(t) = ray_tri(o, d, &self.tris[ti]) {
                        if t > t_min && t <= t_max && best.is_none_or(|b| t < b.0 || (t == b.0 && ti < b.1)) {
                            best = Some((t, ti));
                        }
                    }
                }
            } else {
                stack.push(n.left);
                stack.push(n.right);
            }
        }
        best
    }

    /// Triangles whose closest point to `p` lies within `reach`, in a fixed order.
    fn near(&self, p: Vec3, reach: f64) -> Vec<usize> {
        let mut out = Vec::new();
        if self.nodes.is_empty() {
            return out;
        }
        let r2 = reach * reach;
        let mut stack = vec![0usize];
        while let Some(ni) = stack.pop() {
            let n = self.nodes[ni];
            if box_dist_sq(n.min, n.max, p) > r2 {
                continue;
            }
            if n.count > 0 {
                for &ti in &self.order[n.start..n.start + n.count] {
                    let t = &self.tris[ti];
                    if closest_on_tri(p, t[0], t[1], t[2]).sub(p).length_sq() <= r2 {
                        out.push(ti);
                    }
                }
            } else {
                stack.push(n.right);
                stack.push(n.left);
            }
        }
        out.sort_unstable();
        out
    }

    /// The point of smooth-shaded triangle `ti` whose interpolated normal passes through `p`
    /// (Newton's method on the barycentric weights, from the closest point): its weights and
    /// the signed distance from it to `p` along the normal. `None` when it lies outside the
    /// triangle or does not settle.
    fn normal_foot(&self, ti: usize, p: Vec3) -> Option<([f64; 3], f64)> {
        let [a, b, c] = self.tris[ti];
        let [na, nb, nc] = self.vnormals[ti];
        let q = closest_on_tri(p, a, b, c);
        let (_, mut u, mut v) = barycentric(q, a, b, c);
        let e1 = b.sub(a).normalize();
        let e2 = self.normals[ti].cross(e1);
        let (ab, ac) = (b.sub(a), c.sub(a));
        let (dnb, dnc) = (nb.sub(na), nc.sub(na));
        for _ in 0..12 {
            let w = 1.0 - u - v;
            let x = a.scale(w).add(b.scale(u)).add(c.scale(v));
            let n = na.scale(w).add(nb.scale(u)).add(nc.scale(v));
            let r = p.sub(x);
            let g = r.cross(n);
            let gu = r.cross(dnb).sub(ab.cross(n));
            let gv = r.cross(dnc).sub(ac.cross(n));
            let (j11, j12, j21, j22) = (gu.dot(e1), gv.dot(e1), gu.dot(e2), gv.dot(e2));
            let det = j11 * j22 - j12 * j21;
            if det.abs() < 1e-30 {
                return None;
            }
            let (f1, f2) = (g.dot(e1), g.dot(e2));
            let du = (-f1 * j22 + f2 * j12) / det;
            let dv = (-j11 * f2 + j21 * f1) / det;
            u += du;
            v += dv;
            if !(u.is_finite() && v.is_finite()) || u.abs() > 4.0 || v.abs() > 4.0 {
                return None;
            }
            if du.abs() + dv.abs() < 1e-13 {
                break;
            }
        }
        let w = 1.0 - u - v;
        let eps = -1e-7;
        if u < eps || v < eps || w < eps {
            return None;
        }
        let x = a.scale(w).add(b.scale(u)).add(c.scale(v));
        let n = na.scale(w).add(nb.scale(u)).add(nc.scale(v));
        let r = p.sub(x);
        let nl = n.length();
        if nl < 1e-12 || r.cross(n).length() > 1e-7 * (r.length() * nl).max(1e-12) {
            return None;
        }
        let (u, v, w) = (u.max(0.0), v.max(0.0), w.max(0.0));
        let s = u + v + w;
        Some(([w / s, u / s, v / s], r.dot(n) / nl))
    }

    /// The Phong-lifted point and normalised interpolated normal of triangle `ti` at the
    /// barycentric weights `bw` (for `a`, `b`, `c`).
    fn phong_at(&self, ti: usize, bw: [f64; 3]) -> (Vec3, Vec3) {
        let [a, b, c] = self.tris[ti];
        let [na, nb, nc] = self.vnormals[ti];
        let [la, lb, lc] = self.lnormals[ti];
        let [wa, wb, wc] = bw;
        let x = a.scale(wa).add(b.scale(wb)).add(c.scale(wc));
        let n = na.scale(wa).add(nb.scale(wb)).add(nc.scale(wc));
        let n = if n.length() > 1e-12 { n.normalize() } else { self.normals[ti] };
        let tangent = |y: Vec3, ny: Vec3| x.sub(ny.scale(x.sub(y).dot(ny)));
        let lifted = tangent(a, la).scale(wa).add(tangent(b, lb).scale(wb)).add(tangent(c, lc).scale(wc));
        (x.scale(1.0 - PHONG_LIFT).add(lifted.scale(PHONG_LIFT)), n)
    }

    /// The surface as a wrap sees it, for the point `p`: a point on it and the outward direction
    /// there. On smooth-shaded triangles the point is found along the interpolated shading
    /// normals (the surface point whose normal passes through `p`, Blender's "target normal
    /// projection"), lifted toward the curved surface those normals describe, and the direction is
    /// the normal: a wrap follows a round body as it looks, and the map has no steps at the
    /// facets' ridges (a closest point does: every point in the wedge outside a ridge goes to the
    /// ridge). On flat-shaded triangles the point is the closest point and the direction runs
    /// from it to `p`, so a wrap rounds a box's corners.
    pub(crate) fn surface(&self, p: Vec3) -> (Vec3, Vec3) {
        let (q, ti) = self.closest(p);
        let nf = match self.normals.get(ti) {
            Some(&n) => n,
            None => return (p, Vec3::new(0.0, 1.0, 0.0)),
        };
        if self.flat[ti] {
            let d = p.sub(q);
            let l = d.length();
            if l > 1e-9 && d.dot(nf) > 0.0 {
                return (q, d.scale(1.0 / l));
            }
            return (q, nf);
        }
        let d0 = q.sub(p).length();
        let mut best: Option<(f64, usize, [f64; 3])> = None;
        for tj in self.near(p, d0 * 1.25 + 1e-6) {
            if self.flat[tj] {
                continue;
            }
            if let Some((bw, t)) = self.normal_foot(tj, p) {
                if best.is_none_or(|b| t.abs() < b.0 - 1e-12) {
                    best = Some((t.abs(), tj, bw));
                }
            }
        }
        match best {
            Some((_, tj, bw)) => self.phong_at(tj, bw),
            None => {
                let [a, b, c] = self.tris[ti];
                let (u, v, w) = barycentric(q, a, b, c);
                let (u, v, w) = (u.max(0.0), v.max(0.0), w.max(0.0));
                let s = (u + v + w).max(1e-12);
                self.phong_at(ti, [u / s, v / s, w / s])
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Refinement (local edge splits on an EditMesh)
// ---------------------------------------------------------------------------------------------

fn ekey(a: usize, b: usize) -> (usize, usize) {
    if a < b {
        (a, b)
    } else {
        (b, a)
    }
}

/// Replace polygon `f` by triangles: a fan from its centroid when that is valid (no flipped or
/// sliver triangles), else ear clipping. New faces get new ids whose parent is `f.id`.
fn triangulate_face(em: &mut EditMesh, f: &EFace) -> Vec<EFace> {
    triangulate_face_attr(em, f, None)
}

/// As [`triangulate_face`]; a centre vertex it adds gets the mean of the corners' `attr`.
fn triangulate_face_attr(em: &mut EditMesh, f: &EFace, attr: Option<&mut Vec<f64>>) -> Vec<EFace> {
    let pts: Vec<Vec3> = f.verts.iter().map(|&v| em.verts[v]).collect();
    let n = poly_normal(&pts);
    let m = pts.len();
    let mut tris: Vec<[usize; 3]> = Vec::new();
    if m >= 5 {
        let c = pts.iter().fold(Vec3::ZERO, |a, &p| a.add(p)).scale(1.0 / m as f64);
        let ok = (0..m).all(|i| {
            let cr = pts[i].sub(c).cross(pts[(i + 1) % m].sub(c));
            cr.dot(n) > 1e-14
        });
        if ok {
            let ci = em.add_vert(c);
            if let Some(at) = attr {
                let mean = f.verts.iter().map(|&v| at[v]).sum::<f64>() / m as f64;
                at.resize(ci, 0.0);
                at.push(mean);
            }
            for i in 0..m {
                tris.push([ci, f.verts[i], f.verts[(i + 1) % m]]);
            }
        }
    }
    if tris.is_empty() {
        for [a, b, c] in triangulate_polygon(&pts) {
            tris.push([f.verts[a], f.verts[b], f.verts[c]]);
        }
    }
    let mut out = Vec::with_capacity(tris.len());
    for t in tris {
        out.push(child_face(em, f, t.to_vec()));
    }
    out
}

fn child_face(em: &mut EditMesh, parent: &EFace, verts: Vec<usize>) -> EFace {
    let id = em.new_id();
    em.parents.insert(id, parent.id);
    EFace { verts, color_idx: parent.color_idx, texture_idx: parent.texture_idx, material_idx: parent.material_idx, id }
}

type SplitTest<'a> = &'a dyn Fn(Vec3, f64, Vec3, f64) -> bool;

/// The split test for the edge `(a, b)`, remembered by edge: vertices never move during a
/// refinement, so an edge's answer never changes.
fn edge_needs_split(
    em: &EditMesh,
    attr: &[f64],
    memo: &mut HashMap<(usize, usize), bool>,
    split: SplitTest<'_>,
    a: usize,
    b: usize,
) -> bool {
    let e = ekey(a, b);
    if let Some(&r) = memo.get(&e) {
        return r;
    }
    let r = split(em.verts[e.0], attr[e.0], em.verts[e.1], attr[e.1]);
    memo.insert(e, r);
    r
}

/// True when the inside of a face needs refining: a segment from its centroid to a corner fails
/// the split test (a dent in the middle of a big face whose edges are all far from it).
fn inside_needs_split(em: &EditMesh, attr: &[f64], split: SplitTest<'_>, verts: &[usize]) -> bool {
    let m = verts.len() as f64;
    let c = verts.iter().fold(Vec3::ZERO, |a, &v| a.add(em.verts[v])).scale(1.0 / m);
    let ca = verts.iter().map(|&v| attr[v]).sum::<f64>() / m;
    verts.iter().any(|&v| split(c, ca, em.verts[v], attr[v]))
}

/// The face `id` came from before this refinement began (ids at or above `base` are new).
fn root_id(em: &EditMesh, id: u64, base: u64) -> u64 {
    let mut cur = id;
    while cur >= base {
        match em.parents.get(&cur) {
            Some(&p) => cur = p,
            None => break,
        }
    }
    cur
}

/// One sweep of Delaunay edge flips between pairs of triangles that are coplanar, came from the
/// same face, look the same, and at least one of which is new (id at or above `base`): the shared
/// edge is flipped when the two angles facing it add up to more than 180°. Longest-edge
/// bisection keeps a sliver's shape (a lathe's tall side quads), and flipping turns slivers back
/// into well-shaped triangles. Returns the number of flips.
fn flip_sweep(em: &mut EditMesh, base: u64) -> usize {
    let ef = em.edge_faces();
    let mut used = vec![false; em.faces.len()];
    let mut flips: Vec<(usize, usize, [usize; 3], [usize; 3], u64)> = Vec::new();
    let angle = |p: Vec3, x: Vec3, y: Vec3| x.sub(p).normalize().dot(y.sub(p).normalize()).clamp(-1.0, 1.0).acos();
    for (&(e0, e1), fs) in &ef {
        if fs.len() != 2 || used[fs[0]] || used[fs[1]] {
            continue;
        }
        let (f1, f2) = (fs[0], fs[1]);
        let (t1, t2) = (&em.faces[f1], &em.faces[f2]);
        if t1.verts.len() != 3 || t2.verts.len() != 3 || (t1.id < base && t2.id < base) {
            continue;
        }
        if t1.color_idx != t2.color_idx || t1.material_idx != t2.material_idx || t1.texture_idx != t2.texture_idx {
            continue;
        }
        let root = root_id(em, t1.id, base);
        if root != root_id(em, t2.id, base) {
            continue;
        }
        let k1 = match (0..3).find(|&k| ekey(t1.verts[k], t1.verts[(k + 1) % 3]) == (e0, e1)) {
            Some(k) => k,
            None => continue,
        };
        let (a, b, c) = (t1.verts[k1], t1.verts[(k1 + 1) % 3], t1.verts[(k1 + 2) % 3]);
        let k2 = match (0..3).find(|&k| t2.verts[k] == b && t2.verts[(k + 1) % 3] == a) {
            Some(k) => k,
            None => continue,
        };
        let d = t2.verts[(k2 + 2) % 3];
        if c == d {
            continue;
        }
        let (pa, pb, pc, pd) = (em.verts[a], em.verts[b], em.verts[c], em.verts[d]);
        let n1 = pb.sub(pa).cross(pc.sub(pa));
        let n2 = pa.sub(pb).cross(pd.sub(pb));
        let (l1, l2) = (n1.length(), n2.length());
        if l1 <= 1e-20 || l2 <= 1e-20 {
            continue;
        }
        let n = n1.scale(1.0 / l1);
        if n.dot(n2.scale(1.0 / l2)) < 1.0 - 1e-9 {
            continue;
        }
        if angle(pc, pa, pb) + angle(pd, pa, pb) <= std::f64::consts::PI + 1e-9 {
            continue;
        }
        let m1 = pa.sub(pc).cross(pd.sub(pc));
        let m2 = pb.sub(pd).cross(pc.sub(pd));
        let tiny = (l1 + l2) * 1e-9;
        if m1.dot(n) <= tiny || m2.dot(n) <= tiny {
            continue;
        }
        used[f1] = true;
        used[f2] = true;
        flips.push((f1, f2, [c, a, d], [d, b, c], root));
    }
    for &(f1, f2, v1, v2, root) in &flips {
        for (fi, v) in [(f1, v1), (f2, v2)] {
            let id = em.new_id();
            em.parents.insert(id, root);
            em.faces[fi].verts = v.to_vec();
            em.faces[fi].id = id;
        }
    }
    flips.len()
}

/// Refine `em` (positions in its own space) until `split(a, b)` is false for every edge (and for
/// each segment from a face's centroid to its corners), or the guards stop it. Returns the number
/// of passes run.
pub(crate) fn refine(em: &mut EditMesh, split: &dyn Fn(Vec3, Vec3) -> bool) -> Result<usize, String> {
    let mut attr = vec![0.0; em.verts.len()];
    refine_attr(em, &mut attr, &|a: Vec3, _: f64, b: Vec3, _: f64| split(a, b))
}

fn too_many_faces(op: &str, part: &Part, why: &str) -> String {
    format!(
        "{op}: deforming part {:?} would need more than {MAX_FACES} faces ({why})",
        part_label(part)
    )
}

/// [`refine`] carrying one number per vertex (`attr`, kept the length of `em.verts`): new
/// vertices get the mean of the vertices they are made from, and `split` sees both ends' values.
///
/// First every polygon whose ring or inside needs refining becomes triangles. Then each pass
/// flips edges between new coplanar triangles toward Delaunay ([`flip_sweep`]), collects the
/// edges that need splitting (and, for a triangle whose inside needs it, its longest edge), takes
/// them longest first, skips an edge that shares a face with one already taken, and bisects the
/// taken edges: each triangle on a bisected edge becomes two, and a polygon on one gains the
/// midpoint in its ring (it stays planar). Nothing beyond the two faces of an edge changes, so
/// refinement stays local. An error when the mesh would pass [`MAX_FACES`].
pub(crate) fn refine_attr(em: &mut EditMesh, attr: &mut Vec<f64>, split: SplitTest<'_>) -> Result<usize, String> {
    attr.resize(em.verts.len(), 0.0);
    let base = em.next_id;
    let mut memo: HashMap<(usize, usize), bool> = HashMap::new();
    let mut inside_memo: HashMap<[usize; 3], bool> = HashMap::new();
    // (1) Polygons that need refining become triangles.
    let faces = std::mem::take(&mut em.faces);
    let mut next = Vec::with_capacity(faces.len());
    for f in faces {
        let n = f.verts.len();
        if n > 3 {
            let ring = (0..n).any(|k| edge_needs_split(em, attr, &mut memo, split, f.verts[k], f.verts[(k + 1) % n]));
            if ring || inside_needs_split(em, attr, split, &f.verts) {
                let tris = triangulate_face_attr(em, &f, Some(attr));
                next.extend(tris);
                continue;
            }
        }
        next.push(f);
    }
    em.faces = next;
    attr.resize(em.verts.len(), 0.0);
    // (2) Edge-split passes.
    let mut passes = 0;
    for _ in 0..MAX_PASSES {
        if em.faces.len() > MAX_FACES {
            return Err("it kept refining".to_string());
        }
        passes += 1;
        flip_sweep(em, base);
        let ef = em.edge_faces();
        let len = |e: (usize, usize)| em.verts[e.0].sub(em.verts[e.1]).length();
        let mut cands: Vec<(f64, (usize, usize))> = Vec::new();
        let mut taken: HashSet<(usize, usize)> = HashSet::new();
        for &e in ef.keys() {
            if edge_needs_split(em, attr, &mut memo, split, e.0, e.1) {
                cands.push((len(e), e));
                taken.insert(e);
            }
        }
        for f in &em.faces {
            if f.verts.len() != 3 {
                continue;
            }
            let v = [f.verts[0], f.verts[1], f.verts[2]];
            let es = [ekey(v[0], v[1]), ekey(v[1], v[2]), ekey(v[2], v[0])];
            if es.iter().any(|e| taken.contains(e)) {
                continue;
            }
            let mut key = v;
            key.sort_unstable();
            let inside = match inside_memo.get(&key) {
                Some(&r) => r,
                None => {
                    let r = inside_needs_split(em, attr, split, &v);
                    inside_memo.insert(key, r);
                    r
                }
            };
            if inside {
                let mut best = es[0];
                for &e in &es[1..] {
                    let (l, lb) = (len(e), len(best));
                    if l > lb || (l == lb && e < best) {
                        best = e;
                    }
                }
                taken.insert(best);
                cands.push((len(best), best));
            }
        }
        if cands.is_empty() {
            break;
        }
        cands.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut used = vec![false; em.faces.len()];
        let mut mid: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        for (_, e) in cands {
            let fs = match ef.get(&e) {
                Some(fs) => fs,
                None => continue,
            };
            if fs.iter().any(|&fi| used[fi]) {
                continue;
            }
            for &fi in fs {
                used[fi] = true;
            }
            let p = em.verts[e.0].add(em.verts[e.1]).scale(0.5);
            let vi = em.add_vert(p);
            attr.push((attr[e.0] + attr[e.1]) * 0.5);
            mid.insert(e, vi);
        }
        let faces = std::mem::take(&mut em.faces);
        let mut next = Vec::with_capacity(faces.len() + mid.len() * 2);
        for f in faces {
            let n = f.verts.len();
            let hit = (0..n).find_map(|k| mid.get(&ekey(f.verts[k], f.verts[(k + 1) % n])).map(|&m| (k, m)));
            match hit {
                None => next.push(f),
                Some((k, m)) if n == 3 => {
                    let a = f.verts[k];
                    let b = f.verts[(k + 1) % 3];
                    let c = f.verts[(k + 2) % 3];
                    next.push(child_face(em, &f, vec![a, m, c]));
                    next.push(child_face(em, &f, vec![m, b, c]));
                }
                Some((k, m)) => {
                    let mut g = f;
                    g.verts.insert(k + 1, m);
                    next.push(g);
                }
            }
        }
        em.faces = next;
    }
    Ok(passes)
}

/// Split-test for a deformation `f` (world space, with each point's attribute): the deformed
/// edge strays from the straight line between its deformed ends by more than `tol` at its
/// quarter points.
fn chord_strays(f: &dyn Fn(Vec3, f64) -> Vec3, a: Vec3, ha: f64, b: Vec3, hb: f64, tol: f64) -> bool {
    let fa = f(a, ha);
    let fb = f(b, hb);
    for t in [0.25, 0.5, 0.75] {
        let p = lerp(a, b, t);
        let line = lerp(fa, fb, t);
        if f(p, ha + (hb - ha) * t).sub(line).length() > tol {
            return true;
        }
    }
    false
}

/// Give `em` the vertex positions `new_pos` (own space). A polygon whose corners no longer lie in
/// one plane first becomes triangles (cut in its old, flat shape). Returns the moved vertices.
fn apply_positions(em: &mut EditMesh, new_pos: Vec<Vec3>) -> BTreeSet<usize> {
    let faces = std::mem::take(&mut em.faces);
    let mut next = Vec::with_capacity(faces.len());
    for f in faces {
        if f.verts.len() > 3 {
            let pts: Vec<Vec3> = f.verts.iter().map(|&v| new_pos[v]).collect();
            let n = poly_normal(&pts);
            let c = pts.iter().fold(Vec3::ZERO, |a, &p| a.add(p)).scale(1.0 / pts.len() as f64);
            let size = pts.iter().map(|p| p.sub(c).length()).fold(0.0, f64::max);
            let dev = pts.iter().map(|p| p.sub(c).dot(n).abs()).fold(0.0, f64::max);
            if dev > (size * 1e-3).max(1e-7) {
                let old: Vec<Vec3> = f.verts.iter().map(|&v| em.verts[v]).collect();
                for [a, b, c] in triangulate_polygon(&old) {
                    let t = child_face(em, &f, vec![f.verts[a], f.verts[b], f.verts[c]]);
                    next.push(t);
                }
                continue;
            }
        }
        next.push(f);
    }
    em.faces = next;
    let moved: BTreeSet<usize> = (0..em.verts.len()).filter(|&i| new_pos[i] != em.verts[i]).collect();
    em.verts = new_pos;
    moved
}

/// What a refine-and-move did: passes run, moved vertices, and every vertex's position before
/// the move (own space).
struct Mapped {
    passes: usize,
    moved: BTreeSet<usize>,
    rest: Vec<Vec3>,
}

/// Refine where `split` (world space) says, then move every vertex by the world-space `map`.
fn refine_and_map(
    em: &mut EditMesh,
    attr: &mut Vec<f64>,
    t: RigidTransform,
    split: SplitTest<'_>,
    map: &dyn Fn(Vec3, f64) -> Vec3,
) -> Result<Mapped, String> {
    let passes = refine_attr(em, attr, &|a: Vec3, ha: f64, b: Vec3, hb: f64| {
        split(t.transform_point(a), ha, t.transform_point(b), hb)
    })?;
    let inv = t.inverse();
    let new_pos: Vec<Vec3> = em
        .verts
        .iter()
        .zip(attr.iter())
        .map(|(&v, &h)| {
            let w = t.transform_point(v);
            let w2 = map(w, h);
            if w2.sub(w).length() <= 1e-13 {
                v
            } else {
                inv.transform_point(w2)
            }
        })
        .collect();
    let rest = em.verts.clone();
    let moved = apply_positions(em, new_pos);
    Ok(Mapped { passes, moved, rest })
}

fn set_last_new(em: &mut EditMesh, moved: &BTreeSet<usize>) {
    em.last_new = em
        .faces
        .iter()
        .filter(|f| f.verts.iter().any(|v| moved.contains(v)))
        .map(|f| f.id)
        .collect();
}

/// Move vertex `v` to `p` when that cannot change the shape: every face round it lies in one
/// plane with `p`, and none of them turns over. Returns whether it moved.
fn slide_vertex_to(em: &mut EditMesh, v: usize, p: Vec3) -> bool {
    let around: Vec<usize> = (0..em.faces.len()).filter(|&fi| em.faces[fi].verts.contains(&v)).collect();
    let normals: Vec<Vec3> = around.iter().map(|&fi| em.face_normal(fi)).collect();
    let Some(&n0) = normals.first() else { return false };
    let scale = em.verts[v].sub(p).length().max(1e-12);
    if normals.iter().any(|n| n.dot(n0) < 1.0 - 1e-12) || p.sub(em.verts[v]).dot(n0).abs() > scale * 1e-9 {
        return false;
    }
    let old = em.verts[v];
    em.verts[v] = p;
    let flips = around.iter().any(|&fi| {
        let f = &em.faces[fi];
        let m = f.verts.len();
        (0..m).any(|k| {
            let (a, b, c) = (em.verts[f.verts[k]], em.verts[f.verts[(k + 1) % m]], em.verts[f.verts[(k + 2) % m]]);
            f.verts[(k + 1) % m] == v && b.sub(a).cross(c.sub(b)).dot(n0) <= 0.0
        })
    });
    if flips {
        em.verts[v] = old;
        return false;
    }
    true
}

/// Insert the point `p` (own space) into face `fi`: the face becomes triangles and the one
/// holding `p` is split in three (or its edge in two when `p` lies on an edge). Returns the
/// vertex index at `p`.
///
/// A vertex a sliver's width from an edge breeds long flat triangles whose normals a small
/// error turns far round (they showed as dark rings in a baked texture), so a point within
/// `snap` of the host triangle's smallest height from a corner or an edge goes onto that corner
/// or edge instead, and is then slid to `p` when the faces round it are flat (a point near a
/// sharp edge stays on the edge).
fn insert_point(em: &mut EditMesh, fi: usize, p: Vec3, snap: f64) -> Option<usize> {
    let f = em.faces[fi].clone();
    // An existing corner already there?
    for &v in &f.verts {
        if em.verts[v].sub(p).length() < 1e-7 {
            return Some(v);
        }
    }
    let tris = if f.verts.len() == 3 {
        vec![f.clone()]
    } else {
        triangulate_face(em, &f)
    };
    // Triangle holding p (closest).
    let mut best = (f64::INFINITY, 0usize);
    for (i, t) in tris.iter().enumerate() {
        let q = closest_on_tri(p, em.verts[t.verts[0]], em.verts[t.verts[1]], em.verts[t.verts[2]]);
        let d = q.sub(p).length();
        if d < best.0 {
            best = (d, i);
        }
    }
    let host = tris[best.1].clone();
    let [a, b, c] = [host.verts[0], host.verts[1], host.verts[2]];
    let (pa, pb, pc) = (em.verts[a], em.verts[b], em.verts[c]);
    let n = pb.sub(pa).cross(pc.sub(pa));
    let area = n.length();
    if area <= 1e-18 {
        return None;
    }
    let nn = n.scale(1.0 / area);
    let longest = pb.sub(pa).length().max(pc.sub(pb).length()).max(pa.sub(pc).length());
    let reach = snap * area / longest;
    // Near a corner: use it.
    let near_corner = [a, b, c]
        .into_iter()
        .map(|v| (em.verts[v].sub(p).length(), v))
        .fold((f64::INFINITY, usize::MAX), |m, x| if x.0 < m.0 { x } else { m });
    if near_corner.0 < reach {
        let v = near_corner.1;
        em.faces.splice(fi..fi + 1, tris);
        slide_vertex_to(em, v, p);
        return Some(v);
    }
    // Near an edge: split it at the foot of `p` (and slide the new vertex to `p` if flat).
    let mut p_ins = p;
    let mut slide = false;
    let mut wts = [0.0; 3];
    for (k, (e0, e1)) in [(b, c), (c, a), (a, b)].into_iter().enumerate() {
        let (q0, q1) = (em.verts[e0], em.verts[e1]);
        let foot = q0.add(q1.sub(q0).scale((p.sub(q0).dot(q1.sub(q0)) / q1.sub(q0).length_sq()).clamp(0.0, 1.0)));
        if foot.sub(p).length() < reach && !slide {
            p_ins = foot;
            slide = true;
            wts[k] = 0.0;
            wts[(k + 1) % 3] = 1.0;
            wts[(k + 2) % 3] = 1.0;
        }
    }
    let (wa, wb, wc) = if slide {
        (wts[0], wts[1], wts[2])
    } else {
        let wa = pb.sub(p).cross(pc.sub(p)).dot(nn) / area;
        let wb = pc.sub(p).cross(pa.sub(p)).dot(nn) / area;
        (wa, wb, 1.0 - wa - wb)
    };
    let eps = 1e-4;
    let vi;
    if wa > eps && wb > eps && wc > eps {
        vi = em.add_vert(p);
        let mut new_faces: Vec<EFace> = Vec::new();
        for (k, t) in tris.into_iter().enumerate() {
            if k == best.1 {
                new_faces.push(child_face(em, &t, vec![a, b, vi]));
                new_faces.push(child_face(em, &t, vec![b, c, vi]));
                new_faces.push(child_face(em, &t, vec![c, a, vi]));
            } else {
                new_faces.push(t);
            }
        }
        em.faces.splice(fi..fi + 1, new_faces);
        return Some(vi);
    }
    // On an edge (the one opposite the smallest weight), or at a corner.
    let big = [wa, wb, wc].iter().filter(|&&w| w > eps).count();
    if big <= 1 {
        return None;
    }
    let (e0, e1) = if wa <= eps {
        (b, c)
    } else if wb <= eps {
        (c, a)
    } else {
        (a, b)
    };
    // Put the triangulated face back first, then split the edge everywhere.
    em.faces.splice(fi..fi + 1, tris);
    vi = em.add_vert(p_ins);
    let faces = std::mem::take(&mut em.faces);
    let mut next = Vec::with_capacity(faces.len() + 2);
    for g in faces {
        let n = g.verts.len();
        let pos = (0..n).find(|&k| ekey(g.verts[k], g.verts[(k + 1) % n]) == ekey(e0, e1));
        match pos {
            None => next.push(g),
            Some(k) if n == 3 => {
                let x = g.verts[k];
                let y = g.verts[(k + 1) % 3];
                let z = g.verts[(k + 2) % 3];
                next.push(child_face(em, &g, vec![x, vi, z]));
                next.push(child_face(em, &g, vec![vi, y, z]));
            }
            Some(k) => {
                let mut h = g;
                h.verts.insert(k + 1, vi);
                next.push(h);
            }
        }
    }
    em.faces = next;
    if slide {
        slide_vertex_to(em, vi, p);
    }
    Some(vi)
}

/// Angle-weighted vertex normals (own space) over `faces` (all faces when `None`).
fn vertex_normals(em: &EditMesh, only: Option<&BTreeSet<usize>>) -> Vec<Vec3> {
    let mut acc = vec![Vec3::ZERO; em.verts.len()];
    for (fi, f) in em.faces.iter().enumerate() {
        if let Some(s) = only {
            if !s.contains(&fi) {
                continue;
            }
        }
        let pts: Vec<Vec3> = f.verts.iter().map(|&v| em.verts[v]).collect();
        let n = poly_normal(&pts);
        let m = pts.len();
        for k in 0..m {
            let p = pts[k];
            let e1 = pts[(k + m - 1) % m].sub(p).normalize();
            let e2 = pts[(k + 1) % m].sub(p).normalize();
            let ang = e1.dot(e2).clamp(-1.0, 1.0).acos();
            acc[f.verts[k]] = acc[f.verts[k]].add(n.scale(ang));
        }
    }
    acc.into_iter().map(|v| v.normalize()).collect()
}

fn world_face_tris(em: &EditMesh, t: RigidTransform, faces: impl Iterator<Item = usize>) -> Vec<[Vec3; 3]> {
    let mut out = Vec::new();
    for fi in faces {
        let pts: Vec<Vec3> = em.faces[fi].verts.iter().map(|&v| t.transform_point(em.verts[v])).collect();
        for [a, b, c] in triangulate_polygon(&pts) {
            out.push([pts[a], pts[b], pts[c]]);
        }
    }
    out
}

/// The part's triangles in its own space with the UVs it would be textured with (a lathe's
/// cylindrical map, an earlier deform's carried map), or `None` when it has none worth keeping
/// (it is unwrapped at texturing time). Degenerate triangles are left out.
fn source_uv_triangles(part: &Part) -> Option<Vec<Triangle>> {
    if part.needs_general_unwrap {
        return None;
    }
    let tris = match part.primitive {
        crate::scene::Primitive::Cage(ref cage) if part.deforms.is_empty() => cage.triangles.clone(),
        _ => {
            let mut local = part.clone();
            local.transform = RigidTransform::IDENTITY;
            local.joint = None;
            local.game.morphs.clear();
            local.game.shade = None;
            local.soft_covers.clear();
            local.cover_shell = None;
            let label = part_label(part);
            let pm = local.build_base_mesh_with_options(label.clone(), label, None, crate::curves::ShadingMode::Flat);
            if pm.needs_general_unwrap {
                return None;
            }
            // Slice 34: the UVs as the atlas charts them (a lathe's re-unwrapped neck).
            let mut tris = pm.triangles.clone();
            if let Some(uvs) = crate::atlas::charted_uvs(&pm) {
                for (t, uv) in tris.iter_mut().zip(uvs) {
                    t.uv = uv;
                }
            }
            tris
        }
    };
    let tris: Vec<Triangle> = tris
        .into_iter()
        .filter(|t| t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).length() > 1e-18)
        .collect();
    if tris.is_empty() {
        None
    } else {
        Some(tris)
    }
}

/// Turn the deformed mesh back into a part. With `rest` (each vertex where it was before the
/// deform), the part's UVs come from unwrapping the mesh at rest: a dent or a wrap then keeps the
/// clean charts of the shape it was made from instead of being cut into small charts round each
/// dent (which shows as seams in a baked texture). When the deform stretches the surface by more
/// than 30% anywhere that matters (a big lattice squash), the deformed mesh is unwrapped instead.
fn finish_with_rest(em: EditMesh, rest: Option<&[Vec3]>, part: &Part, op: &str, was_closed: bool) -> Result<Part, String> {
    if was_closed && !em.is_closed() {
        return Err(format!(
            "{op}: deforming part {:?} left {} open edges (internal error; please report the script)",
            part_label(part),
            em.open_edge_count()
        ));
    }
    let key = |p: Vec3| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()];
    let mut to_rest: Option<HashMap<[u64; 3], Vec3>> = rest.map(|r| {
        let mut m = HashMap::with_capacity(em.verts.len());
        for (v, &r0) in em.verts.iter().zip(r) {
            m.insert(key(*v), r0);
        }
        m
    });
    if let (Some(r), Some(m)) = (rest, to_rest.as_ref()) {
        // Two vertices deformed onto one point: the rest shape cannot be told apart there.
        let ambiguous = em.verts.iter().zip(r).any(|(v, r0)| m.get(&key(*v)) != Some(r0));
        if ambiguous {
            to_rest = None;
        }
    }
    let mut out = em.into_part(part, op)?;
    let Some(m) = to_rest else { return Ok(out) };
    let crate::scene::Primitive::Cage(ref mut cage) = out.primitive else { return Ok(out) };
    let mut rest_tris: Vec<Triangle> = Vec::with_capacity(cage.triangles.len());
    let mut stretched_area = 0.0;
    let mut total_area = 0.0;
    for t in &cage.triangles {
        let mut v = [Vec3::ZERO; 3];
        for k in 0..3 {
            match m.get(&key(t.v[k])) {
                Some(&p) => v[k] = p,
                None => return Ok(out),
            }
        }
        let cr = v[1].sub(v[0]).cross(v[2].sub(v[0]));
        let n = if cr.length() > 1e-20 { cr.normalize() } else { t.normal };
        let area = 0.5 * t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).length();
        total_area += area;
        let worst = (0..3)
            .map(|k| {
                let (a, b) = (k, (k + 1) % 3);
                let (l0, l1) = (v[b].sub(v[a]).length(), t.v[b].sub(t.v[a]).length());
                if l0 <= 1e-12 || l1 <= 1e-12 {
                    1.0
                } else {
                    (l1 / l0).max(l0 / l1)
                }
            })
            .fold(1.0, f64::max);
        if worst > 1.3 {
            stretched_area += area;
        }
        let mut rt = t.clone();
        rt.v = v;
        rt.normal = n;
        rt.v_normals = [n; 3];
        rest_tris.push(rt);
    }
    if stretched_area > 0.02 * total_area {
        return Ok(out);
    }
    if let Some(src) = source_uv_triangles(part) {
        // Each corner takes the source triangle it lies in (found from a point nudged toward its
        // own triangle's centre, so the right side of a UV seam is picked) and that triangle's
        // UVs at the corner. A corner on an edge between two source triangles gets the same UV
        // from either, so charts stay whole wherever the source's UVs are continuous.
        let bvh = Bvh::new(&src);
        for (t, rt) in cage.triangles.iter_mut().zip(&rest_tris) {
            let c = rt.v[0].add(rt.v[1]).add(rt.v[2]).scale(1.0 / 3.0);
            for k in 0..3 {
                let (_, si) = bvh.closest(rt.v[k].add(c.sub(rt.v[k]).scale(0.05)));
                let s = &src[si];
                let (wa, wb, wc) = barycentric(rt.v[k], s.v[0], s.v[1], s.v[2]);
                t.uv[k] = [
                    wa * s.uv[0][0] + wb * s.uv[1][0] + wc * s.uv[2][0],
                    wa * s.uv[0][1] + wb * s.uv[1][1] + wc * s.uv[2][1],
                ];
            }
        }
        out.needs_general_unwrap = false;
        return Ok(out);
    }
    let uw = crate::unwrap::unwrap_triangles(&rest_tris);
    if uw.tri_uvs.len() != cage.triangles.len() {
        return Ok(out);
    }
    for (t, uv) in cage.triangles.iter_mut().zip(&uw.tri_uvs) {
        t.uv = *uv;
    }
    out.needs_general_unwrap = false;
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Push, pull, inflate, pinch
// ---------------------------------------------------------------------------------------------

/// Where a push, pull or pinch acts.
#[derive(Debug, Clone)]
pub enum Spot {
    /// A point near or on the surface (world space).
    Point(Vec3),
    /// Selected faces of this part.
    Faces(Selection),
}

/// `part.push(at, radius, depth)` (`out = false`) and `part.pull(...)` (`out = true`).
pub fn push_pull(
    part: &Part,
    at: &Spot,
    radius: f64,
    depth: f64,
    falloff: Falloff,
    toward: Option<Vec3>,
    out: bool,
) -> Result<Part, String> {
    let op = if out { "pull" } else { "push" };
    crate::cards_deform::refuse(part, op)?;
    check_nonneg("depth", depth)?;
    match at {
        Spot::Point(p) => {
            check_pos("radius", radius)?;
            dent_at_point(part, *p, radius, depth, falloff, toward, out, op)
        }
        Spot::Faces(sel) => {
            check_nonneg("radius", radius)?;
            move_selection(part, sel, radius, if out { depth } else { -depth }, falloff, toward, false, op)
        }
    }
}

/// The closest point of a part's surface to `at` (world), with its face index in `em`.
fn closest_face(em: &EditMesh, t: RigidTransform, at: Vec3) -> (f64, usize, Vec3) {
    let mut best = (f64::INFINITY, 0usize, at);
    for fi in 0..em.faces.len() {
        let pts: Vec<Vec3> = em.faces[fi].verts.iter().map(|&v| t.transform_point(em.verts[v])).collect();
        for [a, b, c] in triangulate_polygon(&pts) {
            let q = closest_on_tri(at, pts[a], pts[b], pts[c]);
            let d = q.sub(at).length();
            if d < best.0 {
                best = (d, fi, q);
            }
        }
    }
    best
}

#[allow(clippy::too_many_arguments)]
fn dent_at_point(
    part: &Part,
    at: Vec3,
    radius: f64,
    depth: f64,
    falloff: Falloff,
    toward: Option<Vec3>,
    out: bool,
    op: &str,
) -> Result<Part, String> {
    let mut em = EditMesh::from_part(part)?;
    let was_closed = em.is_closed();
    let t = part.transform;
    let (dist, face, center) = closest_face(&em, t, at);
    if dist > radius {
        return Err(format!(
            "{op}: at is {dist:.4} m from part {:?}, farther than radius {radius}; pass a point on the \
             surface such as part.face_point('front', (0.5, 0.5)) or part.at('front')",
            part_label(part)
        ));
    }
    // Outward area normal round the centre.
    let mut nsum = Vec3::ZERO;
    for fi in 0..em.faces.len() {
        let pts: Vec<Vec3> = em.faces[fi].verts.iter().map(|&v| t.transform_point(em.verts[v])).collect();
        for [a, b, c] in triangulate_polygon(&pts) {
            let q = closest_on_tri(center, pts[a], pts[b], pts[c]);
            if q.sub(center).length() <= radius * 0.5 {
                let cr = pts[b].sub(pts[a]).cross(pts[c].sub(pts[a]));
                nsum = nsum.add(cr.scale(0.5));
            }
        }
    }
    let normal = if nsum.length() > 1e-15 {
        nsum.normalize()
    } else {
        t.transform_normal(em.face_normal(face))
    };
    let dir = match toward {
        Some(d) => d.normalize(),
        None if out => normal,
        None => normal.scale(-1.0),
    };
    let disp = dir.scale(depth);
    let field = move |p: Vec3, _: f64| -> Vec3 { p.add(disp.scale(falloff.weight(p.sub(center).length() / radius))) };
    // A dent needs edges of about a fifth of its radius (the chord test asks for that on a smooth
    // falloff); `hmax` only makes sure no long edge steps over the dent unseen.
    let hmax = radius / 3.0;
    let min_len = radius / 48.0;
    let tol = (depth * 0.03).max(1e-4);
    let split = |a: Vec3, _: f64, b: Vec3, _: f64| {
        let len = b.sub(a).length();
        if len <= min_len {
            return false;
        }
        if len > hmax && seg_dist(center, a, b) < radius {
            return true;
        }
        chord_strays(&field, a, 0.0, b, 0.0, tol)
    };
    let too_many = |_| too_many_faces(op, part, "use a smaller depth or a larger radius");
    // Refine round the dent first, then put a vertex at the centre (so the deepest point moves
    // `depth`): in a small triangle, a centre close to an edge can go onto it without moving far.
    let mut attr = vec![0.0; em.verts.len()];
    refine_attr(&mut em, &mut attr, &|a: Vec3, ha: f64, b: Vec3, hb: f64| {
        split(t.transform_point(a), ha, t.transform_point(b), hb)
    })
    .map_err(too_many)?;
    let (_, face, _) = closest_face(&em, t, center);
    insert_point(&mut em, face, t.inverse().transform_point(center), 0.3);
    attr.resize(em.verts.len(), 0.0);
    let mapped = refine_and_map(&mut em, &mut attr, t, &split, &field).map_err(too_many)?;
    set_last_new(&mut em, &mapped.moved);
    finish_with_rest(em, Some(&mapped.rest), part, op, was_closed)
}

/// Move selected faces (weight 1) and a band `radius` wide round them (falloff), along the
/// selection's normals (`own_normals = false`, push/pull) or each vertex's own normal
/// (`own_normals = true`, inflate). `amount` > 0 moves outward.
#[allow(clippy::too_many_arguments)]
fn move_selection(
    part: &Part,
    sel: &Selection,
    radius: f64,
    amount: f64,
    falloff: Falloff,
    toward: Option<Vec3>,
    own_normals: bool,
    op: &str,
) -> Result<Part, String> {
    let mut em = EditMesh::from_part(part)?;
    let was_closed = em.is_closed();
    let t = part.transform;
    let label = part_label(part);
    let sel_faces: BTreeSet<u64> = em
        .resolve_faces(sel, op, &label)?
        .into_iter()
        .map(|fi| em.faces[fi].id)
        .collect();
    let sel_tris = world_face_tris(
        &em,
        t,
        (0..em.faces.len()).filter(|&fi| sel_faces.contains(&em.faces[fi].id)),
    );
    let dist_sel = |p: Vec3| -> f64 {
        let mut d = f64::INFINITY;
        for tr in &sel_tris {
            d = d.min(closest_on_tri(p, tr[0], tr[1], tr[2]).sub(p).length());
        }
        d
    };
    if radius > 0.0 {
        // Split an edge of the band round the selection while the move's weight along it strays
        // from a straight line by more than 3% of the amount (or while it is long enough to hide
        // the band).
        let tol = (amount.abs() * 0.03).max(1e-4);
        let weight = |d: f64| if d < 1e-9 { 1.0 } else { falloff.weight(d / radius) };
        refine(&mut em, &|a: Vec3, b: Vec3| {
            let wa = t.transform_point(a);
            let wb = t.transform_point(b);
            let len = wb.sub(wa).length();
            if len <= radius / 48.0 {
                return false;
            }
            let ds: Vec<f64> = [0.0, 0.25, 0.5, 0.75, 1.0].iter().map(|&s| dist_sel(lerp(wa, wb, s))).collect();
            if ds.iter().all(|&d| d < 1e-9) || ds.iter().all(|&d| d >= radius) {
                return false;
            }
            if len > radius / 2.0 {
                return true;
            }
            let (w0, w4) = (weight(ds[0]), weight(ds[4]));
            [(1, 0.25), (2, 0.5), (3, 0.75)]
                .iter()
                .any(|&(k, s)| amount.abs() * (weight(ds[k]) - (w0 + (w4 - w0) * s)).abs() > tol)
        })
        .map_err(|_| too_many_faces(op, part, "use a larger radius"))?;
    }
    // Selected faces after refinement (pieces descend from the selected ids).
    let sel_now: BTreeSet<usize> = (0..em.faces.len())
        .filter(|&fi| em.descends_from(em.faces[fi].id, &sel_faces))
        .collect();
    let mut sel_verts: BTreeSet<usize> = BTreeSet::new();
    for &fi in &sel_now {
        sel_verts.extend(em.faces[fi].verts.iter().copied());
    }
    let n_sel = vertex_normals(&em, Some(&sel_now));
    let n_all = vertex_normals(&em, None);
    let sel_list: Vec<usize> = sel_verts.iter().copied().collect();
    let sel_world: Vec<Vec3> = sel_list.iter().map(|&v| t.transform_point(em.verts[v])).collect();
    let inv = t.inverse();
    let mut new_pos = em.verts.clone();
    for vi in 0..em.verts.len() {
        let w = t.transform_point(em.verts[vi]);
        let (weight, nrm_local) = if sel_verts.contains(&vi) {
            (1.0, if own_normals { n_all[vi] } else { n_sel[vi] })
        } else if radius > 0.0 {
            let d = dist_sel(w);
            let wt = falloff.weight(d / radius);
            if wt <= 0.0 {
                continue;
            }
            let nrm = if own_normals {
                n_all[vi]
            } else {
                // The normal of the nearest selected corner.
                let mut bestv = (f64::INFINITY, 0usize);
                for (k, sw) in sel_world.iter().enumerate() {
                    let dd = sw.sub(w).length_sq();
                    if dd < bestv.0 {
                        bestv = (dd, k);
                    }
                }
                n_sel[sel_list[bestv.1]]
            };
            (wt, nrm)
        } else {
            continue;
        };
        let dir = match toward {
            Some(d) => d.normalize(),
            None => t.transform_normal(nrm_local),
        };
        let w2 = w.add(dir.scale(amount * weight));
        if w2.sub(w).length() > 1e-13 {
            new_pos[vi] = inv.transform_point(w2);
        }
    }
    let rest = em.verts.clone();
    let moved = apply_positions(&mut em, new_pos);
    set_last_new(&mut em, &moved);
    finish_with_rest(em, Some(&rest), part, op, was_closed)
}

/// `part.inflate(amount, where=None, radius=0)`: move vertices along their own normals by
/// `amount` (negative shrinks): the whole part, or selected faces with a `radius` band.
pub fn inflate(part: &Part, amount: f64, where_: Option<&Selection>, radius: f64, falloff: Falloff) -> Result<Part, String> {
    crate::cards_deform::refuse(part, "inflate")?;
    if !amount.is_finite() {
        return Err(format!("amount: invalid value {amount}; must be a finite number of metres"));
    }
    check_nonneg("radius", radius)?;
    match where_ {
        Some(sel) => move_selection(part, sel, radius, amount, falloff, None, true, "inflate"),
        None => {
            let mut em = EditMesh::from_part(part)?;
            let was_closed = em.is_closed();
            let n = vertex_normals(&em, None);
            // Own space: the transform is rigid, so the normal moves with it.
            let new_pos: Vec<Vec3> = em.verts.iter().zip(&n).map(|(&v, &nv)| v.add(nv.scale(amount))).collect();
            let rest = em.verts.clone();
            let moved = apply_positions(&mut em, new_pos);
            set_last_new(&mut em, &moved);
            finish_with_rest(em, Some(&rest), part, "inflate", was_closed)
        }
    }
}

/// `part.pinch(at, radius, amount, around=None)`: draw the surface toward the point `at`
/// (a pucker), or with `around="up"` toward the line through `at` along that axis (a waist, a
/// tied sack, a squeezed tube), by the fraction `amount` (0 to 1) at the centre.
pub fn pinch(part: &Part, at: Vec3, radius: f64, amount: f64, falloff: Falloff, around: Option<Vec3>) -> Result<Part, String> {
    crate::cards_deform::refuse(part, "pinch")?;
    check_pos("radius", radius)?;
    if !amount.is_finite() || !(0.0..1.0).contains(&amount) {
        return Err(format!(
            "amount: invalid value {amount}; must be a fraction from 0 to below 1 (0.3 draws the surface 30% of the way in)"
        ));
    }
    let mut em = EditMesh::from_part(part)?;
    let was_closed = em.is_closed();
    let t = part.transform;
    let axis = around.map(|a| a.normalize());
    let field = move |p: Vec3, _: f64| -> Vec3 {
        match axis {
            None => {
                let w = falloff.weight(p.sub(at).length() / radius);
                p.add(at.sub(p).scale(amount * w))
            }
            Some(ax) => {
                let s = p.sub(at).dot(ax);
                let w = falloff.weight(s.abs() / radius);
                let on_axis = at.add(ax.scale(s));
                p.add(on_axis.sub(p).scale(amount * w))
            }
        }
    };
    let span = node_world_bounds(&SceneNode::Part(part.clone()));
    let diag = span.max.sub(span.min).length().max(1e-3);
    let tol = (diag * 0.001).max(3e-4);
    let hmax = radius / 3.0;
    let min_len = radius / 48.0;
    let mut attr = vec![0.0; em.verts.len()];
    let mapped = refine_and_map(
        &mut em,
        &mut attr,
        t,
        &|a: Vec3, _: f64, b: Vec3, _: f64| {
            let len = b.sub(a).length();
            if len <= min_len {
                return false;
            }
            let near = match axis {
                None => seg_dist(at, a, b) < radius,
                Some(ax) => {
                    let sa = a.sub(at).dot(ax);
                    let sb = b.sub(at).dot(ax);
                    !(sa > radius && sb > radius || sa < -radius && sb < -radius)
                }
            };
            if near && len > hmax {
                return true;
            }
            chord_strays(&field, a, 0.0, b, 0.0, tol)
        },
        &field,
    )
    .map_err(|_| too_many_faces("pinch", part, "use a smaller amount or a larger radius"))?;
    set_last_new(&mut em, &mapped.moved);
    finish_with_rest(em, Some(&mapped.rest), part, "pinch", was_closed)
}

// ---------------------------------------------------------------------------------------------
// Lattice
// ---------------------------------------------------------------------------------------------

/// A box of control points round a part or group (`mw.lattice(...)`). Moving points bends the
/// space inside the box smoothly (Bernstein free-form deformation, Sederberg and Parry 1986);
/// unmoved, it changes nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct Lattice {
    pub min: Vec3,
    pub size: Vec3,
    /// Points along left-right (x), up (y), front-back (z); each at least 2.
    pub dims: [usize; 3],
    /// World positions, index `i + nx * (j + ny * k)`.
    pub points: Vec<Vec3>,
}

/// Which lattice points to move: an index with `None` for "every" on that axis, or anchor words.
#[derive(Debug, Clone, PartialEq)]
pub enum PointPick {
    Index([Option<usize>; 3]),
    Named(String),
}

fn binom(n: usize, k: usize) -> f64 {
    let mut r = 1.0;
    for i in 0..k {
        r = r * (n - i) as f64 / (i + 1) as f64;
    }
    r
}

fn bernstein(n: usize, t: f64) -> Vec<f64> {
    // Degree n-1 basis for n points.
    let d = n - 1;
    (0..n).map(|i| binom(d, i) * t.powi(i as i32) * (1.0 - t).powi((d - i) as i32)).collect()
}

impl Lattice {
    pub fn around(bounds: Aabb, dims: [usize; 3]) -> Result<Self, String> {
        for (axis, &n) in ["across (left-right)", "up", "front-back"].iter().zip(dims.iter()) {
            if !(2..=12).contains(&n) {
                return Err(format!(
                    "divisions: invalid count {n} {axis}; each must be 2 to 12 points (3 gives a middle row)"
                ));
            }
        }
        let mut min = bounds.min;
        let mut size = bounds.max.sub(bounds.min);
        // A flat part still gets a box with some depth.
        let pad = 1e-3;
        if size.x < pad {
            min.x -= (pad - size.x) * 0.5;
            size.x = pad;
        }
        if size.y < pad {
            min.y -= (pad - size.y) * 0.5;
            size.y = pad;
        }
        if size.z < pad {
            min.z -= (pad - size.z) * 0.5;
            size.z = pad;
        }
        let mut lat = Self { min, size, dims, points: Vec::new() };
        for k in 0..dims[2] {
            for j in 0..dims[1] {
                for i in 0..dims[0] {
                    lat.points.push(lat.rest_point(i, j, k));
                }
            }
        }
        Ok(lat)
    }

    pub fn index(&self, i: usize, j: usize, k: usize) -> usize {
        i + self.dims[0] * (j + self.dims[1] * k)
    }

    pub fn rest_point(&self, i: usize, j: usize, k: usize) -> Vec3 {
        let f = |n: usize, a: usize| if n <= 1 { 0.0 } else { a as f64 / (n - 1) as f64 };
        Vec3::new(
            self.min.x + self.size.x * f(self.dims[0], i),
            self.min.y + self.size.y * f(self.dims[1], j),
            self.min.z + self.size.z * f(self.dims[2], k),
        )
    }

    /// True when no point has moved.
    pub fn is_rest(&self) -> bool {
        for k in 0..self.dims[2] {
            for j in 0..self.dims[1] {
                for i in 0..self.dims[0] {
                    if self.points[self.index(i, j, k)].sub(self.rest_point(i, j, k)).length() > 1e-12 {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// Indices of the picked points (ascending).
    pub fn pick(&self, which: &PointPick) -> Result<Vec<usize>, String> {
        let [nx, ny, nz] = self.dims;
        let mut want: [Option<usize>; 3] = [None, None, None];
        match which {
            PointPick::Index(ix) => {
                for (a, (&v, n)) in ix.iter().zip([nx, ny, nz]).enumerate() {
                    if let Some(v) = v {
                        if v >= n {
                            return Err(format!(
                                "which: index {v} is out of range on axis {a} (this lattice has {n} points that way, 0 to {})",
                                n - 1
                            ));
                        }
                    }
                }
                want = *ix;
            }
            PointPick::Named(s) => {
                let words: Vec<String> = s
                    .split(|c: char| c == '_' || c == ' ' || c == '-')
                    .filter(|w| !w.is_empty())
                    .map(|w| w.to_ascii_lowercase())
                    .collect();
                if words.is_empty() {
                    return Err("which: empty name; use words like 'top', 'bottom_left', 'all'".to_string());
                }
                for w in &words {
                    let (axis, v) = match w.as_str() {
                        "all" | "every" => continue,
                        "left" => (0, nx - 1),
                        "right" => (0, 0),
                        "top" => (1, ny - 1),
                        "bottom" => (1, 0),
                        "front" => (2, nz - 1),
                        "back" => (2, 0),
                        other => {
                            return Err(format!(
                                "which: unknown word {other:?} in {s:?}; use 'top', 'bottom', 'left', 'right', 'front', 'back' (joined with _) or 'all', or an index tuple such as (1, 3, None)"
                            ))
                        }
                    };
                    if want[axis].is_some_and(|x| x != v) {
                        return Err(format!("which: {s:?} names both ends of one axis"));
                    }
                    want[axis] = Some(v);
                }
            }
        }
        let mut out = Vec::new();
        for k in 0..nz {
            for j in 0..ny {
                for i in 0..nx {
                    if want[0].is_none_or(|x| x == i) && want[1].is_none_or(|x| x == j) && want[2].is_none_or(|x| x == k) {
                        out.push(self.index(i, j, k));
                    }
                }
            }
        }
        Ok(out)
    }

    pub fn moved(&self, which: &PointPick, delta: Vec3) -> Result<Self, String> {
        let ids = self.pick(which)?;
        let mut next = self.clone();
        for i in ids {
            next.points[i] = next.points[i].add(delta);
        }
        Ok(next)
    }

    /// Scale the picked points about `around` (default: their centre) by per-axis factors.
    pub fn scaled(&self, which: &PointPick, f: Vec3, around: Option<Vec3>) -> Result<Self, String> {
        for v in [f.x, f.y, f.z] {
            if !v.is_finite() || v < 0.0 {
                return Err(format!("factor: invalid value {v}; must be zero or positive"));
            }
        }
        let ids = self.pick(which)?;
        let c = around.unwrap_or_else(|| {
            ids.iter().fold(Vec3::ZERO, |a, &i| a.add(self.points[i])).scale(1.0 / ids.len().max(1) as f64)
        });
        let mut next = self.clone();
        for i in ids {
            let d = next.points[i].sub(c);
            next.points[i] = c.add(Vec3::new(d.x * f.x, d.y * f.y, d.z * f.z));
        }
        Ok(next)
    }

    /// The deformed position of world point `p`. Points outside the box move with its faces.
    pub fn eval(&self, p: Vec3) -> Vec3 {
        let s = Vec3::new(
            ((p.x - self.min.x) / self.size.x).clamp(0.0, 1.0),
            ((p.y - self.min.y) / self.size.y).clamp(0.0, 1.0),
            ((p.z - self.min.z) / self.size.z).clamp(0.0, 1.0),
        );
        let inside = Vec3::new(
            self.min.x + s.x * self.size.x,
            self.min.y + s.y * self.size.y,
            self.min.z + s.z * self.size.z,
        );
        let bu = bernstein(self.dims[0], s.x);
        let bv = bernstein(self.dims[1], s.y);
        let bw = bernstein(self.dims[2], s.z);
        let mut q = Vec3::ZERO;
        for k in 0..self.dims[2] {
            for j in 0..self.dims[1] {
                let wjk = bv[j] * bw[k];
                if wjk == 0.0 {
                    continue;
                }
                for i in 0..self.dims[0] {
                    let w = bu[i] * wjk;
                    if w != 0.0 {
                        q = q.add(self.points[self.index(i, j, k)].scale(w));
                    }
                }
            }
        }
        q.add(p.sub(inside))
    }

    fn tol(&self) -> f64 {
        let m = self.size.x.min(self.size.y).min(self.size.z).max(self.size.length() * 0.02);
        (m * 0.002).max(2e-4)
    }
}

fn deform_part_with(part: &Part, f: &dyn Fn(Vec3) -> Vec3, tol: f64, min_len: f64, op: &str) -> Result<Part, String> {
    // Slice 24b: cards move as cards.
    if let Some(r) = crate::cards_deform::deform_cards(part, f) {
        return r;
    }
    let mut em = EditMesh::from_part(part)?;
    let was_closed = em.is_closed();
    let t = part.transform;
    let field = |p: Vec3, _: f64| f(p);
    let mut attr = vec![0.0; em.verts.len()];
    let mapped = refine_and_map(
        &mut em,
        &mut attr,
        t,
        &|a: Vec3, _: f64, b: Vec3, _: f64| b.sub(a).length() > min_len && chord_strays(&field, a, 0.0, b, 0.0, tol),
        &field,
    )
    .map_err(|_| too_many_faces(op, part, "move the lattice points less far, or use more divisions"))?;
    set_last_new(&mut em, &mapped.moved);
    let mut out = finish_with_rest(em, Some(&mapped.rest), part, op, was_closed)?;
    if let Some(ref mut j) = out.joint {
        j.pivot = f(j.pivot);
    }
    Ok(out)
}

/// `part.deform(lattice)`.
pub fn deform_part(part: &Part, lat: &Lattice) -> Result<Part, String> {
    if lat.is_rest() {
        return Ok(part.clone());
    }
    let min_len = lat.size.length() * 0.002;
    deform_part_with(part, &|p| lat.eval(p), lat.tol(), min_len, "deform")
}

/// `group.deform(lattice)`: every part, socket and joint pivot in the group (skeletons and
/// colliders are left as they are).
pub fn deform_group(group: &Group, lat: &Lattice) -> Result<Group, String> {
    if lat.is_rest() {
        return Ok(group.clone());
    }
    let min_len = lat.size.length() * 0.002;
    let f = |p: Vec3| lat.eval(p);
    fn visit(g: &Group, f: &dyn Fn(Vec3) -> Vec3, tol: f64, min_len: f64) -> Result<Group, String> {
        let mut out = g.clone();
        out.children = Vec::with_capacity(g.children.len());
        for ch in &g.children {
            out.children.push(match ch {
                SceneNode::Part(p) => SceneNode::Part(deform_part_with(p, f, tol, min_len, "deform")?),
                SceneNode::Group(h) => SceneNode::Group(visit(h, f, tol, min_len)?),
                SceneNode::Socket(s) => {
                    let mut s2 = s.clone();
                    s2.position = f(s.position);
                    SceneNode::Socket(s2)
                }
                other => other.clone(),
            });
        }
        if let Some(ref mut j) = out.joint {
            j.pivot = f(j.pivot);
        }
        Ok(out)
    }
    visit(group, &f, lat.tol(), min_len)
}

// ---------------------------------------------------------------------------------------------
// Shrinkwrap
// ---------------------------------------------------------------------------------------------

/// Result data of a wrap, for tests and reports.
#[derive(Debug, Clone, Default)]
pub struct WrapStats {
    pub passes: usize,
    pub faces: usize,
    /// For each face of the part before the wrap: its normal and how many faces it became.
    pub per_face: Vec<(Vec3, usize)>,
}

/// `part.wrap_onto(target, offset=)`: conform `part` to the surface of `target_tris` (world
/// triangles), keeping its own thickness: each vertex goes to the surface point nearest it, out
/// by `offset` plus its height above the part's own underside.
pub fn wrap_onto(part: &Part, target_tris: &[Triangle], offset: f64) -> Result<Part, String> {
    wrap_onto_stats(part, target_tris, offset).map(|(p, _)| p)
}

pub fn wrap_onto_stats(part: &Part, target_tris: &[Triangle], offset: f64) -> Result<(Part, WrapStats), String> {
    crate::cards_deform::refuse(part, "wrap_onto")?;
    check_nonneg("offset", offset)?;
    let target = Bvh::new(target_tris);
    if target.is_empty() {
        return Err("wrap_onto: the target has no faces to wrap onto".to_string());
    }
    let mut em = EditMesh::from_part(part)?;
    let was_closed = em.is_closed();
    let t = part.transform;
    let base = em.next_id;
    let before: Vec<(u64, Vec3)> = (0..em.faces.len()).map(|fi| (em.faces[fi].id, t.transform_normal(em.face_normal(fi)))).collect();
    let world: Vec<Vec3> = em.verts.iter().map(|&v| t.transform_point(v)).collect();
    let bb = aabb_of(world.iter().copied());
    let diag = bb.max.sub(bb.min).length().max(1e-3);
    // Each corner's height above the part's own underside: the underside is the corners of the
    // faces that look at the target, and a corner's height is measured from the underside corner
    // most directly below it, along that corner's own outward direction (minus its underside
    // normal), so a flat strap keeps its thickness where the target curves away under its ends.
    let mut under_n = vec![Vec3::ZERO; world.len()];
    for fi in 0..em.faces.len() {
        let n = t.transform_normal(em.face_normal(fi));
        let c = t.transform_point(em.face_centroid(fi));
        if n.dot(target.surface(c).1) < -0.3 {
            for &v in &em.faces[fi].verts {
                under_n[v] = under_n[v].add(n);
            }
        }
    }
    let under: Vec<usize> = (0..world.len()).filter(|&i| under_n[i].length() > 1e-12).collect();
    if under.is_empty() {
        return Err(format!(
            "wrap_onto: no face of part {:?} faces the target; place the part beside the surface it should hug, its underside toward it",
            part_label(part)
        ));
    }
    let up: Vec<Vec3> = under_n.iter().map(|n| if n.length() > 1e-12 { n.normalize().scale(-1.0) } else { Vec3::ZERO }).collect();
    let mut attr: Vec<f64> = vec![0.0; world.len()];
    for i in 0..world.len() {
        if under.binary_search(&i).is_ok() {
            continue;
        }
        let mut best: Option<(f64, f64)> = None;
        for &j in &under {
            let d = world[i].sub(world[j]);
            let along = d.dot(up[j]);
            if along < -1e-9 {
                continue;
            }
            let lateral = d.sub(up[j].scale(along)).length();
            let score = lateral + 0.25 * along;
            if best.is_none_or(|b| score < b.0) {
                best = Some((score, along));
            }
        }
        attr[i] = best.map_or(0.0, |(_, along)| along.max(0.0));
    }
    let field = |p: Vec3, h: f64| -> Vec3 {
        let (c, u) = target.surface(p);
        c.add(u.scale(offset + h))
    };
    // The underside follows the surface within `tol` (so it neither floats nor dips in); higher
    // up the part may be coarser, a quarter of its height, so the outside of a strap round a
    // crate's corner takes a few steps rather than many.
    let tol = (diag * 0.002).clamp(2e-5, 2.5e-4);
    let min_len = (diag * 0.002).clamp(5e-4, 2e-3);
    let Mapped { passes, moved, rest } = refine_and_map(
        &mut em,
        &mut attr,
        t,
        &|a: Vec3, ha: f64, b: Vec3, hb: f64| {
            b.sub(a).length() > min_len && chord_strays(&field, a, ha, b, hb, tol + 0.25 * ha.min(hb))
        },
        &field,
    )
    .map_err(|_| {
        too_many_faces(
            "wrap_onto",
            part,
            "it lies across a sharp edge or beyond the target's surface; place it beside a smooth stretch of the surface",
        )
    })?;
    set_last_new(&mut em, &moved);
    let faces = em.faces.len();
    let per_face = before
        .iter()
        .map(|&(id, n)| (n, em.faces.iter().filter(|f| root_id(&em, f.id, base) == id).count()))
        .collect();
    let out = finish_with_rest(em, Some(&rest), part, "wrap_onto", was_closed)?;
    Ok((out, WrapStats { passes, faces, per_face }))
}

/// `mw.band_around(part, at=, width=, thickness=)`: a strap of `thickness` and `width` round
/// `target` at height `at` above its lowest point (measured along `axis`), wrapped onto it.
#[allow(clippy::too_many_arguments)]
pub fn band_around(
    target: &SceneNode,
    at: f64,
    width: f64,
    thickness: f64,
    offset: f64,
    axis: Direction,
    color: Color,
    material: Option<MaterialSpec>,
    name: Option<String>,
    segments: usize,
) -> Result<Part, String> {
    check_pos("width", width)?;
    check_pos("thickness", thickness)?;
    check_nonneg("offset", offset)?;
    if !at.is_finite() {
        return Err(format!("at: invalid value {at}; must be a height in metres"));
    }
    let tris = node_world_triangles(target);
    if tris.is_empty() {
        return Err("band_around: the part has no faces".to_string());
    }
    let bb = aabb_of(tris.iter().flat_map(|t| t.v.iter().copied()));
    let a = axis.unit_vec();
    let lo = bb.min.dot(a).min(bb.max.dot(a));
    let hi = bb.min.dot(a).max(bb.max.dot(a));
    let h0 = lo + at - width * 0.5;
    let h1 = lo + at + width * 0.5;
    if h0 < lo - 1e-9 || h1 > hi + 1e-9 {
        return Err(format!(
            "at: a band {width} m wide centred {at} m up does not fit on the part, which is {:.4} m tall that way (at must be {:.4} to {:.4})",
            hi - lo,
            width * 0.5,
            hi - lo - width * 0.5
        ));
    }
    // Frame: axis a, and two directions across it.
    let helper = if a.y.abs() < 0.9 { Vec3::new(0.0, 1.0, 0.0) } else { Vec3::new(0.0, 0.0, 1.0) };
    let e1 = helper.cross(a).normalize();
    let e2 = a.cross(e1).normalize();
    let ctr = bb.min.add(bb.max).scale(0.5);
    let axis_pt = |h: f64| ctr.add(a.scale(h - ctr.dot(a)));
    let bvh = Bvh::new(&tris);
    let far = bb.max.sub(bb.min).length() * 2.0 + 1.0;
    let segs = segments.max(8);
    let tau = std::f64::consts::TAU;
    let dir_at = |ang: f64| e1.scale(ang.cos()).add(e2.scale(ang.sin()));
    // Ring angles: evenly spaced, except that the nearest one moves onto each sharp corner of the
    // outline (a crate's edges, a faceted barrel's ridges), so the band has a corner there and
    // need not be refined to follow it.
    let mut angles: Vec<f64> = (0..segs).map(|s| tau * s as f64 / segs as f64).collect();
    {
        let hm = (h0 + h1) * 0.5;
        let fine = segs * 8;
        let hits: Vec<Option<(Vec3, usize)>> = (0..fine)
            .map(|i| {
                let d = dir_at(tau * i as f64 / fine as f64);
                let o = axis_pt(hm).add(d.scale(far));
                bvh.nearest_hit(o, d.scale(-1.0), 0.0, far).map(|(tf, ti)| (o.add(d.scale(-tf)), ti))
            })
            .collect();
        let mut snapped = vec![false; segs];
        for i in 0..fine {
            let j = (i + 1) % fine;
            let (Some((pi, ti)), Some((pj, tj))) = (hits[i], hits[j]) else { continue };
            if ti == tj || !bvh.flat[ti] || !bvh.flat[tj] {
                continue;
            }
            let (ni, nj) = (bvh.normals[ti], bvh.normals[tj]);
            if ni.dot(nj) > 20f64.to_radians().cos() {
                continue;
            }
            // The corner: where the two faces' planes meet the band's middle plane.
            let n3 = a;
            let den = ni.dot(nj.cross(n3));
            if den.abs() < 1e-12 {
                continue;
            }
            let (d1, d2, d3) = (ni.dot(pi), nj.dot(pj), n3.dot(axis_pt(hm)));
            let c = nj.cross(n3).scale(d1).add(n3.cross(ni).scale(d2)).add(ni.cross(nj).scale(d3)).scale(1.0 / den);
            let rel = c.sub(axis_pt(hm));
            let mut ang = rel.dot(e2).atan2(rel.dot(e1));
            if ang < 0.0 {
                ang += tau;
            }
            let (ai, step) = (tau * i as f64 / fine as f64, tau / fine as f64);
            let mut off = ang - ai;
            if off < -tau * 0.5 {
                off += tau;
            }
            if !(-1e-9..=step + 1e-9).contains(&off) {
                continue;
            }
            let k = ((ang / (tau / segs as f64)).round() as usize) % segs;
            if !snapped[k] {
                snapped[k] = true;
                angles[k] = ang;
            }
        }
        // Keep the ring in order round the axis (a snapped angle near 2π belongs at the start).
        for ang in &mut angles {
            if *ang > tau - tau / segs as f64 * 0.5 {
                *ang -= tau;
            }
        }
        angles.sort_by(|x, y| x.total_cmp(y));
    }
    // The outermost surface radius at each angle (over the band's edges and middle), then a ring
    // just outside it for the wrap to pull in.
    let mut inner: Vec<Vec3> = Vec::with_capacity(segs);
    for &ang in &angles {
        let d = dir_at(ang);
        let mut rr = 0.0_f64;
        for h in [h0 + 1e-6, (h0 + h1) * 0.5, h1 - 1e-6] {
            let o = axis_pt(h).add(d.scale(far));
            if let Some((tf, _)) = bvh.nearest_hit(o, d.scale(-1.0), 0.0, far) {
                rr = rr.max(far - tf);
            }
        }
        if rr <= 0.0 {
            return Err(format!(
                "band_around: no surface round the part at height {at} (the part has a gap there)"
            ));
        }
        // The inner ring, `thickness` off the surface, at the band's lower edge.
        inner.push(axis_pt(h0).add(d.scale(rr + thickness)));
    }
    // The outer ring stands `thickness` out from the inner along the bisector of its two edges'
    // outward normals: the direction the wrap measures height along, so the strap keeps its
    // thickness on a crate's flat sides and turns its corners round.
    let mut verts: Vec<Vec3> = Vec::with_capacity(segs * 4);
    let rise = a.scale(h1 - h0);
    for i in 0..segs {
        let (p, prev, next) = (inner[i], inner[(i + segs - 1) % segs], inner[(i + 1) % segs]);
        let outward = |x: Vec3, y: Vec3| {
            let n = y.sub(x).cross(a).normalize();
            let mid = x.add(y).scale(0.5);
            if n.dot(mid.sub(axis_pt(mid.dot(a)))) < 0.0 {
                n.scale(-1.0)
            } else {
                n
            }
        };
        let m = outward(prev, p).add(outward(p, next));
        let m = if m.length() > 1e-12 { m.normalize() } else { p.sub(axis_pt(p.dot(a))).normalize() };
        let q = p.add(m.scale(thickness));
        verts.extend([p, p.add(rise), q.add(rise), q]);
    }
    // Faces: inner (facing the axis), top, outer, bottom; wound outward.
    let mut faces: Vec<EFace> = Vec::with_capacity(segs * 4);
    let mut next_id = verts.len() as u64;
    for s in 0..segs {
        let n = (s + 1) % segs;
        let v = |seg: usize, k: usize| seg * 4 + k;
        let quads = [
            [v(s, 0), v(s, 1), v(n, 1), v(n, 0)],
            [v(s, 1), v(s, 2), v(n, 2), v(n, 1)],
            [v(s, 2), v(s, 3), v(n, 3), v(n, 2)],
            [v(s, 3), v(s, 0), v(n, 0), v(n, 3)],
        ];
        for q in quads {
            faces.push(EFace { verts: q.to_vec(), color_idx: 0, texture_idx: None, material_idx: material.as_ref().map(|_| 0), id: next_id });
            next_id += 1;
        }
    }
    // Wind outward: the outer face's normal should point away from the axis.
    let test = &faces[2];
    let pts: Vec<Vec3> = test.verts.iter().map(|&i| verts[i]).collect();
    let cn = pts.iter().fold(Vec3::ZERO, |acc, &p| acc.add(p)).scale(0.25);
    let radial = cn.sub(axis_pt(cn.dot(a)));
    if poly_normal(&pts).dot(radial) < 0.0 {
        for f in &mut faces {
            f.verts.reverse();
        }
    }
    let nv = verts.len() as u64;
    let mut em = EditMesh {
        vert_ids: (0..nv).collect(),
        verts,
        faces,
        colors: vec![color.clone()],
        palette_colors: vec![color.clone()],
        textures: Vec::new(),
        materials: material.iter().cloned().collect(),
        lineage: 0,
        next_id,
        parents: BTreeMap::new(),
        bevelled: false,
        last_new: Vec::new(),
        last_op: String::new(),
    };
    // A lineage unique to this band's geometry.
    let mut h = 0xba2d_0022_u64;
    for v in &em.verts {
        for c in [v.x, v.y, v.z] {
            h = (h ^ ((c * 1e5).round() as i64 as u64)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            h ^= h >> 29;
        }
    }
    em.lineage = h;
    let mut src = Part::new_box(1.0, 1.0, 1.0, color, None, name.clone())?;
    src.material = material;
    // Slice 34: a step inside the band's width (a rolled rim) is wrapped along radial lines.
    let radii: Vec<f64> = em.verts.iter().step_by(4).map(|p| p.sub(axis_pt(p.dot(a))).length()).collect();
    let stepped = band_radial::jumps(&bvh, &axis_pt, &dir_at, &angles, &radii, h0, h1);
    let ring_em = if stepped { Some(em.clone()) } else { None };
    let ring = em.into_part(&src, "band_around")?;
    let mut wrapped = match ring_em {
        Some(rem) => band_radial::wrap_taut(rem, &ring, &bvh, (a, e1, e2), &axis_pt, far, (h0, h1), segs, thickness, offset)?,
        None => wrap_onto(&ring, &tris, offset)?,
    };
    wrapped.name = name;
    Ok(wrapped)
}
