//! Slice 29 (printing): checks on the finished solid, in millimetres, against the process.
//!
//! - Wall thickness: from every triangle a ray goes inward along its normal to the far side.
//!   Under the process's minimum detail it is small detail (it will vanish); under the minimum wall
//!   it is a thin wall. Each part gets its thinnest reading (the 2% of its area that is thinnest).
//! - Gaps: a ray outward that meets the solid again within the minimum gap (the gap will close).
//! - Relief: how far a part stands proud of the parts it sits on, from its surface inward to the
//!   other parts' source surfaces.
//! - Floating bodies, trapped hollows, overhangs, and the solid's own closedness.
//!
//! Every distance is measured, none assumed, so a 0.6 mm part and a 60 mm part go through the
//! same arithmetic.

use std::collections::HashMap;

use serde_json::{json, Value};

use crate::print::{round_to, SolidObject};
use crate::print_solid::{cross3, dot3, len3, sub3};
use crate::print_spec::Limits;

/// A source part as it went into the solid (print millimetres).
pub struct SourceInfo {
    pub name: String,
    pub tris: Vec<[[f64; 3]; 3]>,
    pub closed: bool,
}

pub struct CheckInput<'a> {
    pub objects: &'a [SolidObject],
    pub part_names: &'a [String],
    pub sources: &'a [SourceInfo],
    pub limits: Limits,
    pub supports: bool,
    pub process: &'a str,
    /// `(object, parts, volume mm³, centroid)` of bodies not joined to their object's main body.
    pub floating: &'a [(String, Vec<String>, f64, [f64; 3])],
    /// `(object, volume mm³, centroid)` of closed hollows.
    pub trapped: &'a [(String, f64, [f64; 3])],
    pub hollowed: bool,
    /// Slice 29d: the objects are the source triangles (large ones read on a lattice).
    pub exact: bool,
}

pub struct CheckOutput {
    pub warnings: Vec<Value>,
    pub parts: Value,
    pub marks: Vec<([f64; 3], String)>,
    pub tri_flags: Vec<Vec<u8>>,
    /// Slice 29d: `{"min_mm", "min_part", "min_point_mm"}` over the whole print.
    pub thinnest: Value,
}

/// A connected piece of a mesh.
pub struct Shell {
    pub tris: Vec<u32>,
    pub volume: f64,
    pub area: f64,
    pub centroid: [f64; 3],
    pub lo: [f64; 3],
    pub hi: [f64; 3],
}

pub fn volume_area(verts: &[[f64; 3]], tris: &[[u32; 3]]) -> (f64, f64) {
    let mut v = 0.0;
    let mut a = 0.0;
    for t in tris {
        let (p, q, r) = (verts[t[0] as usize], verts[t[1] as usize], verts[t[2] as usize]);
        v += dot3(p, cross3(q, r)) / 6.0;
        a += 0.5 * len3(cross3(sub3(q, p), sub3(r, p)));
    }
    (v, a)
}

/// Connected pieces (triangles sharing vertices), in order of their first triangle.
pub fn shells(verts: &[[f64; 3]], tris: &[[u32; 3]]) -> Vec<Shell> {
    let mut parent: Vec<u32> = (0..verts.len() as u32).collect();
    fn find(p: &mut [u32], mut x: u32) -> u32 {
        while p[x as usize] != x {
            p[x as usize] = p[p[x as usize] as usize];
            x = p[x as usize];
        }
        x
    }
    for t in tris {
        for &w in &t[1..] {
            let a = find(&mut parent, t[0]);
            let b = find(&mut parent, w);
            if a != b {
                let (lo, hi) = if a < b { (a, b) } else { (b, a) };
                parent[hi as usize] = lo;
            }
        }
    }
    let mut index: HashMap<u32, usize> = HashMap::new();
    let mut out: Vec<Shell> = Vec::new();
    for (ti, t) in tris.iter().enumerate() {
        let r = find(&mut parent, t[0]);
        let k = *index.entry(r).or_insert_with(|| {
            out.push(Shell {
                tris: Vec::new(),
                volume: 0.0,
                area: 0.0,
                centroid: [0.0; 3],
                lo: [f64::INFINITY; 3],
                hi: [f64::NEG_INFINITY; 3],
            });
            out.len() - 1
        });
        let s = &mut out[k];
        s.tris.push(ti as u32);
        let (p, q, rr) = (verts[t[0] as usize], verts[t[1] as usize], verts[t[2] as usize]);
        s.volume += dot3(p, cross3(q, rr)) / 6.0;
        let a = 0.5 * len3(cross3(sub3(q, p), sub3(rr, p)));
        s.area += a;
        for k in 0..3 {
            s.centroid[k] += a * (p[k] + q[k] + rr[k]) / 3.0;
            s.lo[k] = s.lo[k].min(p[k]).min(q[k]).min(rr[k]);
            s.hi[k] = s.hi[k].max(p[k]).max(q[k]).max(rr[k]);
        }
    }
    for s in out.iter_mut() {
        if s.area > 0.0 {
            for k in 0..3 {
                s.centroid[k] /= s.area;
            }
        }
    }
    out
}

