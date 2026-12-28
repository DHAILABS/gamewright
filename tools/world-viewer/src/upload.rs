// One decoder feeds a FIFO. A large surface can take several frames to upload.
// Publish the draw only once every write it depends on has been queued.
use crate::scene::{Batch, Bounds, Geometry, Stream};
use anyhow::Result;
use std::collections::{BTreeMap, HashMap};
use wgpu::{self as w, util::DeviceExt};

pub const FRAME_BYTES: usize = 8 << 20;
const FRAME_BATCHES: usize = 64;

struct Mesh {
    vertex: w::Buffer,
    index: w::Buffer,
    index_count: u32,
    material: w::BindGroup,
}

struct Draw {
    mesh: u32,
    instances: w::Buffer,
    count: u32,
    bounds: Bounds,
    terrain: bool,
}

#[derive(Default, serde::Serialize)]
pub struct Visible {
    pub draws: usize,
    pub instances: usize,
    pub triangles: u64,
    pub terrain: bool,
}

#[derive(Default)]
pub struct World {
    meshes: HashMap<u32, Mesh>,
    textures: HashMap<String, w::Texture>,
    draws: Vec<Draw>,
    pending: Option<Upload>,
    pub loaded: usize,
    pub kinds: BTreeMap<String, usize>,
    pub bytes: usize,
}

struct Upload {
    batch: Batch,
    vertex_offset: usize,
    index_offset: usize,
    row: u32,
}

