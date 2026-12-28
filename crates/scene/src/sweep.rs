//! Continuous 2D queries for an upright character moving among oriented boxes.
//! World distances are metres. Rect axes must be normalized.
use crate::Rect;
use glam::{Vec2, vec2};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    /// Fraction of the requested delta before first contact, in [0, 1].
    pub fraction: f32,
    /// Unit normal pointing away from the obstacle.
    pub normal: Vec2,
}

impl Rect {
    /// Cast a circular footprint against this rectangle's faces and round corners.
    /// A touch moving parallel to or away from the surface is not a blocking hit.
    pub fn cast_disk(self, start: Vec2, delta: Vec2, radius: f32) -> Option<Contact> {
        if radius <= 0.
            || !radius.is_finite()
            || !start.is_finite()
            || !delta.is_finite()
            || delta == Vec2::ZERO
        {
            return None;
        }
        let p = self.local(start - self.center);
        let d = self.local(delta);
        let half = self.half;
        let outer = half + Vec2::splat(radius);
        let end = p + d;
        if p.min(end).cmpgt(outer).any() || p.max(end).cmplt(-outer).any() {
            return None;
        }
        let hit = |fraction, normal| Contact {
            fraction,
            normal: self.axis.rotate(normal),
        };
        let away = p - p.clamp(-half, half);
        if away.length_squared() <= radius * radius {
            // Newly streamed geometry can contain the centre. Allow escape
            // toward a nearest face, including either side of a central seam.
            let normal = if away == Vec2::ZERO {
                let gap = half - p.abs();
                let axis = if gap.x < gap.y || (gap.x == gap.y && d.x.abs() >= d.y.abs()) {
                    Vec2::X
                } else {
                    Vec2::Y
                };
                let signed = p.dot(axis);
                if signed == 0. {
                    return None;
                }
                axis * signed.signum()
            } else {
                away.normalize()
            };
            return (d.dot(normal) < 0.).then(|| hit(0., normal));
        }
        for i in 0..2 {
            if d[i] == 0. {
                continue;
            }
            let sign = -d[i].signum();
            let fraction = (outer[i] * sign - p[i]) / d[i];
            let other = 1 - i;
            if (0.0..=1.0).contains(&fraction)
                && (p[other] + fraction * d[other]).abs() <= half[other]
            {
                return Some(hit(fraction, if i == 0 { Vec2::X } else { Vec2::Y } * sign));
            }
        }
        // Intersect the four quarter-circles. Use distance perpendicular to
        // the ray instead of subtracting two squared world-scale distances.
        let length = d.length();
        let direction = d / length;
        let mut best = None;
        for signs in [Vec2::ONE, vec2(-1., 1.), -Vec2::ONE, vec2(1., -1.)] {
            let offset = p - signs * half;
            let perpendicular = direction.perp_dot(offset);
            let chord = radius * radius - perpendicular * perpendicular;
            if chord <= 0. {
                continue;
            }
            let travel = -offset.dot(direction) - chord.sqrt();
            if !(0.0..=length).contains(&travel) {
                continue;
            }
            let radial = offset + travel * direction;
            if (signs * radial).min_element() >= 0. && radial.length_squared() > 0. {
                let contact = hit(travel / length, radial.normalize());
                if best.is_none_or(|other: Contact| contact.fraction < other.fraction) {
                    best = Some(contact)
                }
            }
        }
        best
    }
}

/// Resolve a move with at most four sweeps. On contact retain the remaining
/// tangent component. A tiny clearance keeps repeated calls outside the wall.
pub fn move_disk(
    start: Vec2,
    delta: Vec2,
    radius: f32,
    obstacles: impl Iterator<Item = Rect> + Clone,
) -> Vec2 {
    let mut at = start;
    let mut motion = delta;
    for _ in 0..4 {
        if !motion.is_finite() || motion.length_squared() < 1e-14 {
            break;
        }
        let hit = obstacles
            .clone()
            .filter_map(|r| r.cast_disk(at, motion, radius))
            .min_by(|a, b| {
                a.fraction
                    .total_cmp(&b.fraction)
                    .then(a.normal.x.total_cmp(&b.normal.x))
                    .then(a.normal.y.total_cmp(&b.normal.y))
            });
        let Some(hit) = hit else { return at + motion };
        let length = motion.length();
        at += motion * (hit.fraction - 0.0001 / length).max(0.);
        motion *= 1. - hit.fraction;
        motion -= hit.normal * motion.dot(hit.normal);
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wall() -> Rect {
        Rect {
            center: Vec2::ZERO,
            axis: Vec2::X,
            half: vec2(4., 0.01),
        }
    }
    #[test]
    fn thin_wall_at_any_angle_stops_a_fast_body() {
        for degrees in 0..360 {
            let axis = Vec2::from_angle((degrees as f32).to_radians());
            let rect = Rect { axis, ..wall() };
            let from = axis.perp() * 150.;
            let to = move_disk(from, -from * 2., 0.26, [rect].into_iter());
            assert!(
                (to.dot(axis.perp()) - 0.2701).abs() < 0.0002,
                "{degrees} {to}"
            );
            assert!(!rect.touches(to, 0.26))
        }
    }
    #[test]
    fn corner_is_round_and_tangent_does_not_block() {
        let r = Rect {
            half: Vec2::ONE,
            ..wall()
        };
        let h = r.cast_disk(vec2(2., 2.), vec2(-2., -2.), 0.5).unwrap();
        assert!((h.fraction - (1. - 0.5 / 2_f32.sqrt()) / 2.).abs() < 1e-5);
        assert!(h.normal.abs_diff_eq(Vec2::ONE.normalize(), 1e-5));
        assert!(r.cast_disk(vec2(2., 1.5), vec2(-4., 0.), 0.5).is_none());
        assert!(
            r.cast_disk(vec2(1.49, 1.49), vec2(-0.1, -0.1), 0.5)
                .is_none()
        );
    }
    #[test]
    fn contact_allows_sliding_and_recovery() {
        let r = wall();
        for y in [0., 0.05, 0.26] {
            assert!(r.cast_disk(vec2(0., y), Vec2::Y, 0.25).is_none());
        }
        let to = move_disk(vec2(0., 1.), vec2(2., -3.), 0.25, [r].into_iter());
        assert!(to.abs_diff_eq(vec2(2., 0.26), 0.0002));
        assert!(r.cast_disk(vec2(0., 0.1), -Vec2::Y, 0.25).unwrap().fraction == 0.);
        assert!(r.cast_disk(vec2(0., 0.26), Vec2::X, 0.25).is_none());
    }
    #[test]
    fn corner_stop_is_independent_of_insertion_order() {
        let a = wall();
        let b = Rect { axis: Vec2::Y, ..a };
        let run = |r: [Rect; 2]| move_disk(Vec2::ONE, -Vec2::splat(5.), 0.25, r.into_iter());
        assert_eq!(run([a, b]), run([b, a]));
        assert!(run([a, b]).abs_diff_eq(Vec2::splat(0.26), 0.0003));
    }
}
