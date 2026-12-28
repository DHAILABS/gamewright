//! Depth-clipped participating media and heat refraction before HDR bloom.
use super::*;
use wgpu as w;
const LIMIT: usize = 8;
const MASKS: usize = 4 + LIMIT * 4;
pub(crate) struct Frame {
    // Camera, volumes, then 32 column and 32 row masks (volume.wgsl).
    pub data: [[f32; 4]; MASKS + 16],
}
impl Frame {
    /// Project the ellipsoid's extents onto the camera axes. The bounding
    /// box in this frame contains the whole cloud, including tilted views.
    fn with_masks(&self, size: w::Extent3d) -> [[f32; 4]; MASKS + 16] {
        let mut data = self.data;
        let mut masks = [0u32; 64];
        let axis = |k: usize| Vec3::from_slice(&data[k]);
        for i in 0..data[3][1] as usize {
            let at = 4 + i * 4;
            let centre = axis(at);
            let radius = axis(at + 1).recip();
            let extent = |k| (axis(k) * radius).length();
            let depth = axis(2).dot(centre);
            let (front, back) = (depth - extent(2), depth + extent(2));
            if back <= 0. { continue; }
            for (k, pixels) in [size.width, size.height].into_iter().enumerate() {
                let (lo, hi) = if front > 0. {
                    let middle = centre.dot(axis(k));
                    let edge = |v: f32, z: f32| 0.5 + 0.5 * v / (z * data[k][3])
                        * if k == 0 { 1. } else { -1. };
                    let (a, b) = (middle - extent(k), middle + extent(k));
                    // Include the neighbours used by the depth-aware upsample.
                    let pad = 2. / pixels as f32;
                    let ends = [edge(a, front), edge(a, back), edge(b, front), edge(b, back)];
                    (ends.into_iter().fold(1., f32::min) - pad, ends.into_iter().fold(0., f32::max) + pad)
                } else { (0., 1.) };
                let begin = (lo.clamp(0., 1.) * 32.).floor() as usize;
                let end = (hi.clamp(0., 1.) * 32.).ceil() as usize;
                for m in &mut masks[k*32 + begin..k*32 + end] { *m |= 1 << i; }
            }
        }
        data[MASKS..].as_flattened_mut().copy_from_slice(&masks.map(f32::from_bits));
        data
    }
}
impl Vfx {
    pub(crate) fn media(&self, view: glam::Mat4, proj: glam::Mat4, reduced: bool) -> Option<Frame> {
        if self.volume_budget == 0
            || !self.detail
            || reduced
            || (!self.casts.iter().any(|c| !c.effect.1.volumes.is_empty())
                && !self.falls.iter().any(|f| f.mist > 0.))
        {
            return None;
        }
        let eye = view.inverse().w_axis.truncate();
        let mut entries = vec![];
        let planes = crate::scene::frustum(proj * view)
            .map(|p| p / p.truncate().length().max(f32::MIN_POSITIVE));
        for c in &self.casts {
            if c.stopped || c.strength <= 0. {
                continue;
            }
            for v in &c.effect.1.volumes {
                let t = c.tick as f32 * DT - v.delay;
                if !(0.0..v.life).contains(&t) {
                    continue;
                }
                let age = t / v.life;
                let centre = c.to + v.offset + t * v.drift;
                let radius = v.radius.lerp(v.end_radius, 1. - (1. - age).powi(2));
                if planes
                    .iter()
                    .any(|p| p.dot(centre.extend(1.)) < -radius.max_element())
                {
                    continue;
                }
                // A cloud the eye stands in covers the whole picture, and every pixel would march
                // through it: it thins as the eye comes in, and is left out inside.
                let apart = smoothstep(1., 2.2, ((eye - centre) * radius.recip()).length());
                let weight = (age * 16.).min(1.) * ((1. - age) * 2.1).min(1.) * c.strength * apart;
                if weight <= 0. {
                    continue;
                }
                let seed = (c.field_seed % 997) as f32 / 997.;
                let light = self.media_light.as_ref().map_or(Vec3::ONE, |m| m.at(centre));
                entries.push([
                    (centre - eye).extend(t),
                    radius.recip().extend(v.density * weight),
                    (v.color * light).extend(v.heat * (1. - age).powi(2)),
                    Vec4::new(v.swirl, v.refraction * weight, seed, age),
                ]);
            }
        }
        // Permanent foot mist shares the same light, culling and volume budget
        // as finite smoke casts, without periodic fades or recasting.
        for f in self.falls.iter().filter(|f| f.mist > 0.) {
            let size = (0.45 + f.width * 0.65) * (0.6 + f.mist * 0.7);
            let centre = f.foot + Vec3::Y * (0.14 * size);
            if planes.iter().any(|p| p.dot(centre.extend(1.)) < -size) {
                continue;
            }
            let radius = Vec3::new(size, 0.42 * size, size);
            let light = self.media_light.as_ref().map_or(Vec3::ONE, |m| m.at(centre));
            entries.push([
                (centre - eye).extend(f.seconds),
                radius.recip().extend(0.65 * f.mist / size),
                (Vec3::new(0.86, 0.95, 1.) * light).extend(0.),
                Vec4::new(0.45, 0., (f.seed % 997) as f32 / 997., 0.),
            ]);
        }
        if entries.is_empty() {
            return None;
        }
        entries.sort_by(|a, b| {
            a[0].truncate()
                .length_squared()
                .total_cmp(&b[0].truncate().length_squared())
        });
        let mut data = [[0.; 4]; MASKS + 16];
        data[0] = view
            .row(0)
            .truncate()
            .extend(proj.x_axis.x.recip())
            .to_array();
        data[1] = view
            .row(1)
            .truncate()
            .extend(proj.y_axis.y.recip())
            .to_array();
        data[2] = (-view.row(2).truncate()).extend(proj.z_axis.z).to_array();
        data[3] = [
            proj.w_axis.z,
            entries.len().min(LIMIT).min(self.volume_budget) as f32,
            self.volume_steps.clamp(4, 32) as f32,
            0.,
        ];
        for (dst, row) in data[4..MASKS].chunks_exact_mut(4).zip(entries) {
            dst.copy_from_slice(&row.map(|v| v.to_array()));
        }
        Some(Frame { data })
    }
}