/// Whether a mesh is closed and 2-manifold with consistent winding: every edge used by exactly two
/// triangles in opposite directions, no triangle without area, every vertex's fan a single ring.
/// Returns a description of the first fault.
pub fn manifold_fault(verts: &[[f64; 3]], tris: &[[u32; 3]]) -> Option<String> {
    let mut edges: HashMap<(u32, u32), (i32, u32)> = HashMap::new();
    for (ti, t) in tris.iter().enumerate() {
        if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] {
            return Some(format!("triangle {ti} repeats a vertex"));
        }
        let (p, q, r) = (verts[t[0] as usize], verts[t[1] as usize], verts[t[2] as usize]);
        if len3(cross3(sub3(q, p), sub3(r, p))) <= 0.0 {
            return Some(format!("triangle {ti} has no area"));
        }
        for e in 0..3 {
            let (a, b) = (t[e], t[(e + 1) % 3]);
            let (k, s) = if a < b { ((a, b), 1) } else { ((b, a), -1) };
            let ent = edges.entry(k).or_insert((0, 0));
            ent.0 += s;
            ent.1 += 1;
        }
    }
    for ((a, b), (s, n)) in &edges {
        if *n != 2 || *s != 0 {
            return Some(format!("edge {a}-{b} is used by {n} triangle(s), winding sum {s}"));
        }
    }
    // Vertex fans: the triangles round each vertex form one ring.
    let mut vt: Vec<Vec<u32>> = vec![Vec::new(); verts.len()];
    for (ti, t) in tris.iter().enumerate() {
        for &v in t {
            vt[v as usize].push(ti as u32);
        }
    }
    for (v, fan) in vt.iter().enumerate() {
        if fan.is_empty() {
            continue;
        }
        // Walk from the first triangle: next = the triangle sharing the outgoing edge.
        let mut next_of: HashMap<u32, u32> = HashMap::new();
        for &ti in fan {
            let t = tris[ti as usize];
            let k = t.iter().position(|&x| x == v as u32).unwrap_or(0);
            next_of.insert(t[(k + 1) % 3], t[(k + 2) % 3]);
        }
        let start = *next_of.keys().min().unwrap_or(&0);
        let mut cur = start;
        let mut steps = 0usize;
        loop {
            match next_of.get(&cur) {
                Some(&n) => cur = n,
                None => return Some(format!("vertex {v} has an open fan")),
            }
            steps += 1;
            if cur == start || steps > fan.len() {
                break;
            }
        }
        if steps != fan.len() {
            return Some(format!("vertex {v} joins {} separate fans", if steps < fan.len() { "two or more" } else { "broken" }));
        }
    }
    None
}

// ------------------------------------------------------------------ ray BVH

struct Node {
    lo: [f64; 3],
    hi: [f64; 3],
    /// Leaf: `start..start + count` into `order`; inner: `left = start`, `right = start + 1`.
    start: u32,
    count: u32,
}

pub struct Bvh {
    nodes: Vec<Node>,
    order: Vec<u32>,
    tris: Vec<[[f64; 3]; 3]>,
    pub tag: Vec<u32>,
}

