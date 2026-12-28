//! Small garment panels. XPBD multipliers live for one substep. Separate
//! compliance keeps a soft fold without softening the warp and weft.
use super::Capsule;
use glam::Vec3;

struct Link {
    a: usize,
    b: usize,
    length: f32,
    compliance: f32,
    lambda: f32,
}
pub(super) fn solve(points: &mut [Vec3], rest: &[Vec3], cols: usize, h: f32, body: &[Capsule]) {
    let mut links = Vec::with_capacity(rest.len() * 6);
    for i in cols..rest.len() {
        let mut link = |j: usize, compliance: f32| {
            links.push(Link {
                a: i,
                b: j,
                length: rest[i].distance(rest[j]),
                compliance: compliance / (h * h),
                lambda: 0.,
            })
        };
        link(i - cols, 1e-7);
        if i % cols != 0 {
            link(i - 1, 1e-7);
            link(i - cols - 1, 0.000012);
        }
        if i % cols + 1 < cols {
            link(i - cols + 1, 0.000012);
        }
        if i >= cols * 2 {
            link(i - cols * 2, 0.00055);
        }
        if i % cols >= 2 {
            link(i - 2, 0.00055);
        }
    }
    for _ in 0..5 {
        for l in &mut links {
            let d = points[l.a] - points[l.b];
            let length = d.length();
            if length < 1e-7 {
                continue;
            }
            let free = l.b >= cols;
            let inv_mass = if free { 2. } else { 1. };
            let delta = (l.length - length - l.compliance * l.lambda) / (inv_mass + l.compliance);
            l.lambda += delta;
            let correction = d * (delta / length);
            points[l.a] += correction;
            if free {
                points[l.b] -= correction
            }
        }
        separate(points, rest, cols);
        for p in &mut points[cols..] {
            for &c in body {
                let q = c.closest(*p);
                if p.distance_squared(q) < c.radius * c.radius {
                    *p = q + (*p - q).try_normalize().unwrap_or(Vec3::NEG_Z) * c.radius;
                }
            }
        }
    }
}

// Broad phase by X for sheets. Exclude structural neighbours and respect
// small authored clearances (e.g. a fine plait).
fn separate(points: &mut [Vec3], rest: &[Vec3], cols: usize) {
    let mut order: Vec<_> = (0..points.len()).collect();
    if order.len() > 32 {
        order.sort_unstable_by(|&a, &b| points[a].x.total_cmp(&points[b].x).then(a.cmp(&b)))
    }
    for (at, &i) in order.iter().enumerate() {
        for &j in &order[at + 1..] {
            let d = points[j] - points[i];
            if order.len() > 32 && d.x > 0.035 {
                break;
            }
            if d.length_squared() >= 0.035 * 0.035
                || (i / cols).abs_diff(j / cols) <= 1 && (i % cols).abs_diff(j % cols) <= 1
            {
                continue;
            }
            let diameter = (rest[i].distance(rest[j]) * 0.65).min(0.035);
            let penetration = diameter - d.length();
            if penetration <= 0. {
                continue;
            }
            let normal = d
                .try_normalize()
                .or_else(|| (rest[j] - rest[i]).try_normalize())
                .unwrap_or(Vec3::Y);
            let offset = normal * penetration * if i >= cols && j >= cols { 0.5 } else { 1. };
            if i >= cols {
                points[i] -= offset;
            }
            if j >= cols {
                points[j] += offset;
            }
        }
    }
}
#[test]
fn folded_layer_separates_without_moving_pins() {
    let rest = [Vec3::ZERO, Vec3::Y, Vec3::Y * 2., Vec3::Y * 3.];
    let mut p = rest;
    p[3] = p[0];
    separate(&mut p, &rest, 1);
    assert_eq!(p[0], rest[0]);
    assert!(p[3].y >= 0.0349);
}
