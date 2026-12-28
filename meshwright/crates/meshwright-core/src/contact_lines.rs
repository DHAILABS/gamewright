//! Slice 11b: contact lines where toon parts meet.
//!
//! An inverted hull draws a part's outline only where the part stands against something further
//! away. Where two parts meet — a pillar on its step, a cap on the pillar, a roof on its curl —
//! the hull of one hides inside the other, so the outline stopped or pinched at the joint, and
//! came and went along it as the other part's surface wandered within an outline's width of it.
//! Now the toon style draws the joint itself: wherever two outlined, static, opaque parts touch or
//! cut into each other, the curve where their surfaces meet is found (triangle against triangle,
//! touching counts), simplified to within a quarter of the outline's width, and a thin closed
//! three-sided tube of the outline's colour runs along it with one ridge pointing into the open
//! corner between the two surfaces, so a clean line of about the outline's width marks the joint
//! from every side. The tubes are added to the outline mesh of the first of the two parts, so they
//! export with the outline material in the glb and Godot draws them as the preview does.
//!
//! Left out: skinned parts and parts that move (a joint on them or on a group above them), whose
//! joints would come apart in motion; transparent, cut-out and glowing parts; parts whose outline
//! is off; small joints (a loop shorter than [`MIN_LOOP_WIDTHS`] outline widths, such as a thin bar
//! entering a frame, where a line would be a blob). The caller leaves contact lines out entirely
//! when they would take the asset over its triangle budget.

use std::collections::HashMap;

use crate::math::Vec3;
use crate::outline::OutlineTriangle;
use crate::scene::{MeshNode, PartMesh, SceneMesh};

/// Sides of a contact tube's cross-section.
pub const CONTACT_TUBE_SIDES: usize = 3;
/// A contact tube's radius as a fraction of the outline width (a three-sided tube with a ridge in
/// the open corner of a square joint shows about half its radius on each surface, so a joint line
/// is a little lighter than the silhouette's, as inked interior lines are).
pub const CONTACT_TUBE_RADIUS: f64 = 1.2;
/// A contact tube's radius is at most this share of the thinner part's least size, so the line
/// never swallows a thin strip (a slot's frame, a strap) standing on another part.
pub const CONTACT_THIN_PART_SHARE: f64 = 0.5;
/// Closed contact loops shorter than this many outline widths get no line.
pub const MIN_LOOP_WIDTHS: f64 = 10.0;
/// Open contact lines shorter than this many outline widths get no line.
pub const MIN_OPEN_WIDTHS: f64 = 2.0;
/// Contact curves are simplified to within this fraction of the outline width.
pub const SIMPLIFY_WIDTHS: f64 = 0.25;
/// At most this many contact segments per asset (a cap against parts that cut through each other
/// all over); beyond it, no contact lines are drawn and the hulls alone remain.
pub const MAX_CONTACT_SEGMENTS: usize = 6000;

/// One piece of a contact curve and the half-sum of the two surfaces' normals there: it points
/// into the open corner between them, and its length is the cosine of half their angle.
#[derive(Debug, Clone, Copy)]
pub struct ContactSegment {
    pub a: Vec3,
    pub b: Vec3,
    pub open: Vec3,
}

/// How much to scale a tube where the surfaces' normals have the given half-sum: a square joint
/// keeps the radius; a joint opening flat (the tube shows whole) gets half; a tight crevice up to
/// one and a half (so the tube still shows).
pub fn open_scale(open: Vec3) -> f64 {
    let dot = (2.0 * open.length_sq() - 1.0).clamp(-1.0, 1.0);
    (1.0 - 0.5 * dot).clamp(0.5, 1.5)
}

fn moving_parts(nodes: &[MeshNode], inherited: bool, out: &mut [bool]) {
    for n in nodes {
        match n {
            MeshNode::Part { mesh_index, joint, .. } => {
                if let Some(m) = out.get_mut(*mesh_index) {
                    *m = inherited || joint.is_some();
                }
            }
            MeshNode::Group { children, joint, .. } => moving_parts(children, inherited || joint.is_some(), out),
            MeshNode::Socket { .. } => {}
        }
    }
}

