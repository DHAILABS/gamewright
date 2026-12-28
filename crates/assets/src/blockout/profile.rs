//! Exact passages of any closed simple 2D profile cut through a compiled level.
//!
//! Each `cut_profile` step is validated and collected with its world frame while
//! building a plan, then applied in plan order to the finished `Level` (after
//! `mesh::compile`): clipping overlapping triangles, lining the cut passage
//! where it ran through solid, and splitting/merging affected collision boxes.
use super::*;
use glam::{DVec2, DVec3, Vec3};

const MIN_POINTS: usize = 3;
const MAX_POINTS: usize = 512;
const MAX_THROUGH: f64 = 64.0;
const MAX_EDGE_M: f64 = 0.1;
/// Points within this distance of an outer prism face plane count as outside,
/// so floors and walls lying exactly on the prism's faces stay.
const PLANE_EPS: f64 = 1e-4;
/// Tolerance for internal diagonals separating convex pieces of a concave
/// profile so triangles lying along an internal diagonal are still clipped.
const DIAG_EPS: f64 = 1e-7;
/// Inward nudge for lining ray casts so rays never graze coplanar floors/jambs.
const NUDGE_M: f64 = 1e-3;
/// Corners bending by less than this many degrees share a smooth lining normal.
const SMOOTH_DEG: f64 = 30.0;
/// Collision subdivision per cell side.
const QUARTERS: i32 = 4;

/// A validated `cut_profile` step resolved into world metres.
pub(super) struct ProfileCut {
    origin: DVec3,
    /// Unit world vector along profile `+s` (local +X).
    e_s: DVec3,
    /// Unit world vector along passage `+d` (local +Z).
    e_d: DVec3,
    d0: f64,
    d1: f64,
    /// Simple CCW polygon in `(s, h)` metres.
    profile: Vec<DVec2>,
    paint: u16,
}

impl ProfileCut {
    #[inline]
    fn to_local(&self, p: DVec3) -> DVec3 {
        let rel = p - self.origin;
        DVec3::new(rel.dot(self.e_s), rel.y, rel.dot(self.e_d))
    }
    #[inline]
    fn to_world(&self, s: f64, h: f64, d: f64) -> DVec3 {
        self.origin + self.e_s * s + DVec3::Y * h + self.e_d * d
    }
    #[inline]
    fn dir_to_world(&self, v: DVec3) -> DVec3 {
        self.e_s * v.x + DVec3::Y * v.y + self.e_d * v.z
    }
    fn local_bounds(&self) -> (DVec3, DVec3) {
        let mut s_min = f64::INFINITY;
        let mut s_max = f64::NEG_INFINITY;
        let mut h_min = f64::INFINITY;
        let mut h_max = f64::NEG_INFINITY;
        for &p in &self.profile {
            s_min = s_min.min(p.x);
            s_max = s_max.max(p.x);
            h_min = h_min.min(p.y);
            h_max = h_max.max(p.y);
        }
        (
            DVec3::new(s_min, h_min, self.d0),
            DVec3::new(s_max, h_max, self.d1),
        )
    }
    fn world_bounds(&self) -> (DVec3, DVec3) {
        let (lmin, lmax) = self.local_bounds();
        let mut wmin = DVec3::splat(f64::INFINITY);
        let mut wmax = DVec3::splat(f64::NEG_INFINITY);
        for &s in &[lmin.x, lmax.x] {
            for &h in &[lmin.y, lmax.y] {
                for &d in &[lmin.z, lmax.z] {
                    let p = self.to_world(s, h, d);
                    wmin = wmin.min(p);
                    wmax = wmax.max(p);
                }
            }
        }
        (wmin, wmax)
    }
    fn contains_local_strict(&self, p: DVec3) -> bool {
        if p.z <= self.d0 + 1e-7 || p.z >= self.d1 - 1e-7 {
            return false;
        }
        point_in_poly_strict(DVec2::new(p.x, p.y), &self.profile, 1e-7)
    }
}

impl Builder<'_> {
    pub(super) fn cut_profile(
        &mut self,
        at: [f64; 3],
        yaw: f32,
        through: [f64; 2],
        profile: &[[f64; 2]],
        paint: &str,
        pose: Pose,
    ) -> Result<(), String> {
        if !yaw.is_finite() {
            return Err("cut_profile: yaw must be a finite number of degrees".into());
        }
        let limit = LIMIT as f64;
        if !through
            .iter()
            .all(|v| v.is_finite() && (-limit..=limit).contains(v))
        {
            return Err("cut_profile: through must be two finite numbers in range".into());
        }
        if through[0] >= through[1] {
            return Err("cut_profile: through needs d0 < d1".into());
        }
        if through[1] - through[0] > MAX_THROUGH {
            return Err(format!(
                "cut_profile: through length must be at most {MAX_THROUGH} cells"
            ));
        }
        let slot = *self
            .slots
            .get(paint)
            .ok_or_else(|| format!("unknown paint {paint}"))?;
        if !(MIN_POINTS..=MAX_POINTS).contains(&profile.len()) {
            return Err(format!(
                "cut_profile: profile needs {MIN_POINTS} to {MAX_POINTS} points"
            ));
        }
        self.charge(profile.len())?;
        let world_at = pose.point_f64(at)?;
        let mut pts: Vec<DVec2> = Vec::with_capacity(profile.len());
        for (i, &[s, h]) in profile.iter().enumerate() {
            if !(s.is_finite() && h.is_finite() && s.abs() <= limit && h.abs() <= limit) {
                return Err(format!("cut_profile: profile point {i} is out of range"));
            }
            let p = DVec2::new(s, h);
            if pts.last().is_none_or(|prev| prev.distance(p) > 1e-9) {
                pts.push(p);
            }
        }
        while pts.len() > 1 && pts.first().unwrap().distance(*pts.last().unwrap()) <= 1e-9 {
            pts.pop();
        }
        if pts.len() < MIN_POINTS {
            return Err("cut_profile: profile encloses no area".into());
        }
        let area2 = signed_area2(&pts);
        if area2.abs() <= 1e-9 {
            return Err("cut_profile: profile encloses no area".into());
        }
        if !is_simple_polygon(&pts) {
            return Err("cut_profile: profile crosses or touches itself".into());
        }
        if area2 < 0.0 {
            pts.reverse();
        }
        let unit = self.plan.unit as f64;
        let profile_m: Vec<DVec2> = pts.into_iter().map(|p| p * unit).collect();
        let origin = DVec3::new(world_at[0], world_at[1], world_at[2]) * unit;
        let angle = (pose.turn as f64 * 90.0 + yaw as f64).to_radians();
        let (sin, cos) = angle.sin_cos();
        // Matches Pose::turn and Marker::angle() (Quat::from_rotation_y).
        let e_s = DVec3::new(cos, 0.0, -sin);
        let e_d = DVec3::new(sin, 0.0, cos);
        self.profile_cuts.push(ProfileCut {
            origin,
            e_s,
            e_d,
            d0: through[0] * unit,
            d1: through[1] * unit,
            profile: profile_m,
            paint: slot,
        });
        Ok(())
    }
}

