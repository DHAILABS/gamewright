//! Slice 29d: the exact print path.
//!
//! When every part of a printed object is already a closed, 2-manifold mesh, and the parts neither
//! cross themselves nor come within `sep` of each other (nor sit inside each other), the source
//! triangles are the solid: welded, their corners rounded to what the files hold (32-bit floats
//! in STL, six decimals of the unit in 3MF and OBJ), written without a grid or simplification.
//! Everything is checked on the triangles themselves; when anything fails, the reason says why
//! and the print takes the grid as before.

use std::collections::HashMap;

use crate::print::SolidObject;
use crate::print_checks::manifold_fault;
use crate::print_solid::{cross3, dot3, len3, sub3};

/// Why the print needs the grid whatever its parts are, or `None`.
pub fn grid_needed(spec: &crate::print_spec::PrintSpec, thickened: bool) -> Option<String> {
    let why = if !spec.exact {
        "exact=False asks for the grid"
    } else if spec.hollow.is_some() {
        "hollowing works on the grid"
    } else if thickened {
        "open single-sided parts were thickened"
    } else if spec.base.is_some() {
        "the base joins the model on the grid"
    } else if !spec.extra.fits.is_empty() {
        // Slice 39c round 2: a fit wins over separate=True's exact path; say so.
        if spec.separate {
            "fits are cut on the grid (a fit wins over separate=True: the objects stay separate but print from the grid)"
        } else {
            "fits are cut on the grid"
        }
    } else if !spec.extra.holes.is_empty() {
        "holes are cut on the grid"
    } else if spec.extra.relief.is_some() {
        "relief is raised on the grid"
    } else if spec.resolution_mm.is_some() {
        "resolution_mm asks for a grid"
    } else {
        return None;
    };
    Some(why.to_string())
}

/// The exact objects, one slot per printed object (`None` where it has nothing or takes the grid),
/// and why the grid was needed (for every object, or for each that takes it, joined by "; ").
/// Round 2: each object qualifies on its own. `cell_mm` is the scale the checks work at.
pub fn plan(
    spec: &crate::print_spec::PrintSpec,
    thickened: bool,
    per_object: &[Vec<ExactTri>],
    obj_names: &[String],
    part_names: &[String],
    sep: f64,
    cell_mm: f64,
) -> (Vec<Option<SolidObject>>, Option<String>) {
    if let Some(why) = grid_needed(spec, thickened) {
        return (per_object.iter().map(|_| None).collect(), Some(why));
    }
    let unit_mul = if spec.micron { 1000.0 } else { 1.0 };
    let dec = crate::print_write::unit_decimals(spec.micron);
    let mut out = Vec::with_capacity(per_object.len());
    let mut why: Vec<String> = Vec::new();
    let several = per_object.iter().filter(|t| !t.is_empty()).count() > 1;
    for (o, tris) in per_object.iter().enumerate() {
        if tris.is_empty() {
            out.push(None);
            continue;
        }
        match exact_object(&obj_names[o], tris, part_names, sep, unit_mul, dec) {
            Ok(mut so) => {
                so.cell_mm = cell_mm;
                out.push(Some(so));
            }
            Err(e) => {
                why.push(if several { format!("{}: {e}", obj_names[o]) } else { e });
                out.push(None);
            }
        }
    }
    (out, if why.is_empty() { None } else { Some(why.join("; ")) })
}

/// One source triangle of a printed object.
#[derive(Clone, Copy)]
pub struct ExactTri {
    pub v: [[f64; 3]; 3],
    pub part: u32,
    pub colour: u32,
}

