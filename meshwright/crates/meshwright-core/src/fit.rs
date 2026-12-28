//! Slice 9b: surface queries (`face_point`, `surface_at`), part seating (`seat`),
//! opening fitting (`flush`), and helical strap wraps (`wrap`).

use std::collections::VecDeque;
use std::f64::consts::PI;

use crate::curves::{DetailLevel, ShadingMode};
use crate::math::{
    triangle_triangle_dist_sq, Aabb, Color, Direction, Mat3, RigidTransform, Vec3,
};
use crate::material::MaterialSpec;
use crate::scene::{
    validate_finite, validate_non_negative_finite, validate_positive_finite, ChipRole, Group,
    Part, PartGameMeta, PartKind, Primitive, SceneNode, Triangle,
};
use crate::uv::box_project_tri;

/// A point on a shape's surface paired with its unit outward surface normal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfacePoint {
    pub point: Vec3,
    pub normal: Vec3,
}

/// Target specification for `seat`.
#[derive(Debug, Clone, Copy)]
pub enum SeatTarget {
    /// Named face (`front`, `back`, `left`, `right`, `top`/`up`, `bottom`/`down`) and `(u, v)` in `[0, 1]^2`.
    Face { face: Direction, uv: (f64, f64) },
    /// Point in world space and optional ray direction (defaults to aiming toward target's bounds centre).
    PointRay { point: Vec3, along: Option<Vec3> },
}

/// Collect all world-space triangles and combined AABB of a `Part` or `Group`.
pub(crate) fn collect_part_triangles(part: &Part) -> (Vec<Triangle>, Aabb, bool) {
    let label = part.name.as_deref().unwrap_or_else(|| part.kind.prefix());
    let pm = part.build_mesh(label.to_string(), label.to_string());
    let bounds = pm.bounds;
    let is_smooth = pm.is_smooth;
    (pm.triangles, bounds, is_smooth)
}

pub(crate) fn collect_group_triangles(group: &Group) -> (Vec<Triangle>, Aabb, bool) {
    let mut tris = Vec::new();
    let mut any_smooth = false;
    fn visit(node: &SceneNode, out: &mut Vec<Triangle>, any_smooth: &mut bool) {
        match node {
            SceneNode::Part(p) => {
                let label = p.name.as_deref().unwrap_or_else(|| p.kind.prefix());
                let pm = p.build_mesh(label.to_string(), label.to_string());
                *any_smooth |= pm.is_smooth;
                out.extend(pm.triangles);
            }
            SceneNode::Group(g) => {
                for ch in &g.children {
                    visit(ch, out, any_smooth);
                }
            }
            SceneNode::Socket(_) | SceneNode::Skeleton(_) | SceneNode::Collider(_) => {}
        }
    }
    for ch in &group.children {
        visit(ch, &mut tris, &mut any_smooth);
    }
    let bounds = triangles_aabb(&tris);
    (tris, bounds, any_smooth)
}

pub(crate) fn triangles_aabb(tris: &[Triangle]) -> Aabb {
    let mut min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut max = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for t in tris {
        for &v in &t.v {
            min.x = min.x.min(v.x);
            min.y = min.y.min(v.y);
            min.z = min.z.min(v.z);
            max.x = max.x.max(v.x);
            max.y = max.y.max(v.y);
            max.z = max.z.max(v.z);
        }
    }
    if !min.x.is_finite() {
        Aabb {
            min: Vec3::ZERO,
            max: Vec3::ZERO,
        }
    } else {
        Aabb { min, max }
    }
}

/// Möller–Trumbore ray-triangle intersection.
/// Returns `Some((t, b1, b2))` with `t >= t_min` and barycentric coords `(1-b1-b2, b1, b2)`.
#[inline]
pub(crate) fn ray_triangle_hit(
    orig: Vec3,
    dir: Vec3,
    v: [Vec3; 3],
    t_min: f64,
) -> Option<(f64, f64, f64)> {
    let e1 = v[1].sub(v[0]);
    let e2 = v[2].sub(v[0]);
    let h = dir.cross(e2);
    let a = e1.dot(h);
    if a.abs() < 1e-12 {
        return None;
    }
    let f = 1.0 / a;
    let s = orig.sub(v[0]);
    let u = f * s.dot(h);
    if !(-1e-7..=1.0 + 1e-7).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v_b = f * dir.dot(q);
    if v_b < -1e-7 || u + v_b > 1.0 + 1e-7 {
        return None;
    }
    let t = f * e2.dot(q);
    if t >= t_min {
        Some((t, u.clamp(0.0, 1.0), v_b.clamp(0.0, 1.0)))
    } else {
        None
    }
}

/// Closest point on triangle `[a, b, c]` to `p` (Ericson, Real-Time Collision Detection).
fn closest_point_on_triangle(p: Vec3, tri: [Vec3; 3]) -> (Vec3, [f64; 3]) {
    let a = tri[0];
    let b = tri[1];
    let c = tri[2];
    let ab = b.sub(a);
    let ac = c.sub(a);
    let ap = p.sub(a);
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = p.sub(b);
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a.add(ab.scale(v)), [1.0 - v, v, 0.0]);
    }
    let cp = p.sub(c);
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a.add(ac.scale(w)), [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b.add(c.sub(b).scale(w)), [0.0, 1.0 - w, w]);
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let u = 1.0 - v - w;
    (a.add(ab.scale(v)).add(ac.scale(w)), [u, v, w])
}

/// Face local basis `(u_axis, v_axis, normal)` and `(u_origin, v_origin, u_span, v_span)` on `bounds`.
fn face_basis(face: Direction, bounds: Aabb) -> (Vec3, Vec3, Vec3, Vec3, f64, f64) {
    let (w, h, d) = bounds.size();
    let min = bounds.min;
    let max = bounds.max;
    match face {
        Direction::Front => (
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(min.x, min.y, max.z),
            w,
            h,
        ),
        Direction::Back => (
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::new(max.x, min.y, min.z),
            w,
            h,
        ),
        Direction::Left => (
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(max.x, min.y, max.z),
            d,
            h,
        ),
        Direction::Right => (
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(min.x, min.y, min.z),
            d,
            h,
        ),
        Direction::Up => (
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(min.x, max.y, min.z),
            w,
            d,
        ),
        Direction::Down => (
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::new(min.x, min.y, max.z),
            w,
            d,
        ),
    }
}

/// Parse a face name accepting both direction words (`up`, `down`, `front`, `back`, `left`, `right`)
/// and anchor face words (`top`, `bottom`).
pub fn parse_face_direction(raw: &str) -> Result<Direction, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "top" | "up" => Ok(Direction::Up),
        "bottom" | "down" => Ok(Direction::Down),
        "front" => Ok(Direction::Front),
        "back" => Ok(Direction::Back),
        "left" => Ok(Direction::Left),
        "right" => Ok(Direction::Right),
        _ => Err(format!(
            "face: unknown face {raw:?}; expected 'front', 'back', 'left', 'right', 'top', or 'bottom'"
        )),
    }
}

fn eval_tri_normal(tri: &Triangle, bary: [f64; 3], is_smooth: bool, prefer_dir: Vec3) -> Vec3 {
    let mut n = if is_smooth {
        let raw = tri.v_normals[0]
            .scale(bary[0])
            .add(tri.v_normals[1].scale(bary[1]))
            .add(tri.v_normals[2].scale(bary[2]));
        if raw.length_sq() > 1e-12 {
            raw.normalize()
        } else {
            tri.normal
        }
    } else {
        tri.normal
    };
    if n.dot(prefer_dir) < 0.0 {
        n = n.scale(-1.0);
    }
    n
}

