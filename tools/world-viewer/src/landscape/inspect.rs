//! On-demand opaque surface inspection. No additional attachments or
//! readbacks during normal play.
use super::*;
use anyhow::{Context, Result, ensure};
use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(tag = "surface", rename_all = "snake_case")]
pub enum PixelHit {
    Sky,
    Ground {
        world: [f32; 3],
    },
    Model {
        world: [f32; 3],
        source: Option<String>,
        batch: usize,
        instance: usize,
        /// Position, scale along the model's x, y and z, and yaw in radians.
        /// The instance's placement as one transform. In JSON it is twelve
        /// numbers: the x, y and z axes, then the position.
        transform: glam::Affine3A,
        triangles: u32,
    },
}
impl Landscape {
    /// Inspect an opaque pixel centre directly after drawing a walk camera.
    /// Pass the original batches unchanged. Ignores UI, particles and MSAA
    /// edge coverage. Synchronous GPU readback intended for diagnostic captures.
    pub fn inspect_pixel(
        &self,
        r: &Renderer,
        models: &[Batch],
        [x, y]: [u32; 2],
    ) -> Result<PixelHit> {
        let (vp, cull, detail) = self
            .last_view
            .get()
            .context("inspect_pixel needs a rendered walk camera")?;
        let size = r.extent();
        ensure!(
            x < size.width && y < size.height,
            "pixel outside the rendered image"
        );
        let (width, height) = (size.width as f32, size.height as f32);
        let sample = [
            (2. * x as f32 + 1.) / width - 1.,
            1. - (2. * y as f32 + 1.) / height,
            width,
            height,
        ];
        let d = r.device();
        let pixel = d.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("pixel centre"),
            contents: bytemuck::cast_slice(&sample),
            usage: w::BufferUsages::UNIFORM,
        });
        let shader = d.create_shader_module(super::shader());
        let format = w::TextureFormat::Rgba32Uint;
        let make = |entry: &str, buffers: &[w::VertexBufferLayout]| {
            let pipeline = d.create_render_pipeline(&w::RenderPipelineDescriptor {
                label: Some(entry),
                layout: None,
                vertex: w::VertexState {
                    module: &shader,
                    entry_point: Some(entry),
                    buffers,
                    compilation_options: Default::default(),
                },
                fragment: Some(w::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_probe"),
                    targets: &[Some(format.into())],
                    compilation_options: Default::default(),
                }),
                depth_stencil: Some(w::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: true,
                    depth_compare: w::CompareFunction::Greater,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                primitive: Default::default(),
                multisample: Default::default(),
                multiview: None,
                cache: None,
            });
            let mut entries = vec![
                w::BindGroupEntry { binding: 0, resource: self.camera.as_entire_binding() },
                w::BindGroupEntry { binding: 5, resource: pixel.as_entire_binding() },
            ];
            if entry == "vs_probe_model" {
                let view = match &self.full {
                    Some(full) => &full.bindings.machines,
                    None => &self.compact.as_ref().unwrap().machines,
                };
                entries.push(machines::entry(view));
            }
            let group = d.create_bind_group(&w::BindGroupDescriptor {
                label: None, layout: &pipeline.get_bind_group_layout(0), entries: &entries,
            });
            (pipeline, group)
        };
        let vertex = |array_stride| w::VertexBufferLayout {
            array_stride,
            step_mode: w::VertexStepMode::Vertex,
            attributes: &w::vertex_attr_array![0=>Float32x3],
        };
        let (props, props_group) = make(
            "vs_probe_model",
            &[
                vertex(24),
                w::VertexBufferLayout {
                    array_stride: 4 * super::ROW as u64,
                    step_mode: w::VertexStepMode::Instance,
                    attributes: &w::vertex_attr_array![2=>Float32x3,3=>Float32x3,4=>Float32x3,6=>Float32x3,8=>Float32],
                },
            ],
        );
        let (ground, ground_group) = make(
            "vs_probe_ground",
            &[w::VertexBufferLayout {
                attributes: &w::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x3],
                ..vertex(36)
            }],
        );
        let extent = w::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        };
        let texture = |format, usage| {
            d.create_texture(&w::TextureDescriptor {
                label: None,
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: w::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let color = texture(
            format,
            w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC,
        );
        let depth = texture(DEPTH, w::TextureUsages::RENDER_ATTACHMENT);
        let mut visible = VisibleBatches::collect(r, models, vp, BatchView::Other, cull, detail, &mut Stream::default());
        // The number of each placement says what was hit.
        visible.joins = Default::default();
        let mut encoder = d.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("pixel inspection"),
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view: &color.create_view(&Default::default()),
                    resolve_target: None,
                    ops: w::Operations {
                        load: w::LoadOp::Clear(w::Color::TRANSPARENT),
                        store: w::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                    view: &depth.create_view(&Default::default()),
                    depth_ops: Some(w::Operations {
                        load: w::LoadOp::Clear(0.),
                        store: w::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&props);
            pass.set_bind_group(0, &props_group, &[]);
            visible.draw(&mut pass, models, super::Draw::All);
            self.draw_ground(&mut pass, &ground, &ground_group, Some(vp));
        }
        let dst = d.create_buffer(&w::BufferDescriptor {
            label: None,
            size: 16,
            usage: w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            color.as_image_copy(),
            w::TexelCopyBufferInfo {
                buffer: &dst,
                layout: Default::default(),
            },
            extent,
        );
        r.submit(encoder.finish());
        let (send, recv) = std::sync::mpsc::channel();
        dst.slice(..).map_async(w::MapMode::Read, move |v| {
            let _ = send.send(v);
        });
        d.poll(w::Maintain::Wait);
        recv.recv()??;
        let [id, x, y, z]: [u32; 4] =
            bytemuck::pod_read_unaligned(&dst.slice(..).get_mapped_range());
        let world = [x, y, z].map(f32::from_bits);
        if id == 0 {
            return Ok(PixelHit::Sky);
        }
        if id == 1 {
            return Ok(PixelHit::Ground { world });
        }
        let index = id - 2;
        let run = visible
            .runs
            .iter()
            .find(|r| r.range.contains(&index))
            .context("unknown draw")?;
        let ordinal = index - run.range.start;
        let batch = run.batch;
        let model = &models[batch];
        let drawn = mesh_for(models, run);
        let planes =
            crate::scene::frustum(vp).map(|p| p / p.truncate().length().max(f32::MIN_POSITIVE));
        let (instance, transform) = model
            .instances
            .iter()
            .enumerate()
            .filter(|(i, tr)| {
                let coverage=model.coverage.get(*i).copied().unwrap_or(-1.);
                coverage!=0. && model.draw_radius().is_none_or(|radius| {
                    let center = Vec3::from_slice(*tr);
                    let r = reach(tr, radius);
                    intersects_radius(&planes, center, r)
                        && (coverage>=0. || model.pose.is_some() || cull.keep_radius(center, r))
                        && detail.and_then(|d| d.select(center, r, model.levels()))
                            == run.stand_in
                })
            })
            .nth(ordinal as usize)
            .context("unknown placement")?;
        Ok(PixelHit::Model {
            world,
            source: model.source.clone(),
            batch,
            instance,
            transform: self.machines.as_ref().filter(|_| !full(transform) && transform[8] != 0.)
                .and_then(|m| m.transform(transform[8] as usize, self.wheel_seconds))
                .unwrap_or_else(|| placement(transform)),
            triangles: drawn.triangles(),
        })
    }
}
