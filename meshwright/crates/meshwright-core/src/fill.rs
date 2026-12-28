//! Slice 11b: filling a vessel.
//!
//! `vessel.fill(level=0.66, material=..., meniscus=True)` makes a new closed part that fills the
//! inside of a hollow part (a lathe, box or extrude made with `wall=`, or any part with an open
//! cavity) up to `level` (a fraction of the inside height) or `height` (metres above the inner
//! floor). It follows the inner wall exactly with a hair's gap so the two never fight: the
//! vessel is sliced by horizontal planes at every vertex height of its inner wall (and at the
//! floor and the level), so the fill's side faces lie parallel to the wall's own faces; each ring
//! is moved inwards by `gap` measured square to the wall. The top is flat, or with `meniscus` it
//! climbs the wall a little as a liquid does. Works for liquids, sand, grain and soup.
//!
//! Slicing: every triangle crossing the plane gives a segment oriented along `normal x up`, so
//! loops round outward-facing walls run counter-clockwise (seen from above, x towards z) and
//! loops round inward-facing walls (a cavity) run clockwise; the cavity is the largest clockwise
//! loop.

use std::collections::{BTreeMap, HashMap};

use crate::edit::{EFace, EditMesh};
use crate::material::MaterialSpec;
use crate::math::{Color, Vec3};
use crate::scene::Part;

/// Default gap between the fill and the vessel's inner wall (0.3 mm).
pub const FILL_GAP_M: f64 = 0.0003;

/// What to fill to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FillLevel {
    /// A fraction of the inside height (0 < level <= 1).
    Fraction(f64),
    /// Metres above the inner floor.
    Height(f64),
}

/// The options of `fill`.
#[derive(Debug, Clone)]
pub struct FillSpec {
    pub level: FillLevel,
    pub material: Option<MaterialSpec>,
    pub color: Color,
    pub meniscus: bool,
    pub gap: f64,
    pub name: Option<String>,
}

/// What `fill` measured, for tests and error messages.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FillReport {
    /// Height of the inner floor (world y).
    pub floor_y: f64,
    /// Height where the cavity ends (the opening or the top of the inside).
    pub top_y: f64,
    /// Height of the fill's surface where it meets the wall's centre (world y; the meniscus
    /// rises above it at the wall).
    pub level_y: f64,
}

type Loop = Vec<Vec3>;

#[inline]
fn key(p: Vec3) -> (u64, u64) {
    (p.x.to_bits(), p.z.to_bits())
}

/// Point where edge (a, b) crosses y = h, computed from a canonical vertex order so the two
/// triangles sharing an edge produce bit-identical points.
fn edge_cross(a: Vec3, b: Vec3, h: f64) -> Vec3 {
    let (p, q) = if (a.y, a.x, a.z) <= (b.y, b.x, b.z) { (a, b) } else { (b, a) };
    let dy = q.y - p.y;
    let t = if dy.abs() < 1e-300 { 0.0 } else { ((h - p.y) / dy).clamp(0.0, 1.0) };
    Vec3::new(p.x + (q.x - p.x) * t, h, p.z + (q.z - p.z) * t)
}

/// Signed area of a loop in the (x, z) plane (positive counter-clockwise from x towards z).
fn signed_area(l: &[Vec3]) -> f64 {
    let n = l.len();
    let mut a = 0.0;
    for i in 0..n {
        let p = l[i];
        let q = l[(i + 1) % n];
        a += p.x * q.z - q.x * p.z;
    }
    0.5 * a
}