/// Apply all collected `cut_profile` steps to the built level in plan order.
pub(super) fn apply(
    level: &mut Level,
    cuts: &[ProfileCut],
    unit: f32,
    colors: &[[f32; 3]],
) -> Result<(), String> {
    for cut in cuts {
        apply_one(level, cut, unit, colors)?;
    }
    if level.mesh.len() / 3 > MAX_TRIANGLES {
        return Err("level face budget exceeded".into());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 2D polygon geometry helpers
// ---------------------------------------------------------------------------

fn signed_area2(pts: &[DVec2]) -> f64 {
    let Some(&o) = pts.first() else { return 0.0 };
    (1..pts.len().saturating_sub(1))
        .map(|i| (pts[i] - o).perp_dot(pts[i + 1] - o))
        .sum()
}

fn point_on_segment(p: DVec2, a: DVec2, b: DVec2, eps: f64) -> bool {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 <= 1e-24 {
        return p.distance(a) <= eps;
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t) <= eps
}

fn segments_intersect(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
    let eps = 1e-9;
    let (ax0, ax1) = (a.x.min(b.x) - eps, a.x.max(b.x) + eps);
    let (ay0, ay1) = (a.y.min(b.y) - eps, a.y.max(b.y) + eps);
    let (cx0, cx1) = (c.x.min(d.x), c.x.max(d.x));
    let (cy0, cy1) = (c.y.min(d.y), c.y.max(d.y));
    if ax1 < cx0 || cx1 < ax0 || ay1 < cy0 || cy1 < ay0 {
        return false;
    }
    if point_on_segment(a, c, d, eps)
        || point_on_segment(b, c, d, eps)
        || point_on_segment(c, a, b, eps)
        || point_on_segment(d, a, b, eps)
    {
        return true;
    }
    let o1 = (b - a).perp_dot(c - a);
    let o2 = (b - a).perp_dot(d - a);
    let o3 = (d - c).perp_dot(a - c);
    let o4 = (d - c).perp_dot(b - c);
    (o1 * o2 < 0.0) && (o3 * o4 < 0.0)
}

fn is_simple_polygon(pts: &[DVec2]) -> bool {
    let n = pts.len();
    if n < 3 {
        return false;
    }
    // Check adjacent edges do not fold back 180 degrees onto each other.
    for i in 0..n {
        let a = pts[(i + n - 1) % n];
        let b = pts[i];
        let c = pts[(i + 1) % n];
        let u = (b - a).normalize_or_zero();
        let v = (c - b).normalize_or_zero();
        if u.perp_dot(v).abs() <= 1e-9 && u.dot(v) < 0.0 {
            return false;
        }
    }
    // Check all non-adjacent edge pairs.
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        for j in (i + 2)..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            let c = pts[j];
            let d = pts[(j + 1) % n];
            if segments_intersect(a, b, c, d) {
                return false;
            }
        }
    }
    true
}

/// Ray-casting point-in-polygon test, excluding points within `margin` of any
/// polygon edge.
fn point_in_poly_strict(p: DVec2, poly: &[DVec2], margin: f64) -> bool {
    let n = poly.len();
    let mut inside = false;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        if point_on_segment(p, a, b, margin) {
            return false;
        }
        if (a.y > p.y) != (b.y > p.y) {
            let x_cross = a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y);
            if p.x < x_cross {
                inside = !inside;
            }
        }
    }
    inside
}

// ---------------------------------------------------------------------------
// Convex decomposition (ear clipping + greedy Hertel-Mehlhorn merging)
// ---------------------------------------------------------------------------

/// One edge of a convex piece: start point and whether the edge lies on the
/// outer boundary of the original profile (vs. an internal diagonal).
#[derive(Clone, Copy)]
struct PolyEdge {
    a: DVec2,
    is_outer: bool,
}

fn remove_collinear(poly: &[DVec2]) -> Vec<DVec2> {
    let mut cur = poly.to_vec();
    loop {
        let n = cur.len();
        if n <= 3 {
            break;
        }
        let mut next = Vec::with_capacity(n);
        for i in 0..n {
            let prev = cur[(i + n - 1) % n];
            let p = cur[i];
            let succ = cur[(i + 1) % n];
            let u = p - prev;
            let v = succ - p;
            let scale = u.length() * v.length();
            if u.perp_dot(v).abs() <= 1e-12 * scale && u.dot(v) > 0.0 {
                continue;
            }
            next.push(p);
        }
        if next.len() == n || next.len() < 3 {
            break;
        }
        cur = next;
    }
    cur
}

fn is_convex_ccw(pts: &[DVec2]) -> bool {
    let n = pts.len();
    if n < 3 {
        return false;
    }
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let c = pts[(i + 2) % n];
        if (b - a).perp_dot(c - b) < -1e-12 {
            return false;
        }
    }
    true
}

fn point_in_tri_2d(p: DVec2, a: DVec2, b: DVec2, c: DVec2) -> bool {
    let c1 = (b - a).perp_dot(p - a);
    let c2 = (c - b).perp_dot(p - b);
    let c3 = (a - c).perp_dot(p - c);
    c1 >= -1e-12 && c2 >= -1e-12 && c3 >= -1e-12
}

