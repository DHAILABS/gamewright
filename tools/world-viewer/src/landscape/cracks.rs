//! One static triangle list per atlas. Keep whole strips together so a
//! long hand-drawn split can cross a cell boundary without a seam.
use crate::scene::{Bounds, frustum};
use glam::{Mat4, Vec3};
use std::{ops::Range, sync::Arc};

// Position, normal, tangent, UV, tint and lip, signed row height,
// bounding sphere shared by the strip, and width in metres.
pub(crate) type Vertex = [f32; 21];

const CELL: f32 = 6.;
const REACH: f32 = 40.; // End of the fade in fs_crack_blend.

struct Chunk {
    bounds: Bounds,
    vertices: Range<u32>,
}

#[derive(Default, Clone)]
pub(crate) struct Chunks(Arc<[Chunk]>);

impl Chunks {
    pub fn group(vertices: &mut [Vertex]) -> Self {
        let (tris, rest) = vertices.as_chunks_mut::<3>();
        assert!(rest.is_empty());
        let cell = |tri: &[Vertex; 3]| {
            let v = &tri[0];
            [v[16], v[17], v[18]].map(|x| (x / CELL).floor() as i32)
        };
        tris.sort_unstable_by_key(cell);
        let mut first = 0;
        let mut chunks = Vec::new();
        for group in tris.chunk_by(|a, b| cell(a) == cell(b)) {
            // The cell chooses neighbours only. Test the actual extents,
            // including any part of a strip that sticks out of the cell.
            let mut bounds = Bounds::empty();
            for v in group.as_flattened() {
                bounds.include(Vec3::from_slice(v));
            }
            let end = first + 3 * group.len() as u32;
            chunks.push(Chunk { bounds, vertices: first..end });
            first = end;
        }
        Self(chunks.into())
    }

    /// Coalesce adjacent visible cells without rebuilding a buffer each frame.
    pub fn submit(&self, eye: Vec3, vp: Mat4, mut draw: impl FnMut(Range<u32>)) {
        let planes = frustum(vp);
        let mut run = 0..0;
        for chunk in self.0.iter() {
            if chunk.bounds.distance_squared(eye) >= REACH * REACH || !chunk.bounds.visible(&planes) {
                continue;
            }
            if run.end != chunk.vertices.start {
                if !run.is_empty() { draw(run); }
                run = chunk.vertices.clone();
            } else {
                run.end = chunk.vertices.end;
            }
        }
        if !run.is_empty() { draw(run); }
    }
}