/// Remove repeated and collinear points (relative tolerance).
fn simplify(l: &[Vec3]) -> Loop {
    let mut pts: Loop = Vec::with_capacity(l.len());
    for &p in l {
        if pts.last().is_none_or(|q: &Vec3| q.sub(p).length() > 1e-9) {
            pts.push(p);
        }
    }
    while pts.len() > 1 && pts[0].sub(*pts.last().unwrap()).length() <= 1e-9 {
        pts.pop();
    }
    let mut changed = true;
    while changed && pts.len() > 3 {
        changed = false;
        let n = pts.len();
        for i in 0..n {
            let a = pts[(i + n - 1) % n];
            let b = pts[i];
            let c = pts[(i + 1) % n];
            let u = b.sub(a);
            let v = c.sub(b);
            let cr = u.x * v.z - u.z * v.x;
            let lu = (u.x * u.x + u.z * u.z).sqrt();
            let lv = (v.x * v.x + v.z * v.z).sqrt();
            if lu < 1e-12 || lv < 1e-12 || (cr.abs() / (lu * lv) < 1e-5 && u.x * v.x + u.z * v.z > 0.0) {
                pts.remove(i);
                changed = true;
                break;
            }
        }
    }
    pts
}

/// Closed loops where the plane y = h cuts the triangles `tris` (each `[a, b, c]` with outward
/// normal `n`), oriented as the module docs say.
fn slice_loops(tris: &[([Vec3; 3], Vec3)], h: f64) -> Vec<Loop> {
    let up = Vec3::new(0.0, 1.0, 0.0);
    let mut segs: Vec<(Vec3, Vec3)> = Vec::new();
    for (v, n) in tris {
        let above = [v[0].y >= h, v[1].y >= h, v[2].y >= h];
        let n_above = above.iter().filter(|&&a| a).count();
        if n_above == 0 || n_above == 3 {
            continue;
        }
        let mut pts: Vec<Vec3> = Vec::with_capacity(2);
        for k in 0..3 {
            let (i, j) = (k, (k + 1) % 3);
            if above[i] != above[j] {
                pts.push(edge_cross(v[i], v[j], h));
            }
        }
        if pts.len() != 2 || pts[0].sub(pts[1]).length() < 1e-12 {
            continue;
        }
        let dir = n.cross(up);
        let (p, q) = if pts[1].sub(pts[0]).dot(dir) >= 0.0 { (pts[0], pts[1]) } else { (pts[1], pts[0]) };
        segs.push((p, q));
    }
    // Chain segments end to start.
    let mut by_start: HashMap<(u64, u64), Vec<usize>> = HashMap::new();
    for (i, s) in segs.iter().enumerate() {
        by_start.entry(key(s.0)).or_default().push(i);
    }
    let mut used = vec![false; segs.len()];
    let mut loops = Vec::new();
    for s0 in 0..segs.len() {
        if used[s0] {
            continue;
        }
        used[s0] = true;
        let start = key(segs[s0].0);
        let mut l: Loop = vec![segs[s0].0];
        let mut cur = segs[s0].1;
        let mut closed = false;
        for _ in 0..segs.len() {
            if key(cur) == start {
                closed = true;
                break;
            }
            l.push(cur);
            let next = by_start.get(&key(cur)).and_then(|c| c.iter().copied().find(|&i| !used[i]));
            match next {
                Some(i) => {
                    used[i] = true;
                    cur = segs[i].1;
                }
                None => break,
            }
        }
        if closed && l.len() >= 3 {
            let s = simplify(&l);
            if s.len() >= 3 {
                loops.push(s);
            }
        }
    }
    loops
}

/// The cavity loop at height h: the largest clockwise loop, if any.
fn cavity_loop(tris: &[([Vec3; 3], Vec3)], h: f64) -> Option<Loop> {
    slice_loops(tris, h)
        .into_iter()
        .filter(|l| signed_area(l) < -1e-12)
        .max_by(|a, b| signed_area(b).total_cmp(&signed_area(a)))
}

fn centroid(l: &[Vec3]) -> Vec3 {
    let mut c = Vec3::ZERO;
    for &p in l {
        c = c.add(p);
    }
    c.scale(1.0 / l.len().max(1) as f64)
}

