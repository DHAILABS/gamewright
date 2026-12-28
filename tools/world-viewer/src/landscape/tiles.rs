//! Spatially group terrain triangles on upload. Merge neighbouring visible
//! ranges at draw time so an overhead view can still use a single draw.
use crate::scene::{Bounds, frustum};
use glam::{Mat4, Vec3};
use std::{collections::BTreeMap, ops::Range};
pub(super) struct Tiles(pub(super) Vec<(Bounds, Range<u32>)>);
impl Tiles {
    pub fn build(vertices: &[[f32; 9]], indices: &[u32]) -> (Self, Vec<u32>) {
        let mut sorted = Vec::new();
        let tiles = Self::build_into(vertices, indices, &mut sorted);
        (tiles, sorted)
    }
    pub(super) fn build_into(vertices: &[[f32; 9]], indices: &[u32], sorted: &mut Vec<u32>) -> Self {
        let mut cells = BTreeMap::new();
        for tri in indices.as_chunks::<3>().0 {
            let first = vertices[tri[0] as usize];
            let key = (
                (first[2] / 16.).floor() as i32,
                (first[0] / 16.).floor() as i32,
            );
            let (bounds, ids) = cells
                .entry(key)
                .or_insert_with(|| (Bounds::empty(), Vec::new()));
            for &i in tri {
                bounds.include(Vec3::from_slice(&vertices[i as usize]));
                ids.push(i);
            }
        }
        sorted.clear();
        sorted.reserve(indices.len());
        let mut tiles = Vec::with_capacity(cells.len());
        for (bounds, ids) in cells.into_values() {
            let start = sorted.len() as u32;
            sorted.extend(ids);
            tiles.push((bounds, start..sorted.len() as u32));
        }
        Self(tiles)
    }
    pub fn visible(&self, vp: Mat4, mut draw: impl FnMut(Range<u32>)) -> u32 {
        let planes = frustum(vp);
        let mut run = 0..0;
        let mut triangles = 0;
        for (bounds, range) in &self.0 {
            if !bounds.visible(&planes) {
                continue;
            }
            if run.end != range.start {
                if !run.is_empty() {
                    draw(run);
                }
                run = range.clone();
            } else {
                run.end = range.end;
            }
            triangles += (range.end - range.start) / 3;
        }
        if !run.is_empty() {
            draw(run);
        }
        triangles
    }
}
#[test]
fn culling_keeps_boundary_triangles_and_merges_adjacent_tiles() {
    let vertices = [-20., 0., 0.5, 20., 21., 22.].map(|x| {
        let mut v = [0.; 9];
        v[0] = x;
        v
    });
    let (tiles, indices) = Tiles::build(&vertices, &[3, 4, 5, 0, 1, 2, 1, 2, 3]);
    let mut draws = vec![];
    assert_eq!(tiles.visible(Mat4::IDENTITY, |r| draws.push(r)), 2);
    assert_eq!(draws, vec![0..6]);
    assert_eq!(&indices[..6], &[0, 1, 2, 1, 2, 3]);
}

impl Tiles {
    // The streamed grid's bounds cover all source heights in a cell. The
    // stitched levels are convex combinations of those same samples.
    pub(super) fn casters(
        &self,
        light: Mat4,
        count: u32,
        cull: bool,
        mut draw: impl FnMut(Range<u32>),
    ) -> (u32, u32) {
        if count == 0 {
            return (0, 0);
        }
        if !cull || self.0.is_empty() || !light.is_finite() {
            draw(0..count);
            return (count / 3, 1);
        }
        // Pad all six clip planes for boundary rounding. Never intersect
        // with the player camera, which could exclude an uphill caster.
        let mut pad = Mat4::from_scale(Vec3::new(0.999, 0.999, 0.998));
        pad.w_axis.z = 0.001;
        let mut draws = 0;
        let triangles = self.visible(pad * light, |r| {
            draws += 1;
            draw(r);
        });
        (triangles, draws)
    }
}

#[test]
fn light_cuts_are_independent_and_conservative() {
    let vertices = [-31., 0., 32., 65.].map(|x| [x, 0., 0.5, 0., 0., 0., 0., 0., 0.]);
    let (tiles, _) = Tiles::build(&vertices, &[0, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3]);
    let mut draws = vec![];
    let mut run = |vp, enabled| {
        draws.clear();
        let stats = tiles.casters(vp, 12, enabled, |r| draws.push(r));
        (stats, draws.clone())
    };
    assert_eq!(run(Mat4::IDENTITY, true), ((1, 1), vec![3..6]));
    assert_eq!(
        run(Mat4::from_translation(-Vec3::X * 32.), true),
        ((1, 1), vec![6..9])
    );
    assert_eq!(
        run(Mat4::from_scale(Vec3::splat(0.03)), true),
        ((3, 1), vec![0..9])
    );
    assert_eq!(run(Mat4::NAN, true), ((4, 1), vec![0..12]));
    assert_eq!(run(Mat4::IDENTITY, false), ((4, 1), vec![0..12]));
}

#[test]
fn moor_ground_submission() {
    // Reproduce the moor grid and real index grouping, without game data.
    let n = 1001u32;
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for z in 0..n {
        for x in 0..n {
            let i = z * n + x;
            let y = (x as f32 * 0.01).sin() * 12.;
            vertices.push([x as f32 - 500., y, z as f32 - 500., 1., 1., 1., 0., 0., 0.]);
            if x + 1 < n && z + 1 < n {
                indices.extend([i, i + n, i + 1, i + 1, i + n, i + n + 1]);
            }
        }
    }
    let (tiles, _) = Tiles::build(&vertices, &indices);
    for size in [24., 120.] {
        let view = Mat4::look_at_rh(Vec3::new(200., 80., 100.), Vec3::ZERO, Vec3::Y);
        let vp = Mat4::orthographic_rh(-size, size, -size, size, 0., 600.) * view;
        let count = indices.len() as u32;
        let baseline = tiles.casters(vp, count, false, |_| {});
        let actual = tiles.casters(vp, count, true, |_| {});
        println!("half width {size}m full {baseline:?} culled {actual:?}");
        assert!(actual.0 > 0 && actual.0 < baseline.0 / 2);
    }
}