/// Try to make one printed object exactly. `sep`: the nearest two different parts may come (mm);
/// `unit_mul` and `decimals`: how the files write a coordinate (1 and 6 for millimetres).
pub fn exact_object(name: &str, tris: &[ExactTri], part_names: &[String], sep: f64, unit_mul: f64, decimals: usize) -> Result<SolidObject, String> {
    let pname = |p: u32| part_names.get(p as usize).cloned().unwrap_or_else(|| format!("part {p}"));
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for t in tris {
        for p in &t.v {
            for a in 0..3 {
                lo[a] = lo[a].min(p[a]);
                hi[a] = hi[a].max(p[a]);
            }
        }
    }
    let diag = len3(sub3(hi, lo));
    if !diag.is_finite() || diag <= 0.0 {
        return Err("nothing to print".into());
    }
    // Weld corners within a billionth of the object's size (seams of turned and swept shapes).
    let q = diag * 1e-9;
    let mut cells: HashMap<[i64; 3], Vec<u32>> = HashMap::new();
    let mut verts: Vec<[f64; 3]> = Vec::new();
    let mut weld = |p: [f64; 3], verts: &mut Vec<[f64; 3]>| -> u32 {
        let k = [(p[0] / q).floor() as i64, (p[1] / q).floor() as i64, (p[2] / q).floor() as i64];
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(v) = cells.get(&[k[0] + dx, k[1] + dy, k[2] + dz]) {
                        for &i in v {
                            if len3(sub3(verts[i as usize], p)) <= q {
                                return i;
                            }
                        }
                    }
                }
            }
        }
        verts.push(p);
        let i = (verts.len() - 1) as u32;
        cells.entry(k).or_default().push(i);
        i
    };
    let mut out_tris: Vec<[u32; 3]> = Vec::with_capacity(tris.len());
    let mut tri_part = Vec::with_capacity(tris.len());
    let mut tri_colour = Vec::with_capacity(tris.len());
    for t in tris {
        let i = [weld(t.v[0], &mut verts), weld(t.v[1], &mut verts), weld(t.v[2], &mut verts)];
        // A triangle whose corners weld together (a sphere's pole) has no area: leave it out.
        if i[0] == i[1] || i[1] == i[2] || i[0] == i[2] {
            continue;
        }
        out_tris.push(i);
        tri_part.push(t.part);
        tri_colour.push(t.colour);
    }
    // Round to what the files hold, and make sure distinct corners stay distinct in every file.
    let mut f32_seen: HashMap<[u32; 3], u32> = HashMap::new();
    let mut dec_seen: HashMap<[i64; 3], u32> = HashMap::new();
    let scale = 10f64.powi(decimals as i32);
    for (i, v) in verts.iter_mut().enumerate() {
        let f = [(v[0] * unit_mul) as f32, (v[1] * unit_mul) as f32, (v[2] * unit_mul) as f32];
        *v = [f[0] as f64 / unit_mul, f[1] as f64 / unit_mul, f[2] as f64 / unit_mul];
        let fk = [f[0].to_bits(), f[1].to_bits(), f[2].to_bits()];
        let dk = [(v[0] * unit_mul * scale).round() as i64, (v[1] * unit_mul * scale).round() as i64, (v[2] * unit_mul * scale).round() as i64];
        if f32_seen.insert(fk, i as u32).is_some() || dec_seen.insert(dk, i as u32).is_some() {
            return Err("two corners are closer than the print files can hold apart".into());
        }
    }
    // Each part on its own: closed, 2-manifold, consistently wound outward.
    let mut by_part: Vec<(u32, Vec<[u32; 3]>)> = Vec::new();
    {
        let mut idx: HashMap<u32, usize> = HashMap::new();
        for (ti, t) in out_tris.iter().enumerate() {
            let k = *idx.entry(tri_part[ti]).or_insert_with(|| {
                by_part.push((tri_part[ti], Vec::new()));
                by_part.len() - 1
            });
            by_part[k].1.push(*t);
        }
    }
    for (p, pt) in &by_part {
        if let Some(f) = manifold_fault(&verts, pt) {
            return Err(format!("'{}' is not a closed 2-manifold mesh ({f})", pname(*p)));
        }
        let (vol, _) = crate::print_checks::volume_area(&verts, pt);
        if vol <= 0.0 {
            return Err(format!("'{}' has no volume", pname(*p)));
        }
    }
    // No part crosses itself; different parts stay `sep` apart.
    let world: Vec<[[f64; 3]; 3]> = out_tris.iter().map(|t| [verts[t[0] as usize], verts[t[1] as usize], verts[t[2] as usize]]).collect();
    let tiny = diag * 1e-10;
    let tree = BoxTree::new(&world, sep.max(tiny));
    let conflict: Vec<Option<(usize, usize)>> = crate::print_threads::par_map(world.len(), |i| {
        let mut found: Option<usize> = None;
        tree.query(&world[i], sep.max(tiny), |j| {
            if j <= i || found.is_some_and(|f| f <= j) {
                return;
            }
            let (a, b) = (&out_tris[i], &out_tris[j]);
            if tri_part[i] == tri_part[j] {
                if a.iter().any(|x| b.contains(x)) {
                    return;
                }
                if tri_tri_distance(&world[i], &world[j]) <= tiny {
                    found = Some(j);
                }
            } else if tri_tri_distance(&world[i], &world[j]) < sep {
                found = Some(j);
            }
        });
        found.map(|j| (i, j))
    });
    if let Some((i, j)) = conflict.into_iter().flatten().next() {
        let (pi, pj) = (tri_part[i], tri_part[j]);
        return Err(if pi == pj {
            format!("'{}' crosses itself", pname(pi))
        } else {
            format!("'{}' and '{}' overlap or come closer than {} mm", pname(pi), pname(pj), crate::print_write::fmt_num(sep, 4))
        });
    }
    // No part inside another (their surfaces apart, one wholly within the other).
    let boxes: Vec<([f64; 3], [f64; 3])> = by_part
        .iter()
        .map(|(_, pt)| {
            let mut l = [f64::INFINITY; 3];
            let mut h = [f64::NEG_INFINITY; 3];
            for t in pt {
                for &v in t {
                    for a in 0..3 {
                        l[a] = l[a].min(verts[v as usize][a]);
                        h[a] = h[a].max(verts[v as usize][a]);
                    }
                }
            }
            (l, h)
        })
        .collect();
    for a in 0..by_part.len() {
        for b in 0..by_part.len() {
            if a == b {
                continue;
            }
            let (la, ha) = boxes[a];
            let (lb, hb) = boxes[b];
            if !(0..3).all(|k| la[k] >= lb[k] && ha[k] <= hb[k]) {
                continue;
            }
            let p = verts[by_part[a].1[0][0] as usize];
            if winding(&verts, &by_part[b].1, p) > 0.5 {
                return Err(format!("'{}' is inside '{}'", pname(by_part[a].0), pname(by_part[b].0)));
            }
        }
    }
    Ok(SolidObject {
        name: name.to_string(),
        verts,
        tris: out_tris,
        tri_part,
        tri_colour,
        cell_mm: 0.0,
        exact: true,
    })
}