/// Decompose a simple CCW 2D polygon into convex pieces, tracking which edges
/// are original outer boundary edges vs. internal diagonals.
fn decompose_convex(profile: &[DVec2]) -> Vec<Vec<PolyEdge>> {
    let pts = remove_collinear(profile);
    if is_convex_ccw(&pts) {
        return vec![
            pts.into_iter()
                .map(|a| PolyEdge { a, is_outer: true })
                .collect(),
        ];
    }
    // Ear clipping in f64; track whether each edge along the working loop is
    // still an original outer edge.
    let mut ring: Vec<(DVec2, bool)> = pts.into_iter().map(|p| (p, true)).collect();
    let mut pieces: Vec<Vec<PolyEdge>> = vec![];
    while ring.len() > 3 {
        let m = ring.len();
        let mut best: Option<(usize, f64)> = None;
        for i in 0..m {
            let ip = (i + m - 1) % m;
            let inx = (i + 1) % m;
            let a = ring[ip].0;
            let b = ring[i].0;
            let c = ring[inx].0;
            let cross = (b - a).perp_dot(c - b);
            if cross <= 1e-12 {
                continue;
            }
            let blocked = (0..m).any(|k| {
                if k == ip || k == i || k == inx {
                    return false;
                }
                let p = ring[k].0;
                if p.distance_squared(a) <= 1e-18
                    || p.distance_squared(b) <= 1e-18
                    || p.distance_squared(c) <= 1e-18
                {
                    return false;
                }
                point_in_tri_2d(p, a, b, c)
            });
            if !blocked && best.is_none_or(|(_, sc)| cross > sc) {
                best = Some((i, cross));
            }
        }
        // Fallback for nearly collinear corners.
        let i = best.map(|(idx, _)| idx).unwrap_or_else(|| {
            (0..m)
                .max_by(|&u, &v| {
                    let cu = (ring[u].0 - ring[(u + m - 1) % m].0)
                        .perp_dot(ring[(u + 1) % m].0 - ring[u].0);
                    let cv = (ring[v].0 - ring[(v + m - 1) % m].0)
                        .perp_dot(ring[(v + 1) % m].0 - ring[v].0);
                    cu.total_cmp(&cv)
                })
                .unwrap()
        });
        let ip = (i + m - 1) % m;
        let inx = (i + 1) % m;
        let a = ring[ip].0;
        let b = ring[i].0;
        let c = ring[inx].0;
        if (b - a).perp_dot(c - b) > 1e-15 {
            pieces.push(vec![
                PolyEdge {
                    a,
                    is_outer: ring[ip].1,
                },
                PolyEdge {
                    a: b,
                    is_outer: ring[i].1,
                },
                PolyEdge {
                    a: c,
                    is_outer: false,
                },
            ]);
        }
        // Edge ip -> inx becomes an internal diagonal in the remaining ring.
        ring[ip].1 = false;
        ring.remove(i);
    }
    if ring.len() == 3 {
        let (a, b, c) = (ring[0].0, ring[1].0, ring[2].0);
        if (b - a).perp_dot(c - b) > 1e-15 {
            pieces.push(vec![
                PolyEdge {
                    a,
                    is_outer: ring[0].1,
                },
                PolyEdge {
                    a: b,
                    is_outer: ring[1].1,
                },
                PolyEdge {
                    a: c,
                    is_outer: ring[2].1,
                },
            ]);
        }
    }
    // Greedily merge pairs sharing an internal diagonal when the union stays convex.
    let mut merged = true;
    while merged {
        merged = false;
        'outer: for i in 0..pieces.len() {
            for j in (i + 1)..pieces.len() {
                if let Some(combined) = try_merge_convex(&pieces[i], &pieces[j]) {
                    pieces[i] = combined;
                    pieces.remove(j);
                    merged = true;
                    break 'outer;
                }
            }
        }
    }
    pieces
}

