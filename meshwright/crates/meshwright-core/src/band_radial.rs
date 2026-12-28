//! Slice 34: `mw.band_around` on a stepped profile (a lathe with a rolled rim, a bead or a
//! moulding inside the band's width).
//!
//! The ordinary band is wrapped with `wrap_onto`, which moves each point to the surface point
//! nearest it. Outside a concave step that nearest point jumps (from the bead to the wall below
//! it), and the refinement split edges along the jump down to its smallest length all the way
//! round: 22,000 triangles and 30 seconds for one rim band. Here such a band is detected first
//! (the nearest-point map stretches a short run of points across the band by more than three
//! times its length) and laid on as a strap pulled taut: at each angle round the axis it follows
//! the convex hull of the surface's profile across its width, so it rests on the bead and runs
//! straight down to the wall instead of dipping into the step. That surface has no jump and few
//! kinks, so the band costs what a band on a smooth wall costs. Smooth walls keep the nearest-point
//! wrap, unchanged to the byte.

use super::{chord_strays, finish_with_rest, refine_and_map, set_last_new, too_many_faces, Bvh, Mapped};
use crate::edit::EditMesh;
use crate::math::{RigidTransform, Vec3};
use crate::scene::Part;

/// Samples across the band's width (for the step test and the taut profile).
const ACROSS: usize = 17;
/// The stretch, over one sample step, past which the nearest-point map is said to jump.
const JUMP: f64 = 3.0;
/// Profile columns round the axis per ring angle.
const COLUMNS_PER_SEGMENT: usize = 8;

/// Whether the nearest-point map of a band standing at `radius[i]` from the axis (one radius per
/// ring angle) jumps somewhere across its width: the sign of a step the ordinary wrap cannot
/// follow without refining without end.
pub(super) fn jumps(
    bvh: &Bvh,
    axis_pt: &dyn Fn(f64) -> Vec3,
    dir_at: &dyn Fn(f64) -> Vec3,
    angles: &[f64],
    radius: &[f64],
    h0: f64,
    h1: f64,
) -> bool {
    let step = (h1 - h0) / (ACROSS - 1) as f64;
    for (i, &ang) in angles.iter().enumerate() {
        let d = dir_at(ang);
        let mut prev: Option<Vec3> = None;
        for k in 0..ACROSS {
            let h = h0 + step * k as f64;
            let p = axis_pt(h).add(d.scale(radius[i]));
            let (c, _) = bvh.surface(p);
            if let Some(q) = prev {
                if c.sub(q).length() > JUMP * step {
                    return true;
                }
            }
            prev = Some(c);
        }
    }
    false
}

/// The upper convex hull of `r` (samples at even steps), evaluated back at every sample.
fn taut(r: &[f64]) -> Vec<f64> {
    let mut hull: Vec<usize> = Vec::with_capacity(r.len());
    for i in 0..r.len() {
        while hull.len() >= 2 {
            let (a, b) = (hull[hull.len() - 2], hull[hull.len() - 1]);
            // Drop b while it lies on or under the line from a to i.
            let cross = (b as f64 - a as f64) * (r[i] - r[a]) - (i as f64 - a as f64) * (r[b] - r[a]);
            if cross >= 0.0 {
                hull.pop();
            } else {
                break;
            }
        }
        hull.push(i);
    }
    let mut out = vec![0.0; r.len()];
    for w in hull.windows(2) {
        let (a, b) = (w[0], w[1]);
        for (i, o) in out.iter_mut().enumerate().take(b + 1).skip(a) {
            *o = r[a] + (r[b] - r[a]) * (i - a) as f64 / (b - a) as f64;
        }
    }
    if hull.len() == 1 {
        out[hull[0]] = r[hull[0]];
    }
    out
}

