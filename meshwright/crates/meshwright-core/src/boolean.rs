//! Slice 29c: booleans between closed triangle meshes (`part.cut`, `part.union`, `part.intersect`).
//!
//! Method: intersect and classify, with exact predicates.
//!
//! 1. Both meshes are snapped to one integer grid (a power of two per metre, chosen so the pair fits
//!    in 2^38 units, about 10^-11 m for a 2 m pair) and welded. Each must be closed: every edge used
//!    once in each direction.
//! 2. Every decision about where the surfaces cross is made by `orient3d` on grid points, computed
//!    exactly in 128-bit integers: on which side of a triangle's plane a vertex lies, and whether an
//!    edge passes through a triangle. Exact answers cannot contradict one another, so the crossing
//!    curves are consistent between neighbouring triangles by construction. A crossing point is
//!    named by what made it (an edge of one mesh through a triangle of the other) and shared by
//!    every triangle that meets it.
//! 3. When a predicate is exactly zero (touching faces, a vertex on a face, coplanar faces such as
//!    two equal beams crossed), the second mesh is moved by a few grid units in a direction that
//!    changes from try to try (simulated general position) and the crossings are found again. The
//!    moved positions are used for decisions only; the output keeps each vertex where it was, and a
//!    clean-up pass then collapses the zero-length edges such a move leaves.
//! 4. Each triangle crossed by the curves is split along them: the triangle's boundary with its
//!    crossing points, and the chains of crossing segments inside it, are traced into faces
//!    (combinatorially, with no angles), and each face is triangulated in the triangle's plane.
//! 5. The pieces of each mesh, bounded by the curves, are classified inside or outside the other
//!    mesh by the generalised winding number at one point of each piece, and kept by the operation.
//!
//! The result is closed and 2-manifold by construction; it is checked before it is returned.

use std::collections::{HashMap, HashSet};

use crate::bool_bvh::Bvh;
use crate::bool_tri;
use crate::math::Vec3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoolOp {
    Union,
    Intersect,
    Cut,
}

/// One output triangle: its vertices, the mesh it came from (0 = first, 1 = second), the index of
/// the input triangle it lies on, and whether it was turned inside out (the second mesh's faces in
/// a cut).
#[derive(Debug, Clone, PartialEq)]
pub struct OutTri {
    pub v: [u32; 3],
    pub src: u8,
    pub tri: u32,
    pub flipped: bool,
}

#[derive(Debug, Clone, Default)]
pub struct BoolResult {
    pub verts: Vec<Vec3>,
    pub tris: Vec<OutTri>,
    /// True when the two surfaces cross.
    pub crossed: bool,
    /// Triangles of the result taken from the second mesh.
    pub from_second: usize,
    /// Triangles of the first mesh left out of the result.
    pub first_dropped: usize,
    /// How many times the second mesh was nudged to reach general position.
    pub nudges: u32,
    /// Zero-length edges and flat triangles removed by the clean-up.
    pub collapsed: usize,
    /// True for vertices made where the surfaces cross (false for the inputs' own vertices).
    pub is_new: Vec<bool>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BoolError {
    /// Mesh `which` (0 or 1) is not closed: `bad_edges` edges are not used once each way.
    Open { which: u8, bad_edges: usize },
    /// The operation leaves nothing.
    Empty,
    Failed(String),
}

impl std::fmt::Display for BoolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BoolError::Open { which, bad_edges } => write!(
                f,
                "the {} shape is not closed ({bad_edges} edges are not shared by exactly two faces)",
                if *which == 0 { "first" } else { "second" }
            ),
            BoolError::Empty => write!(f, "the result is empty"),
            BoolError::Failed(m) => write!(f, "{m}"),
        }
    }
}

type Q = [i64; 3];

/// Print why a boolean failed (for working on this file).

#[inline]
fn orient(a: Q, b: Q, c: Q, d: Q) -> i128 {
    let (bx, by, bz) = ((b[0] - a[0]) as i128, (b[1] - a[1]) as i128, (b[2] - a[2]) as i128);
    let (cx, cy, cz) = ((c[0] - a[0]) as i128, (c[1] - a[1]) as i128, (c[2] - a[2]) as i128);
    let (dx, dy, dz) = ((d[0] - a[0]) as i128, (d[1] - a[1]) as i128, (d[2] - a[2]) as i128);
    bx * (cy * dz - cz * dy) - by * (cx * dz - cz * dx) + bz * (cx * dy - cy * dx)
}

#[derive(Clone, Copy)]
struct Frame {
    c: Vec3,
    s: f64,
}

impl Frame {
    fn q(&self, p: Vec3) -> Q {
        [
            ((p.x - self.c.x) * self.s).round() as i64,
            ((p.y - self.c.y) * self.s).round() as i64,
            ((p.z - self.c.z) * self.s).round() as i64,
        ]
    }
    fn world(&self, p: [f64; 3]) -> Vec3 {
        Vec3::new(self.c.x + p[0] / self.s, self.c.y + p[1] / self.s, self.c.z + p[2] / self.s)
    }
}