fn eligible(pm: &PartMesh) -> bool {
    !pm.triangles.is_empty()
        && pm.skin_data.is_none()
        && !crate::transparent::part_is_transparent(pm)
        && !crate::transparent::part_is_cutout(pm)
        && !(0..pm.triangles.len()).any(|t| pm.effective_glow(t).is_some())
}

#[derive(Clone, Copy)]
struct Bounds {
    lo: Vec3,
    hi: Vec3,
}

impl Bounds {
    fn of(v: &[Vec3]) -> Bounds {
        let mut lo = v[0];
        let mut hi = v[0];
        for p in &v[1..] {
            lo = Vec3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
            hi = Vec3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
        }
        Bounds { lo, hi }
    }
    fn grow(self, e: f64) -> Bounds {
        Bounds { lo: self.lo.sub(Vec3::new(e, e, e)), hi: self.hi.add(Vec3::new(e, e, e)) }
    }
    fn overlaps(&self, o: &Bounds) -> bool {
        self.lo.x <= o.hi.x
            && o.lo.x <= self.hi.x
            && self.lo.y <= o.hi.y
            && o.lo.y <= self.hi.y
            && self.lo.z <= o.hi.z
            && o.lo.z <= self.hi.z
    }
    fn intersect(&self, o: &Bounds) -> Bounds {
        Bounds {
            lo: Vec3::new(self.lo.x.max(o.lo.x), self.lo.y.max(o.lo.y), self.lo.z.max(o.lo.z)),
            hi: Vec3::new(self.hi.x.min(o.hi.x), self.hi.y.min(o.hi.y), self.hi.z.min(o.hi.z)),
        }
    }
}

/// The segment where triangle `t` crosses or touches the plane `(n, d)`, or None.
fn plane_cut(t: &[Vec3; 3], n: Vec3, d: f64, eps: f64) -> Option<(Vec3, Vec3)> {
    let s = [n.dot(t[0]) - d, n.dot(t[1]) - d, n.dot(t[2]) - d];
    if (s[0] > eps && s[1] > eps && s[2] > eps) || (s[0] < -eps && s[1] < -eps && s[2] < -eps) {
        return None;
    }
    let mut pts: Vec<Vec3> = Vec::with_capacity(3);
    for i in 0..3 {
        if s[i].abs() <= eps {
            pts.push(t[i]);
        }
    }
    for i in 0..3 {
        let j = (i + 1) % 3;
        if (s[i] > eps && s[j] < -eps) || (s[i] < -eps && s[j] > eps) {
            let k = s[i] / (s[i] - s[j]);
            pts.push(t[i].add(t[j].sub(t[i]).scale(k)));
        }
    }
    if pts.len() < 2 {
        return None;
    }
    // The two points furthest apart.
    let mut best = (0, 1, -1.0);
    for a in 0..pts.len() {
        for b in a + 1..pts.len() {
            let l = pts[a].sub(pts[b]).length_sq();
            if l > best.2 {
                best = (a, b, l);
            }
        }
    }
    Some((pts[best.0], pts[best.1]))
}