pub(crate) fn buffer(device: &w::Device, size: usize, usage: w::BufferUsages) -> w::Buffer {
    device.create_buffer(&w::BufferDescriptor {
        label: None,
        size: size as u64,
        usage: usage | w::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

pub(crate) fn write(
    queue: &w::Queue,
    dest: &w::Buffer,
    src: &[u8],
    offset: &mut usize,
    left: &mut usize,
) -> bool {
    let n = (*left).min(src.len() - *offset);
    if n > 0 {
        queue.write_buffer(dest, *offset as u64, &src[*offset..*offset + n]);
        *offset += n;
        *left -= n;
    }
    *offset == src.len()
}

impl Upload {
    fn advance(&mut self, world: &World, queue: &w::Queue, left: &mut usize) -> bool {
        let Some(g) = &self.batch.geometry else {
            return true;
        };
        let mesh = &world.meshes[&self.batch.mesh];
        if !write(
            queue,
            &mesh.vertex,
            &g.vertices,
            &mut self.vertex_offset,
            left,
        ) || !write(queue, &mesh.index, &g.indices, &mut self.index_offset, left)
        {
            return false;
        }
        let Some(pixels) = &g.pixels else { return true };
        let stride = pixels.width() as usize * 4;
        let rows = (pixels.height() - self.row).min((*left / stride) as u32);
        if rows > 0 {
            let start = self.row as usize * stride;
            let size = rows as usize * stride;
            let mut dest = world.textures[&g.texture].as_image_copy();
            dest.origin.y = self.row;
            queue.write_texture(
                dest,
                &pixels.as_raw()[start..start + size],
                w::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride as u32),
                    rows_per_image: None,
                },
                w::Extent3d {
                    width: pixels.width(),
                    height: rows,
                    depth_or_array_layers: 1,
                },
            );
            self.row += rows;
            *left -= size;
        }
        self.row == pixels.height()
    }
}

impl World {
    fn prepare(
        &mut self,
        id: u32,
        g: &mut Geometry,
        device: &w::Device,
        layout: &w::BindGroupLayout,
        sampler: &w::Sampler,
    ) {
        let texture = self.textures.entry(g.texture.clone()).or_insert_with(|| {
            let pixels = g
                .pixels
                .get_or_insert_with(|| image::RgbaImage::from_pixel(1, 1, image::Rgba([255; 4])));
            device.create_texture(&w::TextureDescriptor {
                label: Some("albedo"),
                size: w::Extent3d {
                    width: pixels.width(),
                    height: pixels.height(),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: w::TextureDimension::D2,
                format: w::TextureFormat::Rgba8UnormSrgb,
                usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        });
        let tint = device.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("linear tint"),
            contents: bytemuck::bytes_of(&g.color),
            usage: w::BufferUsages::UNIFORM,
        });
        let material = device.create_bind_group(&w::BindGroupDescriptor {
            label: Some("material"),
            layout,
            entries: &[
                w::BindGroupEntry {
                    binding: 0,
                    resource: w::BindingResource::TextureView(
                        &texture.create_view(&Default::default()),
                    ),
                },
                w::BindGroupEntry {
                    binding: 1,
                    resource: w::BindingResource::Sampler(sampler),
                },
                w::BindGroupEntry {
                    binding: 2,
                    resource: tint.as_entire_binding(),
                },
            ],
        });
        self.meshes.insert(
            id,
            Mesh {
                vertex: buffer(device, g.vertices.len(), w::BufferUsages::VERTEX),
                index: buffer(device, g.indices.len(), w::BufferUsages::INDEX),
                index_count: (g.indices.len() / 4) as u32,
                material,
            },
        );
    }

    pub fn pump(
        &mut self,
        stream: &Stream,
        total: usize,
        device: &w::Device,
        queue: &w::Queue,
        layout: &w::BindGroupLayout,
        sampler: &w::Sampler,
    ) -> Result<()> {
        let mut left = FRAME_BYTES;
        for _ in 0..FRAME_BATCHES {
            if self.loaded == total || left < 16 {
                break;
            }
            let mut upload = if let Some(upload) = self.pending.take() {
                upload
            } else {
                let Some(mut batch) = stream.next()? else {
                    break;
                };
                if let Some(g) = &mut batch.geometry {
                    self.prepare(batch.mesh, g, device, layout, sampler);
                    left -= 16;
                }
                Upload {
                    batch,
                    vertex_offset: 0,
                    index_offset: 0,
                    row: 0,
                }
            };
            let size = upload.batch.transforms.len() * 48;
            if !upload.advance(self, queue, &mut left) || left < size {
                self.pending = Some(upload);
                break;
            }
            let b = upload.batch;
            let instances = device.create_buffer_init(&w::util::BufferInitDescriptor {
                label: Some("cell transforms"),
                contents: bytemuck::cast_slice(&b.transforms),
                usage: w::BufferUsages::VERTEX,
            });
            left -= size;
            self.draws.push(Draw {
                mesh: b.mesh,
                instances,
                count: b.transforms.len() as u32,
                bounds: b.bounds,
                terrain: b.kind == "terrain",
            });
            self.loaded += b.transforms.len();
            *self.kinds.entry(b.kind).or_default() += b.transforms.len();
        }
        self.bytes += FRAME_BYTES - left;
        Ok(())
    }

    pub fn draw(&self, pass: &mut w::RenderPass, vp: glam::Mat4) -> Visible {
        let planes = crate::scene::frustum(vp);
        let mut stats = Visible::default();
        for draw in &self.draws {
            if !draw.bounds.visible(&planes) {
                continue;
            }
            let mesh = &self.meshes[&draw.mesh];
            pass.set_bind_group(1, &mesh.material, &[]);
            pass.set_vertex_buffer(0, mesh.vertex.slice(..));
            pass.set_vertex_buffer(1, draw.instances.slice(..));
            pass.set_index_buffer(mesh.index.slice(..), w::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.index_count, 0, 0..draw.count);
            stats.draws += 1;
            stats.instances += draw.count as usize;
            stats.triangles += u64::from(mesh.index_count / 3) * u64::from(draw.count);
            stats.terrain |= draw.terrain;
        }
        stats
    }

    pub fn mesh_count(&self) -> usize {
        self.meshes.len()
    }
}

pub mod pending;