struct Welded {
    q: Vec<Q>,
    w: Vec<Vec3>,
    tris: Vec<[u32; 3]>,
    /// Input triangle of each welded triangle.
    src: Vec<u32>,
    tri_edges: Vec<[u32; 3]>,
    edge_verts: Vec<(u32, u32)>,
}

fn weld(soup: &[[Vec3; 3]], fr: Frame, off: Q) -> Welded {
    let mut map: HashMap<Q, u32> = HashMap::new();
    let mut q = Vec::new();
    let mut w = Vec::new();
    let mut tris = Vec::new();
    let mut src = Vec::new();
    for (ti, t) in soup.iter().enumerate() {
        let mut ids = [0u32; 3];
        for k in 0..3 {
            let g = fr.q(t[k]);
            let n = q.len() as u32;
            let id = *map.entry(g).or_insert_with(|| {
                q.push([g[0] + off[0], g[1] + off[1], g[2] + off[2]]);
                w.push(t[k]);
                n
            });
            ids[k] = id;
        }
        if ids[0] == ids[1] || ids[1] == ids[2] || ids[0] == ids[2] {
            continue;
        }
        tris.push(ids);
        src.push(ti as u32);
    }
    let mut emap: HashMap<(u32, u32), u32> = HashMap::new();
    let mut edge_verts = Vec::new();
    let mut tri_edges = Vec::with_capacity(tris.len());
    for t in &tris {
        let mut te = [0u32; 3];
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let key = (a.min(b), a.max(b));
            let n = edge_verts.len() as u32;
            te[k] = *emap.entry(key).or_insert_with(|| {
                edge_verts.push(key);
                n
            });
        }
        tri_edges.push(te);
    }
    Welded { q, w, tris, src, tri_edges, edge_verts }
}

/// Number of edges not used exactly once in each direction (0 for a closed 2-manifold surface).
fn open_edges(tris: &[[u32; 3]]) -> usize {
    let mut directed: HashMap<(u32, u32), u32> = HashMap::new();
    for t in tris {
        for k in 0..3 {
            *directed.entry((t[k], t[(k + 1) % 3])).or_insert(0) += 1;
        }
    }
    let mut bad = 0;
    for (&(a, b), &n) in &directed {
        let back = directed.get(&(b, a)).copied().unwrap_or(0);
        if n != 1 || back != 1 {
            bad += 1;
        }
    }
    bad
}

/// Number of open edges of a triangle soup after welding identical positions.
pub fn soup_open_edges(soup: &[[Vec3; 3]]) -> usize {
    if soup.is_empty() {
        return 0;
    }
    let fr = frame_for(&[soup]);
    open_edges(&weld(soup, fr, [0; 3]).tris)
}