/// The segment where triangles `a` and `b` meet (crossing or touching), or None. Coplanar pairs
/// give None: their shared boundary is found from the triangles that stand off the plane.
pub fn triangle_contact(a: &[Vec3; 3], na: Vec3, b: &[Vec3; 3], nb: Vec3, eps: f64) -> Option<(Vec3, Vec3)> {
    let da = na.dot(a[0]);
    let db = nb.dot(b[0]);
    let off_a = b.iter().map(|p| (na.dot(*p) - da).abs()).fold(0.0, f64::max);
    let off_b = a.iter().map(|p| (nb.dot(*p) - db).abs()).fold(0.0, f64::max);
    if off_a <= eps || off_b <= eps {
        return None;
    }
    let (a0, a1) = plane_cut(a, nb, db, eps)?;
    let (b0, b1) = plane_cut(b, na, da, eps)?;
    let dir = na.cross(nb);
    let dl = dir.length();
    if dl < 1e-9 {
        return None;
    }
    let dir = dir.scale(1.0 / dl);
    let (ta0, ta1) = (dir.dot(a0), dir.dot(a1));
    let (tb0, tb1) = (dir.dot(b0), dir.dot(b1));
    let (a_lo, a_hi, pa_lo, pa_hi) = if ta0 <= ta1 { (ta0, ta1, a0, a1) } else { (ta1, ta0, a1, a0) };
    let (b_lo, b_hi) = (tb0.min(tb1), tb0.max(tb1));
    let lo = a_lo.max(b_lo);
    let hi = a_hi.min(b_hi);
    if hi - lo <= eps {
        return None;
    }
    let span = (a_hi - a_lo).max(1e-12);
    let at = |t: f64| pa_lo.add(pa_hi.sub(pa_lo).scale((t - a_lo) / span));
    Some((at(lo), at(hi)))
}

fn mesh_bounds(pm: &PartMesh, eps: f64) -> Bounds {
    Bounds::of(&pm.triangles.iter().flat_map(|t| t.v).collect::<Vec<_>>()).grow(eps)
}

/// All contact segments between parts `a` and `b`.
fn pair_segments(a: &PartMesh, ba: Bounds, b: &PartMesh, bb: Bounds, eps: f64, out: &mut Vec<ContactSegment>) {
    if !ba.overlaps(&bb) {
        return;
    }
    let region = ba.intersect(&bb);
    let near = |pm: &PartMesh| -> Vec<(usize, Bounds)> {
        pm.triangles
            .iter()
            .enumerate()
            .filter(|(_, t)| t.normal.length_sq() > 0.5)
            .map(|(i, t)| (i, Bounds::of(&t.v).grow(eps)))
            .filter(|(_, bx)| bx.overlaps(&region))
            .collect()
    };
    let ta = near(a);
    let tb = near(b);
    if ta.is_empty() || tb.is_empty() {
        return;
    }
    // A uniform grid over the region for b's triangles.
    let size = region.hi.sub(region.lo);
    let cells = 24usize;
    let cell = |p: f64, lo: f64, span: f64| -> usize {
        if span <= 1e-12 {
            0
        } else {
            (((p - lo) / span * cells as f64).floor().max(0.0) as usize).min(cells - 1)
        }
    };
    let range = |bx: &Bounds| {
        (
            cell(bx.lo.x, region.lo.x, size.x)..=cell(bx.hi.x, region.lo.x, size.x),
            cell(bx.lo.y, region.lo.y, size.y)..=cell(bx.hi.y, region.lo.y, size.y),
            cell(bx.lo.z, region.lo.z, size.z)..=cell(bx.hi.z, region.lo.z, size.z),
        )
    };
    let mut grid: HashMap<(usize, usize, usize), Vec<usize>> = HashMap::new();
    for (k, (_, bx)) in tb.iter().enumerate() {
        let (rx, ry, rz) = range(bx);
        for x in rx {
            for y in ry.clone() {
                for z in rz.clone() {
                    grid.entry((x, y, z)).or_default().push(k);
                }
            }
        }
    }
    let mut seen: Vec<usize> = vec![usize::MAX; tb.len()];
    for (stamp, (ia, bxa)) in ta.iter().enumerate() {
        let tri_a = &a.triangles[*ia];
        let (rx, ry, rz) = range(bxa);
        for x in rx {
            for y in ry.clone() {
                for z in rz.clone() {
                    let Some(list) = grid.get(&(x, y, z)) else { continue };
                    for &k in list {
                        if seen[k] == stamp {
                            continue;
                        }
                        seen[k] = stamp;
                        let (ib, bxb) = &tb[k];
                        if !bxa.overlaps(bxb) {
                            continue;
                        }
                        let tri_b = &b.triangles[*ib];
                        if let Some((p, q)) = triangle_contact(&tri_a.v, tri_a.normal, &tri_b.v, tri_b.normal, eps) {
                            let open = tri_a.normal.add(tri_b.normal).scale(0.5);
                            out.push(ContactSegment { a: p, b: q, open });
                        }
                    }
                }
            }
        }
    }
}

