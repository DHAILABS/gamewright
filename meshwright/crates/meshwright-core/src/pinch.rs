//! Slice 9c: telling a real pinch from a tight but clean bend.
//!
//! When a tube or sweep bends tighter than its own section, the inner side of its surface folds
//! back on itself. If the fold stays inside the tube's own volume (a hip ring's tight corner, a rib
//! bending sharply where it leaves the backbone), nothing of it can be seen: the outside surface is
//! whole and the renders show no fault. It is a real pinch only when folded geometry comes out of
//! the tube, past the volume swept by the sections elsewhere along the path, by a visible amount:
//! then the surface is crossed. `fold_is_buried` makes that test for the folded vertices of one
//! station.

use crate::math::Vec3;

/// How far folded geometry may stand out of the rest of the tube, as a share of the section's
/// inscribed radius, and still be a clean bend: a fold that small sits as a shallow crease on the
/// inside of the bend, which smooth shading hides.
pub const PINCH_VISIBLE_SHARE: f64 = 0.05;

/// Smallest distance from a ring's centre to its outline (the radius of the inscribed circle).
fn inscribed_radius(centre: Vec3, ring: &[Vec3]) -> f64 {
    if ring.len() < 3 {
        return 0.0;
    }
    let mut best = f64::INFINITY;
    for k in 0..ring.len() {
        let a = ring[k];
        let b = ring[(k + 1) % ring.len()];
        let ab = b.sub(a);
        let l2 = ab.dot(ab);
        let t = if l2 <= 1e-18 {
            0.0
        } else {
            (centre.sub(a).dot(ab) / l2).clamp(0.0, 1.0)
        };
        let d = centre.sub(a.add(ab.scale(t))).length();
        best = best.min(d);
    }
    best
}

/// How far `p` lies outside the frustum between stations `a` and `b` (centres and inscribed
/// radii); 0 or less when inside.
fn outside_frustum(p: Vec3, ca: Vec3, ra: f64, cb: Vec3, rb: f64) -> f64 {
    let d = cb.sub(ca);
    let l2 = d.dot(d);
    if l2 <= 1e-18 {
        return f64::INFINITY;
    }
    let len = l2.sqrt();
    let t = p.sub(ca).dot(d) / l2;
    let axial = if t < 0.0 { -t * len } else if t > 1.0 { (t - 1.0) * len } else { 0.0 };
    let tc = t.clamp(0.0, 1.0);
    let axis = ca.add(d.scale(tc));
    let r = ra + (rb - ra) * tc;
    axial.max(p.sub(axis).length() - r)
}

/// How far `p` lies outside the prism between two rings of the same convex outline (0 or less
/// when inside). `None` when the rings differ in count or the outline is not convex.
fn outside_prism(p: Vec3, ca: Vec3, ring_a: &[Vec3], cb: Vec3, ring_b: &[Vec3]) -> Option<f64> {
    let m = ring_a.len();
    if m < 3 || ring_b.len() != m {
        return None;
    }
    let d = cb.sub(ca);
    let l2 = d.dot(d);
    if l2 <= 1e-18 {
        return Some(f64::INFINITY);
    }
    let len = l2.sqrt();
    let t = p.sub(ca).dot(d) / l2;
    let axial = if t < 0.0 { -t * len } else if t > 1.0 { (t - 1.0) * len } else { 0.0 };
    let tc = t.clamp(0.0, 1.0);
    let c = ca.add(d.scale(tc));
    let ring: Vec<Vec3> = (0..m).map(|k| ring_a[k].add(ring_b[k].sub(ring_a[k]).scale(tc))).collect();
    let dir = d.scale(1.0 / len);
    let mut worst = axial;
    for k in 0..m {
        let a = ring[k];
        let b = ring[(k + 1) % m];
        let nrm = b.sub(a).cross(dir);
        let nl = nrm.length();
        if nl <= 1e-15 {
            continue;
        }
        let mut n = nrm.scale(1.0 / nl);
        if c.sub(a).dot(n) < 0.0 {
            n = n.scale(-1.0);
        }
        // Convex outline: every vertex on the inner side of every side.
        if ring.iter().any(|v| v.sub(a).dot(n) < -1e-9) {
            return None;
        }
        worst = worst.max(-p.sub(a).dot(n));
    }
    Some(worst)
}

/// True when every folded vertex of station `i` lies inside (or stands less than
/// `PINCH_VISIBLE_SHARE` of the section out of) the tube's volume swept by the segments that do not
/// touch station `i`, so the fold cannot be seen from outside.
pub fn fold_is_buried(
    pts: &[Vec3],
    rings: &[Vec<Vec3>],
    closed: bool,
    i: usize,
    folded: &[Vec3],
) -> bool {
    let n = pts.len();
    if folded.is_empty() || n < 3 || rings.len() != n {
        return false;
    }
    let radii: Vec<f64> = (0..n).map(|k| inscribed_radius(pts[k], &rings[k])).collect();
    let allowed = PINCH_VISIBLE_SHARE * radii[i];
    if allowed <= 0.0 {
        return false;
    }
    let seg_count = if closed { n } else { n - 1 };
    for &p in folded {
        let mut best = f64::INFINITY;
        for s in 0..seg_count {
            let e = (s + 1) % n;
            if s == i || e == i {
                continue;
            }
            let out = outside_prism(p, pts[s], &rings[s], pts[e], &rings[e])
                .unwrap_or_else(|| outside_frustum(p, pts[s], radii[s], pts[e], radii[e]));
            best = best.min(out);
            if best <= 0.0 {
                break;
            }
        }
        if best > allowed {
            return false;
        }
    }
    true
}