fn frame_for(soups: &[&[[Vec3; 3]]]) -> Frame {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for s in soups {
        for t in s.iter() {
            for p in t {
                let a = [p.x, p.y, p.z];
                for k in 0..3 {
                    lo[k] = lo[k].min(a[k]);
                    hi[k] = hi[k].max(a[k]);
                }
            }
        }
    }
    let c = Vec3::new((lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5, (lo[2] + hi[2]) * 0.5);
    let half = ((hi[0] - lo[0]).max(hi[1] - lo[1]).max(hi[2] - lo[2]) * 0.5).max(1e-9);
    // The largest power of two keeping every coordinate within 2^38 grid units.
    let k = ((2f64.powi(38) / half).log2().floor()).clamp(-60.0, 90.0) as i32;
    Frame { c, s: 2f64.powi(k) }
}

/// What made a crossing point: an edge of the first mesh through a triangle of the second (0), or
/// an edge of the second through a triangle of the first (1).
type PKey = (u8, u32, u32);

struct Crossings {
    keys: HashMap<PKey, u32>,
    pos: Vec<[f64; 3]>,
    /// Points on each mesh's edges: edge -> (parameter along the edge's low-to-high vertex, point id).
    on_edge: [HashMap<u32, Vec<(f64, u32)>>; 2],
    /// Segments on each mesh's triangles.
    segs: [Vec<Vec<(u32, u32)>>; 2],
    base: u32,
}

enum Fail {
    Degenerate,
    Hard(String),
}

impl Crossings {
    /// The id of the point where edge `e` of mesh `m` (endpoints `u`, `v`, low then high) crosses the
    /// plane of a triangle of the other mesh, with signed volumes `ou`, `ov` of its endpoints.
    fn point(&mut self, m: u8, e: u32, face: u32, uq: Q, vq: Q, ou: i128, ov: i128) -> u32 {
        let key = (m, e, face);
        if let Some(&id) = self.keys.get(&key) {
            return id;
        }
        let t = (ou as f64) / ((ou - ov) as f64);
        let p = [
            uq[0] as f64 + t * (vq[0] - uq[0]) as f64,
            uq[1] as f64 + t * (vq[1] - uq[1]) as f64,
            uq[2] as f64 + t * (vq[2] - uq[2]) as f64,
        ];
        let id = self.base + self.pos.len() as u32;
        self.pos.push(p);
        self.keys.insert(key, id);
        self.on_edge[m as usize].entry(e).or_default().push((t, id));
        id
    }
}

fn sign(v: i128) -> i8 {
    if v > 0 {
        1
    } else if v < 0 {
        -1
    } else {
        0
    }
}

/// Crossings between triangle `ta` of `a` and `tb` of `b`: none, or one segment.
fn tri_tri(a: &Welded, b: &Welded, ta: usize, tb: usize, cx: &mut Crossings) -> Result<Option<(u32, u32)>, Fail> {
    let at = a.tris[ta];
    let bt = b.tris[tb];
    let aq = [a.q[at[0] as usize], a.q[at[1] as usize], a.q[at[2] as usize]];
    let bq = [b.q[bt[0] as usize], b.q[bt[1] as usize], b.q[bt[2] as usize]];
    let oa = [orient(bq[0], bq[1], bq[2], aq[0]), orient(bq[0], bq[1], bq[2], aq[1]), orient(bq[0], bq[1], bq[2], aq[2])];
    let sa = [sign(oa[0]), sign(oa[1]), sign(oa[2])];
    if sa.contains(&0) {
        return Err(Fail::Degenerate);
    }
    if sa[0] == sa[1] && sa[1] == sa[2] {
        return Ok(None);
    }
    let ob = [orient(aq[0], aq[1], aq[2], bq[0]), orient(aq[0], aq[1], aq[2], bq[1]), orient(aq[0], aq[1], aq[2], bq[2])];
    let sb = [sign(ob[0]), sign(ob[1]), sign(ob[2])];
    if sb.contains(&0) {
        return Err(Fail::Degenerate);
    }
    if sb[0] == sb[1] && sb[1] == sb[2] {
        return Ok(None);
    }
    let mut pts: [u32; 4] = [0; 4];
    let mut n = 0usize;
    // Edges of ta through tb.
    for k in 0..3 {
        let (i, j) = (k, (k + 1) % 3);
        if sa[i] == sa[j] {
            continue;
        }
        let e = a.tri_edges[ta][k];
        let (lo, hi) = a.edge_verts[e as usize];
        let (uq, vq) = (a.q[lo as usize], a.q[hi as usize]);
        let s1 = sign(orient(uq, vq, bq[0], bq[1]));
        let s2 = sign(orient(uq, vq, bq[1], bq[2]));
        let s3 = sign(orient(uq, vq, bq[2], bq[0]));
        if s1 == 0 || s2 == 0 || s3 == 0 {
            return Err(Fail::Degenerate);
        }
        if s1 == s2 && s2 == s3 {
            if n == 4 {
                return Err(Fail::Hard("more than two crossings between two triangles".into()));
            }
            let (ou, ov) = if lo == at[i] { (oa[i], oa[j]) } else { (oa[j], oa[i]) };
            pts[n] = cx.point(0, e, tb as u32, uq, vq, ou, ov);
            n += 1;
        }
    }
    for k in 0..3 {
        let (i, j) = (k, (k + 1) % 3);
        if sb[i] == sb[j] {
            continue;
        }
        let e = b.tri_edges[tb][k];
        let (lo, hi) = b.edge_verts[e as usize];
        let (uq, vq) = (b.q[lo as usize], b.q[hi as usize]);
        let s1 = sign(orient(uq, vq, aq[0], aq[1]));
        let s2 = sign(orient(uq, vq, aq[1], aq[2]));
        let s3 = sign(orient(uq, vq, aq[2], aq[0]));
        if s1 == 0 || s2 == 0 || s3 == 0 {
            return Err(Fail::Degenerate);
        }
        if s1 == s2 && s2 == s3 {
            if n == 4 {
                return Err(Fail::Hard("more than two crossings between two triangles".into()));
            }
            let (ou, ov) = if lo == bt[i] { (ob[i], ob[j]) } else { (ob[j], ob[i]) };
            pts[n] = cx.point(1, e, ta as u32, uq, vq, ou, ov);
            n += 1;
        }
    }
    match n {
        0 => Ok(None),
        2 => Ok(Some((pts[0], pts[1]))),
        _ => Err(Fail::Hard(format!("{n} crossings between two triangles"))),
    }
}

/// The pieces of a split mesh: each triangle's welded source triangle, global vertex ids and face;
/// each face's area and a point strictly inside it (for classification, independent of how the
/// face was triangulated).
struct Pieces {
    tris: Vec<(u32, [u32; 3], u32)>,
    /// For each piece, bit k set when its edge k (v[k] -> v[k+1]) lies on its input triangle's
    /// boundary (and bounds its face there), so it may join the piece across that edge.
    rim: Vec<u8>,
    face_area: Vec<f64>,
    face_point: Vec<[f64; 3]>,
}

/// Split every crossed triangle of mesh `m` (global vertex ids start at `base`) along its segments.
fn split_mesh(w: &Welded, m: usize, base: u32, cx: &Crossings, pos: &dyn Fn(u32) -> [f64; 3]) -> Result<Pieces, String> {
    let mut out = Pieces { tris: Vec::with_capacity(w.tris.len() + 64), rim: Vec::new(), face_area: Vec::new(), face_point: Vec::new() };
    for (ti, t) in w.tris.iter().enumerate() {
        let g = [base + t[0], base + t[1], base + t[2]];
        let segs = &cx.segs[m][ti];
        if segs.is_empty() {
            let (a, b, c) = (pos(g[0]), pos(g[1]), pos(g[2]));
            let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let x = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            let fid = out.face_area.len() as u32;
            out.face_area.push((x[0] * x[0] + x[1] * x[1] + x[2] * x[2]).sqrt());
            out.face_point.push([(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0, (a[2] + b[2] + c[2]) / 3.0]);
            out.tris.push((ti as u32, g, fid));
            out.rim.push(0b111);
            continue;
        }
        // The boundary ring: corners and the crossing points on each edge, in order.
        let mut ring: Vec<u32> = Vec::new();
        for k in 0..3 {
            ring.push(g[k]);
            let e = w.tri_edges[ti][k];
            if let Some(list) = cx.on_edge[m].get(&e) {
                let mut l = list.clone();
                let forward = w.edge_verts[e as usize].0 == t[k];
                l.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal).then(x.1.cmp(&y.1)));
                if !forward {
                    l.reverse();
                }
                ring.extend(l.into_iter().map(|(_, id)| id));
            }
        }
        let rn = ring.len();
        let ring_pos: HashMap<u32, usize> = ring.iter().enumerate().map(|(i, &id)| (id, i)).collect();
        let mut adj: HashMap<u32, Vec<u32>> = HashMap::new();
        for &(p, q) in segs {
            adj.entry(p).or_default().push(q);
            adj.entry(q).or_default().push(p);
        }
        // Half-edges to trace: the boundary one way, the chains both ways.
        let mut half: Vec<(u32, u32)> = (0..rn).map(|i| (ring[i], ring[(i + 1) % rn])).collect();
        let mut chain_half: Vec<(u32, u32)> = segs.iter().flat_map(|&(p, q)| [(p, q), (q, p)]).collect();
        chain_half.sort_unstable();
        half.extend(chain_half);
        let next = |u: u32, v: u32| -> Result<u32, String> {
            if let Some(&pv) = ring_pos.get(&v) {
                let pred = ring[(pv + rn - 1) % rn];
                let succ = ring[(pv + 1) % rn];
                let chain = adj.get(&v);
                if u == pred && ring_pos.get(&u).is_some() && !chain.is_some_and(|c| c.contains(&u)) {
                    match chain {
                        Some(c) if c.len() == 1 => Ok(c[0]),
                        Some(c) if !c.is_empty() => Err(format!("a boundary point meets {} crossing segments", c.len())),
                        _ => Ok(succ),
                    }
                } else {
                    Ok(succ)
                }
            } else {
                let c = adj.get(&v).ok_or("a crossing point with no segment")?;
                if c.len() != 2 {
                    return Err(format!("a crossing point inside a triangle meets {} segments", c.len()));
                }
                Ok(if c[0] == u { c[1] } else { c[0] })
            }
        };
        let mut seen: HashSet<(u32, u32)> = HashSet::new();
        let mut cycles: Vec<(Vec<u32>, bool)> = Vec::new();
        for (hi, &h) in half.iter().enumerate() {
            if seen.contains(&h) {
                continue;
            }
            let mut cyc = Vec::new();
            let mut touches = false;
            let (mut u, mut v) = h;
            let limit = half.len() + 4;
            loop {
                if !seen.insert((u, v)) {
                    return Err("the crossing curves do not close inside a triangle".into());
                }
                if ring_pos.contains_key(&u) && ring_pos.contains_key(&v) && !adj.get(&u).is_some_and(|c| c.contains(&v)) {
                    touches = true;
                }
                cyc.push(u);
                let w2 = next(u, v)?;
                u = v;
                v = w2;
                if (u, v) == h {
                    break;
                }
                if cyc.len() > limit {
                    return Err("a face of a split triangle does not close".into());
                }
            }
            let _ = hi;
            cycles.push((cyc, touches));
        }
        // 2D frame in the triangle's plane.
        let p0 = pos(g[0]);
        let p1 = pos(g[1]);
        let p2 = pos(g[2]);
        let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let crs = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let nrm = |a: [f64; 3]| {
            let l = dot(a, a).sqrt();
            if l > 0.0 { [a[0] / l, a[1] / l, a[2] / l] } else { a }
        };
        let e1 = nrm(sub(p1, p0));
        let nn = crs(sub(p1, p0), sub(p2, p0));
        let e2 = nrm(crs(nn, e1));
        let mut local: HashMap<u32, usize> = HashMap::new();
        let mut pts2: Vec<[f64; 2]> = Vec::new();
        let mut ids: Vec<u32> = Vec::new();
        let mut loc = |id: u32, pts2: &mut Vec<[f64; 2]>, ids: &mut Vec<u32>| -> usize {
            *local.entry(id).or_insert_with(|| {
                let d = sub(pos(id), p0);
                pts2.push([dot(d, e1), dot(d, e2)]);
                ids.push(id);
                pts2.len() - 1
            })
        };
        let mut faces: Vec<Vec<usize>> = Vec::new();
        let mut holes: Vec<Vec<usize>> = Vec::new();
        let mut face_sets: Vec<Vec<u32>> = Vec::new();
        let mut hole_sets: Vec<Vec<u32>> = Vec::new();
        // A closed loop inside the triangle is traced once each way: exactly one traversal is the
        // face inside the loop and the other the hole it makes in the face around it. Decide by
        // the orientation at the loop's extreme corner (robust for thin loops), never by two
        // separate area signs, which can agree for a loop of almost no area.
        let mut loop_face: HashMap<Vec<u32>, bool> = HashMap::new();
        for (cyc, touches) in &cycles {
            let lr: Vec<usize> = cyc.iter().map(|&id| loc(id, &mut pts2, &mut ids)).collect();
            let mut set = cyc.clone();
            set.sort_unstable();
            let is_face = if *touches {
                true
            } else if let Some(&twin_is_face) = loop_face.get(&set) {
                !twin_is_face
            } else {
                let f = ring_orientation(&pts2, &lr) >= 0.0;
                loop_face.insert(set.clone(), f);
                f
            };
            if is_face {
                faces.push(lr);
                face_sets.push(set);
            } else {
                holes.push(lr);
                hole_sets.push(set);
            }
        }
        let mut face_holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); faces.len()];
        for (hk, h) in holes.iter().enumerate() {
            let probe = pts2[h[0]];
            let mut best: Option<(f64, usize)> = None;
            for (fk, f) in faces.iter().enumerate() {
                if face_sets[fk] == hole_sets[hk] {
                    continue;
                }
                if bool_tri::point_in_ring(&pts2, f, probe) {
                    let a = bool_tri::ring_area2(&pts2, f).abs();
                    if best.is_none_or(|(ba, _)| a < ba) {
                        best = Some((a, fk));
                    }
                }
            }
            match best {
                Some((_, fk)) => face_holes[fk].push(h.clone()),
                None => return Err("a closed crossing curve lies in no face of its triangle".into()),
            }
        }
        for (fk, f) in faces.iter().enumerate() {
            let fid = out.face_area.len() as u32;
            let hole_area: f64 = face_holes[fk].iter().map(|h| bool_tri::ring_area2(&pts2, h).abs()).sum();
            out.face_area.push((bool_tri::ring_area2(&pts2, f).abs() - hole_area).max(0.0));
            let face_tris = bool_tri::triangulate(&pts2, f, &face_holes[fk]);
            // The face is sampled at the centre of its fattest triangle (largest inradius), well
            // inside it: the ear at one corner can be flat where nudges leave a run of nearly
            // straight points, and its centre would then lie on the face's own edge.
            let mut ip = bool_tri::interior_point(&pts2, f, &face_holes[fk]);
            let mut best_r = 0.0;
            for tri in &face_tris {
                let (a, b, c) = (pts2[tri[0]], pts2[tri[1]], pts2[tri[2]]);
                let area2 = ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs();
                let len = |p: [f64; 2], q: [f64; 2]| ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
                let per = len(a, b) + len(b, c) + len(c, a);
                if per > 0.0 && area2 / per > best_r {
                    best_r = area2 / per;
                    ip = [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0];
                }
            }
            out.face_point.push([
                p0[0] + e1[0] * ip[0] + e2[0] * ip[1],
                p0[1] + e1[1] * ip[0] + e2[1] * ip[1],
                p0[2] + e1[2] * ip[0] + e2[2] * ip[1],
            ]);
            // The face's own half-edges along the triangle's boundary.
            let mut rim_half: HashSet<(u32, u32)> = HashSet::new();
            for k in 0..f.len() {
                let (u, v) = (ids[f[k]], ids[f[(k + 1) % f.len()]]);
                if let (Some(&pu), Some(&pv)) = (ring_pos.get(&u), ring_pos.get(&v)) {
                    if (pu + 1) % rn == pv && !adj.get(&u).is_some_and(|c| c.contains(&v)) {
                        rim_half.insert((u, v));
                    }
                }
            }
            for tri in face_tris {
                let v = [ids[tri[0]], ids[tri[1]], ids[tri[2]]];
                let mut mask = 0u8;
                for k in 0..3 {
                    if rim_half.contains(&(v[k], v[(k + 1) % 3])) {
                        mask |= 1 << k;
                    }
                }
                out.tris.push((ti as u32, v, fid));
                out.rim.push(mask);
            }
        }
    }
    Ok(out)
}