fn qkey(p: Vec3, q: f64) -> (i64, i64, i64) {
    ((p.x / q).round() as i64, (p.y / q).round() as i64, (p.z / q).round() as i64)
}

/// A polyline of a contact curve: points, the open direction at each point, closed or not.
pub struct ContactLine {
    pub pts: Vec<Vec3>,
    pub open: Vec<Vec3>,
    pub closed: bool,
}

impl ContactLine {
    pub fn length(&self) -> f64 {
        let n = self.pts.len();
        let m = if self.closed { n } else { n.saturating_sub(1) };
        (0..m).map(|i| self.pts[(i + 1) % n].sub(self.pts[i]).length()).sum()
    }
}

/// Join segments into polylines (closed when they come back to their start).
pub fn chain(segs: &[ContactSegment], q: f64) -> Vec<ContactLine> {
    let mut pos: Vec<Vec3> = Vec::new();
    let mut ids: HashMap<(i64, i64, i64), usize> = HashMap::new();
    let mut id = |p: Vec3, pos: &mut Vec<Vec3>| -> usize {
        *ids.entry(qkey(p, q)).or_insert_with(|| {
            pos.push(p);
            pos.len() - 1
        })
    };
    let mut edges: Vec<(usize, usize, Vec3)> = Vec::new();
    let mut seen_edge: std::collections::HashSet<(usize, usize)> = std::collections::HashSet::new();
    for s in segs {
        let (i, j) = (id(s.a, &mut pos), id(s.b, &mut pos));
        if i == j {
            continue;
        }
        if seen_edge.insert((i.min(j), i.max(j))) {
            edges.push((i, j, s.open));
        }
    }
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); pos.len()];
    for (e, &(i, j, _)) in edges.iter().enumerate() {
        adj[i].push(e);
        adj[j].push(e);
    }
    let mut used = vec![false; edges.len()];
    let other = |e: usize, v: usize| if edges[e].0 == v { edges[e].1 } else { edges[e].0 };
    let mut lines = Vec::new();
    // Open chains start at vertices that do not have exactly two edges; then the loops remain.
    let mut starts: Vec<usize> = (0..pos.len()).filter(|&v| adj[v].len() != 2).collect();
    starts.extend((0..pos.len()).filter(|&v| adj[v].len() == 2));
    for s in starts {
        while let Some(&e0) = adj[s].iter().find(|&&e| !used[e]) {
            let mut line = vec![s];
            let mut line_edges = Vec::new();
            let mut v = s;
            let mut e = e0;
            loop {
                used[e] = true;
                line_edges.push(e);
                v = other(e, v);
                line.push(v);
                if adj[v].len() != 2 {
                    break;
                }
                match adj[v].iter().find(|&&f| !used[f]) {
                    Some(&f) => e = f,
                    None => break,
                }
            }
            let closed = line.len() > 3 && line[0] == *line.last().unwrap();
            if closed {
                line.pop();
            }
            // Open direction per point: the mean of its edges'.
            let n = line.len();
            let m = line_edges.len();
            let open: Vec<Vec3> = (0..n)
                .map(|i| {
                    let before = if i > 0 { Some(line_edges[i - 1]) } else if closed { Some(line_edges[m - 1]) } else { None };
                    let after = if i < m { Some(line_edges[i]) } else { None };
                    let mut acc = Vec3::ZERO;
                    let mut k = 0.0;
                    for e in [before, after].into_iter().flatten() {
                        acc = acc.add(edges[e].2);
                        k += 1.0;
                    }
                    if k > 0.0 {
                        acc.scale(1.0 / k)
                    } else {
                        Vec3::ZERO
                    }
                })
                .collect();
            lines.push(ContactLine { pts: line.iter().map(|&i| pos[i]).collect(), open, closed });
        }
    }
    lines
}