/// Evaluate exact surface point and outward normal on `tris` for a named face and `(u, v)` in `[0, 1]^2`.
pub fn triangles_face_point(
    tris: &[Triangle],
    bounds: Aabb,
    is_smooth: bool,
    face: Direction,
    uv: (f64, f64),
) -> Result<SurfacePoint, String> {
    validate_finite("uv[0]", uv.0)?;
    validate_finite("uv[1]", uv.1)?;
    if !(-1e-9..=1.0 + 1e-9).contains(&uv.0) || !(-1e-9..=1.0 + 1e-9).contains(&uv.1) {
        return Err(format!(
            "uv: got ({}, {}); both coordinates must be between 0.0 and 1.0",
            uv.0, uv.1
        ));
    }
    if tris.is_empty() {
        return Err("face_point: target shape has no geometry".to_string());
    }
    let u = uv.0.clamp(0.0, 1.0);
    let v = uv.1.clamp(0.0, 1.0);
    let (u_ax, v_ax, face_n, origin_corner, u_span, v_span) = face_basis(face, bounds);
    let probe_on_face = origin_corner
        .add(u_ax.scale(u * u_span))
        .add(v_ax.scale(v * v_span));

    let (sx, sy, sz) = bounds.size();
    let diag = (sx * sx + sy * sy + sz * sz).sqrt().max(0.1);
    let ray_orig = probe_on_face.add(face_n.scale(diag + 0.1));
    let ray_dir = face_n.scale(-1.0);

    let mut best_hit: Option<(f64, Vec3, Vec3)> = None;
    for tri in tris {
        if let Some((t, b1, b2)) = ray_triangle_hit(ray_orig, ray_dir, tri.v, 0.0) {
            let is_better = match best_hit {
                None => true,
                Some((bt, _, _)) => t < bt - 1e-9,
            };
            if is_better {
                let b0 = (1.0 - b1 - b2).max(0.0);
                let hit_p = ray_orig.add(ray_dir.scale(t));
                let hit_n = eval_tri_normal(tri, [b0, b1, b2], is_smooth, face_n);
                best_hit = Some((t, hit_p, hit_n));
            }
        }
    }

    if let Some((_, point, normal)) = best_hit {
        return Ok(SurfacePoint { point, normal });
    }

    // Fallback when (u, v) falls just outside a curved/tapered silhouette: closest point on a
    // front-facing triangle (or nearest triangle overall).
    let mut best_front: Option<(f64, Vec3, Vec3)> = None;
    let mut best_any: Option<(f64, Vec3, Vec3)> = None;
    for tri in tris {
        let (cp, bary) = closest_point_on_triangle(probe_on_face, tri.v);
        let d2 = cp.sub(probe_on_face).length_sq();
        let n = eval_tri_normal(tri, bary, is_smooth, face_n);
        if tri.normal.dot(face_n) > 0.05 {
            if best_front.is_none_or(|(bd, _, _)| d2 < bd) {
                best_front = Some((d2, cp, n));
            }
        }
        if best_any.is_none_or(|(bd, _, _)| d2 < bd) {
            best_any = Some((d2, cp, n));
        }
    }
    let (_, point, normal) = best_front
        .or(best_any)
        .ok_or_else(|| "face_point: could not locate surface point on target".to_string())?;
    Ok(SurfacePoint { point, normal })
}

pub fn part_face_point(
    part: &Part,
    face: Direction,
    uv: (f64, f64),
) -> Result<SurfacePoint, String> {
    let (tris, bounds, is_smooth) = collect_part_triangles(part);
    triangles_face_point(&tris, bounds, is_smooth, face, uv)
}

pub fn group_face_point(
    group: &Group,
    face: Direction,
    uv: (f64, f64),
) -> Result<SurfacePoint, String> {
    let (tris, bounds, is_smooth) = collect_group_triangles(group);
    triangles_face_point(&tris, bounds, is_smooth, face, uv)
}

/// Resolve a `SeatTarget` to a `SurfacePoint` on `target_tris`.
fn resolve_seat_surface(
    target_tris: &[Triangle],
    target_bounds: Aabb,
    target_smooth: bool,
    target: SeatTarget,
) -> Result<SurfacePoint, String> {
    match target {
        SeatTarget::Face { face, uv } => {
            triangles_face_point(target_tris, target_bounds, target_smooth, face, uv)
        }
        SeatTarget::PointRay { point, along } => {
            if target_tris.is_empty() {
                return Err("seat: target shape has no geometry".to_string());
            }
            let dir = match along {
                Some(d) => {
                    let l = d.length();
                    if l <= 1e-12 {
                        return Err("along: direction vector must be non-zero".to_string());
                    }
                    d.scale(1.0 / l)
                }
                None => {
                    let to_c = target_bounds.center().sub(point);
                    if to_c.length() > 1e-9 {
                        to_c.normalize()
                    } else {
                        Vec3::new(0.0, -1.0, 0.0)
                    }
                }
            };
            let prefer_out = dir.scale(-1.0);
            let mut best_hit: Option<(f64, Vec3, Vec3)> = None;
            for tri in target_tris {
                if let Some((t, b1, b2)) = ray_triangle_hit(point, dir, tri.v, 0.0) {
                    if best_hit.is_none_or(|(bt, _, _)| t < bt - 1e-9) {
                        let b0 = (1.0 - b1 - b2).max(0.0);
                        let p = point.add(dir.scale(t));
                        let n = eval_tri_normal(tri, [b0, b1, b2], target_smooth, prefer_out);
                        best_hit = Some((t, p, n));
                    }
                }
            }
            if let Some((_, pt, n)) = best_hit {
                return Ok(SurfacePoint {
                    point: pt,
                    normal: n,
                });
            }
            // Closest point fallback when `point` is already on/near the target surface.
            let mut best: Option<(f64, Vec3, Vec3)> = None;
            for tri in target_tris {
                let (cp, bary) = closest_point_on_triangle(point, tri.v);
                let d2 = cp.sub(point).length_sq();
                if best.is_none_or(|(bd, _, _)| d2 < bd) {
                    let n = eval_tri_normal(tri, bary, target_smooth, prefer_out);
                    best = Some((d2, cp, n));
                }
            }
            let (_, pt, n) = best
                .ok_or_else(|| "seat: could not find surface contact on target".to_string())?;
            Ok(SurfacePoint {
                point: pt,
                normal: n,
            })
        }
    }
}

/// Shortest-arc orthonormal rotation matrix mapping unit vector `from` to unit vector `to`.
fn rotation_aligning(from: Vec3, to: Vec3) -> Mat3 {
    let f = from.normalize();
    let t = to.normalize();
    let dot = f.dot(t).clamp(-1.0, 1.0);
    if dot > 1.0 - 1e-10 {
        return Mat3::IDENTITY;
    }
    if dot < -1.0 + 1e-10 {
        // 180-degree flip about a deterministic perpendicular axis
        let perp = if f.x.abs() < 0.9 {
            Vec3::new(1.0, 0.0, 0.0)
        } else {
            Vec3::new(0.0, 0.0, 1.0)
        };
        let axis = f.cross(perp).normalize();
        return Mat3::from_axis_angle_deg(axis, 180.0);
    }
    let axis = f.cross(t).normalize();
    let angle_deg = dot.acos().to_degrees();
    Mat3::from_axis_angle_deg(axis, angle_deg)
}

/// Exact minimum triangle-to-triangle distance between `child_tris` shifted by `shift` and `target_tris`.
fn shifted_mesh_distance(
    child_tris: &[Triangle],
    shift: Vec3,
    target_tris: &[Triangle],
    target_boxes: &[Aabb],
    target_bounds: Aabb,
) -> f64 {
    let mut best_sq = f64::INFINITY;
    for ct in child_tris {
        let cv = [
            ct.v[0].add(shift),
            ct.v[1].add(shift),
            ct.v[2].add(shift),
        ];
        let cb = Aabb::from_points(&cv);
        if cb.distance_sq_to(target_bounds) >= best_sq {
            continue;
        }
        for (tt, tb) in target_tris.iter().zip(target_boxes.iter()) {
            if cb.distance_sq_to(*tb) >= best_sq {
                continue;
            }
            let d2 = triangle_triangle_dist_sq(cv, tt.v);
            if d2 < best_sq {
                best_sq = d2;
                if best_sq <= 1e-14 {
                    return 0.0;
                }
            }
        }
    }
    best_sq.sqrt()
}