impl Bvh {
    pub fn new(tris: Vec<[[f64; 3]; 3]>, tag: Vec<u32>) -> Self {
        let n = tris.len();
        let mut order: Vec<u32> = (0..n as u32).collect();
        let cent: Vec<[f64; 3]> = tris
            .iter()
            .map(|t| [(t[0][0] + t[1][0] + t[2][0]) / 3.0, (t[0][1] + t[1][1] + t[2][1]) / 3.0, (t[0][2] + t[1][2] + t[2][2]) / 3.0])
            .collect();
        let mut nodes: Vec<Node> = Vec::with_capacity(2 * n / 3 + 1);
        nodes.push(Node {
            lo: [0.0; 3],
            hi: [0.0; 3],
            start: 0,
            count: n as u32,
        });
        let mut stack = vec![(0usize, 0usize, n)];
        while let Some((ni, s, e)) = stack.pop() {
            let mut lo = [f64::INFINITY; 3];
            let mut hi = [f64::NEG_INFINITY; 3];
            let mut clo = [f64::INFINITY; 3];
            let mut chi = [f64::NEG_INFINITY; 3];
            for &ti in &order[s..e] {
                for p in &tris[ti as usize] {
                    for a in 0..3 {
                        lo[a] = lo[a].min(p[a]);
                        hi[a] = hi[a].max(p[a]);
                    }
                }
                let c = cent[ti as usize];
                for a in 0..3 {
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
                cent[*a as usize][axis]
                    .partial_cmp(&cent[*b as usize][axis])
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.cmp(b))
            });
            let l = nodes.len();
            nodes.push(Node { lo: [0.0; 3], hi: [0.0; 3], start: 0, count: 0 });
            nodes.push(Node { lo: [0.0; 3], hi: [0.0; 3], start: 0, count: 0 });
            nodes[ni].start = l as u32;
            nodes[ni].count = 0;
            stack.push((l, s, mid));
            stack.push((l + 1, mid, e));
        }
        Self { nodes, order, tris, tag }
    }

    pub fn tri(&self, i: u32) -> [[f64; 3]; 3] {
        self.tris[i as usize]
    }

    /// Nearest hit along `dir` from `o` with `t > tmin`, skipping triangle `skip` and triangles
    /// whose tag is `skip_tag`: `(t, triangle)`.
    pub fn ray(&self, o: [f64; 3], dir: [f64; 3], tmin: f64, tmax: f64, skip: u32, skip_tag: u32) -> Option<(f64, u32)> {
        if self.tris.is_empty() {
            return None;
        }
        let inv = [1.0 / dir[0], 1.0 / dir[1], 1.0 / dir[2]];
        let mut best: Option<(f64, u32)> = None;
        let mut tbest = tmax;
        let mut stack: Vec<u32> = Vec::with_capacity(64);
        stack.push(0);
        while let Some(ni) = stack.pop() {
            let n = &self.nodes[ni as usize];
            // Slab test.
            let mut t0 = tmin;
            let mut t1 = tbest;
            let mut miss = false;
            for a in 0..3 {
                let (mut ta, mut tb) = ((n.lo[a] - o[a]) * inv[a], (n.hi[a] - o[a]) * inv[a]);
                if ta > tb {
                    std::mem::swap(&mut ta, &mut tb);
                }
                if ta.is_nan() || tb.is_nan() {
                    // Ray parallel to the slab and on its edge: keep it.
                    if o[a] < n.lo[a] || o[a] > n.hi[a] {
                        miss = true;
                        break;
                    }
                    continue;
                }
                t0 = t0.max(ta);
                t1 = t1.min(tb);
                if t0 > t1 {
                    miss = true;
                    break;
                }
            }
            if miss {
                continue;
            }
            if n.count > 0 {
                for &ti in &self.order[n.start as usize..(n.start + n.count) as usize] {
                    if ti == skip || (skip_tag != u32::MAX && self.tag.get(ti as usize) == Some(&skip_tag)) {
                        continue;
                    }
                    if let Some(t) = ray_tri(o, dir, &self.tris[ti as usize]) {
                        if t > tmin && t < tbest {
                            tbest = t;
                            best = Some((t, ti));
                        }
                    }
                }
            } else {
                stack.push(n.start);
                stack.push(n.start + 1);
            }
        }
        best
    }
}

fn ray_tri(o: [f64; 3], d: [f64; 3], t: &[[f64; 3]; 3]) -> Option<f64> {
    let e1 = sub3(t[1], t[0]);
    let e2 = sub3(t[2], t[0]);
    let p = cross3(d, e2);
    let det = dot3(e1, p);
    let scale = len3(e1) * len3(e2);
    if det.abs() <= 1e-14 * scale {
        return None;
    }
    let inv = 1.0 / det;
    let s = sub3(o, t[0]);
    let u = dot3(s, p) * inv;
    if !(-1e-12..=1.0 + 1e-12).contains(&u) {
        return None;
    }
    let q = cross3(s, e1);
    let v = dot3(d, q) * inv;
    if v < -1e-12 || u + v > 1.0 + 1e-12 {
        return None;
    }
    Some(dot3(e2, q) * inv)
}

use crate::print_threads::par_map;

// ------------------------------------------------------------------ the checks

const RECESS_WORDS: [&str; 14] = [
    "dimple", "recess", "hole", "groove", "notch", "slot", "pocket", "indent", "cavity", "hollow", "engrav", "inset", "countersink", "dent",
];

fn names_list(v: &[(String, f64)], max: usize) -> Vec<String> {
    v.iter().take(max).map(|x| x.0.clone()).collect()
}

fn issue(code: &str, advice: bool, message: String) -> Value {
    json!({"code": code, "class": "print", "advice": advice, "message": message})
}