fn seg_dist(p: Vec3, a: Vec3, b: Vec3) -> f64 {
    let d = b.sub(a);
    let l2 = d.length_sq();
    let t = if l2 > 1e-18 { (p.sub(a).dot(d) / l2).clamp(0.0, 1.0) } else { 0.0 };
    p.sub(a.add(d.scale(t))).length()
}

fn douglas_peucker(pts: &[Vec3], lo: usize, hi: usize, tol: f64, keep: &mut [bool]) {
    if hi <= lo + 1 {
        return;
    }
    let (mut best, mut far) = (lo, -1.0);
    for i in lo + 1..hi {
        let d = seg_dist(pts[i], pts[lo], pts[hi]);
        if d > far {
            far = d;
            best = i;
        }
    }
    if far > tol {
        keep[best] = true;
        douglas_peucker(pts, lo, best, tol, keep);
        douglas_peucker(pts, best, hi, tol, keep);
    }
}

/// Simplify a contact line to within `tol` (Douglas–Peucker; a loop is split at its two most
/// distant points).
pub fn simplify(line: &ContactLine, tol: f64) -> ContactLine {
    let n = line.pts.len();
    if n < 3 {
        return ContactLine { pts: line.pts.clone(), open: line.open.clone(), closed: line.closed };
    }
    let mut keep = vec![false; n];
    if line.closed {
        let far = (1..n).max_by(|&i, &j| line.pts[i].sub(line.pts[0]).length_sq().total_cmp(&line.pts[j].sub(line.pts[0]).length_sq())).unwrap();
        keep[0] = true;
        keep[far] = true;
        // Rotate so the loop runs 0 .. far .. n (and back to 0).
        let mut ring: Vec<Vec3> = line.pts.clone();
        ring.push(line.pts[0]);
        let mut k2 = vec![false; n + 1];
        douglas_peucker(&ring, 0, far, tol, &mut k2);
        douglas_peucker(&ring, far, n, tol, &mut k2);
        for i in 0..n {
            keep[i] |= k2[i];
        }
    } else {
        keep[0] = true;
        keep[n - 1] = true;
        douglas_peucker(&line.pts, 0, n - 1, tol, &mut keep);
    }
    let mut idx: Vec<usize> = (0..n).filter(|&i| keep[i]).collect();
    // A loop's start was kept only because it was the start: drop it if it lies on the line.
    if line.closed && idx.len() >= 4 && idx[0] == 0 {
        let (prev, next) = (line.pts[*idx.last().unwrap()], line.pts[idx[1]]);
        if seg_dist(line.pts[0], prev, next) <= tol {
            idx.remove(0);
        }
    }
    ContactLine { pts: idx.iter().map(|&i| line.pts[i]).collect(), open: idx.iter().map(|&i| line.open[i]).collect(), closed: line.closed }
}

fn perpendicular(t: Vec3) -> Vec3 {
    let a = if t.x.abs() < 0.6 { Vec3::new(1.0, 0.0, 0.0) } else { Vec3::new(0.0, 1.0, 0.0) };
    t.cross(a).normalize()
}

fn push_tri(out: &mut Vec<OutlineTriangle>, a: Vec3, b: Vec3, c: Vec3) {
    let n = b.sub(a).cross(c.sub(a));
    let l = n.length();
    if l < 1e-18 {
        return;
    }
    let n = n.scale(1.0 / l);
    out.push(OutlineTriangle { v: [a, b, c], normal: n, v_normals: [n; 3], uv: [[0.0; 2]; 3], joints: None, weights: None });
}