/// Resample a closed loop to `m` points evenly by arc length, starting at index `start`.
fn resample(l: &[Vec3], m: usize, start: usize) -> Loop {
    let n = l.len();
    let pts: Vec<Vec3> = (0..=n).map(|i| l[(start + i) % n]).collect();
    let mut cum = vec![0.0_f64; n + 1];
    for i in 1..=n {
        cum[i] = cum[i - 1] + pts[i].sub(pts[i - 1]).length();
    }
    let total = cum[n].max(1e-12);
    let mut out = Vec::with_capacity(m);
    let mut seg = 0;
    for k in 0..m {
        let s = total * k as f64 / m as f64;
        while seg + 1 < n && cum[seg + 1] < s {
            seg += 1;
        }
        let len = (cum[seg + 1] - cum[seg]).max(1e-12);
        let t = ((s - cum[seg]) / len).clamp(0.0, 1.0);
        out.push(pts[seg].add(pts[seg + 1].sub(pts[seg]).scale(t)));
    }
    out
}

/// Index of the loop point nearest to `p`.
fn nearest(l: &[Vec3], p: Vec3) -> usize {
    let mut best = 0;
    let mut bd = f64::INFINITY;
    for (i, q) in l.iter().enumerate() {
        let d = q.sub(p).length();
        if d < bd - 1e-12 {
            bd = d;
            best = i;
        }
    }
    best
}