/// Orientation of a simple ring (positive when counter-clockwise), from the turn at its lowest,
/// then leftmost corner (always convex), falling back to the area.
fn ring_orientation(pts: &[[f64; 2]], ring: &[usize]) -> f64 {
    let n = ring.len();
    let mut k = 0;
    for i in 1..n {
        let p = pts[ring[i]];
        let q = pts[ring[k]];
        if p[1] < q[1] || (p[1] == q[1] && p[0] < q[0]) {
            k = i;
        }
    }
    let a = pts[ring[(k + n - 1) % n]];
    let b = pts[ring[k]];
    let c = pts[ring[(k + 1) % n]];
    let cr = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
    if cr != 0.0 {
        cr
    } else {
        bool_tri::ring_area2(pts, ring)
    }
}

/// Generalised winding number of the closed mesh (`q` positions, `tris`) at `p`.
fn winding(p: [f64; 3], q: &[Q], tris: &[[u32; 3]]) -> f64 {
    let mut total = 0.0;
    for t in tris {
        let a = q[t[0] as usize];
        let b = q[t[1] as usize];
        let c = q[t[2] as usize];
        let va = [a[0] as f64 - p[0], a[1] as f64 - p[1], a[2] as f64 - p[2]];
        let vb = [b[0] as f64 - p[0], b[1] as f64 - p[1], b[2] as f64 - p[2]];
        let vc = [c[0] as f64 - p[0], c[1] as f64 - p[1], c[2] as f64 - p[2]];
        let la = (va[0] * va[0] + va[1] * va[1] + va[2] * va[2]).sqrt();
        let lb = (vb[0] * vb[0] + vb[1] * vb[1] + vb[2] * vb[2]).sqrt();
        let lc = (vc[0] * vc[0] + vc[1] * vc[1] + vc[2] * vc[2]).sqrt();
        let det = va[0] * (vb[1] * vc[2] - vb[2] * vc[1]) - va[1] * (vb[0] * vc[2] - vb[2] * vc[0]) + va[2] * (vb[0] * vc[1] - vb[1] * vc[0]);
        let dab = va[0] * vb[0] + va[1] * vb[1] + va[2] * vb[2];
        let dbc = vb[0] * vc[0] + vb[1] * vc[1] + vb[2] * vc[2];
        let dca = vc[0] * va[0] + vc[1] * va[1] + vc[2] * va[2];
        let den = la * lb * lc + dab * lc + dbc * la + dca * lb;
        total += 2.0 * det.atan2(den);
    }
    total / (4.0 * std::f64::consts::PI)
}