/// A closed tube of `radius` along the line, one ridge pointing along the line's open direction
/// (outward winding, so ordinary back-face culling shows its outside).
pub fn tube(line: &ContactLine, radius: f64, out: &mut Vec<OutlineTriangle>) {
    let pts = &line.pts;
    let closed = line.closed;
    let n = pts.len();
    if n < 2 || (closed && n < 3) {
        return;
    }
    let k = CONTACT_TUBE_SIDES;
    let nseg = if closed { n } else { n - 1 };
    let dirs: Vec<Vec3> = (0..nseg).map(|i| pts[(i + 1) % n].sub(pts[i]).normalize()).collect();
    let mut rings: Vec<Vec<Vec3>> = Vec::with_capacity(n);
    let mut prev_u: Option<Vec3> = None;
    for i in 0..n {
        let (t_in, t_out) = if closed {
            (dirs[(i + nseg - 1) % nseg], dirs[i % nseg])
        } else if i == 0 {
            (dirs[0], dirs[0])
        } else if i == n - 1 {
            (dirs[nseg - 1], dirs[nseg - 1])
        } else {
            (dirs[i - 1], dirs[i])
        };
        let t = t_in.add(t_out);
        let t = if t.length_sq() < 1e-12 { t_out } else { t.normalize() };
        // The ridge points into the open corner; without one, carry the last frame along.
        let want = line.open.get(i).copied().unwrap_or(Vec3::ZERO);
        let mut u = want.sub(t.scale(want.dot(t)));
        if u.length_sq() < 1e-8 {
            u = prev_u.unwrap_or_else(|| perpendicular(t));
            u = u.sub(t.scale(u.dot(t)));
            if u.length_sq() < 1e-12 {
                u = perpendicular(t);
            }
        }
        let u = u.normalize();
        prev_u = Some(u);
        let w = t.cross(u);
        // Stretch the ring along the bend so the tube keeps its width round a corner.
        let miter = 1.0 / t.dot(t_out).abs().max(0.5);
        let bend = t_out.sub(t_in);
        let bend_dir = if bend.length_sq() > 1e-12 { bend.sub(t.scale(bend.dot(t))).normalize() } else { u };
        let r = if want.length_sq() > 1e-12 { radius * open_scale(want) } else { radius };
        let mut ring = Vec::with_capacity(k);
        for s in 0..k {
            let a = 2.0 * std::f64::consts::PI * s as f64 / k as f64;
            let off = u.scale(a.cos()).add(w.scale(a.sin()));
            let along = off.dot(bend_dir);
            let off = off.add(bend_dir.scale(along * (miter - 1.0)));
            ring.push(pts[i].add(off.scale(r)));
        }
        rings.push(ring);
    }
    for i in 0..nseg {
        let j = (i + 1) % n;
        for s in 0..k {
            let s1 = (s + 1) % k;
            push_tri(out, rings[i][s], rings[i][s1], rings[j][s1]);
            push_tri(out, rings[i][s], rings[j][s1], rings[j][s]);
        }
    }
    if !closed {
        // Caps: fans facing back along the line at the start and forward at the end.
        let (r0, r1) = (&rings[0], &rings[n - 1]);
        for s in 1..k - 1 {
            push_tri(out, r0[0], r0[s + 1], r0[s]);
            push_tri(out, r1[0], r1[s], r1[s + 1]);
        }
    }
}

