//! The skin has its own topology but uses the zone's culling and draw lists.
pub(crate) mod boundary;

use super::{Landscape, Renderer, TerrainPage, Vec3, w, zone};
use crate::scene::Bounds;
use std::{cell::Cell, ops::Range};
use w::util::DeviceExt;

#[derive(Default)]
pub(crate) struct Tile {
    pub vertices: Vec<[f32;9]>,
    pub indices: [Vec<u32>;4],
}

pub(super) fn center(bounds: Bounds) -> Vec3 {
    ((bounds.min+bounds.max)*0.5).round()
}

impl Tile {
    // Store a common 3D anchor in two lanes. Each vertex lies within
    // ten horizontal metres of the midpoint of this 16 m tile.
    fn anchor(&mut self) -> Bounds {
        let mut bounds = Bounds::empty();
        for v in &self.vertices { bounds.include(Vec3::from_slice(v)); }
        let mid = center(bounds);
        for v in &mut self.vertices {
            let x = mid.x-v[0].floor()+16.;
            let z = mid.z-v[2].floor()+16.;
            v[7] = x+32.*z;
            v[8] = mid.y;
            #[cfg(test)]
            {
                assert_eq!(v[0].floor()+v[7]%32.-16.,mid.x);
                assert_eq!(v[2].floor()+(v[7]/32.).floor()-16.,mid.z);
            }
        }
        bounds
    }
}

#[derive(Default)]
pub(super) struct Skin {
    pub(super) frame: [f32;4],
    pub(super) eye: Cell<Vec3>,
}

impl Landscape {
    pub(crate) fn append_rock(&mut self, r: &Renderer, frame: [f32;4], tiles: impl Iterator<Item=Tile>) {
        self.rock.frame = frame;
        let mut tiles = tiles.peekable();
        while tiles.peek().is_some() {
            let mut vertices = Vec::new();
            let mut indices = Vec::new();
            let mut ranges = Vec::new();
            for mut tile in &mut tiles {
                let bounds = tile.anchor();
                let offset = vertices.len() as u32;
                vertices.extend(tile.vertices);
                let mut add = |src: Vec<u32>| -> Range<u32> {
                    let start = indices.len() as u32;
                    indices.extend(src.into_iter().map(|i| i+offset));
                    start..indices.len() as u32
                };
                self.count += tile.indices[0].len() as u32;
                ranges.push(zone::Tile::rock(bounds,tile.indices.map(&mut add)));
                if vertices.len()>=256*1024 { break; }
            }
            let upload = |contents: &[u8], usage| r.device().create_buffer_init(
                &w::util::BufferInitDescriptor { label: Some("Cliff skin"), contents, usage });
            let vertices = upload(bytemuck::cast_slice(&vertices),w::BufferUsages::VERTEX);
            // A skin vertex already contains its coarse position in lanes 3..6.
            // Alias the second zone stream so both depth and colour see it.
            self.pages.push(TerrainPage {
                targets: vertices.clone(),
                vertices,
                indices: upload(bytemuck::cast_slice(&indices),w::BufferUsages::INDEX),
                tiles: ranges,
            });
        }
    }
}

#[cfg(test)]
pub(crate) fn submission(tile:&mut Tile, eye:Vec3, vp:glam::Mat4) -> Option<(usize,usize)> {
    let bounds = tile.anchor();
    if !bounds.visible(&crate::scene::frustum(vp)) { return None; }
    let lod = zone::Tile::rock(bounds,Default::default()).level(eye,1.);
    Some((lod,tile.indices[lod].len()/3))
}