struct Dsu(Vec<u32>);
impl Dsu {
    fn find(&mut self, mut x: u32) -> u32 {
        while self.0[x as usize] != x {
            let p = self.0[self.0[x as usize] as usize];
            self.0[x as usize] = p;
            x = p;
        }
        x
    }
    fn join(&mut self, a: u32, b: u32) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            let (lo, hi) = (ra.min(rb), ra.max(rb));
            self.0[hi as usize] = lo;
        }
    }
}

/// For each piece, whether it lies inside the other mesh.
fn classify(pc: &Pieces, constraints: &HashSet<(u32, u32)>, other: &Welded) -> Vec<(bool, f64, u32)> {
    let pieces = &pc.tris;
    let n = pieces.len();
    // Pieces are joined (a) within a face, which the crossing curves do not divide, and (b) across
    // the input's own edges, between pieces of different input triangles. Edges inside one input
    // triangle are either crossing segments (never joined) or a face's diagonals (already joined);
    // skipping them keeps a nearly flat face's diagonal, which can repeat in the face beside it,
    // from joining the two sides of a curve.
    let mut dsu = Dsu((0..n as u32).collect());
    let mut face_first: HashMap<u32, u32> = HashMap::new();
    for (i, (_, _, f)) in pieces.iter().enumerate() {
        match face_first.get(f) {
            Some(&j) => dsu.join(i as u32, j),
            None => {
                face_first.insert(*f, i as u32);
            }
        }
    }
    let mut edges: HashMap<(u32, u32), (u32, u32)> = HashMap::new();
    for (i, (t, v, _)) in pieces.iter().enumerate() {
        for k in 0..3 {
            if pc.rim[i] & (1 << k) == 0 {
                continue;
            }
            let (a, b) = (v[k], v[(k + 1) % 3]);
            let key = (a.min(b), a.max(b));
            if constraints.contains(&key) {
                continue;
            }
            match edges.get(&key) {
                Some(&(j, tj)) => {
                    if tj != *t {
                        dsu.join(i as u32, j);
                    }
                }
                None => {
                    edges.insert(key, (i as u32, *t));
                }
            }
        }
    }
    // One sample per piece: a point inside its largest face.
    let mut best: HashMap<u32, (f64, u32)> = HashMap::new();
    for (i, (_, _, f)) in pieces.iter().enumerate() {
        let r = dsu.find(i as u32);
        let area = pc.face_area[*f as usize];
        let e = best.entry(r).or_insert((-1.0, *f));
        if area > e.0 {
            *e = (area, *f);
        }
    }
    let mut inside_of: HashMap<u32, (bool, f64)> = HashMap::new();
    let mut roots: Vec<(&u32, &(f64, u32))> = best.iter().collect();
    roots.sort_by_key(|(r, _)| **r);
    for (r, &(_, f)) in roots {
        let p = pc.face_point[f as usize];
        let w = winding(p, &other.q, &other.tris);
        inside_of.insert(*r, (w > 0.5, w));
    }
    (0..n)
        .map(|i| {
            let r = dsu.find(i as u32);
            let (inside, w) = inside_of[&r];
            (inside, w, r)
        })
        .collect()
}