pub(crate) struct Pass {
    pub source: w::TextureView,
    scatter: w::TextureView,
    path: w::TextureView,
    size: w::Extent3d,
    march: w::RenderPipeline,
    compose: w::RenderPipeline,
    params: w::Buffer,
    noise: w::TextureView,
    sampler: w::Sampler,
}
impl Pass {
    // Reuse the noise volume, sampler and shader on dynamic resolution changes.
    pub fn resize(&mut self, d: &w::Device, size: w::Extent3d) {
        if self.size != size {
            self.size = size;
            self.source = Self::source_view(d, size);
            [self.scatter, self.path] = Self::half_targets(d, size);
        }
    }
    fn half_targets(d: &w::Device, size: w::Extent3d) -> [w::TextureView; 2] {
        let half = w::Extent3d {
            width: size.width.div_ceil(2),
            height: size.height.div_ceil(2),
            ..size
        };
        std::array::from_fn(|_| Self::source_view(d, half))
    }
    fn source_view(d: &w::Device, size: w::Extent3d) -> w::TextureView {
        d.create_texture(&w::TextureDescriptor {
            label: Some("VFX media"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: crate::post::HDR,
            usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        }).create_view(&Default::default())
    }
    pub fn new(d: &w::Device, q: &w::Queue, size: w::Extent3d) -> Self {
        let source = Self::source_view(d, size);
        let [scatter, path] = Self::half_targets(d, size);
        let extent = w::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 64,
        };
        let noise = d.create_texture(&w::TextureDescriptor {
            label: Some("VFX volume noise"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D3,
            format: w::TextureFormat::R8Unorm,
            usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut seed = 48u32;
        let bytes: Vec<_> = (0..64 * 64 * 64)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 24) as u8
            })
            .collect();
        q.write_texture(
            noise.as_image_copy(),
            &bytes,
            w::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(64),
                rows_per_image: Some(64),
            },
            extent,
        );
        let sampler = d.create_sampler(&w::SamplerDescriptor {
            address_mode_u: w::AddressMode::Repeat,
            address_mode_v: w::AddressMode::Repeat,
            address_mode_w: w::AddressMode::Repeat,
            min_filter: w::FilterMode::Linear,
            mag_filter: w::FilterMode::Linear,
            ..Default::default()
        });
        let params = d.create_buffer(&w::BufferDescriptor {
            label: Some("VFX media"),
            size: std::mem::size_of::<Frame>() as u64,
            usage: w::BufferUsages::COPY_DST | w::BufferUsages::UNIFORM,
            mapped_at_creation: false,
        });
        let shader = d.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("VFX media"),
            source: w::ShaderSource::Wgsl(include_str!("volume.wgsl").into()),
        });
        let make = |entry, targets: &[Option<w::ColorTargetState>]| d.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some(entry),
            layout: None,
            vertex: w::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(w::FragmentState {
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets,
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        Self {
            source,
            scatter,
            path,
            size,
            march: make("march", &[Some(crate::post::HDR.into()), Some(crate::post::HDR.into())]),
            compose: make("compose", &[Some(crate::post::HDR.into())]),
            params,
            noise: noise.create_view(&Default::default()),
            sampler,
        }
    }
    pub fn encode(
        &self,
        r: &crate::renderer::Renderer,
        encoder: &mut w::CommandEncoder,
        frame: &Frame,
        depth: &w::TextureView,
        target: &w::TextureView,
    ) {
        r.queue()
            .write_buffer(&self.params, 0, bytemuck::cast_slice(&frame.with_masks(self.size)));
        let params = || w::BindGroupEntry { binding: 0, resource: self.params.as_entire_binding() };
        let sampler = || w::BindGroupEntry { binding: 4, resource: w::BindingResource::Sampler(&self.sampler) };
        let view = |binding, texture| w::BindGroupEntry {
            binding, resource: w::BindingResource::TextureView(texture),
        };
        let output = |view| Some(w::RenderPassColorAttachment {
            view,
            resolve_target: None,
            ops: w::Operations {
                load: w::LoadOp::Clear(w::Color::TRANSPARENT),
                store: w::StoreOp::Store,
            },
        });
        let mut draw = |label, pipeline: &w::RenderPipeline, entries: &[w::BindGroupEntry],
                        outputs: &[Option<w::RenderPassColorAttachment>]| {
            let group = r.device().create_bind_group(&w::BindGroupDescriptor {
                label: Some(label),
                layout: &pipeline.get_bind_group_layout(0),
                entries,
            });
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some(label),
                color_attachments: outputs,
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        };
        draw("VFX media rays", &self.march,
            &[params(), view(2, depth), view(3, &self.noise), sampler()],
            &[output(&self.scatter), output(&self.path)]);
        draw("VFX media composite", &self.compose,
            &[params(), view(1, &self.source), view(2, depth), sampler(), view(5, &self.scatter), view(6, &self.path)],
            &[output(target)]);
    }
}