/// Fill the inside of `vessel` (see the module docs). Returns the new part and what was measured.
pub fn fill_vessel(vessel: &Part, spec: &FillSpec) -> Result<(Part, FillReport), String> {
    let label = vessel.name.clone().unwrap_or_else(|| "part".to_string());
    if !(spec.gap.is_finite() && spec.gap >= 0.0 && spec.gap < 0.01) {
        return Err(format!("fill: gap must be between 0 and 0.01 m, got {}", spec.gap));
    }
    match spec.level {
        FillLevel::Fraction(f) if !(f.is_finite() && f > 0.0 && f <= 1.0) => {
            return Err(format!("fill: level must be a fraction of the inside height in (0, 1], got {f}"));
        }
        FillLevel::Height(h) if !(h.is_finite() && h > 0.0) => {
            return Err(format!("fill: height must be a positive number of metres, got {h}"));
        }
        _ => {}
    }
    let pm = vessel.build_mesh(label.clone(), label.clone());
    let tris: Vec<([Vec3; 3], Vec3)> = pm.triangles.iter().map(|t| (t.v, t.normal)).collect();
    if tris.is_empty() {
        return Err(format!("fill: part {label:?} has no faces"));
    }
    // Distinct vertex heights.
    let mut heights: Vec<f64> = tris.iter().flat_map(|(v, _)| v.iter().map(|p| p.y)).collect();
    heights.sort_by(|a, b| a.total_cmp(b));
    heights.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    if heights.len() < 2 {
        return Err(format!("fill: part {label:?} is flat; there is no inside to fill"));
    }
    // Find the cavity: the lowest run of slabs between vertex heights that cut a cavity loop.
    let mut floor_y = None;
    let mut top_y = None;
    for w in heights.windows(2) {
        let mid = 0.5 * (w[0] + w[1]);
        let has = cavity_loop(&tris, mid).is_some_and(|l| signed_area(&l).abs() > 1e-10);
        match (has, floor_y) {
            (true, None) => {
                floor_y = Some(w[0]);
                top_y = Some(w[1]);
            }
            (true, Some(_)) => top_y = Some(w[1]),
            (false, Some(_)) => break,
            (false, None) => {}
        }
    }
    let (Some(floor_y), Some(top_y)) = (floor_y, top_y) else {
        return Err(format!(
            "fill: part {label:?} has no inside to fill; fill() needs a hollow part (a lathe, box or \
             extrude made with wall=, or a part with an open cavity)"
        ));
    };
    let inside_h = top_y - floor_y;
    let level_y = match spec.level {
        FillLevel::Fraction(f) => floor_y + f * inside_h,
        FillLevel::Height(h) => {
            if h > inside_h + 1e-9 {
                return Err(format!(
                    "fill: height {h:.4} m is above the inside of part {label:?} ({inside_h:.4} m deep)"
                ));
            }
            floor_y + h
        }
    };
    let gap = spec.gap;
    let bottom_y = floor_y + gap.max(1e-5);
    if level_y <= bottom_y + 1e-4 {
        return Err(format!("fill: level is too low to fill part {label:?} (less than 0.1 mm deep)"));
    }
    // Meniscus: the surface climbs the wall by about 2 mm (less in narrow vessels).
    let probe = cavity_loop(&tris, level_y.min(top_y - 1e-7)).ok_or_else(|| {
        format!("fill: part {label:?} has no inside at the level asked")
    })?;
    let eq_radius = (signed_area(&probe).abs() / std::f64::consts::PI).sqrt();
    let men_h = if spec.meniscus { (0.03 * eq_radius).clamp(0.0005, 0.0015) } else { 0.0 };
    let rim_y = (level_y + men_h).min(top_y - gap.max(1e-5));
    // Ring heights: the bottom, every vertex height of the wall in between, the rim.
    let mut ring_ys: Vec<f64> = vec![bottom_y];
    for &h in &heights {
        if h > bottom_y + 1e-7 && h < rim_y - 1e-7 {
            ring_ys.push(h);
        }
    }
    ring_ys.push(rim_y);
    let mut rings: Vec<Loop> = Vec::with_capacity(ring_ys.len());
    for &y in &ring_ys {
        // A plane exactly through a ring of vertices is fragile (their heights differ by float
        // noise): slice a tenth of a micrometre below it and put the ring back at y.
        let near_vertex = heights.iter().any(|&h| (h - y).abs() < 1e-7);
        let ys = if near_vertex { y - 1e-7 } else { y };
        let l = cavity_loop(&tris, ys).ok_or_else(|| {
            format!("fill: the inside of part {label:?} is not closed at height {y:.4} m")
        })?;
        // Counter-clockwise for the solid.
        let mut l: Loop = l.into_iter().map(|p| Vec3::new(p.x, y, p.z)).collect();
        l.reverse();
        rings.push(l);
    }
    // Align and give every ring the same number of points.
    let m = rings.iter().map(|r| r.len()).max().unwrap_or(3);
    let same = rings.iter().all(|r| r.len() == m);
    let mut aligned: Vec<Loop> = Vec::with_capacity(rings.len());
    let anchor = {
        let r0 = &rings[0];
        let c = centroid(r0);
        // Start where the loop is furthest towards +x then +z: stable across rings of a lathe.
        let mut best = 0;
        for (i, p) in r0.iter().enumerate() {
            let q = r0[best];
            if (p.x - c.x, p.z - c.z) > (q.x - c.x, q.z - c.z) {
                best = i;
            }
        }
        r0[best]
    };
    let mut prev_start = anchor;
    for r in &rings {
        let s = nearest(r, Vec3::new(prev_start.x, r[0].y, prev_start.z));
        let ring = if same {
            (0..m).map(|k| r[(s + k) % r.len()]).collect::<Loop>()
        } else {
            resample(r, m, s)
        };
        prev_start = ring[0];
        aligned.push(ring);
    }
    // Move every ring point inwards by `gap` measured square to the wall.
    let nr = aligned.len();
    let mut shrunk: Vec<Loop> = Vec::with_capacity(nr);
    for i in 0..nr {
        let r = &aligned[i];
        let mut out = Vec::with_capacity(m);
        for k in 0..m {
            let p = r[k];
            let a = r[(k + m - 1) % m];
            let b = r[(k + 1) % m];
            // Inward horizontal normal of a counter-clockwise loop (x towards z): rotate the
            // tangent by +90 degrees about up.
            let t = b.sub(a);
            let mut nh = Vec3::new(-t.z, 0.0, t.x);
            let ln = nh.length();
            if ln < 1e-15 {
                out.push(p);
                continue;
            }
            nh = nh.scale(1.0 / ln);
            // Slope of the wall here: horizontal offset d gives a square gap d * |ty| / |t|.
            let below = if i > 0 { aligned[i - 1][k] } else { p };
            let above = if i + 1 < nr { aligned[i + 1][k] } else { p };
            let w = above.sub(below);
            let f = if w.length() > 1e-12 { (w.y.abs() / w.length()).max(0.2) } else { 1.0 };
            out.push(p.add(nh.scale(gap / f)));
        }
        shrunk.push(out);
    }
    // Meniscus: inner rings bend the surface down from the rim to the level in a gentle concave
    // curve. No band is steeper than about 27 degrees: a steeper band shows its underside to a
    // camera looking down at 30 degrees and reads as a row of beads, one per wall facet.
    let mut top_rings: Vec<Loop> = Vec::new();
    if men_h > 0.0 {
        let rim = shrunk.last().unwrap().clone();
        let c = centroid(&rim);
        let width = (4.0 * men_h).min(0.35 * eq_radius);
        for (frac_in, frac_down) in [(0.20_f64, 0.40_f64), (0.45, 0.72), (1.0, 1.0)] {
            let ring: Loop = rim
                .iter()
                .map(|p| {
                    let to_c = Vec3::new(c.x - p.x, 0.0, c.z - p.z);
                    let d = to_c.length().max(1e-12);
                    let step = (width * frac_in).min(0.8 * d);
                    let q = p.add(to_c.scale(step / d));
                    Vec3::new(q.x, rim_y - (rim_y - level_y) * frac_down, q.z)
                })
                .collect();
            top_rings.push(ring);
        }
    }
    // Build the closed polygon mesh.
    let mut verts: Vec<Vec3> = Vec::new();
    let mut ring_idx: Vec<Vec<usize>> = Vec::new();
    for r in shrunk.iter().chain(top_rings.iter()) {
        let base = verts.len();
        verts.extend_from_slice(r);
        ring_idx.push((base..base + m).collect());
    }
    let mut faces: Vec<Vec<usize>> = Vec::new();
    // Bottom cap (normal down: a counter-clockwise loop seen from above, x towards z, faces -y).
    faces.push(ring_idx[0].clone());
    for i in 0..ring_idx.len() - 1 {
        let (a, b) = (&ring_idx[i], &ring_idx[i + 1]);
        for k in 0..m {
            let k1 = (k + 1) % m;
            faces.push(vec![a[k], b[k], b[k1], a[k1]]);
        }
    }
    let mut top: Vec<usize> = ring_idx.last().unwrap().clone();
    top.reverse();
    faces.push(top);

    let mut em = EditMesh {
        vert_ids: (0..verts.len() as u64).collect(),
        verts,
        faces: Vec::new(),
        colors: vec![spec.color.clone()],
        palette_colors: Vec::new(),
        textures: Vec::new(),
        materials: spec.material.iter().cloned().collect(),
        lineage: 0,
        next_id: 0,
        parents: BTreeMap::new(),
        bevelled: false,
        last_new: Vec::new(),
        last_op: String::new(),
    };
    let nv = em.verts.len() as u64;
    em.faces = faces
        .into_iter()
        .enumerate()
        .map(|(i, f)| EFace {
            verts: f,
            color_idx: 0,
            texture_idx: None,
            material_idx: if spec.material.is_some() { Some(0) } else { None },
            id: nv + i as u64,
        })
        .collect();
    em.next_id = nv + em.faces.len() as u64;
    if let Some(ref m) = spec.material {
        em.palette_colors = m.palette_colors();
    } else {
        em.palette_colors = vec![spec.color.clone()];
    }
    em.lineage = em.geometry_hash();
    if !em.is_closed() {
        return Err(format!("fill: internal error filling part {label:?} (the fill is not closed)"));
    }
    let name = spec.name.clone().unwrap_or_else(|| format!("{label}_fill"));
    let mut src = Part::new_box(1.0, 1.0, 1.0, spec.color.clone(), None, Some(name))?;
    src.smooth_crease = vessel.smooth_crease;
    let part = em.into_part(&src, "fill")?;
    Ok((part, FillReport { floor_y, top_y, level_y }))
}