/// `a op b` for two closed triangle soups (each triangle counter-clockwise seen from outside).
pub fn boolean(a: &[[Vec3; 3]], b: &[[Vec3; 3]], op: BoolOp) -> Result<BoolResult, BoolError> {
    let fr = frame_for(&[a, b]);
    let wa = weld(a, fr, [0; 3]);
    let bad = open_edges(&wa.tris);
    if bad > 0 || wa.tris.is_empty() {
        return Err(BoolError::Open { which: 0, bad_edges: bad });
    }
    // Nudges for general position, in directions that differ from try to try. Their size (about
    // 5e-8 of the pair's size: 2^10 grid units per step, the grid being 2^-38 of it) sits between
    // the 2D triangulation's tolerance (1e-9 of a face) and the clean-up's weld (1e-6), so the
    // strips a nudge leaves where faces lay on one plane triangulate cleanly and are welded away.
    const DIRS: [[i64; 3]; 6] = [[0, 0, 0], [7, 11, 13], [-17, 5, 19], [23, -29, 3], [-31, -37, 41], [43, 47, -53]];
    const STEP: i64 = 1024;
    // Slice 39b: where the shapes touch (a wall standing on a floor, side faces level, a cutter
    // level with a face), a union or a cut first grows the second shape by `GROW` grid units along
    // its vertex normals, so touching faces overlap: touching parts join, and a cutter level with a
    // face cuts through it. A nudge alone can part them instead, leaving two solids that share a
    // face or an edge, which is not one closed solid. Small shifts (`SMALL` grid units per step,
    // under the growth) settle what the growth alone leaves exactly on a plane.
    const GROW: f64 = 4096.0;
    const SMALL: i64 = 8;
    let mut last = String::new();
    let mut open_result = 0usize;
    let mut tries: Vec<(Q, bool)> = vec![([0; 3], false)];
    if op != BoolOp::Intersect {
        for d in DIRS.iter() {
            tries.push(([d[0] * SMALL, d[1] * SMALL, d[2] * SMALL], true));
        }
    }
    for d in DIRS.iter().skip(1) {
        tries.push(([d[0] * STEP, d[1] * STEP, d[2] * STEP], false));
    }
    for (k, &(off, grow)) in tries.iter().enumerate() {
        let wb = if grow { weld_grown(b, fr, off, GROW) } else { weld(b, fr, off) };
        if k == 0 {
            let bad = open_edges(&wb.tris);
            if bad > 0 || wb.tris.is_empty() {
                return Err(BoolError::Open { which: 1, bad_edges: bad });
            }
        }
        match run(&wa, &wb, fr, op) {
            Ok(mut r) => {
                // Slice 39b: never an open result. Closed by index is not enough: two vertices at
                // one place (two solids sharing an edge) open it once the next step welds it.
                let bad = result_open_edges(&r);
                if bad > 0 {
                    open_result = bad;
                    continue;
                }
                r.nudges = k as u32;
                return Ok(r);
            }
            Err(Fail::Degenerate) => {
                continue;
            }
            Err(Fail::Hard(m)) => {
                last = m;
                continue;
            }
        }
    }
    Err(BoolError::Failed(if open_result > 0 {
        format!(
            "the result would not be a closed solid ({open_result} open edges where the shapes touch); move one a little so they overlap clearly, or apart"
        )
    } else if last.is_empty() {
        "the shapes touch in a way that could not be resolved (faces lying exactly on each other after six nudges)".into()
    } else {
        last
    }))
}