/// Contact tubes per mesh index, for meshes whose outline width is `widths[mi]`.
pub fn contact_tubes(scene: &SceneMesh, widths: &[Option<f64>]) -> Vec<Vec<OutlineTriangle>> {
    let n = scene.meshes.len();
    let mut out: Vec<Vec<OutlineTriangle>> = vec![Vec::new(); n];
    if n < 2 {
        return out;
    }
    let mut moving = vec![false; n];
    moving_parts(&scene.root_children, false, &mut moving);
    let ok: Vec<bool> = (0..n)
        .map(|i| widths.get(i).copied().flatten().is_some() && !moving[i] && eligible(&scene.meshes[i]))
        .collect();
    let diag = scene.bounds.size();
    let diag = (diag.0 * diag.0 + diag.1 * diag.1 + diag.2 * diag.2).sqrt().max(1e-3);
    let eps = (1e-6 * diag).max(1e-7);
    let bounds: Vec<Option<Bounds>> =
        (0..n).map(|i| if ok[i] { Some(mesh_bounds(&scene.meshes[i], eps)) } else { None }).collect();
    let mut per_pair: Vec<(usize, usize, Vec<ContactSegment>)> = Vec::new();
    let mut total = 0usize;
    for ia in 0..n {
        let Some(ba) = bounds[ia] else { continue };
        for ib in ia + 1..n {
            let Some(bb) = bounds[ib] else { continue };
            if !ba.overlaps(&bb) {
                continue;
            }
            let mut segs = Vec::new();
            pair_segments(&scene.meshes[ia], ba, &scene.meshes[ib], bb, eps, &mut segs);
            if segs.is_empty() {
                continue;
            }
            total += segs.len();
            if total > MAX_CONTACT_SEGMENTS {
                return vec![Vec::new(); n];
            }
            per_pair.push((ia, ib, segs));
        }
    }
    // The tube takes the thinner outline of the two and belongs to the part listed first.
    let q = (1e-5 * diag).max(1e-6);
    let least = |b: Option<Bounds>| b.map_or(0.0, |b| (b.hi.x - b.lo.x).min(b.hi.y - b.lo.y).min(b.hi.z - b.lo.z));
    for (ia, ib, segs) in per_pair {
        let w = widths[ia].unwrap_or(0.0).min(widths[ib].unwrap_or(0.0));
        if w <= 0.0 {
            continue;
        }
        let radius = (CONTACT_TUBE_RADIUS * w).min(CONTACT_THIN_PART_SHARE * least(bounds[ia]).min(least(bounds[ib])));
        if radius <= 1e-6 {
            continue;
        }
        for line in chain(&segs, q) {
            let len = line.length();
            if (line.closed && len < MIN_LOOP_WIDTHS * w) || (!line.closed && len < MIN_OPEN_WIDTHS * w) {
                continue;
            }
            let line = simplify(&line, SIMPLIFY_WIDTHS * w);
            tube(&line, radius, &mut out[ia]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touching_and_crossing_triangles_meet_along_a_segment() {
        let up = Vec3::new(0.0, 1.0, 0.0);
        let floor = [Vec3::new(-1.0, 0.0, -1.0), Vec3::new(-1.0, 0.0, 1.0), Vec3::new(1.0, 0.0, 0.0)];
        // A wall standing on the floor along z = 0 from x = -0.5 to 0.5 (touching).
        let wall = [Vec3::new(-0.5, 0.0, 0.0), Vec3::new(0.5, 0.0, 0.0), Vec3::new(0.0, 0.5, 0.0)];
        let nz = Vec3::new(0.0, 0.0, 1.0);
        let (p, q) = triangle_contact(&wall, nz, &floor, up, 1e-9).unwrap();
        assert!((p.sub(q).length() - 1.0).abs() < 1e-9, "{p:?} {q:?}");
        assert!(p.y.abs() < 1e-12 && q.y.abs() < 1e-12);
        // Sunk 0.1 into the floor: the crossing is shorter than the touching edge.
        let sunk = wall.map(|v| Vec3::new(v.x, v.y - 0.1, v.z));
        let (p, q) = triangle_contact(&sunk, nz, &floor, up, 1e-9).unwrap();
        assert!((p.sub(q).length() - 0.8).abs() < 1e-9);
        // Lifted off the floor: nothing.
        let lifted = wall.map(|v| Vec3::new(v.x, v.y + 0.01, v.z));
        assert!(triangle_contact(&lifted, nz, &floor, up, 1e-9).is_none());
        // Coplanar: nothing (the edges of the faces standing off the plane draw the line).
        let flat = [Vec3::new(-0.2, 0.0, -0.2), Vec3::new(-0.2, 0.0, 0.2), Vec3::new(0.2, 0.0, 0.0)];
        assert!(triangle_contact(&flat, up.scale(-1.0), &floor, up, 1e-9).is_none());
    }

    #[test]
    fn chains_close_a_square_and_the_tube_is_closed_with_its_ridge_in_the_open_corner() {
        // The foot of a 1 m square pillar standing on a floor: the open corner is out and up.
        let c = [Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 1.0)];
        let centre = Vec3::new(0.5, 0.0, 0.5);
        let mut segs = Vec::new();
        for i in 0..4 {
            // Split each side in two, out of order, to test the joining.
            let (a, b) = (c[i], c[(i + 1) % 4]);
            let m = a.add(b).scale(0.5);
            let out_n = m.sub(centre).normalize();
            let open = out_n.add(Vec3::new(0.0, 1.0, 0.0)).scale(0.5);
            assert!((open_scale(open) - 1.0).abs() < 1e-9, "a square joint keeps the radius");
            segs.push(ContactSegment { a: m, b, open });
            segs.push(ContactSegment { a, b: m, open });
        }
        let lines = chain(&segs, 1e-6);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].closed, "closed");
        assert!((lines[0].length() - 4.0).abs() < 1e-9);
        let line = simplify(&lines[0], 1e-4);
        assert_eq!(line.pts.len(), 4, "the side midpoints go: {:?}", line.pts);
        let mut tris = Vec::new();
        tube(&line, 0.01, &mut tris);
        assert_eq!(tris.len(), 4 * 2 * CONTACT_TUBE_SIDES);
        let mesh = crate::outline::OutlineMesh { part_idx: 0, part_name: "t".into(), width_m: 0.01, hull_triangles: 0, triangles: tris.clone() };
        assert!(crate::outline::is_closed_outline_hull(&mesh));
        // The ridge (the vertex furthest up and out) points into the open corner, and every face
        // faces away from the line it runs along.
        let top = tris.iter().flat_map(|t| t.v).map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
        assert!(top > 0.006, "ridge up and out: {top}");
        for t in &tris {
            let mid = t.v[0].add(t.v[1]).add(t.v[2]).scale(1.0 / 3.0);
            let nearest = (0..4)
                .map(|i| {
                    let (a, b) = (line.pts[i], line.pts[(i + 1) % 4]);
                    let d = b.sub(a);
                    let s = (mid.sub(a).dot(d) / d.length_sq()).clamp(0.0, 1.0);
                    a.add(d.scale(s))
                })
                .min_by(|p, q| p.sub(mid).length_sq().total_cmp(&q.sub(mid).length_sq()))
                .unwrap();
            assert!(t.normal.dot(mid.sub(nearest)) > 0.0, "inward face");
        }
        // An open line gets caps and is closed too.
        let open = ContactLine { pts: vec![c[0], c[1], c[2]], open: vec![Vec3::new(0.0, 1.0, 0.0); 3], closed: false };
        let mut tris = Vec::new();
        tube(&open, 0.01, &mut tris);
        let mesh = crate::outline::OutlineMesh { part_idx: 0, part_name: "t".into(), width_m: 0.01, hull_triangles: 0, triangles: tris };
        assert!(crate::outline::is_closed_outline_hull(&mesh));
    }

    #[test]
    fn a_dense_arc_simplifies_to_within_a_quarter_width() {
        let pts: Vec<Vec3> = (0..64)
            .map(|i| {
                let a = 2.0 * std::f64::consts::PI * i as f64 / 64.0;
                Vec3::new(0.05 * a.cos(), 0.0, 0.05 * a.sin())
            })
            .collect();
        let line = ContactLine { open: vec![Vec3::new(0.0, 1.0, 0.0); pts.len()], pts, closed: true };
        let s = simplify(&line, 0.0025);
        assert!(s.pts.len() >= 6 && s.pts.len() <= 16, "{}", s.pts.len());
        for p in &line.pts {
            let d = (0..s.pts.len()).map(|i| seg_dist(*p, s.pts[i], s.pts[(i + 1) % s.pts.len()])).fold(f64::INFINITY, f64::min);
            assert!(d <= 0.0025 + 1e-9, "{d}");
        }
    }
}