pub fn run(inp: &CheckInput) -> CheckOutput {
    let l = inp.limits;
    let mut warnings = Vec::new();
    let mut marks = Vec::new();
    let mut tri_flags = Vec::new();
    let np = inp.part_names.len();
    // Per part: (area, thickness readings (t, area)), relief readings, area by flag.
    let mut part_area = vec![0.0f64; np];
    let mut part_thick: Vec<Vec<(f64, f64)>> = vec![Vec::new(); np];
    let mut part_small = vec![0.0f64; np];
    let mut part_thin = vec![0.0f64; np];
    let mut part_gap = vec![0.0f64; np];
    let mut part_over = vec![0.0f64; np];
    let mut part_present = vec![false; np];
    let mut small_pts: Vec<([f64; 3], f64)> = Vec::new();
    let mut thin_pts: Vec<([f64; 3], f64)> = Vec::new();
    let mut gap_pts: Vec<([f64; 3], f64)> = Vec::new();
    let mut over_pts: Vec<([f64; 3], f64)> = Vec::new();
    let mut over_total = 0.0;
    let mut not_solid: Vec<String> = Vec::new();

    // Source BVH for relief (all closed parts' surfaces, tagged by part).
    let mut stris = Vec::new();
    let mut stag = Vec::new();
    for (pi, s) in inp.sources.iter().enumerate() {
        for t in &s.tris {
            stris.push(*t);
            stag.push(pi as u32);
        }
    }
    let src_bvh = Bvh::new(stris, stag);
    let mut part_relief: Vec<Vec<(f64, f64)>> = vec![Vec::new(); np];
    // Slice 39b: gaps in the crease where two overlapping solids meet (`print_crease`, advice).
    let creases = crate::print_crease::Creases::new(inp.sources, (6.0 * l.min_detail).max(4.0 * l.min_gap), 0.25 * l.min_gap);
    let mut crease_area = 0.0f64;
    let mut crease_pairs: HashMap<(u32, u32), f64> = HashMap::new();
    let mut part_min: Vec<(f64, [f64; 3])> = vec![(f64::INFINITY, [0.0; 3]); np];
    let mut all_min: Option<(f64, u32, [f64; 3])> = None;

    for o in inp.objects {
        let n = o.tris.len();
        if let Some(f) = manifold_fault(&o.verts, &o.tris) {
            not_solid.push(format!("{}: {f}", o.name));
        }
        let tris: Vec<[[f64; 3]; 3]> = o
            .tris
            .iter()
            .map(|t| [o.verts[t[0] as usize], o.verts[t[1] as usize], o.verts[t[2] as usize]])
            .collect();
        let zmin = o.verts.iter().map(|v| v[2]).fold(f64::INFINITY, f64::min);
        let bvh = Bvh::new(tris.clone(), vec![0; n]);
        let eps = o.cell_mm * 1e-4;
        let far = 1e9;
        // Per triangle: area, centre, normal, and its readings `(area, thick, gap, point)`. A grid
        // print's triangles are a few cells across and read once at the centre; slice 29d: an
        // exact print's large triangles read on a lattice of up to 8 × 8 sub-triangles.
        let readings: Vec<(f64, [f64; 3], [f64; 3], Vec<(f64, f64, f64, [f64; 3])>)> = par_map(n, |ti| {
            let t = &tris[ti];
            let nn = cross3(sub3(t[1], t[0]), sub3(t[2], t[0]));
            let a2 = len3(nn);
            if a2 <= 0.0 {
                return (0.0, [0.0; 3], [0.0; 3], Vec::new());
            }
            let nrm = [nn[0] / a2, nn[1] / a2, nn[2] / a2];
            let c = [(t[0][0] + t[1][0] + t[2][0]) / 3.0, (t[0][1] + t[1][1] + t[2][1]) / 3.0, (t[0][2] + t[1][2] + t[2][2]) / 3.0];
            let inward = [-nrm[0], -nrm[1], -nrm[2]];
            let read = |q: [f64; 3]| -> (f64, f64) {
                // A wall's far side faces back toward the ray; near an edge that is not acute (a
                // bevel, a base's slope) the ray meets a neighbouring face instead, which says
                // nothing about thickness.
                let thick = bvh
                    .ray(q, inward, eps, far, ti as u32, u32::MAX)
                    .filter(|h| {
                        let u = &tris[h.1 as usize];
                        let hn = cross3(sub3(u[1], u[0]), sub3(u[2], u[0]));
                        let l = len3(hn);
                        l > 0.0 && dot3(hn, nrm) < -0.5 * l
                    })
                    .map(|h| h.0)
                    .unwrap_or(f64::INFINITY);
                let gap = bvh
                    .ray(q, nrm, eps, l.min_gap * 1.5, ti as u32, u32::MAX)
                    .filter(|h| {
                        let u = &tris[h.1 as usize];
                        let hn = cross3(sub3(u[1], u[0]), sub3(u[2], u[0]));
                        dot3(hn, nrm) < 0.0
                    })
                    .map(|h| h.0)
                    .unwrap_or(f64::INFINITY);
                (thick, gap)
            };
            let longest = len3(sub3(t[1], t[0])).max(len3(sub3(t[2], t[1]))).max(len3(sub3(t[0], t[2])));
            let k = if inp.exact && o.exact && longest > 2.0 * l.min_detail { ((longest / l.min_detail).ceil() as usize).min(8) } else { 1 };
            let mut out = Vec::with_capacity(k * k);
            if k == 1 {
                let (th, g) = read(c);
                out.push((0.5 * a2, th, g, c));
            } else {
                for q in crate::print_thin::sub_centres(t, k) {
                    let (th, g) = read(q);
                    out.push((0.5 * a2 / (k * k) as f64, th, g, q));
                }
            }
            (0.5 * a2, c, nrm, out)
        });
        // Relief readings: from each part's surface inward to the other parts' surfaces.
        let relief: Vec<f64> = par_map(n, |ti| {
            let p = o.tri_part[ti];
            if p == u32::MAX || (p as usize) >= inp.sources.len() || !inp.sources[p as usize].closed {
                return f64::INFINITY;
            }
            let (_, c, nrm, _) = readings[ti];
            let inward = [-nrm[0], -nrm[1], -nrm[2]];
            // Relief is a face standing over a surface that faces the same way (a label's top
            // over the wheel's face); sides and the seam where they meet say nothing about it.
            src_bvh
                .ray(c, inward, 0.0, far, u32::MAX, p)
                .filter(|h| {
                    let u = &src_bvh.tri(h.1);
                    let hn = cross3(sub3(u[1], u[0]), sub3(u[2], u[0]));
                    let l = len3(hn);
                    l > 0.0 && dot3(hn, nrm) > 0.9 * l
                })
                .map(|h| h.0)
                .unwrap_or(f64::NAN)
        });
        // Slice 29d: the true thinnest reading, over patches of at least the minimum detail squared.
        {
            let rs: Vec<crate::print_thin::Reading> = (0..n)
                .flat_map(|ti| readings[ti].3.iter().map(move |s| crate::print_thin::Reading { centre: s.3, thick: s.1, area: s.0, group: o.tri_part[ti] }))
                .collect();
            let patch = crate::print_thin::patch_minima(&rs, l.min_detail, l.min_detail * l.min_detail);
            for (ti, &p) in patch.iter().enumerate() {
                if !p.is_finite() {
                    continue;
                }
                let g = rs[ti].group as usize;
                if g < np && p < part_min[g].0 {
                    part_min[g] = (p, rs[ti].centre);
                }
            }
            if let Some((p, g, c)) = crate::print_thin::smallest(&rs, &patch) {
                if all_min.map(|b| p < b.0).unwrap_or(true) {
                    all_min = Some((p, g, c));
                }
            }
        }
        let mut flags = vec![0u8; n];
        for ti in 0..n {
            let (a, c, nrm, ref samples) = readings[ti];
            let p = o.tri_part[ti];
            if a <= 0.0 {
                continue;
            }
            if (p as usize) < np {
                part_area[p as usize] += a;
                part_present[p as usize] = true;
                if relief[ti].is_finite() {
                    part_relief[p as usize].push((relief[ti], a));
                }
            }
            for &(sa, thick, gap, q) in samples {
                if (p as usize) < np {
                    part_thick[p as usize].push((thick, sa));
                }
                if thick < l.min_detail {
                    flags[ti] = flags[ti].max(2);
                    small_pts.push((q, sa));
                    if (p as usize) < np {
                        part_small[p as usize] += sa;
                    }
                } else if thick < l.min_wall {
                    flags[ti] = flags[ti].max(1);
                    thin_pts.push((q, sa));
                    if (p as usize) < np {
                        part_thin[p as usize] += sa;
                    }
                }
                // Slice 39b: two sheets of a grid's surface closer than a quarter of its cell are a
                // fold the grid made (a gap that narrow would have closed on the grid), not a gap.
                if gap < l.min_gap && !o.exact && gap < 0.25 * o.cell_mm {
                    continue;
                }
                if gap < l.min_gap {
                    if let Some((pa, pb)) = creases.test(q, nrm, gap, o.cell_mm) {
                        crease_area += sa;
                        *crease_pairs.entry((pa.min(pb), pa.max(pb))).or_insert(0.0) += sa;
                        continue;
                    }
                    flags[ti] = flags[ti].max(2);
                    gap_pts.push((q, sa));
                    if (p as usize) < np {
                        part_gap[p as usize] += sa;
                    }
                }
            }
            // Facing down more steeply than 45 degrees, and not on the build plate.
            if nrm[2] < -std::f64::consts::FRAC_1_SQRT_2 && c[2] > zmin + 2.0 * o.cell_mm {
                over_total += a;
                over_pts.push((c, a));
                if (p as usize) < np {
                    part_over[p as usize] += a;
                }
            }
        }
        tri_flags.push(flags);
    }

    let centroid = |pts: &[([f64; 3], f64)]| -> [f64; 3] {
        let mut s = [0.0; 3];
        let mut w = 0.0;
        for (p, a) in pts {
            for k in 0..3 {
                s[k] += p[k] * a;
            }
            w += a;
        }
        if w > 0.0 {
            [s[0] / w, s[1] / w, s[2] / w]
        } else {
            s
        }
    };
    // The largest patch's middle: the point with the most flagged area within a few cells.
    let densest = |pts: &[([f64; 3], f64)], r: f64| -> [f64; 3] {
        if pts.len() > 4000 {
            return centroid(pts);
        }
        let mut best = (f64::NEG_INFINITY, [0.0; 3]);
        for (p, _) in pts {
            let s: f64 = pts.iter().filter(|(q, _)| len3(sub3(*p, *q)) <= r).map(|x| x.1).sum();
            if s > best.0 {
                best = (s, *p);
            }
        }
        best.1
    };
    let by_part = |v: &[f64]| -> Vec<(String, f64)> {
        let mut out: Vec<(String, f64)> = v
            .iter()
            .enumerate()
            .filter(|(_, a)| **a > 0.0)
            .map(|(i, a)| (inp.part_names[i].clone(), *a))
            .collect();
        out.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap().then(a.0.cmp(&b.0)));
        out
    };
    let pt = |p: [f64; 3]| -> Vec<f64> { p.iter().map(|x| round_to(*x, 5)).collect() };

    // Per part numbers.
    let mut parts_rep = Vec::new();
    let mut relief_small: Vec<(String, f64)> = Vec::new();
    let mut seams: Vec<(String, f64)> = Vec::new();
    let mut vanished: Vec<String> = Vec::new();
    let mut bumps: Vec<(String, [f64; 3])> = Vec::new();
    for pi in 0..np {
        let name = &inp.part_names[pi];
        let src = inp.sources.get(pi);
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        if let Some(s) = src {
            for t in &s.tris {
                for p in t {
                    for a in 0..3 {
                        lo[a] = lo[a].min(p[a]);
                        hi[a] = hi[a].max(p[a]);
                    }
                }
            }
        }
        let ext = if lo[0].is_finite() { sub3(hi, lo) } else { [0.0; 3] };
        if !part_present[pi] {
            if src.map(|s| s.closed && !s.tris.is_empty()).unwrap_or(false) {
                // Wholly inside other parts, or smaller than the grid: only a size tells which.
                let smallest = ext[0].min(ext[1]).min(ext[2]);
                if smallest < l.min_detail {
                    vanished.push(name.clone());
                }
            }
            parts_rep.push(json!({"name": name, "on_surface": false, "size_mm": ext.iter().map(|x| round_to(*x, 5)).collect::<Vec<_>>()}));
            continue;
        }
        let mut th = part_thick[pi].clone();
        th.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let tot: f64 = th.iter().map(|x| x.1).sum();
        let mut acc = 0.0;
        let mut thinnest = f64::INFINITY;
        for (t, a) in &th {
            acc += a;
            if acc >= 0.02 * tot {
                thinnest = *t;
                break;
            }
        }
        let mut rl = part_relief[pi].clone();
        rl.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let rtot: f64 = rl.iter().map(|x| x.1).sum();
        let mut acc = 0.0;
        let mut relief = f64::INFINITY;
        for (t, a) in &rl {
            acc += a;
            if acc >= 0.5 * rtot {
                relief = *t;
                break;
            }
        }
        // Relief is how far a part stands out from others; a part that touches none has none.
        let relief_v = if relief.is_finite() && relief < ext[0].max(ext[1]).max(ext[2]) { Some(relief) } else { None };
        // Slice 29d, round 2: relief read only near where the part dips into another (under a fifth
        // of its print surface) on a part larger than a few details is the seam between
        // overlapping parts, not a detail: said as advice, with union to remove it.
        let seam = relief_v.is_some() && rtot < 0.2 * part_area[pi] && ext[0].min(ext[1]).min(ext[2]) > 4.0 * l.min_detail;
        if let Some(r) = relief_v {
            if r < l.min_detail {
                if seam {
                    seams.push((name.clone(), r));
                } else {
                    relief_small.push((name.clone(), r));
                }
            }
        }
        let low = name.to_ascii_lowercase();
        let recess_named = low
            .split(|c: char| !c.is_ascii_alphabetic())
            .any(|tok| RECESS_WORDS.iter().any(|w| tok == *w || tok == format!("{w}s") || (w.len() > 5 && tok.starts_with(w))));
        if recess_named && src.map(|s| s.closed).unwrap_or(false) {
            bumps.push((name.clone(), [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5, hi[2]]));
        }
        parts_rep.push(json!({
            "name": name,
            "on_surface": true,
            "size_mm": ext.iter().map(|x| round_to(*x, 5)).collect::<Vec<_>>(),
            "dims_mm": crate::print_source::dims(ext, 5),
            "area_mm2": round_to(part_area[pi], 5),
            "thinnest_mm": if thinnest.is_finite() { Value::from(round_to(thinnest, 5)) } else { Value::Null },
            "relief_mm": relief_v.map(|r| round_to(r, 5)),
            "seam": seam,
            "below_min_detail_mm2": round_to(part_small[pi] + part_gap[pi], 5),
            "below_min_wall_mm2": round_to(part_thin[pi], 5),
            "overhang_mm2": round_to(part_over[pi], 5),
            "min_mm": if part_min[pi].0.is_finite() { Value::from(round_to(part_min[pi].0, 5)) } else { Value::Null },
            "min_point_mm": if part_min[pi].0.is_finite() { json!(pt(part_min[pi].1)) } else { Value::Null },
        }));
    }
    // Slice 29d: the whole print's true thinnest reading, in words for the messages.
    let min_name = all_min.and_then(|(_, g, _)| inp.part_names.get(g as usize).cloned());
    let thinnest = match all_min {
        Some((p, _, c)) => json!({"min_mm": round_to(p, 5), "min_part": min_name, "min_point_mm": pt(c)}),
        None => json!({"min_mm": null, "min_part": null, "min_point_mm": null}),
    };
    let fmt1 = |x: f64| -> String { crate::print_write::fmt_num(round_to(x, 3), 3) };
    let thinnest_words = |limit: f64| -> String {
        match all_min {
            Some((p, _, c)) => {
                let on = min_name.as_ref().map(|n| format!(" on '{n}'")).unwrap_or_else(|| " on a hollow's wall".into());
                let scattered = if p >= limit { ", so the thin area is scattered in bits smaller than the minimum detail squared" } else { "" };
                format!("; the thinnest patch is {} mm{on}, at ({}, {}, {}) mm{scattered}", fmt1(p), fmt1(c[0]), fmt1(c[1]), fmt1(c[2]))
            }
            None => String::new(),
        }
    };
    let add_min = |w: &mut Value| {
        w["min_mm"] = thinnest["min_mm"].clone();
        w["min_part"] = thinnest["min_part"].clone();
        w["min_point_mm"] = thinnest["min_point_mm"].clone();
    };

    // Small detail: thin features, closing gaps, low relief and parts too small to make.
    let small_area: f64 = small_pts.iter().map(|x| x.1).sum();
    let gap_area: f64 = gap_pts.iter().map(|x| x.1).sum();
    let floor = l.min_detail * l.min_detail;
    if small_area >= floor || gap_area >= floor || !relief_small.is_empty() || !vanished.is_empty() {
        let mut parts = by_part(&part_small.iter().zip(part_gap.iter()).map(|(a, b)| a + b).collect::<Vec<_>>());
        if small_area < floor && gap_area < floor {
            parts.clear();
        }
        for (n, _) in &relief_small {
            if !parts.iter().any(|p| &p.0 == n) {
                parts.push((n.clone(), 0.0));
            }
        }
        for n in &vanished {
            if !parts.iter().any(|p| &p.0 == n) {
                parts.push((n.clone(), 0.0));
            }
        }
        let mut bits = Vec::new();
        if small_area >= floor {
            bits.push(format!("{} mm² thinner than {} mm", round_to(small_area, 3), l.min_detail));
        }
        if gap_area >= floor {
            bits.push(format!("{} mm² of gaps narrower than {} mm, which will close", round_to(gap_area, 3), l.min_gap));
        }
        for (n, r) in &relief_small {
            bits.push(format!("'{n}' stands only {} mm proud", round_to(*r, 4)));
        }
        if !vanished.is_empty() {
            bits.push(format!("{} smaller than {} mm across", vanished.join(", "), l.min_detail));
        }
        let mut w = issue(
            "print_small_detail",
            false,
            format!(
                "print: detail the {} process cannot make (minimum detail {} mm): {}{}; parts: {}",
                inp.process,
                l.min_detail,
                bits.join("; "),
                if small_area >= floor { thinnest_words(l.min_detail) } else { String::new() },
                names_list(&parts, 8).join(", ")
            ),
        );
        add_min(&mut w);
        let mut all_pts = small_pts.clone();
        all_pts.extend(gap_pts.iter().cloned());
        let mark = if !all_pts.is_empty() && (small_area >= floor || gap_area >= floor) {
            densest(&all_pts, l.min_wall * 3.0)
        } else {
            inp.sources
                .iter()
                .find(|s| relief_small.iter().any(|r| r.0 == s.name) || vanished.contains(&s.name))
                .and_then(|s| s.tris.first().map(|t| t[0]))
                .unwrap_or([0.0; 3])
        };
        w["parts"] = json!(names_list(&parts, 32));
        w["area_mm2"] = json!(round_to(small_area, 5));
        w["gap_area_mm2"] = json!(round_to(gap_area, 5));
        w["relief_mm"] = json!(relief_small.iter().map(|(n, r)| json!({"part": n, "relief_mm": round_to(*r, 5)})).collect::<Vec<_>>());
        w["point_mm"] = json!(pt(mark));
        marks.push((mark, "print_small_detail".to_string()));
        warnings.push(w);
    }
    if !seams.is_empty() {
        let mut w = issue(
            "print_seam",
            true,
            format!(
                "print: {} {} into other parts, and where they meet the seam stands under the {} mm minimum detail ({} mm): that is the parts' union, not a detail, and prints as it is; to make one smooth solid, join them with part.union(...)",
                seams.iter().map(|(n, _)| format!("'{n}'")).collect::<Vec<_>>().join(", "),
                if seams.len() == 1 { "dips" } else { "dip" },
                l.min_detail,
                seams.iter().map(|(_, r)| crate::print_write::fmt_num(round_to(*r, 4), 4)).collect::<Vec<_>>().join(", ")
            ),
        );
        w["parts"] = json!(seams.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>());
        w["relief_mm"] = json!(seams.iter().map(|(n, r)| json!({"part": n, "relief_mm": round_to(*r, 5)})).collect::<Vec<_>>());
        warnings.push(w);
    }
    if crease_area >= floor {
        let mut pairs: Vec<((u32, u32), f64)> = crease_pairs.into_iter().collect();
        pairs.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(&b.0)));
        let name = |i: u32| inp.sources.get(i as usize).map(|s| s.name.clone()).unwrap_or_default();
        let words: Vec<String> = pairs
            .iter()
            .take(6)
            .map(|((a, b), _)| if a == b { format!("the pieces of '{}'", name(*a)) } else { format!("'{}' and '{}'", name(*a), name(*b)) })
            .collect();
        let mut w = issue(
            "print_crease",
            true,
            format!(
                "print: {} mm² of creases narrower than {} mm where overlapping parts meet ({}): they close in print, which joins the parts as the script meant, so this is not a defect; to make one smooth solid, join them with part.union(...)",
                round_to(crease_area, 3),
                l.min_gap,
                words.join("; ")
            ),
        );
        w["area_mm2"] = json!(round_to(crease_area, 5));
        w["pairs"] = json!(pairs
            .iter()
            .map(|((a, b), ar)| json!({"parts": [name(*a), name(*b)], "area_mm2": round_to(*ar, 5)}))
            .collect::<Vec<_>>());
        warnings.push(w);
    }
    let thin_area: f64 = thin_pts.iter().map(|x| x.1).sum();
    if thin_area >= l.min_wall * l.min_wall {
        let parts = by_part(&part_thin);
        let mark = densest(&thin_pts, l.min_wall * 3.0);
        // Slice 39c (round 2): `part` and `point_m` mark the middle of the largest thin area, which
        // can lie on another part than the thinnest reading: say both, so they agree.
        let marked_words = match all_min {
            Some((_, _, c)) if len3(sub3(c, mark)) > l.min_wall * 3.0 => format!(
                "; the largest thin area (`point_m`, `part`) is around ({}, {}, {}) mm",
                fmt1(mark[0]),
                fmt1(mark[1]),
                fmt1(mark[2])
            ),
            _ => String::new(),
        };
        let mut w = issue(
            "print_thin_wall",
            false,
            format!(
                "print: {} mm² of wall thinner than the {} process's {} mm minimum wall{}{}; parts: {}",
                round_to(thin_area, 3),
                inp.process,
                l.min_wall,
                thinnest_words(l.min_wall),
                marked_words,
                names_list(&parts, 8).join(", ")
            ),
        );
        add_min(&mut w);
        w["parts"] = json!(names_list(&parts, 32));
        w["area_mm2"] = json!(round_to(thin_area, 5));
        w["point_mm"] = json!(pt(mark));
        marks.push((mark, "print_thin_wall".to_string()));
        warnings.push(w);
    }
    if !inp.floating.is_empty() {
        let mut parts: Vec<String> = Vec::new();
        for f in inp.floating {
            for p in &f.1 {
                if !parts.contains(p) {
                    parts.push(p.clone());
                }
            }
        }
        let vol: f64 = inp.floating.iter().map(|f| f.2).sum();
        let mut w = issue(
            "print_floating",
            false,
            format!(
                "print: {} piece(s) not joined to the main solid ({} mm³), which a service rejects or prints loose; parts: {}. Join them, or allow floating_parts to print each as its own object",
                inp.floating.len(),
                round_to(vol, 3),
                parts.iter().take(8).cloned().collect::<Vec<_>>().join(", ")
            ),
        );
        w["parts"] = json!(parts);
        w["volume_mm3"] = json!(round_to(vol, 5));
        w["point_mm"] = json!(pt(inp.floating[0].3));
        marks.push((inp.floating[0].3, "print_floating".to_string()));
        warnings.push(w);
    }
    if !inp.trapped.is_empty() {
        let vol: f64 = inp.trapped.iter().map(|t| t.1).sum();
        let mut w = issue(
            "print_trapped_volume",
            true,
            format!(
                "print: {} closed hollow(s) with no way out ({} mm³): resin or powder stays inside{}",
                inp.trapped.len(),
                round_to(vol, 3),
                if inp.hollowed { "; add drain_holes" } else { "; open them, or fill them in the script" }
            ),
        );
        w["volume_mm3"] = json!(round_to(vol, 5));
        w["objects"] = json!(inp.trapped.iter().map(|t| t.0.clone()).collect::<Vec<_>>());
        w["point_mm"] = json!(pt(inp.trapped[0].2));
        marks.push((inp.trapped[0].2, "print_trapped_volume".to_string()));
        warnings.push(w);
    }
    if inp.supports && over_total >= l.min_wall * l.min_wall * 4.0 {
        let parts = by_part(&part_over);
        let top = parts.first().map(|p| p.0.clone());
        let top_pts: Vec<([f64; 3], f64)> = over_pts.clone();
        let mark = densest(&top_pts, l.min_wall * 5.0);
        let mut w = issue(
            "print_overhang",
            true,
            format!(
                "print: {} mm² faces down more steeply than 45 degrees and needs supports in {}; most under: {}",
                round_to(over_total, 3),
                inp.process,
                names_list(&parts, 6).join(", ")
            ),
        );
        w["parts"] = json!(names_list(&parts, 32));
        w["area_mm2"] = json!(round_to(over_total, 5));
        w["by_part_mm2"] = json!(parts.iter().take(16).map(|(n, a)| json!({"part": n, "area_mm2": round_to(*a, 4)})).collect::<Vec<_>>());
        w["point_mm"] = json!(pt(mark));
        let _ = top;
        marks.push((mark, "print_overhang".to_string()));
        warnings.push(w);
    }
    for (name, p) in &bumps {
        let mut w = issue(
            "print_bump",
            true,
            format!("print: part '{name}' is named like a recess but adds material (it prints as a bump); cut it into the surface if a recess is meant"),
        );
        w["parts"] = json!([name]);
        w["point_mm"] = json!(pt(*p));
        marks.push((*p, "print_bump".to_string()));
        warnings.push(w);
    }
    if !not_solid.is_empty() {
        let mut w = issue(
            "print_not_solid",
            false,
            format!("print: the solid is not watertight and manifold ({}); this is the engine's fault, please report it", not_solid.join("; ")),
        );
        w["objects"] = json!(not_solid);
        warnings.push(w);
    }
    CheckOutput {
        warnings,
        parts: Value::Array(parts_rep),
        marks,
        tri_flags,
        thinnest,
    }
}