/// Wrap the band ring `ring`, whose polygons (world space) are `em` with vertices in rings of four
/// per angle (inner low, inner high, outer high, outer low; the outer pair `thickness` out), onto
/// the taut profile of the surface round the axis `a` (through `axis_pt`, with `e1`, `e2` across
/// it), between heights `h0` and `h1`.
#[allow(clippy::too_many_arguments)]
pub(super) fn wrap_taut(
    mut em: EditMesh,
    ring: &Part,
    bvh: &Bvh,
    frame: (Vec3, Vec3, Vec3),
    axis_pt: &dyn Fn(f64) -> Vec3,
    far: f64,
    heights: (f64, f64),
    segments: usize,
    thickness: f64,
    offset: f64,
) -> Result<Part, String> {
    let (a, e1, e2) = frame;
    let (h0, h1) = heights;
    let tau = std::f64::consts::TAU;
    // The taut profile in columns round the axis.
    let cols = segments.max(8) * COLUMNS_PER_SEGMENT;
    let step = (h1 - h0) / (ACROSS - 1) as f64;
    let mut grid: Vec<f64> = Vec::with_capacity(cols * ACROSS);
    for c in 0..cols {
        let ang = tau * c as f64 / cols as f64;
        let d = e1.scale(ang.cos()).add(e2.scale(ang.sin()));
        let r: Vec<f64> = (0..ACROSS)
            .map(|k| {
                // Just inside the band's edges, so a ledge exactly at an edge counts.
                let h = (h0 + step * k as f64).clamp(h0 + 1e-6, h1 - 1e-6);
                let o = axis_pt(h).add(d.scale(far));
                bvh.nearest_hit(o, d.scale(-1.0), 0.0, far).map_or(0.0, |(tf, _)| far - tf)
            })
            .collect();
        grid.extend(taut(&r));
    }
    let profile = |ang: f64, h: f64| -> f64 {
        let fa = (ang.rem_euclid(tau) / tau) * cols as f64;
        let c0 = (fa.floor() as usize) % cols;
        let c1 = (c0 + 1) % cols;
        let ta = fa - fa.floor();
        let fh = ((h - h0) / step).clamp(0.0, (ACROSS - 1) as f64);
        let k0 = (fh.floor() as usize).min(ACROSS - 2);
        let th = fh - k0 as f64;
        let at = |c: usize| grid[c * ACROSS + k0] * (1.0 - th) + grid[c * ACROSS + k0 + 1] * th;
        at(c0) * (1.0 - ta) + at(c1) * ta
    };
    let was_closed = em.is_closed();
    let t = RigidTransform::IDENTITY;
    let mut lo = em.verts[0];
    let mut hi = em.verts[0];
    for p in &em.verts {
        lo = Vec3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
        hi = Vec3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
    }
    let diag = hi.sub(lo).length().max(1e-3);
    let mut attr: Vec<f64> = (0..em.verts.len()).map(|i| if i % 4 >= 2 { thickness } else { 0.0 }).collect();
    let field = |p: Vec3, h: f64| -> Vec3 {
        let ap = axis_pt(p.dot(a));
        let r = p.sub(ap);
        if r.length() < 1e-12 {
            return p;
        }
        let d = r.normalize();
        let ang = d.dot(e2).atan2(d.dot(e1));
        ap.add(d.scale(profile(ang, p.dot(a)) + offset + h))
    };
    let tol = (diag * 0.002).clamp(2e-5, 2.5e-4);
    let min_len = (diag * 0.002).clamp(5e-4, 2e-3);
    let Mapped { moved, rest, .. } = refine_and_map(
        &mut em,
        &mut attr,
        t,
        &|p: Vec3, hp: f64, q: Vec3, hq: f64| q.sub(p).length() > min_len && chord_strays(&field, p, hp, q, hq, tol + 0.25 * hp.min(hq)),
        &field,
    )
    .map_err(|_| too_many_faces("band_around", ring, "the surface under the band has a gap or an overhang; move the band"))?;
    set_last_new(&mut em, &moved);
    finish_with_rest(em, Some(&rest), ring, "band_around", was_closed)
}

#[cfg(test)]
mod tests {
    use super::taut;

    #[test]
    fn taut_bridges_a_step() {
        // A bead (0.103) low on a wall of 0.098: the hull runs from the bead straight to the top.
        let r = [0.103, 0.103, 0.101, 0.099, 0.0985, 0.098];
        let h = taut(&r);
        assert_eq!(h[0], 0.103);
        assert_eq!(h[5], 0.098);
        for (i, v) in h.iter().enumerate() {
            assert!(*v >= r[i] - 1e-12, "{i}: {v} under {}", r[i]);
        }
    }
}