/// The generalised winding number of a closed mesh around `p` (1 inside, 0 outside).
pub fn winding(verts: &[[f64; 3]], tris: &[[u32; 3]], p: [f64; 3]) -> f64 {
    let mut w = 0.0;
    for t in tris {
        let a = sub3(verts[t[0] as usize], p);
        let b = sub3(verts[t[1] as usize], p);
        let c = sub3(verts[t[2] as usize], p);
        let (la, lb, lc) = (len3(a), len3(b), len3(c));
        let num = dot3(a, cross3(b, c));
        let den = la * lb * lc + dot3(a, b) * lc + dot3(b, c) * la + dot3(c, a) * lb;
        w += 2.0 * num.atan2(den);
    }
    w / (4.0 * std::f64::consts::PI)
}

// ------------------------------------------------------------------ distances

pub(crate) fn closest_on_tri(p: [f64; 3], t: &[[f64; 3]; 3]) -> [f64; 3] {
    // Ericson, Real-Time Collision Detection, 5.1.5.
    let (a, b, c) = (t[0], t[1], t[2]);
    let ab = sub3(b, a);
    let ac = sub3(c, a);
    let ap = sub3(p, a);
    let d1 = dot3(ab, ap);
    let d2 = dot3(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = sub3(p, b);
    let d3 = dot3(ab, bp);
    let d4 = dot3(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return [a[0] + v * ab[0], a[1] + v * ab[1], a[2] + v * ab[2]];
    }
    let cp = sub3(p, c);
    let d5 = dot3(ab, cp);
    let d6 = dot3(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return [a[0] + w * ac[0], a[1] + w * ac[1], a[2] + w * ac[2]];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let bc = sub3(c, b);
        return [b[0] + w * bc[0], b[1] + w * bc[1], b[2] + w * bc[2]];
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    [a[0] + ab[0] * v + ac[0] * w, a[1] + ab[1] * v + ac[1] * w, a[2] + ab[2] * v + ac[2] * w]
}

/// The distance from `p` to triangle `t`.
pub fn point_tri_distance(p: [f64; 3], t: &[[f64; 3]; 3]) -> f64 {
    len3(sub3(p, closest_on_tri(p, t)))
}

fn seg_seg_distance(p1: [f64; 3], q1: [f64; 3], p2: [f64; 3], q2: [f64; 3]) -> f64 {
    // Ericson 5.1.9.
    let d1 = sub3(q1, p1);
    let d2 = sub3(q2, p2);
    let r = sub3(p1, p2);
    let a = dot3(d1, d1);
    let e = dot3(d2, d2);
    let f = dot3(d2, r);
    let eps = 1e-300;
    let (s, t);
    if a <= eps && e <= eps {
        return len3(r);
    }
    if a <= eps {
        s = 0.0;
        t = (f / e).clamp(0.0, 1.0);
    } else {
        let c = dot3(d1, r);
        if e <= eps {
            t = 0.0;
            s = (-c / a).clamp(0.0, 1.0);
        } else {
            let b = dot3(d1, d2);
            let denom = a * e - b * b;
            let mut s0 = if denom > 0.0 { ((b * f - c * e) / denom).clamp(0.0, 1.0) } else { 0.0 };
            let mut t0 = (b * s0 + f) / e;
            if t0 < 0.0 {
                t0 = 0.0;
                s0 = (-c / a).clamp(0.0, 1.0);
            } else if t0 > 1.0 {
                t0 = 1.0;
                s0 = ((b - c) / a).clamp(0.0, 1.0);
            }
            s = s0;
            t = t0;
        }
    }
    let c1 = [p1[0] + d1[0] * s, p1[1] + d1[1] * s, p1[2] + d1[2] * s];
    let c2 = [p2[0] + d2[0] * t, p2[1] + d2[1] * t, p2[2] + d2[2] * t];
    len3(sub3(c1, c2))
}

/// Whether segment `p..q` passes through triangle `t` (not along its plane).
fn seg_crosses_tri(p: [f64; 3], q: [f64; 3], t: &[[f64; 3]; 3]) -> bool {
    let n = cross3(sub3(t[1], t[0]), sub3(t[2], t[0]));
    let dp = dot3(n, sub3(p, t[0]));
    let dq = dot3(n, sub3(q, t[0]));
    if (dp > 0.0 && dq > 0.0) || (dp < 0.0 && dq < 0.0) || dp == dq {
        return false;
    }
    let s = dp / (dp - dq);
    let x = [p[0] + (q[0] - p[0]) * s, p[1] + (q[1] - p[1]) * s, p[2] + (q[2] - p[2]) * s];
    // Inside by edge signs.
    for e in 0..3 {
        let a = t[e];
        let b = t[(e + 1) % 3];
        if dot3(n, cross3(sub3(b, a), sub3(x, a))) < 0.0 {
            return false;
        }
    }
    true
}

/// The distance between two triangles (0 when they cross).
pub fn tri_tri_distance(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> f64 {
    for e in 0..3 {
        if seg_crosses_tri(a[e], a[(e + 1) % 3], b) || seg_crosses_tri(b[e], b[(e + 1) % 3], a) {
            return 0.0;
        }
    }
    let mut d = f64::INFINITY;
    for k in 0..3 {
        d = d.min(point_tri_distance(a[k], b)).min(point_tri_distance(b[k], a));
    }
    for i in 0..3 {
        for j in 0..3 {
            d = d.min(seg_seg_distance(a[i], a[(i + 1) % 3], b[j], b[(j + 1) % 3]));
        }
    }
    d
}

// ------------------------------------------------------------------ box tree

struct BoxNode {
    lo: [f64; 3],
    hi: [f64; 3],
    start: u32,
    count: u32,
}

/// Triangles' boxes in a tree, for "which boxes come within `pad` of this triangle".
struct BoxTree {
    nodes: Vec<BoxNode>,
    order: Vec<u32>,
}

impl BoxTree {
    fn new(tris: &[[[f64; 3]; 3]], _pad: f64) -> Self {
        let n = tris.len();
        let bx: Vec<([f64; 3], [f64; 3])> = tris.iter().map(tri_box).collect();
        let cent: Vec<[f64; 3]> = bx.iter().map(|(l, h)| [(l[0] + h[0]) * 0.5, (l[1] + h[1]) * 0.5, (l[2] + h[2]) * 0.5]).collect();
        let mut order: Vec<u32> = (0..n as u32).collect();
        let mut nodes = vec![BoxNode { lo: [0.0; 3], hi: [0.0; 3], start: 0, count: n as u32 }];
        let mut stack = vec![(0usize, 0usize, n)];
        while let Some((ni, s, e)) = stack.pop() {
            let mut lo = [f64::INFINITY; 3];
            let mut hi = [f64::NEG_INFINITY; 3];
            let mut clo = [f64::INFINITY; 3];
            let mut chi = [f64::NEG_INFINITY; 3];
            for &ti in &order[s..e] {
                let (l, h) = bx[ti as usize];
                let c = cent[ti as usize];
                for a in 0..3 {
                    lo[a] = lo[a].min(l[a]);
                    hi[a] = hi[a].max(h[a]);
                    clo[a] = clo[a].min(c[a]);
                    chi[a] = chi[a].max(c[a]);
                }
            }
            nodes[ni].lo = lo;
            nodes[ni].hi = hi;
            if e - s <= 4 {
                nodes[ni].start = s as u32;
                nodes[ni].count = (e - s) as u32;
                continue;
            }
            let ext = sub3(chi, clo);
            let axis = if ext[0] >= ext[1] && ext[0] >= ext[2] { 0 } else if ext[1] >= ext[2] { 1 } else { 2 };
            let mid = (s + e) / 2;
            order[s..e].select_nth_unstable_by(mid - s, |a, b| {
                cent[*a as usize][axis].partial_cmp(&cent[*b as usize][axis]).unwrap_or(std::cmp::Ordering::Equal).then(a.cmp(b))
            });
            let l = nodes.len();
            nodes.push(BoxNode { lo: [0.0; 3], hi: [0.0; 3], start: 0, count: 0 });
            nodes.push(BoxNode { lo: [0.0; 3], hi: [0.0; 3], start: 0, count: 0 });
            nodes[ni].start = l as u32;
            nodes[ni].count = 0;
            stack.push((l, s, mid));
            stack.push((l + 1, mid, e));
        }
        Self { nodes, order }
    }

    /// Calls `f` with every triangle whose box comes within `pad` of `t`'s box.
    fn query(&self, t: &[[f64; 3]; 3], pad: f64, mut f: impl FnMut(usize)) {
        if self.order.is_empty() {
            return;
        }
        let (mut l, mut h) = tri_box(t);
        for a in 0..3 {
            l[a] -= pad;
            h[a] += pad;
        }
        let mut stack = vec![0u32];
        while let Some(ni) = stack.pop() {
            let n = &self.nodes[ni as usize];
            if (0..3).any(|a| n.lo[a] > h[a] || n.hi[a] < l[a]) {
                continue;
            }
            if n.count > 0 {
                for &ti in &self.order[n.start as usize..(n.start + n.count) as usize] {
                    f(ti as usize);
                }
            } else {
                stack.push(n.start);
                stack.push(n.start + 1);
            }
        }
    }
}

fn tri_box(t: &[[f64; 3]; 3]) -> ([f64; 3], [f64; 3]) {
    let mut l = [f64::INFINITY; 3];
    let mut h = [f64::NEG_INFINITY; 3];
    for p in t {
        for a in 0..3 {
            l[a] = l[a].min(p[a]);
            h[a] = h[a].max(p[a]);
        }
    }
    (l, h)
}