/// Compute exact seating translation `delta` after rotating `child` so it touches `target` at
/// `surf` (within < 0.05 mm, zero floating and zero sinking) plus `clearance` along `surf.normal`.
fn compute_seat_translation(
    child_tris: &[Triangle],
    child_bounds: Aabb,
    target_tris: &[Triangle],
    target_bounds: Aabb,
    surf: SurfacePoint,
    clearance: f64,
) -> Vec3 {
    let n = surf.normal.normalize();
    let c0 = child_bounds.center();

    // Align child's center onto `surf.point` in the plane perpendicular to `n`.
    let diff = surf.point.sub(c0);
    let delta_perp = diff.sub(n.scale(diff.dot(n)));

    // Minimum projection of child vertices onto `n` (resting on tangent plane at `surf.point`).
    let mut min_proj = f64::INFINITY;
    let mut max_proj = f64::NEG_INFINITY;
    for tri in child_tris {
        for &v in &tri.v {
            let p = v.dot(n);
            min_proj = min_proj.min(p);
            max_proj = max_proj.max(p);
        }
    }
    let child_h = (max_proj - min_proj).max(1e-4);
    let base_shift_n = surf.point.dot(n) - min_proj;
    let init_delta = delta_perp.add(n.scale(base_shift_n));

    let target_boxes: Vec<Aabb> = target_tris
        .iter()
        .map(|t| Aabb::from_points(&t.v))
        .collect();

    let d_init = shifted_mesh_distance(
        child_tris,
        init_delta,
        target_tris,
        &target_boxes,
        target_bounds,
    );

    // Refine along `n` so curved/bumpy surfaces (e.g., displaced stone or convex cylinders)
    // achieve true zero-penetration, zero-gap surface contact before applying `clearance`.
    let refine_n = if d_init > 5e-5 {
        // Child's lowest vertex sits slightly above target (e.g. convex base on curved cylinder):
        // search inward along -n for first contact.
        let max_in = (d_init + child_h * 0.5).min(child_h);
        let mut lo = -max_in;
        let mut hi = 0.0_f64;
        // Verify lo actually touches/overlaps; if not, keep 0.0
        let d_lo = shifted_mesh_distance(
            child_tris,
            init_delta.add(n.scale(lo)),
            target_tris,
            &target_boxes,
            target_bounds,
        );
        if d_lo <= 1e-6 {
            for _ in 0..18 {
                let mid = 0.5 * (lo + hi);
                let dm = shifted_mesh_distance(
                    child_tris,
                    init_delta.add(n.scale(mid)),
                    target_tris,
                    &target_boxes,
                    target_bounds,
                );
                if dm <= 5e-5 {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            lo
        } else {
            0.0
        }
    } else {
        // Already touching at tangent plane; check if a bump on a displaced target pokes above
        // the tangent plane inside child's footprint and lift just enough to clear without floating.
        let eps_lift = 2e-4;
        let d_eps = shifted_mesh_distance(
            child_tris,
            init_delta.add(n.scale(eps_lift)),
            target_tris,
            &target_boxes,
            target_bounds,
        );
        if d_eps > 1e-6 {
            // Barely lifting separates them -> zero penetration already!
            0.0
        } else {
            // Find smallest upward lift `t > 0` where they separate, then back off by 0.02 mm to touch.
            let mut hi = eps_lift;
            while hi < child_h * 2.0 {
                let dh = shifted_mesh_distance(
                    child_tris,
                    init_delta.add(n.scale(hi)),
                    target_tris,
                    &target_boxes,
                    target_bounds,
                );
                if dh > 1e-5 {
                    break;
                }
                hi *= 2.0;
            }
            let mut lo = 0.0_f64;
            for _ in 0..18 {
                let mid = 0.5 * (lo + hi);
                let dm = shifted_mesh_distance(
                    child_tris,
                    init_delta.add(n.scale(mid)),
                    target_tris,
                    &target_boxes,
                    target_bounds,
                );
                if dm <= 1e-5 {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            lo
        }
    };

    init_delta.add(n.scale(refine_n + clearance))
}

/// Apply an arbitrary orthonormal rotation matrix `rot` around `pivot` to a `Part`.
pub(crate) fn rotate_part_matrix(part: &Part, rot: Mat3, pivot: Vec3) -> Part {
    if rot == Mat3::IDENTITY {
        return part.clone();
    }
    let mut out = part.clone();
    // Transform `p' = pivot + rot * (p - pivot)` composed on top of `part.transform`.
    let new_r = rot.mul_mat(part.transform.rot);
    let new_t = pivot.add(rot.mul_vec(part.transform.translation.sub(pivot)));
    out.transform = RigidTransform {
        rot: new_r,
        translation: new_t,
    };
    if let Some(ref j) = part.joint {
        let mut nj = j.clone();
        nj.pivot = pivot.add(rot.mul_vec(j.pivot.sub(pivot)));
        nj.axis = rot.mul_vec(j.axis).normalize();
        out.joint = Some(nj);
    }
    out
}

pub(crate) fn rotate_group_matrix(group: &Group, rot: Mat3, pivot: Vec3) -> Group {
    if rot == Mat3::IDENTITY {
        return group.clone();
    }
    let mut out = group.clone();
    out.children = group
        .children
        .iter()
        .map(|node| match node {
            SceneNode::Part(p) => SceneNode::Part(rotate_part_matrix(p, rot, pivot)),
            SceneNode::Group(g) => SceneNode::Group(rotate_group_matrix(g, rot, pivot)),
            SceneNode::Socket(s) => {
                let mut ns = s.clone();
                ns.position = pivot.add(rot.mul_vec(s.position.sub(pivot)));
                ns.facing = rot.mul_vec(s.facing).normalize();
                SceneNode::Socket(ns)
            }
            SceneNode::Skeleton(sk) => SceneNode::Skeleton(sk.clone()),
            SceneNode::Collider(c) => {
                let mut nc = c.clone();
                nc.shape = rotate_part_matrix(&c.shape, rot, pivot);
                SceneNode::Collider(nc)
            }
        })
        .collect();
    if let Some(ref j) = group.joint {
        let mut nj = j.clone();
        nj.pivot = pivot.add(rot.mul_vec(j.pivot.sub(pivot)));
        nj.axis = rot.mul_vec(j.axis).normalize();
        out.joint = Some(nj);
    }
    out
}

/// Seat a `Part` onto a target `Part` or `Group`.
#[allow(clippy::too_many_arguments)]
pub fn seat_part_on_triangles(
    child: &Part,
    target_tris: &[Triangle],
    target_bounds: Aabb,
    target_smooth: bool,
    target: SeatTarget,
    align_axis: Option<Direction>,
    clearance: f64,
    spin_deg: f64,
) -> Result<Part, String> {
    validate_finite("clearance", clearance)?;
    validate_finite("spin", spin_deg)?;
    let surf = resolve_seat_surface(target_tris, target_bounds, target_smooth, target)?;

    let mut rot = match align_axis {
        Some(ax) => rotation_aligning(ax.unit_vec(), surf.normal),
        None => Mat3::IDENTITY,
    };
    if spin_deg.abs() > 1e-9 {
        let spin_m = Mat3::from_axis_angle_deg(surf.normal, spin_deg);
        rot = spin_m.mul_mat(rot);
    }

    let c0 = child.bounds().center();
    let rotated = rotate_part_matrix(child, rot, c0);
    let (child_tris, child_bounds, _) = collect_part_triangles(&rotated);
    if child_tris.is_empty() {
        return Err("seat: child part has no geometry".to_string());
    }
    let delta = compute_seat_translation(
        &child_tris,
        child_bounds,
        target_tris,
        target_bounds,
        surf,
        clearance,
    );
    Ok(rotated.translate(delta))
}

/// Seat a `Group` onto a target `Part` or `Group`.
#[allow(clippy::too_many_arguments)]
pub fn seat_group_on_triangles(
    child: &Group,
    target_tris: &[Triangle],
    target_bounds: Aabb,
    target_smooth: bool,
    target: SeatTarget,
    align_axis: Option<Direction>,
    clearance: f64,
    spin_deg: f64,
) -> Result<Group, String> {
    validate_finite("clearance", clearance)?;
    validate_finite("spin", spin_deg)?;
    let surf = resolve_seat_surface(target_tris, target_bounds, target_smooth, target)?;

    let mut rot = match align_axis {
        Some(ax) => rotation_aligning(ax.unit_vec(), surf.normal),
        None => Mat3::IDENTITY,
    };
    if spin_deg.abs() > 1e-9 {
        let spin_m = Mat3::from_axis_angle_deg(surf.normal, spin_deg);
        rot = spin_m.mul_mat(rot);
    }

    let c0 = child.bounds().center();
    let rotated = rotate_group_matrix(child, rot, c0);
    let (child_tris, child_bounds, _) = collect_group_triangles(&rotated);
    if child_tris.is_empty() {
        return Err("seat: child group has no geometry".to_string());
    }
    let delta = compute_seat_translation(
        &child_tris,
        child_bounds,
        target_tris,
        target_bounds,
        surf,
        clearance,
    );
    Ok(rotated.translate(delta))
}

// =========================================================================
// Opening detection and `flush` fitting
// =========================================================================

#[derive(Debug, Clone, Copy)]
struct DetectedOpening {
    u_axis: Vec3,
    v_axis: Vec3,
    face_normal: Vec3,
    u0: f64,
    u1: f64,
    v0: f64,
    v1: f64,
    w_front: f64,
}

/// Detect an opening in `frame_tris` looking inward from `face` (default `Front`).
/// Refuses with a descriptive error when no framed opening is found (e.g. a solid block).
fn detect_opening_on_face(
    frame_tris: &[Triangle],
    frame_bounds: Aabb,
    face: Direction,
    label: &str,
) -> Result<DetectedOpening, String> {
    if frame_tris.is_empty() {
        return Err(format!("flush: target '{label}' has no geometry"));
    }
    let (u_axis, v_axis, face_n, _, _, _) = face_basis(face, frame_bounds);
    let mut u_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut v_min = f64::INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    let mut w_min = f64::INFINITY;
    let mut w_max = f64::NEG_INFINITY;

    for tri in frame_tris {
        for &p in &tri.v {
            let u = p.dot(u_axis);
            let v = p.dot(v_axis);
            let w = p.dot(face_n);
            u_min = u_min.min(u);
            u_max = u_max.max(u);
            v_min = v_min.min(v);
            v_max = v_max.max(v);
            w_min = w_min.min(w);
            w_max = w_max.max(w);
        }
    }
    let u_span = u_max - u_min;
    let v_span = v_max - v_min;
    let w_span = w_max - w_min;
    if u_span < 1e-4 || v_span < 1e-4 || w_span < 1e-4 {
        return Err(format!(
            "flush: no opening found in '{label}' (degenerate frame bounds)"
        ));
    }

    let ray_start_w = w_max + 0.05;
    let ray_dir = face_n.scale(-1.0);
    // A point is "open" if a ray from the front misses completely OR passes at least `depth_thresh`
    // past the front face (recessed carcass/cabinet/firebox opening).
    let depth_thresh = (w_span * 0.25).min(0.015).max(0.002);

    let tri_uv_boxes: Vec<(f64, f64, f64, f64)> = frame_tris
        .iter()
        .map(|tri| {
            let mut tu0 = f64::INFINITY;
            let mut tu1 = f64::NEG_INFINITY;
            let mut tv0 = f64::INFINITY;
            let mut tv1 = f64::NEG_INFINITY;
            for &p in &tri.v {
                let u = p.dot(u_axis);
                let v = p.dot(v_axis);
                tu0 = tu0.min(u);
                tu1 = tu1.max(u);
                tv0 = tv0.min(v);
                tv1 = tv1.max(v);
            }
            (tu0, tu1, tv0, tv1)
        })
        .collect();

    let is_open_at = |u: f64, v: f64| -> bool {
        let orig = u_axis
            .scale(u)
            .add(v_axis.scale(v))
            .add(face_n.scale(ray_start_w));
        let mut best_t = f64::INFINITY;
        for (ti, tri) in frame_tris.iter().enumerate() {
            let (tu0, tu1, tv0, tv1) = tri_uv_boxes[ti];
            if u < tu0 - 1e-6 || u > tu1 + 1e-6 || v < tv0 - 1e-6 || v > tv1 + 1e-6 {
                continue;
            }
            if let Some((t, _, _)) = ray_triangle_hit(orig, ray_dir, tri.v, 0.0) {
                if t < best_t {
                    best_t = t;
                }
            }
        }
        if !best_t.is_finite() {
            return true;
        }
        let hit_w = ray_start_w - best_t;
        hit_w < w_max - depth_thresh
    };

    const GRID: usize = 80;
    let mut open_grid = vec![false; GRID * GRID];
    for iv in 0..GRID {
        let v = v_min + ((iv as f64) + 0.5) / (GRID as f64) * v_span;
        for iu in 0..GRID {
            let u = u_min + ((iu as f64) + 0.5) / (GRID as f64) * u_span;
            open_grid[iv * GRID + iu] = is_open_at(u, v);
        }
    }

    // Connected components of open cells; require the opening to be framed on at least 3 sides
    // (either fully enclosed on all 4 sides, or a doorway open at the bottom only).
    let mut visited = vec![false; GRID * GRID];
    let mut best_comp: Option<(usize, usize, usize, usize, usize)> = None; // (count, iu0, iu1, iv0, iv1)
    let mut queue = VecDeque::new();

    for start in 0..(GRID * GRID) {
        if !open_grid[start] || visited[start] {
            continue;
        }
        visited[start] = true;
        queue.clear();
        queue.push_back(start);
        let mut cnt = 0_usize;
        let mut iu_min = GRID;
        let mut iu_max = 0_usize;
        let mut iv_min = GRID;
        let mut iv_max = 0_usize;
        let mut touches_left = false;
        let mut touches_right = false;
        let mut touches_top = false;
        let mut touches_bot = false;

        while let Some(idx) = queue.pop_front() {
            let iu = idx % GRID;
            let iv = idx / GRID;
            cnt += 1;
            iu_min = iu_min.min(iu);
            iu_max = iu_max.max(iu);
            iv_min = iv_min.min(iv);
            iv_max = iv_max.max(iv);
            if iu == 0 {
                touches_left = true;
            }
            if iu == GRID - 1 {
                touches_right = true;
            }
            if iv == 0 {
                touches_bot = true;
            }
            if iv == GRID - 1 {
                touches_top = true;
            }
            for (du, dv) in [(-1_isize, 0_isize), (1, 0), (0, -1), (0, 1)] {
                let nu = iu as isize + du;
                let nv = iv as isize + dv;
                if nu >= 0 && nu < GRID as isize && nv >= 0 && nv < GRID as isize {
                    let nidx = (nv as usize) * GRID + (nu as usize);
                    if open_grid[nidx] && !visited[nidx] {
                        visited[nidx] = true;
                        queue.push_back(nidx);
                    }
                }
            }
        }

        let open_sides = (touches_left as usize)
            + (touches_right as usize)
            + (touches_top as usize)
            + (touches_bot as usize);
        // Must be enclosed on at least 3 sides (e.g., 4-sided window/frame or 3-sided doorway).
        if open_sides > 1 || cnt < 8 {
            continue;
        }
        if best_comp.is_none_or(|(bc, _, _, _, _)| cnt > bc) {
            best_comp = Some((cnt, iu_min, iu_max, iv_min, iv_max));
        }
    }

    let Some((_, iu0, iu1, iv0, iv1)) = best_comp else {
        return Err(format!(
            "flush: no opening found in '{label}' on face '{face:?}'"
        ));
    };

    // Refine the 4 opening edges to sub-millimetre accuracy via bisection at the opening midline.
    let cell_u = u_span / (GRID as f64);
    let cell_v = v_span / (GRID as f64);
    let u_mid = u_min + 0.5 * ((iu0 + iu1) as f64 + 1.0) * cell_u;
    let v_mid = v_min + 0.5 * ((iv0 + iv1) as f64 + 1.0) * cell_v;

    let refine_edge = |in_val: f64, out_val: f64, is_u: bool| -> f64 {
        let mut a = in_val; // known open
        let mut b = out_val; // known solid or boundary
        for _ in 0..18 {
            let m = 0.5 * (a + b);
            let open = if is_u {
                is_open_at(m, v_mid)
            } else {
                is_open_at(u_mid, m)
            };
            if open {
                a = m;
            } else {
                b = m;
            }
        }
        0.5 * (a + b)
    };

    let u0 = if iu0 == 0 {
        u_min
    } else {
        refine_edge(
            u_min + (iu0 as f64 + 0.5) * cell_u,
            u_min + (iu0 as f64 - 0.5) * cell_u,
            true,
        )
    };
    let u1 = if iu1 == GRID - 1 {
        u_max
    } else {
        refine_edge(
            u_min + (iu1 as f64 + 0.5) * cell_u,
            u_min + (iu1 as f64 + 1.5) * cell_u,
            true,
        )
    };
    let v0 = if iv0 == 0 {
        v_min
    } else {
        refine_edge(
            v_min + (iv0 as f64 + 0.5) * cell_v,
            v_min + (iv0 as f64 - 0.5) * cell_v,
            false,
        )
    };
    let v1 = if iv1 == GRID - 1 {
        v_max
    } else {
        refine_edge(
            v_min + (iv1 as f64 + 0.5) * cell_v,
            v_min + (iv1 as f64 + 1.5) * cell_v,
            false,
        )
    };

    if (u1 - u0) < 1e-3 || (v1 - v0) < 1e-3 {
        return Err(format!(
            "flush: detected opening in '{label}' is too small ({:.4} x {:.4} m)",
            u1 - u0,
            v1 - v0
        ));
    }

    Ok(DetectedOpening {
        u_axis,
        v_axis,
        face_normal: face_n,
        u0,
        u1,
        v0,
        v1,
        w_front: w_max,
    })
}

/// Non-uniformly scale a `Part` along world orthonormal axes `(u_axis, v_axis, n_axis)` around its
/// bounds center, keeping box primitives clean when axis-aligned.
fn scale_part_along_frame(
    part: &Part,
    u_axis: Vec3,
    v_axis: Vec3,
    n_axis: Vec3,
    scale_u: f64,
    scale_v: f64,
    target_center_uv: Vec3,
    target_front_w: f64,
) -> Result<Part, String> {
    // Fast exact path for unrotated/axis-aligned plain Box primitives: update exact dimensions
    // so bevels, UVs, and future ops remain analytic!
    if part.deforms.is_empty() && part.transform.rot == Mat3::IDENTITY {
        if let Primitive::Box {
            width,
            height,
            depth,
            taper,
            bevel,
            round,
            wall,
            open,
        } = part.primitive
        {
            let sx = 1.0
                + (scale_u - 1.0) * u_axis.x.abs()
                + (scale_v - 1.0) * v_axis.x.abs();
            let sy = 1.0
                + (scale_u - 1.0) * u_axis.y.abs()
                + (scale_v - 1.0) * v_axis.y.abs();
            let sz = 1.0
                + (scale_u - 1.0) * u_axis.z.abs()
                + (scale_v - 1.0) * v_axis.z.abs();
            let nw = width * sx;
            let nh = height * sy;
            let nd = depth * sz;
            let mut out = part.clone();
            out.primitive = Primitive::Box {
                width: nw,
                height: nh,
                depth: nd,
                taper,
                bevel,
                round,
                wall,
                open,
            };
            let b = out.bounds();
            let cur_c = b.center();
            let du = target_center_uv.dot(u_axis) - cur_c.dot(u_axis);
            let dv = target_center_uv.dot(v_axis) - cur_c.dot(v_axis);
            let cur_front = [b.min, b.max]
                .iter()
                .map(|p| p.dot(n_axis))
                .fold(f64::NEG_INFINITY, f64::max);
            let dw = target_front_w - cur_front;
            let delta = u_axis.scale(du).add(v_axis.scale(dv)).add(n_axis.scale(dw));
            return Ok(out.translate(delta));
        }
    }

    // General path: bake base triangles, scale cleanly around center along (u_axis, v_axis),
    // recompute face/vertex normals and world-scale UVs, and translate flush.
    let label = part.name.as_deref().unwrap_or_else(|| part.kind.prefix());
    let pm = part.build_base_mesh_with_options(
        label.to_string(),
        String::new(),
        None,
        ShadingMode::Flat,
    );
    let c0 = pm.bounds.center();
    let xform_pt = |p: Vec3| -> Vec3 {
        let rel = p.sub(c0);
        let u = rel.dot(u_axis) * scale_u;
        let v = rel.dot(v_axis) * scale_v;
        let w = rel.dot(n_axis);
        c0.add(u_axis.scale(u)).add(v_axis.scale(v)).add(n_axis.scale(w))
    };

    let mut scaled_tris = Vec::with_capacity(pm.triangles.len());
    let mut cur_front = f64::NEG_INFINITY;
    for tri in &pm.triangles {
        let nv = [xform_pt(tri.v[0]), xform_pt(tri.v[1]), xform_pt(tri.v[2])];
        for &p in &nv {
            cur_front = cur_front.max(p.dot(n_axis));
        }
        let cross = nv[1].sub(nv[0]).cross(nv[2].sub(nv[0]));
        let len = cross.length();
        let nrm = if len > 1e-12 {
            cross.scale(1.0 / len)
        } else {
            tri.normal
        };
        let uv = box_project_tri(nv, nrm);
        scaled_tris.push(Triangle {
            v: nv,
            normal: nrm,
            v_normals: [nrm, nrm, nrm],
            color_idx: tri.color_idx,
            vertex_colors: tri.vertex_colors,
            uv,
            texture_idx: tri.texture_idx,
            chip_role: tri.chip_role,
        });
    }

    let du = target_center_uv.dot(u_axis) - c0.dot(u_axis);
    let dv = target_center_uv.dot(v_axis) - c0.dot(v_axis);
    let dw = target_front_w - cur_front;
    let delta = u_axis.scale(du).add(v_axis.scale(dv)).add(n_axis.scale(dw));
    for tri in &mut scaled_tris {
        for v in &mut tri.v {
            *v = v.add(delta);
        }
        tri.uv = box_project_tri(tri.v, tri.normal);
    }

    Ok(Part {
        name: part.name.clone(),
        kind: part.kind,
        primitive: Primitive::Baked {
            triangles: scaled_tris,
            colors: pm.colors,
            palette_colors: pm.palette_colors,
            textures: pm.textures,
            has_baked_smooth: pm.is_smooth,
            pinch_points: pm.pinch_points,
            curved_info: pm.curved_info,
        },
        color: part.color.clone(),
        transform: RigidTransform::IDENTITY,
        joint: part.joint.as_ref().map(|j| j.translate(delta)),
        texture: part.texture.clone(),
        material: part.material.clone(),
        baked_materials: part.baked_materials.clone(),
        baked_tri_materials: part.baked_tri_materials.clone(),
        from_copy_op: part.from_copy_op,
        is_mirrored_copy: part.is_mirrored_copy,
        deforms: Vec::new(),
        smooth_crease: part.smooth_crease,
        skin_binding: part.skin_binding.clone(),
        detail_tag: part.detail_tag,
        outline: part.outline,
        glow: part.glow.clone(),
        needs_general_unwrap: part.needs_general_unwrap,
        is_displaced: part.is_displaced,
        split_volume_ratio: part.split_volume_ratio,
        bake_source: part.bake_source.clone(),
        soft_covers: part.soft_covers.clone(),
        cover_shell: part.cover_shell.clone(),
        baked_meta: None,
        decals: part.decals.clone(),
        stains: part.stains.clone(),
        auto_far_budget: part.auto_far_budget,
        game: PartGameMeta::fresh(),
    })
}

/// Fit a `Part` flush (or inset by `inset`, with perimeter clearance `gap`) into an opening of `frame`.
#[allow(clippy::too_many_arguments)]
pub fn flush_part_in_triangles(
    part: &Part,
    frame_tris: &[Triangle],
    frame_bounds: Aabb,
    frame_label: &str,
    inset: f64,
    gap: f64,
    face: Direction,
) -> Result<Part, String> {
    validate_finite("inset", inset)?;
    validate_non_negative_finite("gap", gap)?;
    let opening = detect_opening_on_face(frame_tris, frame_bounds, face, frame_label)?;
    let target_u = (opening.u1 - opening.u0) - 2.0 * gap;
    let target_v = (opening.v1 - opening.v0) - 2.0 * gap;
    if target_u <= 1e-4 || target_v <= 1e-4 {
        return Err(format!(
            "flush: gap {gap} m leaves non-positive opening size ({target_u:.4} x {target_v:.4} m)"
        ));
    }

    let (ptris, _, _) = collect_part_triangles(part);
    if ptris.is_empty() {
        return Err("flush: part has no geometry".to_string());
    }
    let mut pu_min = f64::INFINITY;
    let mut pu_max = f64::NEG_INFINITY;
    let mut pv_min = f64::INFINITY;
    let mut pv_max = f64::NEG_INFINITY;
    for t in &ptris {
        for &v in &t.v {
            pu_min = pu_min.min(v.dot(opening.u_axis));
            pu_max = pu_max.max(v.dot(opening.u_axis));
            pv_min = pv_min.min(v.dot(opening.v_axis));
            pv_max = pv_max.max(v.dot(opening.v_axis));
        }
    }
    let cur_u = (pu_max - pu_min).max(1e-6);
    let cur_v = (pv_max - pv_min).max(1e-6);
    let scale_u = target_u / cur_u;
    let scale_v = target_v / cur_v;

    let target_center_uv = opening
        .u_axis
        .scale(0.5 * (opening.u0 + opening.u1))
        .add(opening.v_axis.scale(0.5 * (opening.v0 + opening.v1)));
    let target_front_w = opening.w_front - inset;

    scale_part_along_frame(
        part,
        opening.u_axis,
        opening.v_axis,
        opening.face_normal,
        scale_u,
        scale_v,
        target_center_uv,
        target_front_w,
    )
}

/// Fit a `Group` flush into an opening of `frame`.
#[allow(clippy::too_many_arguments)]
pub fn flush_group_in_triangles(
    group: &Group,
    frame_tris: &[Triangle],
    frame_bounds: Aabb,
    frame_label: &str,
    inset: f64,
    gap: f64,
    face: Direction,
) -> Result<Group, String> {
    validate_finite("inset", inset)?;
    validate_non_negative_finite("gap", gap)?;
    let opening = detect_opening_on_face(frame_tris, frame_bounds, face, frame_label)?;
    let target_u = (opening.u1 - opening.u0) - 2.0 * gap;
    let target_v = (opening.v1 - opening.v0) - 2.0 * gap;
    if target_u <= 1e-4 || target_v <= 1e-4 {
        return Err(format!(
            "flush: gap {gap} m leaves non-positive opening size ({target_u:.4} x {target_v:.4} m)"
        ));
    }
    let (gtris, gbounds, _) = collect_group_triangles(group);
    if gtris.is_empty() {
        return Err("flush: group has no geometry".to_string());
    }
    let c0 = gbounds.center();
    let mut gu_min = f64::INFINITY;
    let mut gu_max = f64::NEG_INFINITY;
    let mut gv_min = f64::INFINITY;
    let mut gv_max = f64::NEG_INFINITY;
    let mut gw_max = f64::NEG_INFINITY;
    for t in &gtris {
        for &v in &t.v {
            gu_min = gu_min.min(v.dot(opening.u_axis));
            gu_max = gu_max.max(v.dot(opening.u_axis));
            gv_min = gv_min.min(v.dot(opening.v_axis));
            gv_max = gv_max.max(v.dot(opening.v_axis));
            gw_max = gw_max.max(v.dot(opening.face_normal));
        }
    }
    let scale_u = target_u / (gu_max - gu_min).max(1e-6);
    let scale_v = target_v / (gv_max - gv_min).max(1e-6);
    let target_center_uv = opening
        .u_axis
        .scale(0.5 * (opening.u0 + opening.u1))
        .add(opening.v_axis.scale(0.5 * (opening.v0 + opening.v1)));
    let du = target_center_uv.dot(opening.u_axis) - c0.dot(opening.u_axis);
    let dv = target_center_uv.dot(opening.v_axis) - c0.dot(opening.v_axis);
    let dw = (opening.w_front - inset) - gw_max;
    let delta = opening
        .u_axis
        .scale(du)
        .add(opening.v_axis.scale(dv))
        .add(opening.face_normal.scale(dw));

    fn scale_node(
        node: &SceneNode,
        c0: Vec3,
        u_ax: Vec3,
        v_ax: Vec3,
        n_ax: Vec3,
        su: f64,
        sv: f64,
        delta: Vec3,
    ) -> Result<SceneNode, String> {
        let map_pt = |p: Vec3| -> Vec3 {
            let rel = p.sub(c0);
            c0.add(u_ax.scale(rel.dot(u_ax) * su))
                .add(v_ax.scale(rel.dot(v_ax) * sv))
                .add(n_ax.scale(rel.dot(n_ax)))
                .add(delta)
        };
        match node {
            SceneNode::Part(p) => {
                let pb = p.bounds();
                let pc = map_pt(pb.center());
                let p_front = [pb.min, pb.max]
                    .iter()
                    .map(|q| map_pt(*q).dot(n_ax))
                    .fold(f64::NEG_INFINITY, f64::max);
                let sp = scale_part_along_frame(p, u_ax, v_ax, n_ax, su, sv, pc, p_front)?;
                Ok(SceneNode::Part(sp))
            }
            SceneNode::Group(g) => {
                let mut children = Vec::with_capacity(g.children.len());
                for ch in &g.children {
                    children.push(scale_node(ch, c0, u_ax, v_ax, n_ax, su, sv, delta)?);
                }
                let mut out = g.clone();
                out.children = children;
                if let Some(ref j) = g.joint {
                    let mut nj = j.clone();
                    nj.pivot = map_pt(j.pivot);
                    out.joint = Some(nj);
                }
                Ok(SceneNode::Group(out))
            }
            SceneNode::Socket(s) => {
                let mut ns = s.clone();
                ns.position = map_pt(s.position);
                Ok(SceneNode::Socket(ns))
            }
            other => Ok(other.clone()),
        }
    }

    let mut out_children = Vec::with_capacity(group.children.len());
    for ch in &group.children {
        out_children.push(scale_node(
            ch,
            c0,
            opening.u_axis,
            opening.v_axis,
            opening.face_normal,
            scale_u,
            scale_v,
            delta,
        )?);
    }
    let mut out = group.clone();
    out.children = out_children;
    if let Some(ref j) = group.joint {
        let mut nj = j.clone();
        nj.pivot = nj.pivot.add(delta);
        out.joint = Some(nj);
    }
    Ok(out)
}

// =========================================================================
// `tube.surface_at(t, angle)`
// =========================================================================

/// Return a `SurfacePoint` lying exactly on the outer triangulated surface of a `tube` (or `rod` / `cylinder`)
/// at arc-length fraction `t` in `[0, 1]` and azimuth `angle_deg` (degrees around the cross-section).
pub fn part_surface_at(
    part: &Part,
    fraction: f64,
    angle_deg: f64,
) -> Result<SurfacePoint, String> {
    validate_finite("t", fraction)?;
    validate_finite("angle", angle_deg)?;
    if !(-1e-9..=1.0 + 1e-9).contains(&fraction) {
        return Err(format!(
            "t: invalid value {fraction}; must be between 0.0 and 1.0"
        ));
    }
    let f = fraction.clamp(0.0, 1.0);
    let ang_rad = angle_deg.to_radians();

    match &part.primitive {
        Primitive::Tube {
            path,
            radii,
            sides,
            ..
        } => {
            let detail = DetailLevel::Medium;
            let pts = path.sample(detail);
            let n_pts = pts.len();
            if n_pts < 2 {
                return Err("surface_at: tube path is degenerate".to_string());
            }
            let (u_ax, v_ax, _t_ax) = path.frame_at(f, detail)?;
            let center_local = path.at(f)?;

            let eval_radius = |frac: f64| -> f64 {
                if radii.len() == 1 {
                    return radii[0];
                }
                let scaled = frac.clamp(0.0, 1.0) * (radii.len() - 1) as f64;
                let i0 = (scaled.floor() as usize).min(radii.len() - 2);
                let lt = scaled - i0 as f64;
                radii[i0] + (radii[i0 + 1] - radii[i0]) * lt
            };
            let r = eval_radius(f).max(0.0);

            // Account for polygonal cross-section apothem between vertices so the returned point
            // sits exactly on the flat side of the tube's triangulated polygon!
            let eff_sides = sides.unwrap_or_else(|| detail.circle_sides()).max(3);
            let step = 2.0 * PI / (eff_sides as f64);
            let a_norm = ang_rad.rem_euclid(2.0 * PI);
            let seg = (a_norm / step).floor();
            let local_a = a_norm - seg * step; // in [0, step)
            let a0 = seg * step;
            let a1 = (seg + 1.0) * step;
            // Ray at angle `a_norm` hits chord from (cos a0, sin a0) to (cos a1, sin a1) at exact radial factor:
            let mid_offset = local_a - 0.5 * step;
            let chord_r = r * (0.5 * step).cos() / mid_offset.cos().max(1e-6);

            let radial_local = u_ax
                .scale(ang_rad.cos())
                .add(v_ax.scale(ang_rad.sin()))
                .normalize();
            let p_local = center_local.add(radial_local.scale(chord_r));
            let face_n_local = u_ax
                .scale((0.5 * (a0 + a1)).cos())
                .add(v_ax.scale((0.5 * (a0 + a1)).sin()))
                .normalize();
            let n_local = if part.smooth_crease.is_some() {
                radial_local
            } else {
                face_n_local
            };

            Ok(SurfacePoint {
                point: part.transform.transform_point(p_local),
                normal: part.transform.transform_normal(n_local).normalize(),
            })
        }
        Primitive::Lathe {
            profile,
            sides,
            ..
        } => {
            if profile.len() < 2 {
                return Err("surface_at: lathe profile has < 2 points".to_string());
            }
            // Slice 23b: the lowest and highest points (the first and last unless the profile
            // turns back down, as a recessed lid does).
            let h0 = profile.iter().map(|p| p.1).fold(profile[0].1, f64::min);
            let h1 = profile.iter().map(|p| p.1).fold(profile[0].1, f64::max);
            let y_mid = 0.5 * (h0 + h1);
            let h_target = h0 + f * (h1 - h0);
            let r = sample_lathe_radius(profile, h_target);
            let eff_sides = sides.unwrap_or_else(|| crate::scene::default_round_sides(profile.iter().map(|p| p.0.abs()).fold(0.0_f64, f64::max))).max(3);
            let step = 2.0 * PI / (eff_sides as f64);
            // Match lathe apothem convention: radius = apothem
            let radial_local = Vec3::new(ang_rad.sin(), 0.0, ang_rad.cos()).normalize();
            let a_norm = ang_rad.rem_euclid(2.0 * PI);
            let local_a = (a_norm % step) - 0.5 * step;
            let r_poly = r / local_a.cos().max(1e-6);
            let p_local = Vec3::new(
                radial_local.x * r_poly,
                h_target - y_mid,
                radial_local.z * r_poly,
            );
            Ok(SurfacePoint {
                point: part.transform.transform_point(p_local),
                normal: part.transform.transform_normal(radial_local).normalize(),
            })
        }
        _ => Err(format!(
            "surface_at: part '{}' is not a tube or lathe; use face_point() or seat() instead",
            part.name.as_deref().unwrap_or(part.kind.prefix())
        )),
    }
}

fn sample_lathe_radius(profile: &[(f64, f64)], h: f64) -> f64 {
    if profile.is_empty() {
        return 0.0;
    }
    if h <= profile[0].1 {
        return profile[0].0;
    }
    for w in profile.windows(2) {
        let (r0, h0) = w[0];
        let (r1, h1) = w[1];
        if h >= h0 && h <= h1 {
            let dh = h1 - h0;
            if dh.abs() <= 1e-12 {
                return r0.max(r1);
            }
            let t = ((h - h0) / dh).clamp(0.0, 1.0);
            return r0 + (r1 - r0) * t;
        }
    }
    profile.last().unwrap().0
}

// =========================================================================
// `mw.wrap(rod, ...)` — helical overlapping strap wound round a rod/lathe
// =========================================================================

/// Extract `(height, radius_fn_samples, transform)` for wrapping a strap around a cylinder, lathe,
/// rod, or general elongated part.
fn extract_rod_profile(rod: &Part) -> Result<(f64, Vec<(f64, f64)>, RigidTransform, f64), String> {
    match &rod.primitive {
        Primitive::Lathe {
            profile,
            sides,
            smooth_profile,
            ..
        } => {
            let prof = if *smooth_profile && profile.len() >= 3 {
                crate::curves::sample_smooth_profile(profile, DetailLevel::Medium)
            } else {
                profile.clone()
            };
            if prof.len() < 2 {
                return Err("wrap: target lathe profile must have at least 2 points".to_string());
            }
            let h0 = prof.first().unwrap().1;
            let h1 = prof.last().unwrap().1;
            let height = (h1 - h0).abs();
            if height <= 1e-5 {
                return Err("wrap: target lathe has zero height".to_string());
            }
            let eff_sides = sides.unwrap_or_else(|| crate::scene::default_round_sides(profile.iter().map(|p| p.0.abs()).fold(0.0_f64, f64::max))).max(3) as f64;
            // Outer circumradius so the strap hugs the corners cleanly without sinking inside facets
            let circum_scale = 1.0 / (PI / eff_sides).cos().max(0.5);
            let norm_prof: Vec<(f64, f64)> = prof
                .iter()
                .map(|&(r, h)| (r * circum_scale, h - h0))
                .collect();
            let y_offset = -0.5 * height;
            Ok((height, norm_prof, rod.transform, y_offset))
        }
        Primitive::Rod {
            length,
            radius,
            sides,
        } => {
            if *length <= 1e-5 {
                return Err("wrap: target rod has zero length".to_string());
            }
            let eff_sides = sides.unwrap_or_else(|| crate::scene::default_round_sides(*radius)).max(3) as f64;
            let circum_scale = 1.0 / (PI / eff_sides).cos().max(0.5);
            let r_outer = radius * circum_scale;
            Ok((
                *length,
                vec![(r_outer, 0.0), (r_outer, *length)],
                rod.transform,
                -0.5 * *length,
            ))
        }
        _ => {
            // General elongated part (e.g. a box handle or baked/chipped haft): wrap around its
            // longest AABB axis using its measured cross-section half-extent.
            let b = rod.bounds();
            let (sx, sy, sz) = b.size();
            let center = b.center();
            if sy >= sx && sy >= sz {
                let r = 0.5 * (sx.max(sz));
                let xform = RigidTransform {
                    rot: Mat3::IDENTITY,
                    translation: center,
                };
                Ok((sy, vec![(r, 0.0), (r, sy)], xform, -0.5 * sy))
            } else if sx >= sz {
                let r = 0.5 * (sy.max(sz));
                let rot = Mat3::from_axis_angle_deg(Vec3::new(0.0, 0.0, 1.0), -90.0);
                let xform = RigidTransform { rot, translation: center };
                Ok((sx, vec![(r, 0.0), (r, sx)], xform, -0.5 * sx))
            } else {
                let r = 0.5 * (sx.max(sy));
                let rot = Mat3::from_axis_angle_deg(Vec3::new(1.0, 0.0, 0.0), 90.0);
                let xform = RigidTransform { rot, translation: center };
                Ok((sz, vec![(r, 0.0), (r, sz)], xform, -0.5 * sz))
            }
        }
    }
}

/// Build a closed, watertight helical strap wound around `rod` between `start` and `end`,
/// with each turn overlapping the previous turn and both ends tucked cleanly into the rod.
#[allow(clippy::too_many_arguments)]
pub fn build_wrap_part(
    rod: &Part,
    width: f64,
    thickness: f64,
    pitch: Option<f64>,
    overlap: f64,
    start: Option<f64>,
    end: Option<f64>,
    color: Color,
    material: Option<MaterialSpec>,
    name: Option<String>,
) -> Result<Part, String> {
    validate_positive_finite("width", width)?;
    validate_positive_finite("thickness", thickness)?;
    validate_finite("overlap", overlap)?;
    if !(0.0..=0.85).contains(&overlap) {
        return Err(format!(
            "overlap: invalid value {overlap}; must be between 0.0 and 0.85"
        ));
    }
    let eff_pitch = match pitch {
        Some(p) => {
            validate_positive_finite("pitch", p)?;
            p
        }
        None => (width * (1.0 - overlap)).max(width * 0.15),
    };

    let (rod_height, profile, rod_xform, y_offset) = extract_rod_profile(rod)?;
    let h_start = match start {
        Some(s) => {
            validate_finite("start", s)?;
            s
        }
        None => 0.0,
    };
    let h_end = match end {
        Some(e) => {
            validate_finite("end", e)?;
            e
        }
        None => rod_height,
    };
    if h_end <= h_start + 1e-5 {
        return Err(format!(
            "wrap: end ({h_end}) must be greater than start ({h_start})"
        ));
    }
    let span_h = h_end - h_start;
    let turns = (span_h / eff_pitch).max(1.0);
    let steps_per_turn: usize = 16;
    let total_steps = ((turns * steps_per_turn as f64).ceil() as usize).max(12);
    let total_angle = turns * 2.0 * PI;

    // Cross-section across the strap width: 4 points around the rectangular/shingled strap loop
    // (0 = inner-lower, 1 = outer-lower, 2 = outer-upper, 3 = inner-upper) so the leading edge
    // steps cleanly OVER the trailing edge of the previous turn without Z-fighting.
    let mut rings: Vec<[Vec3; 4]> = Vec::with_capacity(total_steps + 1);
    let mut s_along: Vec<f64> = Vec::with_capacity(total_steps + 1);
    let mut acc_len = 0.0_f64;
    let mut prev_center = Vec3::ZERO;

    let half_w = 0.5 * width;
    let tuck_frac = (0.25 / turns).min(0.18);

    for i in 0..=total_steps {
        let f = i as f64 / total_steps as f64;
        let theta = f * total_angle;
        let h_c = h_start + f * span_h;
        let r_base = sample_lathe_radius(&profile, h_c).max(0.002);

        // Smooth tuck at start and end quarter-turns so strap ends bury neatly into the rod.
        let tuck_start = if f < tuck_frac {
            let t = (f / tuck_frac).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        } else {
            1.0
        };
        let tuck_end = if f > 1.0 - tuck_frac {
            let t = ((1.0 - f) / tuck_frac).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        } else {
            1.0
        };
        let tuck = tuck_start.min(tuck_end);

        // Inner radius embeds slightly inside the rod so the strap never gaps or floats.
        let embed = (thickness * 0.25).min(0.0008).min(r_base * 0.2);
        let r_in = (r_base - embed).max(0.0005);
        // Shingled outer profile: lower edge sits at r_base + 0.55*t, upper (overlapping) edge rises
        // to r_base + 1.15*t so each turn visibly overlaps the previous turn with zero coplanar flicker.
        let t_eff = thickness * (0.15 + 0.85 * tuck);
        let r_out_lo = r_base + t_eff * 0.55;
        let r_out_hi = r_base + t_eff * 1.15;

        let radial = Vec3::new(theta.cos(), 0.0, theta.sin());
        let h_lo = (h_c - half_w).clamp(h_start - half_w * 0.2, h_end + half_w * 0.2);
        let h_hi = (h_c + half_w).clamp(h_start - half_w * 0.2, h_end + half_w * 0.2);

        let p_in_lo = Vec3::new(radial.x * r_in, h_lo + y_offset, radial.z * r_in);
        let p_out_lo = Vec3::new(radial.x * r_out_lo, h_lo + y_offset, radial.z * r_out_lo);
        let p_out_hi = Vec3::new(radial.x * r_out_hi, h_hi + y_offset, radial.z * r_out_hi);
        let p_in_hi = Vec3::new(radial.x * r_in, h_hi + y_offset, radial.z * r_in);

        let center_p = Vec3::new(radial.x * r_out_lo, h_c + y_offset, radial.z * r_out_lo);
        if i > 0 {
            acc_len += center_p.sub(prev_center).length();
        }
        prev_center = center_p;
        s_along.push(acc_len);
        rings.push([p_in_lo, p_out_lo, p_out_hi, p_in_hi]);
    }

    let mut tris: Vec<Triangle> = Vec::with_capacity(total_steps * 8 + 4);
    let push_wrap_tri = |tris: &mut Vec<Triangle>,
                         a: Vec3,
                         b: Vec3,
                         c: Vec3,
                         uv: [[f64; 2]; 3]| {
        let ta = rod_xform.transform_point(a);
        let tb = rod_xform.transform_point(b);
        let tc = rod_xform.transform_point(c);
        let (v0, v1, v2, uvs) = if rod_xform.is_reflected() {
            (ta, tc, tb, [uv[0], uv[2], uv[1]])
        } else {
            (ta, tb, tc, uv)
        };
        let cross = v1.sub(v0).cross(v2.sub(v0));
        let len = cross.length();
        if len <= 1e-14 {
            return;
        }
        let n = cross.scale(1.0 / len);
        tris.push(Triangle {
            v: [v0, v1, v2],
            normal: n,
            v_normals: [n, n, n],
            color_idx: 0,
            vertex_colors: None,
            uv: uvs,
            texture_idx: None,
            chip_role: ChipRole::None,
        });
    };

    // Perimeter v-coords around the 4-sided ribbon cross-section in metres
    let v_perim = [0.0, thickness, thickness + width, 2.0 * thickness + width, 2.0 * (thickness + width)];

    for i in 0..total_steps {
        let r0 = &rings[i];
        let r1 = &rings[i + 1];
        let u0 = s_along[i];
        let u1 = s_along[i + 1];
        // Cross-section edges: 0->1 (bottom thickness), 1->2 (outer strap face),
        // 2->3 (top thickness), 3->0 (inner strap face).
        // Tangent is +theta (CCW from +Y looking down -> (-sin, 0, cos)),
        // so outward normals require winding (r0[k], r1[k], r1[k1]) and (r0[k], r1[k1], r0[k1])!
        // Verify on outer face k=1 (r0[1]=out_lo, r0[2]=out_hi):
        //   e1 = r1[1] - r0[1] ~ +tangent (-sin, 0, cos)
        //   e2 = r0[2] - r0[1] ~ +Y (0, 1, 0)
        //   e1 x e2 = (-cos, 0, -sin) = -radial -> INWARD!
        //   So outward CCW is (r0[k], r0[k1], r1[k1]) and (r0[k], r1[k1], r1[k])!
        //   Check: e1 = +Y, e2 = +tangent -> (+Y) x (-sin, 0, cos) = (+cos, 0, +sin) = +radial! OUTWARD!
        for k in 0..4 {
            let k1 = (k + 1) % 4;
            let va = v_perim[k];
            let vb = v_perim[k + 1];
            push_wrap_tri(
                &mut tris,
                r0[k],
                r0[k1],
                r1[k1],
                [[u0, va], [u0, vb], [u1, vb]],
            );
            push_wrap_tri(
                &mut tris,
                r0[k],
                r1[k1],
                r1[k],
                [[u0, va], [u1, vb], [u1, va]],
            );
        }
    }

    // Start cap (faces -tangent -> reverse of (0,1,2) -> (0,2,1) and (0,3,2))
    {
        let r0 = &rings[0];
        push_wrap_tri(
            &mut tris,
            r0[0],
            r0[2],
            r0[1],
            [[0.0, 0.0], [thickness, width], [thickness, 0.0]],
        );
        push_wrap_tri(
            &mut tris,
            r0[0],
            r0[3],
            r0[2],
            [[0.0, 0.0], [0.0, width], [thickness, width]],
        );
    }
    // End cap (faces +tangent -> (0,1,2) and (0,2,3))
    {
        let rn = &rings[total_steps];
        push_wrap_tri(
            &mut tris,
            rn[0],
            rn[1],
            rn[2],
            [[0.0, 0.0], [thickness, 0.0], [thickness, width]],
        );
        push_wrap_tri(
            &mut tris,
            rn[0],
            rn[2],
            rn[3],
            [[0.0, 0.0], [thickness, width], [0.0, width]],
        );
    }

    let wrap_name = name.or_else(|| {
        rod.name
            .as_ref()
            .map(|n| format!("{n}_wrap"))
            .or_else(|| Some("wrap".to_string()))
    });

    let mut palette_colors = vec![color.clone()];
    if let Some(ref mat) = material {
        if let Some(ref t) = mat.tint {
            if !palette_colors.iter().any(|c| c.hex == t.hex) {
                palette_colors.push(t.clone());
            }
        }
        if let Some(ref ct) = mat.coating_tint {
            if !palette_colors.iter().any(|c| c.hex == ct.hex) {
                palette_colors.push(ct.clone());
            }
        }
    }

    let mut out = Part {
        name: wrap_name,
        kind: PartKind::Merged,
        primitive: Primitive::Baked {
            triangles: tris,
            colors: vec![color.clone()],
            palette_colors,
            textures: Vec::new(),
            has_baked_smooth: false,
            pinch_points: Vec::new(),
            curved_info: Vec::new(),
        },
        color,
        transform: RigidTransform::IDENTITY,
        joint: None,
        texture: None,
        material: None,
        baked_materials: Vec::new(),
        baked_tri_materials: Vec::new(),
        from_copy_op: false,
        is_mirrored_copy: false,
        deforms: Vec::new(),
        smooth_crease: None,
        skin_binding: None,
        detail_tag: rod.detail_tag,
        outline: rod.outline,
        glow: None,
        needs_general_unwrap: false,
        is_displaced: false,
        split_volume_ratio: None,
        bake_source: None,
        soft_covers: Vec::new(),
        cover_shell: None,
        baked_meta: None,
        decals: Vec::new(),
        stains: Vec::new(),
        auto_far_budget: None,
        game: PartGameMeta::fresh(),
    };
    if let Some(mat) = material {
        out = out.apply_material(mat);
    }
    Ok(out)
}