fn try_merge_convex(a: &[PolyEdge], b: &[PolyEdge]) -> Option<Vec<PolyEdge>> {
    let na = a.len();
    let nb = b.len();
    for ia in 0..na {
        if a[ia].is_outer {
            continue;
        }
        let a0 = a[ia].a;
        let a1 = a[(ia + 1) % na].a;
        for ib in 0..nb {
            if b[ib].is_outer {
                continue;
            }
            let b0 = b[ib].a;
            let b1 = b[(ib + 1) % nb].a;
            if a0.distance_squared(b1) > 1e-16 || a1.distance_squared(b0) > 1e-16 {
                continue;
            }
            // Splice b's edges after b1 into a in place of edge ia.
            let mut out = Vec::with_capacity(na + nb - 2);
            for k in 1..na {
                out.push(a[(ia + k) % na]);
            }
            for k in 1..nb {
                out.push(b[(ib + k) % nb]);
            }
            let pts: Vec<DVec2> = out.iter().map(|e| e.a).collect();
            if is_convex_ccw(&pts) {
                return Some(out);
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Step 1: Plane-clipping subtraction of convex prisms
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct WorldPlane {
    normal: DVec3,
    c: f64,
    /// Signed distance threshold: points with `dot(n, p) - c >= eps_outside`
    /// count as outside this face plane.
    eps_outside: f64,
}

struct ConvexPrism {
    planes: Vec<WorldPlane>,
}

impl ConvexPrism {
    fn from_piece(piece: &[PolyEdge], cut: &ProfileCut) -> Self {
        let mut planes = Vec::with_capacity(piece.len() + 2);
        let n = piece.len();
        for i in 0..n {
            let a = piece[i].a;
            let b = piece[(i + 1) % n].a;
            let d = b - a;
            let Some(u) = d.try_normalize() else {
                continue;
            };
            // CCW polygon: outward normal is right of edge (du.y, -du.x).
            let n_local = DVec3::new(u.y, -u.x, 0.0);
            let normal = cut.dir_to_world(n_local).normalize();
            let p_world = cut.to_world(a.x, a.y, 0.0);
            planes.push(WorldPlane {
                normal,
                c: normal.dot(p_world),
                eps_outside: if piece[i].is_outer {
                    -PLANE_EPS
                } else {
                    DIAG_EPS
                },
            });
        }
        // Front cap (d = d0): outward normal is -e_d.
        let n_front = -cut.e_d;
        let p_front = cut.to_world(0.0, 0.0, cut.d0);
        planes.push(WorldPlane {
            normal: n_front,
            c: n_front.dot(p_front),
            eps_outside: -PLANE_EPS,
        });
        // Back cap (d = d1): outward normal is +e_d.
        let n_back = cut.e_d;
        let p_back = cut.to_world(0.0, 0.0, cut.d1);
        planes.push(WorldPlane {
            normal: n_back,
            c: n_back.dot(p_back),
            eps_outside: -PLANE_EPS,
        });
        Self { planes }
    }
}

#[derive(Clone, Copy)]
struct ClipVert {
    pos: DVec3,
    color: [f32; 3],
    uv: [f32; 2],
    normal: [f32; 3],
}

impl ClipVert {
    fn lerp(a: Self, b: Self, t: f64, with_normals: bool) -> Self {
        let tf = t as f32;
        let lerp3 = |u: [f32; 3], v: [f32; 3]| [0, 1, 2].map(|i| u[i] + (v[i] - u[i]) * tf);
        let normal = if with_normals {
            let n = Vec3::from(lerp3(a.normal, b.normal));
            n.try_normalize().map(|v| v.to_array()).unwrap_or(a.normal)
        } else {
            [0.0; 3]
        };
        Self {
            pos: a.pos.lerp(b.pos, t),
            color: lerp3(a.color, b.color),
            uv: [
                a.uv[0] + (b.uv[0] - a.uv[0]) * tf,
                a.uv[1] + (b.uv[1] - a.uv[1]) * tf,
            ],
            normal,
        }
    }
}

fn push_dedup(poly: &mut Vec<ClipVert>, v: ClipVert) {
    if poly
        .last()
        .is_none_or(|prev| prev.pos.distance_squared(v.pos) > 1e-14)
    {
        poly.push(v);
    }
}

fn close_poly(poly: &mut Vec<ClipVert>) -> bool {
    while poly.len() > 1
        && poly
            .first()
            .unwrap()
            .pos
            .distance_squared(poly.last().unwrap().pos)
            <= 1e-14
    {
        poly.pop();
    }
    if poly.len() < 3 {
        return false;
    }
    let p0 = poly[0].pos;
    let mut area2 = 0.0;
    for i in 1..(poly.len() - 1) {
        area2 += (poly[i].pos - p0).cross(poly[i + 1].pos - p0).length();
    }
    area2 > 1e-11
}

/// Split a convex polygon against one plane: returns `(outside, inside)`.
fn split_poly_plane(
    poly: &[ClipVert],
    plane: &WorldPlane,
    with_normals: bool,
) -> (Option<Vec<ClipVert>>, Option<Vec<ClipVert>>) {
    let mut all_out = true;
    let mut all_in = true;
    let mut dists = Vec::with_capacity(poly.len());
    for v in poly {
        let d = plane.normal.dot(v.pos) - plane.c;
        let out = d >= plane.eps_outside;
        all_out &= out;
        all_in &= !out;
        dists.push((d, out));
    }
    if all_out {
        return (Some(poly.to_vec()), None);
    }
    if all_in {
        return (None, Some(poly.to_vec()));
    }
    let n = poly.len();
    let mut out_poly = Vec::with_capacity(n + 1);
    let mut in_poly = Vec::with_capacity(n + 1);
    for i in 0..n {
        let j = (i + 1) % n;
        let (va, vb) = (poly[i], poly[j]);
        let (da, a_out) = dists[i];
        let (db, b_out) = dists[j];
        if a_out {
            push_dedup(&mut out_poly, va);
        } else {
            push_dedup(&mut in_poly, va);
        }
        if a_out != b_out {
            let denom = db - da;
            let t = if denom.abs() > 1e-18 {
                (-da / denom).clamp(0.0, 1.0)
            } else {
                0.5
            };
            let mid = ClipVert::lerp(va, vb, t, with_normals);
            push_dedup(&mut out_poly, mid);
            push_dedup(&mut in_poly, mid);
        }
    }
    let out_res = close_poly(&mut out_poly).then_some(out_poly);
    let in_res = close_poly(&mut in_poly).then_some(in_poly);
    (out_res, in_res)
}

/// Subtract one convex prism from a single convex polygon, appending kept
/// outside polygons to `kept`.
fn subtract_prism(
    poly: Vec<ClipVert>,
    prism: &ConvexPrism,
    with_normals: bool,
    kept: &mut Vec<Vec<ClipVert>>,
) {
    let mut inside = poly;
    for plane in &prism.planes {
        let (out_part, in_part) = split_poly_plane(&inside, plane, with_normals);
        if let Some(o) = out_part {
            kept.push(o);
        }
        match in_part {
            Some(i) => inside = i,
            None => return,
        }
    }
    // Whatever remains is strictly inside all planes of the prism and is dropped.
}

// ---------------------------------------------------------------------------
// Step 2: Ray-casting along +d and emitting lining quads
// ---------------------------------------------------------------------------

struct RayTri {
    a: DVec3,
    b: DVec3,
    c: DVec3,
    s_min: f64,
    s_max: f64,
    h_min: f64,
    h_max: f64,
    normal: DVec3,
    plane_c: f64,
    entering: bool,
    project_plane: bool,
}

impl RayTri {
    fn new(a: DVec3, b: DVec3, c: DVec3, d0: f64, d1: f64) -> Option<Self> {
        let d_min = a.z.min(b.z).min(c.z);
        let d_max = a.z.max(b.z).max(c.z);
        if d_max < d0 - PLANE_EPS || d_min > d1 + PLANE_EPS {
            return None;
        }
        let normal = (b - a).cross(c - a);
        let n_len = normal.length();
        if n_len <= 1e-12 || normal.z.abs() <= 1e-9 * n_len {
            // Nearly parallel to the d axis (floor, ceiling or grazing side).
            return None;
        }
        let s_min = a.x.min(b.x).min(c.x);
        let s_max = a.x.max(b.x).max(c.x);
        let h_min = a.y.min(b.y).min(c.y);
        let h_max = a.y.max(b.y).max(c.y);
        let plane_c = normal.dot(a);
        let entering = normal.z < 0.0;
        let project_plane = normal.z.abs() > 0.05 * n_len;
        Some(Self {
            a,
            b,
            c,
            s_min,
            s_max,
            h_min,
            h_max,
            normal,
            plane_c,
            entering,
            project_plane,
        })
    }

    /// Intersect the `+d` line at `nudged = (s, h)` with this triangle,
    /// returning `(d_nudged, d_at_exact, enter, exact_margin)` if hit.
    fn hit(&self, nudged: DVec2, exact: DVec2, d0: f64, d1: f64) -> Option<(f64, f64, bool, f64)> {
        if nudged.x < self.s_min - 1e-7
            || nudged.x > self.s_max + 1e-7
            || nudged.y < self.h_min - 1e-7
            || nudged.y > self.h_max + 1e-7
        {
            return None;
        }
        let a2 = DVec2::new(self.a.x, self.a.y);
        let b2 = DVec2::new(self.b.x, self.b.y);
        let c2 = DVec2::new(self.c.x, self.c.y);
        let denom = (b2 - a2).perp_dot(c2 - a2);
        if denom.abs() <= 1e-16 {
            return None;
        }
        let inv = 1.0 / denom;
        let u = (nudged - a2).perp_dot(c2 - a2) * inv;
        let v = (b2 - a2).perp_dot(nudged - a2) * inv;
        let w = 1.0 - u - v;
        if u < -1e-7 || v < -1e-7 || w < -1e-7 {
            return None;
        }
        let d_nudged = w * self.a.z + u * self.b.z + v * self.c.z;
        if d_nudged < d0 - PLANE_EPS || d_nudged > d1 + PLANE_EPS {
            return None;
        }
        // Project d onto the hit triangle's exact plane at the un-nudged profile
        // point so lining ends meet slanted and curved wall faces without a 1 mm gap.
        let d_exact = if self.project_plane {
            let proj =
                (self.plane_c - self.normal.x * exact.x - self.normal.y * exact.y) / self.normal.z;
            if (proj - d_nudged).abs() <= 0.02 {
                proj.clamp(d0, d1)
            } else {
                d_nudged.clamp(d0, d1)
            }
        } else {
            d_nudged.clamp(d0, d1)
        };
        // Prefer the facet containing the un-nudged point when deduplicating shared edges.
        let ue = (exact - a2).perp_dot(c2 - a2) * inv;
        let ve = (b2 - a2).perp_dot(exact - a2) * inv;
        let we = 1.0 - ue - ve;
        let margin = ue.min(ve).min(we);
        Some((d_nudged, d_exact, self.entering, margin))
    }
}

fn resample_profile(profile: &[DVec2]) -> Vec<DVec2> {
    let n = profile.len();
    let mut out = Vec::with_capacity(n * 2);
    for i in 0..n {
        let a = profile[i];
        let b = profile[(i + 1) % n];
        let len = a.distance(b);
        let sub = (len / MAX_EDGE_M).ceil().max(1.0) as usize;
        for k in 0..sub {
            out.push(a.lerp(b, k as f64 / sub as f64));
        }
    }
    out
}

fn inside_any_solid(p: DVec3, solids: &[&Collider]) -> bool {
    solids.iter().any(|b| {
        p.x >= b.min[0] as f64
            && p.x <= b.max[0] as f64
            && p.y >= b.min[1] as f64
            && p.y <= b.max[1] as f64
            && p.z >= b.min[2] as f64
            && p.z <= b.max[2] as f64
    })
}

fn solid_stretches(
    nudged: DVec2,
    exact: DVec2,
    cut: &ProfileCut,
    ray_tris: &[RayTri],
    near_solids: &[&Collider],
) -> Vec<(f64, f64)> {
    let mut raw: Vec<(f64, f64, bool, f64)> = vec![];
    for tri in ray_tris {
        if let Some(h) = tri.hit(nudged, exact, cut.d0, cut.d1) {
            raw.push(h);
        }
    }
    raw.sort_by(|x, y| x.0.total_cmp(&y.0));

    // Merge duplicate same-facing hits (shared edges/vertices between triangles).
    let mut dedup: Vec<(f64, f64, bool, f64)> = Vec::with_capacity(raw.len());
    for h in raw {
        if let Some(last) = dedup.last_mut()
            && last.2 == h.2
            && (h.0 - last.0).abs() <= 5e-4
        {
            if h.3 > last.3 {
                *last = h;
            }
            continue;
        }
        dedup.push(h);
    }

    // Cancel opposite-facing hits at the exact same d (abutting faces).
    let mut hits: Vec<(f64, bool)> = Vec::with_capacity(dedup.len());
    let mut idx = 0;
    while idx < dedup.len() {
        if idx + 1 < dedup.len()
            && dedup[idx].2 != dedup[idx + 1].2
            && (dedup[idx + 1].1 - dedup[idx].1).abs() <= PLANE_EPS
        {
            idx += 2;
            continue;
        }
        hits.push((dedup[idx].1, dedup[idx].2));
        idx += 1;
    }

    if hits.is_empty() {
        let mid = cut.to_world(nudged.x, nudged.y, 0.5 * (cut.d0 + cut.d1));
        return if inside_any_solid(mid, near_solids) {
            vec![(cut.d0, cut.d1)]
        } else {
            vec![]
        };
    }

    let mut stretches = vec![];
    // If the first hit is leaving solid, we started inside at d0.
    let mut inside = !hits[0].1;
    let mut start = cut.d0;
    for (d, enter) in hits {
        if enter {
            if !inside {
                inside = true;
                start = d;
            }
        } else if inside {
            if d - start > PLANE_EPS {
                stretches.push((start, d));
            }
            inside = false;
        }
    }
    if inside && cut.d1 - start > PLANE_EPS {
        stretches.push((start, cut.d1));
    }
    stretches
}

/// Pair matching solid stretches of an edge's two endpoints so trapezoids
/// connect across slanted and curved walls without overlapping.
fn match_stretches(sa: &[(f64, f64)], sb: &[(f64, f64)]) -> Vec<((f64, f64), (f64, f64))> {
    if sa.is_empty() || sb.is_empty() {
        return vec![];
    }
    if sa.len() == sb.len()
        && sa
            .iter()
            .zip(sb)
            .all(|(&(a0, a1), &(b0, b1))| a0.max(b0) < a1.min(b1))
    {
        return sa.iter().copied().zip(sb.iter().copied()).collect();
    }
    // General case: match overlapping stretches, splitting a stretch only if
    // it overlaps multiple stretches on the opposite endpoint.
    let mut out = vec![];
    for &(a0, a1) in sa {
        let hits: Vec<(f64, f64)> = sb
            .iter()
            .copied()
            .filter(|&(b0, b1)| a0.max(b0) < a1.min(b1))
            .collect();
        match hits.as_slice() {
            [] => {}
            &[b] => {
                // Check whether b also overlaps multiple stretches in sa.
                let rev: usize = sa
                    .iter()
                    .filter(|&&(x0, x1)| x0.max(b.0) < x1.min(b.1))
                    .count();
                if rev == 1 {
                    out.push(((a0, a1), b));
                } else {
                    out.push(((a0, a1), (b.0.max(a0), b.1.min(a1))));
                }
            }
            many => {
                for &b in many {
                    out.push(((a0.max(b.0), a1.min(b.1)), b));
                }
            }
        }
    }
    out
}

struct LiningTri {
    pos: [Vec3; 3],
    uv: [[f32; 2]; 3],
    normal: [[f32; 3]; 3],
}

fn build_lining(
    cut: &ProfileCut,
    ray_tris: &[RayTri],
    near_solids: &[&Collider],
) -> (Vec<LiningTri>, bool) {
    let pts = resample_profile(&cut.profile);
    let m = pts.len();
    let mut arc = Vec::with_capacity(m + 1);
    arc.push(0.0);
    let mut edge_n = Vec::with_capacity(m);
    for i in 0..m {
        let a = pts[i];
        let b = pts[(i + 1) % m];
        let d = b - a;
        let len = d.length();
        arc.push(arc[i] + len);
        let u = d / len.max(1e-12);
        // CCW profile: inward normal is left of edge (-u.y, u.x).
        edge_n.push(DVec2::new(-u.y, u.x));
    }

    let cos_smooth = SMOOTH_DEG.to_radians().cos();
    let mut n_in = Vec::with_capacity(m);
    let mut n_out = Vec::with_capacity(m);
    let mut nudged = Vec::with_capacity(m);
    for i in 0..m {
        let prev = (i + m - 1) % m;
        let np = edge_n[prev];
        let nn = edge_n[i];
        if np.dot(nn) > cos_smooth {
            let avg = (np + nn).try_normalize().unwrap_or(nn);
            n_in.push(avg);
            n_out.push(avg);
        } else {
            n_in.push(np);
            n_out.push(nn);
        }
        let bis = (np + nn).try_normalize().unwrap_or(nn);
        let mut step = (NUDGE_M / bis.dot(nn).max(0.5)).min(2.0 * NUDGE_M);
        let mut q = pts[i] + bis * step;
        for _ in 0..8 {
            if point_in_poly_strict(q, &cut.profile, 1e-9) {
                break;
            }
            step *= 0.5;
            q = pts[i] + bis * step;
        }
        nudged.push(q);
    }

    let stretches: Vec<Vec<(f64, f64)>> = (0..m)
        .map(|i| solid_stretches(nudged[i], pts[i], cut, ray_tris, near_solids))
        .collect();

    let mut tris = vec![];
    let mut has_smooth = false;
    let to_world_norm = |n2: DVec2| -> [f32; 3] {
        cut.dir_to_world(DVec3::new(n2.x, n2.y, 0.0))
            .normalize()
            .as_vec3()
            .to_array()
    };

    for i in 0..m {
        let next = (i + 1) % m;
        let pairs = match_stretches(&stretches[i], &stretches[next]);
        if pairs.is_empty() {
            continue;
        }
        let pa = pts[i];
        let pb = pts[next];
        let va = arc[i] as f32;
        let vb = arc[i + 1] as f32;
        let na = to_world_norm(n_out[i]);
        let nb = to_world_norm(n_in[next]);
        let n_flat = to_world_norm(edge_n[i]);
        let edge_smooth = (Vec3::from(na) - Vec3::from(n_flat)).length() > 1e-4
            || (Vec3::from(nb) - Vec3::from(n_flat)).length() > 1e-4;

        for ((a0, a1), (b0, b1)) in pairs {
            if a1 - a0 <= PLANE_EPS && b1 - b0 <= PLANE_EPS {
                continue;
            }
            let p_a0 = cut.to_world(pa.x, pa.y, a0).as_vec3();
            let p_a1 = cut.to_world(pa.x, pa.y, a1).as_vec3();
            let p_b0 = cut.to_world(pb.x, pb.y, b0).as_vec3();
            let p_b1 = cut.to_world(pb.x, pb.y, b1).as_vec3();
            let uv_a0 = [a0 as f32, va];
            let uv_a1 = [a1 as f32, va];
            let uv_b0 = [b0 as f32, vb];
            let uv_b1 = [b1 as f32, vb];

            for (pos, uv, normal) in [
                ([p_a0, p_a1, p_b1], [uv_a0, uv_a1, uv_b1], [na, na, nb]),
                ([p_a0, p_b1, p_b0], [uv_a0, uv_b1, uv_b0], [na, nb, nb]),
            ] {
                let face = (pos[1] - pos[0]).cross(pos[2] - pos[0]);
                if face.try_normalize().is_some() && face.length() > 1e-9 {
                    has_smooth |= edge_smooth;
                    tris.push(LiningTri { pos, uv, normal });
                }
            }
        }
    }
    (tris, has_smooth)
}

// ---------------------------------------------------------------------------
// Step 3: Quarter-cell collision splitting & greedy merging
// ---------------------------------------------------------------------------

fn boxes_overlap(b: &Collider, lo: DVec3, hi: DVec3) -> bool {
    (b.max[0] as f64) > lo.x
        && (b.min[0] as f64) < hi.x
        && (b.max[1] as f64) > lo.y
        && (b.min[1] as f64) < hi.y
        && (b.max[2] as f64) > lo.z
        && (b.min[2] as f64) < hi.z
}

fn is_grid_aligned(v: f64, q: f64) -> bool {
    let k = (v / q).round();
    (v - k * q).abs() <= 1e-4 * q
}

/// Partition an arbitrary (non-grid-aligned) box along quarter-cell ticks,
/// drop sub-boxes whose centre lies inside the prism, and greedily merge back.
fn split_unaligned_box(
    bmin: [f64; 3],
    bmax: [f64; 3],
    q: f64,
    cut: &ProfileCut,
    out: &mut Vec<Collider>,
) {
    let ticks = |lo: f64, hi: f64| -> Vec<f64> {
        let mut ts = vec![lo];
        let mut k = (lo / q).floor() as i64 + 1;
        while (k as f64) * q < hi - 1e-5 * q {
            let v = k as f64 * q;
            if v > lo + 1e-5 * q {
                ts.push(v);
            }
            k += 1;
        }
        ts.push(hi);
        ts
    };
    let xs = ticks(bmin[0], bmax[0]);
    let ys = ticks(bmin[1], bmax[1]);
    let zs = ticks(bmin[2], bmax[2]);
    let nx = xs.len() - 1;
    let ny = ys.len() - 1;
    let nz = zs.len() - 1;
    let mut solid = vec![false; nx * ny * nz];
    for iy in 0..ny {
        let cy = 0.5 * (ys[iy] + ys[iy + 1]);
        for iz in 0..nz {
            let cz = 0.5 * (zs[iz] + zs[iz + 1]);
            for ix in 0..nx {
                let cx = 0.5 * (xs[ix] + xs[ix + 1]);
                let local = cut.to_local(DVec3::new(cx, cy, cz));
                if !cut.contains_local_strict(local) {
                    solid[(iy * nz + iz) * nx + ix] = true;
                }
            }
        }
    }
    // Greedy 3D box merge within this box's non-uniform grid.
    let mut used = vec![false; nx * ny * nz];
    let idx = |ix: usize, iy: usize, iz: usize| (iy * nz + iz) * nx + ix;
    for iy in 0..ny {
        for iz in 0..nz {
            for ix in 0..nx {
                if !solid[idx(ix, iy, iz)] || used[idx(ix, iy, iz)] {
                    continue;
                }
                let mut x1 = ix + 1;
                while x1 < nx && solid[idx(x1, iy, iz)] && !used[idx(x1, iy, iz)] {
                    x1 += 1;
                }
                let mut z1 = iz + 1;
                while z1 < nz && (ix..x1).all(|x| solid[idx(x, iy, z1)] && !used[idx(x, iy, z1)]) {
                    z1 += 1;
                }
                let mut y1 = iy + 1;
                while y1 < ny
                    && (iz..z1)
                        .all(|z| (ix..x1).all(|x| solid[idx(x, y1, z)] && !used[idx(x, y1, z)]))
                {
                    y1 += 1;
                }
                for y in iy..y1 {
                    for z in iz..z1 {
                        for x in ix..x1 {
                            used[idx(x, y, z)] = true;
                        }
                    }
                }
                out.push(Collider {
                    min: [xs[ix] as f32, ys[iy] as f32, zs[iz] as f32],
                    max: [xs[x1] as f32, ys[y1] as f32, zs[z1] as f32],
                });
            }
        }
    }
}

pub(super) fn clip_all_solids(solids: &mut Vec<Collider>, cuts: &[ProfileCut], unit: f32) {
    for cut in cuts {
        clip_solids(solids, cut, unit, false);
    }
}

/// Only the slabs strictly outside a profile's bounding prism can hide a view.
/// The quarter cells at its edge are an approximation for walking.
pub(super) fn clip_walls(walls: &mut Vec<Collider>, cuts: &[ProfileCut], unit: f32) {
    for cut in cuts {
        clip_solids(walls, cut, unit, true);
    }
}

fn clip_solids(solids: &mut Vec<Collider>, cut: &ProfileCut, unit: f32, walls: bool) {
    let (wmin, wmax) = cut.world_bounds();
    let pad = DVec3::splat(1e-4);
    let (pmin, pmax) = (wmin - pad, wmax + pad);
    let q = unit as f64 / QUARTERS as f64;

    let mut kept: Vec<Collider> = Vec::with_capacity(solids.len());
    let mut grid_layers: BTreeMap<i32, Vec<(i32, i32)>> = BTreeMap::new();

    for &b in solids.iter() {
        if !boxes_overlap(&b, pmin, pmax) {
            kept.push(b);
            continue;
        }
        let bmin = b.min.map(|v| v as f64);
        let bmax = b.max.map(|v| v as f64);
        // Carve off up to 6 outer slabs outside the prism's snapped AABB so
        // large walls/floors only subdivide near the opening.
        let p_lo = [pmin.x, pmin.y, pmin.z];
        let p_hi = [pmax.x, pmax.y, pmax.z];
        let cut_lo: [f64; 3] = std::array::from_fn(|i| ((p_lo[i] / q).floor() * q).max(bmin[i]));
        let cut_hi: [f64; 3] = std::array::from_fn(|i| ((p_hi[i] / q).ceil() * q).min(bmax[i]));
        if (0..3).any(|i| cut_lo[i] >= cut_hi[i] - 1e-6 * q) {
            kept.push(b);
            continue;
        }
        let mut push_slab = |lo: [f64; 3], hi: [f64; 3]| {
            if (0..3).all(|i| hi[i] - lo[i] > 1e-6 * q) {
                kept.push(Collider {
                    min: lo.map(|v| v as f32),
                    max: hi.map(|v| v as f32),
                });
            }
        };
        if bmin[0] < cut_lo[0] {
            push_slab(bmin, [cut_lo[0], bmax[1], bmax[2]]);
        }
        if cut_hi[0] < bmax[0] {
            push_slab([cut_hi[0], bmin[1], bmin[2]], bmax);
        }
        if bmin[1] < cut_lo[1] {
            push_slab(
                [cut_lo[0], bmin[1], bmin[2]],
                [cut_hi[0], cut_lo[1], bmax[2]],
            );
        }
        if cut_hi[1] < bmax[1] {
            push_slab(
                [cut_lo[0], cut_hi[1], bmin[2]],
                [cut_hi[0], bmax[1], bmax[2]],
            );
        }
        if bmin[2] < cut_lo[2] {
            push_slab(
                [cut_lo[0], cut_lo[1], bmin[2]],
                [cut_hi[0], cut_hi[1], cut_lo[2]],
            );
        }
        if cut_hi[2] < bmax[2] {
            push_slab(
                [cut_lo[0], cut_lo[1], cut_hi[2]],
                [cut_hi[0], cut_hi[1], bmax[2]],
            );
        }

        if walls { continue; }
        let aligned = cut_lo.iter().chain(&cut_hi).all(|&v| is_grid_aligned(v, q));
        if aligned {
            let ix0 = (cut_lo[0] / q).round() as i32;
            let ix1 = (cut_hi[0] / q).round() as i32;
            let iy0 = (cut_lo[1] / q).round() as i32;
            let iy1 = (cut_hi[1] / q).round() as i32;
            let iz0 = (cut_lo[2] / q).round() as i32;
            let iz1 = (cut_hi[2] / q).round() as i32;
            for iy in iy0..iy1 {
                let cy = (iy as f64 + 0.5) * q;
                let layer = grid_layers.entry(iy).or_default();
                for iz in iz0..iz1 {
                    let cz = (iz as f64 + 0.5) * q;
                    for ix in ix0..ix1 {
                        let cx = (ix as f64 + 0.5) * q;
                        let local = cut.to_local(DVec3::new(cx, cy, cz));
                        if !cut.contains_local_strict(local) {
                            layer.push((iz, ix));
                        }
                    }
                }
            }
        } else {
            split_unaligned_box(cut_lo, cut_hi, q, cut, &mut kept);
        }
    }

    if !grid_layers.is_empty() {
        kept.extend(super::mesh::boxes(grid_layers, q as f32, q as f32));
    }
    *solids = kept;
}

// ---------------------------------------------------------------------------
// Orchestrate one cut on a Level
// ---------------------------------------------------------------------------

fn apply_one(
    level: &mut Level,
    cut: &ProfileCut,
    unit: f32,
    colors: &[[f32; 3]],
) -> Result<(), String> {
    let (wmin, wmax) = cut.world_bounds();
    let pad = DVec3::splat(1e-3);
    let (pmin, pmax) = (wmin - pad, wmax + pad);
    let (lmin, lmax) = cut.local_bounds();
    let (lmin_pad, lmax_pad) = (lmin - pad, lmax + pad);

    let pieces = decompose_convex(&cut.profile);
    let prisms: Vec<ConvexPrism> = pieces
        .iter()
        .map(|p| ConvexPrism::from_piece(p, cut))
        .collect();

    let with_normals = !level.normals.is_empty();
    let tri_count = level.mesh.len() / 3;
    let mut new_mesh = Vec::with_capacity(level.mesh.len());
    let mut new_uv = Vec::with_capacity(level.uv.len());
    let mut new_paint = Vec::with_capacity(level.paint.len());
    let mut new_normals = if with_normals {
        Vec::with_capacity(level.normals.len())
    } else {
        vec![]
    };
    let mut ray_tris: Vec<RayTri> = vec![];
    let mut polys: Vec<Vec<ClipVert>> = vec![];
    let mut next_polys: Vec<Vec<ClipVert>> = vec![];

    for t in 0..tri_count {
        let base = t * 3;
        let v0 = level.mesh[base];
        let v1 = level.mesh[base + 1];
        let v2 = level.mesh[base + 2];
        let p0 = DVec3::new(v0[0] as f64, v0[1] as f64, v0[2] as f64);
        let p1 = DVec3::new(v1[0] as f64, v1[1] as f64, v1[2] as f64);
        let p2 = DVec3::new(v2[0] as f64, v2[1] as f64, v2[2] as f64);
        let tmin = p0.min(p1).min(p2);
        let tmax = p0.max(p1).max(p2);
        let overlaps_world = tmax.x >= pmin.x
            && tmin.x <= pmax.x
            && tmax.y >= pmin.y
            && tmin.y <= pmax.y
            && tmax.z >= pmin.z
            && tmin.z <= pmax.z;

        let mut keep_untouched = !overlaps_world;
        if overlaps_world {
            let l0 = cut.to_local(p0);
            let l1 = cut.to_local(p1);
            let l2 = cut.to_local(p2);
            let ltmin = l0.min(l1).min(l2);
            let ltmax = l0.max(l1).max(l2);
            if ltmax.x < lmin_pad.x
                || ltmin.x > lmax_pad.x
                || ltmax.y < lmin_pad.y
                || ltmin.y > lmax_pad.y
                || ltmax.z < lmin_pad.z
                || ltmin.z > lmax_pad.z
            {
                keep_untouched = true;
            } else if let Some(rt) = RayTri::new(l0, l1, l2, cut.d0, cut.d1) {
                ray_tris.push(rt);
            }
        }

        let paint = level.paint[t];
        if keep_untouched {
            if new_paint.len() >= MAX_TRIANGLES {
                return Err("level face budget exceeded".into());
            }
            new_mesh.extend_from_slice(&level.mesh[base..base + 3]);
            new_uv.extend_from_slice(&level.uv[base..base + 3]);
            if with_normals {
                new_normals.extend_from_slice(&level.normals[base..base + 3]);
            }
            new_paint.push(paint);
            continue;
        }

        // Clip candidate triangle against every convex prism piece in turn.
        let tri_verts = [0, 1, 2].map(|k| {
            let m = level.mesh[base + k];
            ClipVert {
                pos: DVec3::new(m[0] as f64, m[1] as f64, m[2] as f64),
                color: [m[3], m[4], m[5]],
                uv: level.uv[base + k],
                normal: if with_normals {
                    level.normals[base + k]
                } else {
                    [0.0; 3]
                },
            }
        });
        polys.clear();
        polys.push(tri_verts.to_vec());
        for prism in &prisms {
            next_polys.clear();
            for poly in polys.drain(..) {
                subtract_prism(poly, prism, with_normals, &mut next_polys);
            }
            std::mem::swap(&mut polys, &mut next_polys);
            if polys.is_empty() {
                break;
            }
        }
        // Fan-triangulate the kept convex pieces.
        for poly in &polys {
            let a = poly[0];
            for k in 1..(poly.len() - 1) {
                let b = poly[k];
                let c = poly[k + 1];
                let fa = a.pos.as_vec3();
                let fb = b.pos.as_vec3();
                let fc = c.pos.as_vec3();
                let face = (fb - fa).cross(fc - fa);
                if face.try_normalize().is_none() || face.length() <= 1e-9 {
                    continue;
                }
                if new_paint.len() >= MAX_TRIANGLES {
                    return Err("level face budget exceeded".into());
                }
                for v in [a, b, c] {
                    let p = v.pos.as_vec3();
                    new_mesh.push([p.x, p.y, p.z, v.color[0], v.color[1], v.color[2]]);
                    new_uv.push(v.uv);
                    if with_normals {
                        new_normals.push(v.normal);
                    }
                }
                new_paint.push(paint);
            }
        }
    }

    // Step 2: build lining from the original pre-clip mesh & solids.
    let near_solids: Vec<&Collider> = level
        .solids
        .iter()
        .filter(|b| boxes_overlap(b, pmin, pmax))
        .collect();
    let (lining, has_smooth) = build_lining(cut, &ray_tris, &near_solids);

    if !lining.is_empty() {
        let mut emit_normals = with_normals;
        if !emit_normals && has_smooth {
            new_normals.reserve(new_mesh.len() + lining.len() * 3);
            for tri in new_mesh.as_chunks::<3>().0 {
                let [a, b, c] = tri.map(|v| Vec3::from_slice(&v));
                let face = (b - a)
                    .cross(c - a)
                    .try_normalize()
                    .unwrap_or(Vec3::Y)
                    .to_array();
                new_normals.extend([face; 3]);
            }
            emit_normals = true;
        }
        let [r, g, b] = colors[cut.paint as usize];
        for lt in lining {
            if new_paint.len() >= MAX_TRIANGLES {
                return Err("level face budget exceeded".into());
            }
            for k in 0..3 {
                let p = lt.pos[k];
                new_mesh.push([p.x, p.y, p.z, r, g, b]);
                new_uv.push(lt.uv[k]);
                if emit_normals {
                    new_normals.push(lt.normal[k]);
                }
            }
            new_paint.push(cut.paint);
        }
    }

    level.mesh = new_mesh;
    level.uv = new_uv;
    level.paint = new_paint;
    level.normals = new_normals;

    // Step 3: split and merge affected collision boxes.
    clip_solids(&mut level.solids, cut, unit, false);
    Ok(())
}
