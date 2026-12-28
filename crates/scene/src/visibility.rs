//! Visibility for upright spatial bodies and triangulated height maps.
use crate::{Ray, spatial::Spatial};
use glam::{Vec2, Vec3, Vec3Swizzles};

impl<T> Spatial<T> {
    /// Closed segment. Geometry beyond the target never hides it.
    pub fn unobstructed(&self, from: Vec3, to: Vec3, layers: u32) -> bool {
        let delta = to - from;
        let length = delta.length();
        if !from.is_finite() || !length.is_finite() {
            return false;
        }
        let ray = Ray {
            origin: from,
            direction: delta.normalize_or_zero(),
            reach: length,
        };
        self.ray(ray, layers).next().is_none()
    }
}

/// Check the sight segment against a regular triangulated height grid.
/// Translate to grid-local metres first. The height callback interpolates
/// triangle faces. Between grid and diagonal crossings the difference of
/// ray and terrain height is linear, so extrema occur at the crossings.
/// Unknown samples or spans exceeding 4096 grid intervals per axis return None.
pub fn above_ground(
    from: Vec3,
    to: Vec3,
    cell: f32,
    height: impl Fn(Vec2) -> Option<f32>,
) -> Option<bool> {
    if !from.is_finite() || !to.is_finite() || !cell.is_finite() || cell <= 0. {
        return None;
    }
    let clear = |p: Vec3| height(p.xz()).filter(|h| h.is_finite()).map(|h| p.y > h);
    if !clear(from)? || !clear(to)? {
        return Some(false);
    }
    let axes = |p: Vec3| [p.x, p.z, p.x + p.z, p.x - p.z].map(|v| v / cell);
    for (a, b) in axes(from).into_iter().zip(axes(to)) {
        let delta = b - a;
        if !delta.is_finite() || delta.abs() > 4096. {
            return None;
        }
        let start = a.min(b).floor();
        for step in 1..=delta.abs().ceil() as usize {
            let at = start + step as f32;
            if at >= a.max(b) {
                break;
            }
            if !clear(from.lerp(to, (at - a) / delta))? {
                return Some(false);
            }
        }
    }
    Some(true)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Body, Rect};
    use glam::vec3;
    #[test]
    fn catches_diagonal_ridge_in_both_directions() {
        let ridge = |p: Vec2| Some(1. - (p.x - p.y).abs());
        let a = vec3(0.05, 0.999, 0.37);
        let b = vec3(0.98, 0.999, 0.37);
        assert_eq!(above_ground(a, b, 1., ridge), Some(false));
        assert_eq!(above_ground(b, a, 1., ridge), Some(false));
        assert_eq!(above_ground(a, b, 1., |_| Some(0.)), Some(true));
        assert_eq!(above_ground(a, b, 1., |_| None), None);
        assert_eq!(above_ground(a, b, 0., ridge), None);
        assert_eq!(above_ground(a, b, 1e-6, ridge), None);
    }
    #[test]
    fn sight_obeys_layers_height_and_range() {
        let mut index = Spatial::default();
        index.insert(
            4,
            Body {
                footprint: Rect {
                    center: Vec2::X * 2.,
                    axis: Vec2::X,
                    half: Vec2::splat(0.2),
                },
                heights: [0., 2.],
                target: Some(1),
            },
        );
        let end = vec3(3., 1., 0.);
        assert!(!index.unobstructed(Vec3::Y, end, 4));
        assert!(index.unobstructed(Vec3::Y, end, 2));
        assert!(index.unobstructed(Vec3::Y, end * 0.5, 4));
        assert!(index.unobstructed(Vec3::Y * 3., end + Vec3::Y * 2., 4));
    }
}