/// Open edges of a result once its vertices are welded by position (as the next boolean, the
/// print step and the glb see it).
fn result_open_edges(r: &BoolResult) -> usize {
    let soup: Vec<[Vec3; 3]> = r
        .tris
        .iter()
        .map(|t| [r.verts[t.v[0] as usize], r.verts[t.v[1] as usize], r.verts[t.v[2] as usize]])
        .collect();
    soup_open_edges(&soup)
}

/// As `weld`, with every vertex moved `grow` grid units outward along its normal (the area-weighted
/// mean of its faces' normals), then by `off`.
fn weld_grown(soup: &[[Vec3; 3]], fr: Frame, off: Q, grow: f64) -> Welded {
    let mut w = weld(soup, fr, [0; 3]);
    let mut nrm = vec![[0.0f64; 3]; w.q.len()];
    for t in &w.tris {
        let p = [w.q[t[0] as usize], w.q[t[1] as usize], w.q[t[2] as usize]];
        let e1 = [(p[1][0] - p[0][0]) as f64, (p[1][1] - p[0][1]) as f64, (p[1][2] - p[0][2]) as f64];
        let e2 = [(p[2][0] - p[0][0]) as f64, (p[2][1] - p[0][1]) as f64, (p[2][2] - p[0][2]) as f64];
        let n = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
        for &v in t {
            for k in 0..3 {
                nrm[v as usize][k] += n[k];
            }
        }
    }
    for (i, q) in w.q.iter_mut().enumerate() {
        let n = nrm[i];
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        let m = if l > 0.0 { [n[0] / l, n[1] / l, n[2] / l] } else { [0.0; 3] };
        for k in 0..3 {
            q[k] += (m[k] * grow).round() as i64 + off[k];
        }
    }
    w
}

