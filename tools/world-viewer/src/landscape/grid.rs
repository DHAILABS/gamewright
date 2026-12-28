//! Repeated rectangular heightfield pages. Cache connectivity and reuse
//! vertex storage, without regrouping every triangle on each publication.
use super::{Landscape, Renderer, tiles::Tiles, w};
use crate::scene::Bounds;
use glam::Vec3;
use wgpu::util::DeviceExt;

fn prepare(
    vertices: &[[f32; 9]],
    side: usize,
    rebuild: bool,
) -> Result<(Tiles, Vec<u32>), &'static str> {
    if !(2..=1025).contains(&side)
        || vertices.is_empty()
        || !vertices.len().is_multiple_of(side * side)
        || vertices.len() > u32::MAX as usize / 6
    {
        return Err("invalid terrain page dimensions");
    }
    let mut tiles = vec![];
    let mut indices = vec![];
    let mut at = 0;
    for (page, samples) in vertices.chunks_exact(side * side).enumerate() {
        for row in (0..side - 1).step_by(8) {
            for col in (0..side - 1).step_by(8) {
                let mut bounds = Bounds::empty();
                let bottom = (row + 8).min(side - 1);
                let right = (col + 8).min(side - 1);
                for y in row..=bottom {
                    for x in col..=right {
                        let i = y * side + x;
                        let pos = Vec3::from_slice(&samples[i]);
                        if !pos.is_finite() {
                            return Err("non-finite terrain position");
                        }
                        bounds.include(pos);
                        if rebuild && y < bottom && x < right {
                            let a = (page * side * side + i) as u32;
                            let z = a + side as u32;
                            indices.extend([a, a + 1, z, z, a + 1, z + 1]);
                        }
                    }
                }
                let end = at + ((bottom - row) * (right - col) * 6) as u32;
                tiles.push((bounds, at..end));
                at = end;
            }
        }
    }
    Ok((Tiles(tiles), indices))
}

impl Landscape {
    /// Row-major square pages with duplicated boundaries. Supply all pages
    /// together. Triangle winding follows (x,y), (x+1,y), (x,y+1).
    pub fn replace_grid(
        &mut self,
        r: &Renderer,
        vertices: &[[f32; 9]],
        side: usize,
    ) -> Result<(), &'static str> {
        let key = (side, vertices.len());
        let rebuild = self.grid_layout != Some(key);
        let (tiles, indices) = prepare(vertices, side, rebuild)?;
        let data = bytemuck::cast_slice(vertices);
        let max = r.device().limits().max_buffer_size;
        if data.len() as u64 > max || indices.len() as u64 * 4 > max {
            return Err("terrain page buffer exceeds device limit");
        }
        if rebuild {
            self.vertices = r
                .device()
                .create_buffer_init(&w::util::BufferInitDescriptor {
                    label: Some("Terrain page vertices"),
                    contents: data,
                    usage: w::BufferUsages::VERTEX | w::BufferUsages::COPY_DST,
                });
            self.indices = r
                .device()
                .create_buffer_init(&w::util::BufferInitDescriptor {
                    label: Some("Terrain page indices"),
                    contents: bytemuck::cast_slice(&indices),
                    usage: w::BufferUsages::INDEX,
                });
            self.grid_layout = Some(key);
            self.count = indices.len() as u32;
        } else {
            r.queue().write_buffer(&self.vertices, 0, data);
        }
        self.terrain_bands = None;
        self.last_view.set(None);
        self.pages.clear();
        self.tiles = tiles;
        Ok(())
    }
}
#[test]
fn reuse_page_topology_at_partial_edges() {
    let mut vertices = vec![[0.; 9]; 2 * 21 * 21];
    for (i, v) in vertices.iter_mut().enumerate() {
        v[0] = (i % 21) as f32;
        v[2] = (i / 21) as f32;
    }
    let (tiles, indices) = prepare(&vertices, 21, true).unwrap();
    assert_eq!(tiles.0.len(), 18);
    assert_eq!(tiles.0.last().unwrap().1.end, 4800);
    let mut found = std::collections::BTreeSet::new();
    for f in indices.chunks_exact(6) {
        let a = f[0];
        assert!(found.insert(a));
        assert!(a % 21 < 20 && a / 21 % 21 < 20);
        assert_eq!(f, &[a, a + 1, a + 21, a + 21, a + 1, a + 22]);
    }
    assert_eq!(found.len(), 800);
    assert!(prepare(&vertices, 21, false).unwrap().1.is_empty());
    vertices[100][1] = f32::INFINITY;
    assert!(prepare(&vertices, 21, false).is_err());
}
