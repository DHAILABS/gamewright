//! Layer-filtered broad phase for a static or periodically rebuilt world.
//! Query results are unique and retain insertion order across cell boundaries.
mod camera;
pub mod cinematic;
pub use camera::{CameraProbe,Clearance,Near,Obstruction};
use crate::{Body, Ray, Rect};
use glam::{IVec2, Vec2, Vec3Swizzles};
use std::collections::HashMap;
const CELL: f32 = 4.;
fn bounds(r: Rect) -> [Vec2; 2] {
    let e = r.axis.abs() * r.half.x + r.axis.perp().abs() * r.half.y;
    [r.center - e, r.center + e]
}
fn cells(min: Vec2, max: Vec2) -> Option<impl Iterator<Item = IVec2>> {
    let lo = (min / CELL).floor().as_ivec2();
    let hi = (max / CELL).floor().as_ivec2();
    let size = hi.as_i64vec2() - lo.as_i64vec2();
    if size.max_element() > 128 || (size.x + 1) * (size.y + 1) > 4096 {
        return None;
    }
    Some((lo.y..=hi.y).flat_map(move |y| (lo.x..=hi.x).map(move |x| IVec2::new(x, y))))
}
pub struct Spatial<T> {
    entries: Vec<(u32, Body<T>)>,
    buckets: HashMap<IVec2, Vec<usize>>,
    large: Vec<usize>,
}
impl<T> Default for Spatial<T> {
    fn default() -> Self {
        Self {
            entries: vec![],
            buckets: HashMap::new(),
            large: vec![],
        }
    }
}
impl<T> Spatial<T> {
    pub fn clear(&mut self) {
        self.entries.clear();
        self.buckets.clear();
        self.large.clear()
    }
    /// Layer bits are application-defined. A zero mask disables all queries.
    pub fn insert(&mut self, layers: u32, body: Body<T>) {
        let index = self.entries.len();
        let [min, max] = bounds(body.footprint);
        if let Some(keys) = cells(min, max) {
            for key in keys {
                self.buckets.entry(key).or_default().push(index)
            }
        } else {
            self.large.push(index)
        }
        self.entries.push((layers, body));
    }
    /// Keep surviving bodies in query order without indexing their footprints again.
    pub fn retain(&mut self, mut keep: impl FnMut(&Body<T>) -> bool) {
        let mut ids = Vec::with_capacity(self.entries.len());
        let mut next = 0;
        self.entries.retain(|(_, b)| {
            let stays = keep(b);
            ids.push(stays.then_some(next));
            next += usize::from(stays);
            stays
        });
        if next == ids.len() { return; }
        let remap = |bucket: &mut Vec<usize>| {
            bucket.retain_mut(|i| {
                let Some(id) = ids[*i] else { return false };
                *i = id;
                true
            });
        };
        remap(&mut self.large);
        self.buckets.retain(|_, bucket| {
            remap(bucket);
            !bucket.is_empty()
        });
    }
    pub fn iter(&self, mask: u32) -> impl Iterator<Item = &Body<T>> {
        self.entries
            .iter()
            .filter(move |(layer, _)| layer & mask != 0)
            .map(|(_, b)| b)
    }
    pub fn query(&self, a: Vec2, b: Vec2, mask: u32) -> impl Iterator<Item = &Body<T>> + Clone {
        let (lo, hi) = (a.min(b), a.max(b));
        let mut ids = Vec::new();
        if let Some(keys) = cells(lo, hi) {
            for key in keys {
                if let Some(indices) = self.buckets.get(&key) {
                    ids.extend_from_slice(indices)
                }
            }
            ids.extend_from_slice(&self.large);
            ids.sort_unstable();
            ids.dedup();
        } else {
            ids.extend(0..self.entries.len());
        }
        ids.into_iter().filter_map(move |id| {
            let (layers, body) = &self.entries[id];
            if layers & mask == 0 {
                return None;
            }
            let [min, max] = bounds(body.footprint);
            (min.cmple(hi).all() && max.cmpge(lo).all()).then_some(body)
        })
    }
    pub fn ray(&self, ray: Ray, mask: u32) -> impl Iterator<Item = &Body<T>> {
        self.query(
            ray.origin.xz(),
            (ray.origin + ray.direction * ray.reach).xz(),
            mask,
        )
        .filter(move |b| ray.distance(b).is_some())
    }
    pub fn overlap(&self, center: Vec2, radius: f32, mask: u32) -> impl Iterator<Item = &Body<T>> {
        let pad = Vec2::splat(radius);
        self.query(center - pad, center + pad, mask)
            .filter(move |b| b.footprint.touches(center, radius))
    }
    pub fn slide(&self, start: Vec2, delta: Vec2, radius: f32, mask: u32) -> Vec2 {
        // A slide can turn at first contact. Bound all remaining legs by the
        // total movement budget, including motion outside the direct segment.
        let pad = Vec2::splat(delta.length() + radius);
        let rects: Vec<_> = self
            .query(start - pad, start + pad, mask)
            .map(|b| b.footprint)
            .collect();
        crate::move_disk(start, delta, radius, rects.iter().copied())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Vec3, vec2};
    fn item(center: Vec2, axis: Vec2, half: Vec2, key: usize) -> Body<usize> {
        Body {
            footprint: Rect { center, axis, half },
            heights: [0., 2.],
            target: Some(key),
        }
    }
    #[test]
    fn large_and_multicell_layers_have_unique_ordered_hits() {
        let mut tree = Spatial::default();
        for (key, size, mask) in [(0, 4., 1), (1, 1., 2), (2, 10000., 3)] {
            tree.insert(mask, item(Vec2::ZERO, Vec2::X, Vec2::splat(size), key))
        }
        let hits = tree
            .overlap(Vec2::ZERO, 5., 1)
            .map(|b| b.target.unwrap())
            .collect::<Vec<_>>();
        assert_eq!(hits, [0, 2]);
        assert_eq!(
            tree.query(Vec2::splat(1e6), Vec2::splat(-1e6), 2).count(),
            2
        );
        assert_eq!(
            tree.ray(
                Ray {
                    origin: Vec3::Y * 4.,
                    direction: -Vec3::Y,
                    reach: 4.
                },
                3
            )
            .count(),
            3
        );
        tree.clear();
        assert_eq!(tree.iter(u32::MAX).count(), 0);
    }
    #[test]
    fn indexed_sliding_matches_brute_force() {
        let mut tree = Spatial::default();
        for i in 0..300 {
            let center = vec2((i % 20) as f32 - 10., (i / 20) as f32 - 7.) * 3.;
            tree.insert(
                1,
                item(center, Vec2::from_angle(i as f32), vec2(1.3, 0.08), i),
            );
        }
        for i in 0..180 {
            let axis = Vec2::from_angle(i as f32 * 0.13);
            let start = axis * 13.;
            let delta = (axis.perp() - axis) * 4.;
            let brute = crate::move_disk(
                start,
                delta,
                0.24,
                tree.entries.iter().map(|(_, b)| b.footprint),
            );
            assert_eq!(brute, tree.slide(start, delta, 0.24, 1));
        }
    }
}