fn run(wa: &Welded, wb: &Welded, fr: Frame, op: BoolOp) -> Result<BoolResult, Fail> {
    let na = wa.q.len() as u32;
    let nb = wb.q.len() as u32;
    let mut cx = Crossings {
        keys: HashMap::new(),
        pos: Vec::new(),
        on_edge: [HashMap::new(), HashMap::new()],
        segs: [vec![Vec::new(); wa.tris.len()], vec![Vec::new(); wb.tris.len()]],
        base: na + nb,
    };
    let bx = |w: &Welded, t: &[u32; 3]| -> ([f64; 3], [f64; 3]) {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for &v in t {
            let p = w.q[v as usize];
            for k in 0..3 {
                lo[k] = lo[k].min(p[k] as f64 - 1.0);
                hi[k] = hi[k].max(p[k] as f64 + 1.0);
            }
        }
        (lo, hi)
    };
    let bboxes: Vec<_> = wb.tris.iter().map(|t| bx(wb, t)).collect();
    let tree = Bvh::build(&bboxes);
    let mut cand = Vec::new();
    for (ta, t) in wa.tris.iter().enumerate() {
        let (lo, hi) = bx(wa, t);
        cand.clear();
        tree.query(lo, hi, &mut cand);
        cand.sort_unstable();
        for &tb in &cand {
            if let Some((p, q)) = tri_tri(wa, wb, ta, tb as usize, &mut cx)? {
                cx.segs[0][ta].push((p, q));
                cx.segs[1][tb as usize].push((p, q));
            }
        }
    }
    let crossed = !cx.pos.is_empty();
    let posf = |id: u32| -> [f64; 3] {
        if id < na {
            let p = wa.q[id as usize];
            [p[0] as f64, p[1] as f64, p[2] as f64]
        } else if id < na + nb {
            let p = wb.q[(id - na) as usize];
            [p[0] as f64, p[1] as f64, p[2] as f64]
        } else {
            cx.pos[(id - na - nb) as usize]
        }
    };
    let pa = split_mesh(wa, 0, 0, &cx, &posf).map_err(Fail::Hard)?;
    let pb = split_mesh(wb, 1, na, &cx, &posf).map_err(Fail::Hard)?;
    let mut constraints: HashSet<(u32, u32)> = HashSet::new();
    for list in cx.segs[0].iter() {
        for &(p, q) in list {
            constraints.insert((p.min(q), p.max(q)));
        }
    }
    let cb = classify(&pa, &constraints, wb);
    let ca = classify(&pb, &constraints, wa);
    let in_b: Vec<bool> = cb.iter().map(|c| c.0).collect();
    let in_a: Vec<bool> = ca.iter().map(|c| c.0).collect();
    let keep_a = |inside: bool| match op {
        BoolOp::Union | BoolOp::Cut => !inside,
        BoolOp::Intersect => inside,
    };
    let keep_b = |inside: bool| match op {
        BoolOp::Union => !inside,
        BoolOp::Intersect | BoolOp::Cut => inside,
    };
    let flip_b = op == BoolOp::Cut;
    let mut remap: HashMap<u32, u32> = HashMap::new();
    let mut verts: Vec<Vec3> = Vec::new();
    let mut is_new: Vec<bool> = Vec::new();
    let mut tris: Vec<OutTri> = Vec::new();
    let mut vid = |id: u32, verts: &mut Vec<Vec3>| -> u32 {
        *remap.entry(id).or_insert_with(|| {
            is_new.push(id >= na + nb);
            let p = if id < na {
                wa.w[id as usize]
            } else if id < na + nb {
                wb.w[(id - na) as usize]
            } else {
                fr.world(cx.pos[(id - na - nb) as usize])
            };
            verts.push(p);
            (verts.len() - 1) as u32
        })
    };
    let mut first_dropped = 0;
    for (i, (t, v, _)) in pa.tris.iter().enumerate() {
        if keep_a(in_b[i]) {
            let vv = [vid(v[0], &mut verts), vid(v[1], &mut verts), vid(v[2], &mut verts)];
            tris.push(OutTri { v: vv, src: 0, tri: wa.src[*t as usize], flipped: false });
        } else {
            first_dropped += 1;
        }
    }
    let mut from_second = 0;
    for (i, (t, v, _)) in pb.tris.iter().enumerate() {
        if keep_b(in_a[i]) {
            let mut vv = [vid(v[0], &mut verts), vid(v[1], &mut verts), vid(v[2], &mut verts)];
            if flip_b {
                vv.swap(1, 2);
            }
            tris.push(OutTri { v: vv, src: 1, tri: wb.src[*t as usize], flipped: flip_b });
            from_second += 1;
        }
    }
    let plain: Vec<[u32; 3]> = tris.iter().map(|t| t.v).collect();
    let bad = open_edges(&plain);
    if bad > 0 {
        return Err(Fail::Hard(format!("the result is not closed ({bad} open edges)")));
    }
    let mut r = BoolResult { verts, tris, crossed, from_second, first_dropped, nudges: 0, collapsed: 0, is_new };
    crate::bool_clean::clean(&mut r);
    Ok(r)
}
