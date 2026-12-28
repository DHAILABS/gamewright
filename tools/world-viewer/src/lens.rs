//! Optional HDR temporal resolve, camera motion blur and depth of field.
mod indirect;
use glam::{Mat4, Vec3};
pub use indirect::{Indirect, IndirectResolution};
/// A horizontal water surface over opaque geometry. All lengths in metres.
#[derive(Clone, Copy, Debug)]
pub struct Water {
    pub level: f32,
    pub tint: Vec3,
    pub absorption: f32,
    pub ripples: f32,
    pub reflection: f32,
    /// Render a second HDR view reflected across the water plane.
    pub planar: bool,
    pub refraction: f32,
    pub foam_width: f32,
    pub seconds: f32,
}
impl Default for Water {
    fn default() -> Self {
        Self {
            level: 0.,
            tint: Vec3::new(0.025, 0.16, 0.19),
            absorption: 0.42,
            ripples: 0.04,
            reflection: 0.65,
            planar: false,
            refraction: 0.6,
            foam_width: 0.16,
            seconds: 0.,
        }
    }
}
/// Light scattering in a spherical pocket. A zero axis produces uniform mist.
/// Otherwise the axis points along a beam through the centre.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mist {
    pub centre: Vec3,
    pub radius: f32,
    pub radiance: Vec3,
    pub density: f32,
    pub axis: Vec3,
    pub beam_radius: f32,
}
/// Trace towards the light for short-range occlusion.
#[derive(Clone, Copy, Debug, Default)]
pub struct Contact {
    pub direction: Vec3,
    pub reach: f32,
}
/// Reproject a moving rigid object's visible points inside its local bounds.
/// Overlapping boxes resolve in slot order. Use tight bounds to avoid
/// assigning the motion to nearby geometry.
#[derive(Debug, Clone, Copy)]
pub struct Motion {
    unit: Mat4,
    back: Mat4,
}
impl Motion {
    pub fn rigid(now: glam::Affine3A, previous: glam::Affine3A, half: Vec3) -> Option<Self> {
        if !half.is_finite()
            || half.min_element() <= 0.
            || now.matrix3.determinant().abs() < 1e-8
            || previous.matrix3.determinant().abs() < 1e-8
        {
            return None;
        }
        let inv = now.inverse();
        let unit = Mat4::from_scale(half.recip()) * Mat4::from(inv);
        let back = Mat4::from(previous * inv);
        (unit.is_finite() && back.is_finite()).then_some(Self { unit, back })
    }
}
const INDIRECT_AT: usize = 128 + 8 * 32;
const REFLECTION_AT: usize = INDIRECT_AT + 4;
const RIPPLES_AT: usize = REFLECTION_AT + 12;
const FLOATS: usize = RIPPLES_AT + 36;

/// A region of reflective opaque surfaces in world space. Depth supplies
/// the local normal. A direction filter can restrict a box to e.g. the floor.
#[derive(Clone, Copy, Debug)]
pub struct ScreenReflection {
    pub center: Vec3,
    pub half_size: Vec3,
    /// Only receivers within 30 degrees of this direction. None uses all normals.
    pub normal: Option<Vec3>,
    pub strength: f32,
    pub reach: f32,
    /// Zero is sharp. One widens the filter and dims the reflection.
    pub roughness: f32,
}
impl ScreenReflection {
    fn pack(self, dst: &mut [f32]) {
        if !self.center.is_finite()
            || !self.half_size.is_finite()
            || self.half_size.min_element() <= 0.
            || !self.strength.is_finite()
            || self.strength <= 0.
            || !self.reach.is_finite()
            || self.reach <= 0.
            || !self.roughness.is_finite()
        {
            return;
        }
        let axis = match self.normal {
            Some(v) => match v.try_normalize() {
                Some(n) => n,
                None => return,
            },
            None => Vec3::ZERO,
        };
        dst[..4].copy_from_slice(&self.center.extend(self.strength.min(1.)).to_array());
        dst[4..8].copy_from_slice(&self.half_size.extend(self.reach.min(128.)).to_array());
        dst[8..12].copy_from_slice(&axis.extend(self.roughness.clamp(0., 1.)).to_array());
    }
}

use wgpu as w;
#[derive(Clone, Copy, Debug, Default)]
pub struct Lens {
    pub water: Option<Water>,
    pub mist: [Mist; 4],
    pub contact: Contact,
    /// Gather a single diffuse bounce from nearby visible surfaces.
    pub indirect: Option<Indirect>,
    /// Depth-traced reflections on opaque geometry, independent of water.
    pub reflection: Option<ScreenReflection>,
    pub temporal: f32,
    pub shutter: f32,
    pub motion: [Option<Motion>; 8],
    pub focus_metres: f32,
    pub blur_pixels: f32,
    pub tilt_shift: Option<TiltShift>,
}
/// Centre from top and full sharp width in units of frame height.
/// Positive angles slope down to the right. Both gains are neutral at one.
#[derive(Clone, Copy, Debug)]
pub struct TiltShift {
    pub center: f32,
    pub width: f32,
    pub angle_deg: f32,
    pub blur_pixels: f32,
    pub saturation: f32,
    pub contrast: f32,
}
impl Default for TiltShift {
    fn default() -> Self {
        Self {
            center: 0.5,
            width: 0.24,
            angle_deg: 0.,
            blur_pixels: 10.,
            saturation: 1.,
            contrast: 1.,
        }
    }
}
pub(crate) struct Pass {
    pub source: w::TextureView,
    pub mirror: Option<w::TextureView>,
    mirror_size: Option<w::Extent3d>,
    pub mirror_depth: Option<w::TextureView>,
    pub mirror_msaa: Option<w::TextureView>,
    size: w::Extent3d,
    rays: w::RenderPipeline,
    ray_targets: Option<[w::TextureView; 2]>,
    current: w::RenderPipeline,
    pipeline: w::RenderPipeline,
    blur: w::RenderPipeline,
    indirect: Option<indirect::Pass>,
    resolved: Option<w::TextureView>,
    params: w::Buffer,
    /// Made when something first asks for the picture before.
    history: Option<[w::TextureView; 2]>,
    previous: Option<Mat4>,
    index: usize,
    sampler: w::Sampler,
}
impl Pass {
    // No previous transform disables both history blending and object motion.
    // The next draw overwrites a whole history target before it is read.
    pub fn reset_history(&mut self) {
        self.previous = None;
    }

    // The mirror is just an extra view. Adding water must not recompile the
    // lens and indirect pipelines or discard their size-dependent textures.
    pub fn prepare(
        cache: &mut Option<Self>,
        d: &w::Device,
        size: w::Extent3d,
        planar: bool,
        half_samples: Option<u32>,
    ) {
        if cache.is_none() {
            *cache = Some(Self::new(d, size));
        }
        let pass = cache.as_mut().unwrap();
        if pass.size != size {
            // Resolution changes invalidate sampled pixels, not shader programs.
            // Indirect targets already resize on demand in indirect::Pass::encode.
            pass.size = size;
            pass.source = Self::target(d, size);
            pass.history = None;
            pass.resolved = None;
            pass.ray_targets = None;
            pass.mirror = None;
            pass.mirror_depth = None;
            pass.mirror_msaa = None;
            pass.mirror_size = None;
            pass.reset_history();
        }
        let mirror_size = if half_samples.is_some() {
            w::Extent3d { width: size.width.div_ceil(2), height: size.height.div_ceil(2), ..size }
        } else { size };
        if planar && (pass.mirror_size != Some(mirror_size)
            || pass.mirror_msaa.is_some() != half_samples.is_some_and(|n| n > 1)
            || pass.mirror_depth.is_some() != half_samples.is_some()) {
            pass.mirror_size = Some(mirror_size);
            pass.mirror = Some(Self::target(d, mirror_size));
            let attachment = |format, sample_count| d.create_texture(&w::TextureDescriptor {
                label: Some("Half-resolution reflection"),
                size: mirror_size,
                mip_level_count: 1,
                sample_count,
                dimension: w::TextureDimension::D2,
                format,
                usage: w::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            }).create_view(&Default::default());
            pass.mirror_depth = half_samples.map(|n| attachment(crate::renderer::DEPTH, n));
            pass.mirror_msaa = half_samples.filter(|&n| n > 1).map(|n| attachment(crate::post::HDR, n));
            pass.reset_history();
        }
    }

    fn target(d: &w::Device, size: w::Extent3d) -> w::TextureView {
        d.create_texture(&w::TextureDescriptor {
            label: Some("Lens"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: crate::post::HDR,
            usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&Default::default())
    }

    fn new(d: &w::Device, size: w::Extent3d) -> Self {
        let source = Self::target(d, size);
        let sampler = d.create_sampler(&w::SamplerDescriptor {
            min_filter: w::FilterMode::Linear,
            mag_filter: w::FilterMode::Linear,
            ..Default::default()
        });
        let params = d.create_buffer(&w::BufferDescriptor {
            label: Some("Lens"),
            size: (4 * FLOATS) as u64,
            usage: w::BufferUsages::COPY_DST | w::BufferUsages::UNIFORM,
            mapped_at_creation: false,
        });
        let shader = shader(d, "");
        let make =
            |entry, targets: &[Option<w::ColorTargetState>]| pipeline(d, &shader, entry, targets);
        Self {
            mirror: None,
            mirror_size: None,
            mirror_depth: None,
            mirror_msaa: None,
            source,
            size,
            rays: make("rays", &[Some(crate::post::HDR.into()), Some(crate::post::HDR.into())]),
            ray_targets: None,
            current: make("current", &[Some(crate::post::HDR.into())]),
            pipeline: make(
                "fs",
                &[Some(crate::post::HDR.into()), Some(crate::post::HDR.into())],
            ),
            blur: make("blur", &[Some(crate::post::HDR.into())]),
            indirect: None,
            resolved: None,
            params,
            history: None,
            index: 0,
            previous: None,
            sampler,
        }
    }
    pub fn encode(
        &mut self,
        r: &crate::renderer::Renderer,
        encoder: &mut w::CommandEncoder,
        vp: Mat4,
        lens: Lens,
        vfx: &crate::vfx::Vfx,
        depth: &w::TextureView,
        target: &w::TextureView,
    ) {
        let mut data = [0f32; FLOATS];
        data[..16].copy_from_slice(&vp.inverse().to_cols_array());
        data[16..32].copy_from_slice(&self.previous.unwrap_or(vp).to_cols_array());
        data[32..36].copy_from_slice(&[
            if self.previous.is_some() {
                lens.temporal.clamp(0., 0.95)
            } else {
                0.
            },
            lens.shutter.clamp(0., 1.),
            lens.focus_metres.max(0.),
            lens.blur_pixels.clamp(0., 24.),
        ]);
        if let Some(b) = lens.tilt_shift {
            data[36..44].copy_from_slice(&[
                b.center,
                b.width.max(0.),
                b.angle_deg.to_radians(),
                b.blur_pixels.clamp(0., 32.),
                b.saturation.max(0.),
                b.contrast.max(0.),
                1.,
                0.,
            ]);
        }
        data[44..60].copy_from_slice(&vp.to_cols_array());
        data[125] = f32::from(r.reflection_steps);
        // Shafts use the same quality as animated mist, 16 samples at the
        // default 20 steps. Zero means no shaft reads in the composite.
        if lens.mist.iter().any(|m| m.radius > 0. && m.density > 0.) {
            data[126] = (vfx.volume_steps.clamp(4, 32) * 4).div_ceil(5) as f32;
        }
        if let Some(w) = lens.water {
            data[60..64].copy_from_slice(&[
                w.level,
                w.ripples.max(0.),
                w.reflection.clamp(0., 1.),
                w.refraction.clamp(0., 1.),
            ]);
            data[64..68].copy_from_slice(&w.tint.extend(w.absorption.max(0.)).to_array());
            data[68..72].copy_from_slice(&[
                w.foam_width.max(0.),
                w.seconds,
                1.,
                w.planar as u8 as f32,
            ]);
        }
        for (slot, m) in data[72..120].chunks_exact_mut(12).zip(lens.mist) {
            slot[..4].copy_from_slice(&m.centre.extend(m.radius.max(0.)).to_array());
            slot[4..8].copy_from_slice(&m.radiance.extend(m.density.max(0.)).to_array());
            slot[8..12].copy_from_slice(
                &m.axis
                    .normalize_or_zero()
                    .extend(m.beam_radius.max(0.001))
                    .to_array(),
            );
        }
        data[120..124].copy_from_slice(
            &lens
                .contact
                .direction
                .normalize_or_zero()
                .extend(lens.contact.reach.max(0.))
                .to_array(),
        );
        if self.previous.is_some() {
            for (i, m) in lens.motion.iter().flatten().enumerate() {
                let k = 128 + 32 * i;
                data[k..k + 16].copy_from_slice(&m.unit.to_cols_array());
                data[k + 16..k + 32].copy_from_slice(&m.back.to_cols_array());
                data[124] += 1.;
            }
        }
        let indirect = lens.indirect.and_then(Indirect::settings);
        if let Some(settings) = indirect {
            data[INDIRECT_AT..REFLECTION_AT].copy_from_slice(&settings);
        }
        if let Some(reflection) = lens.reflection {
            reflection.pack(&mut data[REFLECTION_AT..RIPPLES_AT]);
            data[RIPPLES_AT..].copy_from_slice(vfx.ripples.data.as_flattened());
        }
        // Water and mist alone need neither reprojection nor a full-size history write.
        let spatial = lens.tilt_shift.is_some() || lens.shutter > 0. || lens.blur_pixels > 0.;
        let direct = lens.temporal <= 0. && !spatial && indirect.is_none();
        self.previous = (!direct).then_some(vp);
        if direct { self.history = None; }
        else if self.history.is_none() { self.history = Some(std::array::from_fn(|_| Self::target(r.device(), self.size))); }
        let [old, new] = self.history.as_ref().map_or([&self.source; 2], |h| [&h[self.index], &h[1 - self.index]]);
        r.queue()
            .write_buffer(&self.params, 0, bytemuck::cast_slice(&data));
        let reflect = data[REFLECTION_AT + 3] > 0.
            || lens.water.is_some_and(|water| !water.planar && water.reflection > 0.);
        let scatter = data[126] > 0.;
        let (reflections, shafts) = if reflect || scatter {
            let size = indirect::Targets::size(self.size, 2);
            let targets = self.ray_targets.get_or_insert_with(|| {
                std::array::from_fn(|_| Self::target(r.device(), size))
            });
            let group = r.device().create_bind_group(&w::BindGroupDescriptor {
                label: Some("Reflection and shaft rays"),
                layout: &self.rays.get_bind_group_layout(0),
                entries: &[
                    uniform(&self.params),
                    view(1, &self.source),
                    view(2, depth),
                    w::BindGroupEntry {
                        binding: 4,
                        resource: w::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            let attachments = [(&targets[0], reflect), (&targets[1], scatter)].map(|(view, keep)| {
                Some(w::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: w::Operations {
                        load: w::LoadOp::Clear(w::Color::TRANSPARENT),
                        store: if keep { w::StoreOp::Store } else { w::StoreOp::Discard },
                    },
                })
            });
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("Reflection and shaft rays"),
                color_attachments: &attachments,
                ..Default::default()
            });
            pass.set_pipeline(&self.rays);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
            (
                if reflect { &targets[0] } else { &self.source },
                if scatter { &targets[1] } else { &self.source },
            )
        } else {
            (&self.source, &self.source)
        };
        let bounce = indirect.map(|settings| {
            let size = indirect::Targets::size(self.size, settings[3] as u32);
            let pass = self
                .indirect
                .get_or_insert_with(|| indirect::Pass::new(r.device(), size));
            pass.encode(size, r.device(), encoder, &self.params, &self.source, depth);
            &*pass
        });
        let (pipeline, inputs) = match bounce {
            Some(b) => (&b.resolve, 10),
            None if direct => (&self.current, 7),
            None => (&self.pipeline, 8),
        };
        let bindings = [
            uniform(&self.params),
            view(1, &self.source),
            view(2, depth),
            w::BindGroupEntry {
                binding: 4,
                resource: w::BindingResource::Sampler(&self.sampler),
            },
            view(5, self.mirror.as_ref().unwrap_or(&self.source)),
            view(8, reflections),
            view(9, shafts),
            view(3, old),
            view(6, bounce.map_or(&self.source, |b| &b.targets.geometry)),
            view(7, bounce.map_or(&self.source, |b| &b.targets.radiance)),
        ];
        let group = r.device().create_bind_group(&w::BindGroupDescriptor {
            label: Some("Lens"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &bindings[..inputs],
        });
        let resolved = spatial.then(|| {
            self.resolved.get_or_insert_with(|| {
                r.device()
                    .create_texture(&w::TextureDescriptor {
                        label: Some("Resolved optics"),
                        size: self.size,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: w::TextureDimension::D2,
                        format: crate::post::HDR,
                        usage: w::TextureUsages::TEXTURE_BINDING
                            | w::TextureUsages::RENDER_ATTACHMENT,
                        view_formats: &[],
                    })
                    .create_view(&Default::default())
            })
        });
        let outputs = [resolved.as_deref().unwrap_or(target), new]
            .map(|view| Some(w::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: w::Operations {
                    load: w::LoadOp::Clear(w::Color::BLACK),
                    store: w::StoreOp::Store,
                },
            }));
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            label: Some("Lens"),
            color_attachments: &outputs[..if direct { 1 } else { 2 }],
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        if let Some(source) = resolved {
            let group = r.device().create_bind_group(&w::BindGroupDescriptor {
                label: Some("Post-optics blur"),
                layout: &self.blur.get_bind_group_layout(0),
                entries: &[
                    w::BindGroupEntry {
                        binding: 0,
                        resource: self.params.as_entire_binding(),
                    },
                    w::BindGroupEntry {
                        binding: 1,
                        resource: w::BindingResource::TextureView(source),
                    },
                    w::BindGroupEntry {
                        binding: 2,
                        resource: w::BindingResource::TextureView(depth),
                    },
                    w::BindGroupEntry {
                        binding: 4,
                        resource: w::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("Post-optics blur"),
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    ops: w::Operations {
                        load: w::LoadOp::Clear(w::Color::BLACK),
                        store: w::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.blur);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        self.index = 1 - self.index;
    }
}

fn shader(d: &w::Device, extra: &str) -> w::ShaderModule {
    let mut code = concat!(include_str!("ripples.wgsl"), include_str!("lens.wgsl")).to_string();
    code.push_str(extra);
    d.create_shader_module(w::ShaderModuleDescriptor {
        label: Some("Lens"),
        source: w::ShaderSource::Wgsl(code.into()),
    })
}

fn pipeline(
    d: &w::Device,
    shader: &w::ShaderModule,
    entry: &str,
    targets: &[Option<w::ColorTargetState>],
) -> w::RenderPipeline {
    d.create_render_pipeline(&w::RenderPipelineDescriptor {
        label: Some(entry),
        layout: None,
        vertex: w::VertexState {
            module: shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(w::FragmentState {
            module: shader,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets,
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview: None,
        cache: None,
    })
}

fn uniform(params: &w::Buffer) -> w::BindGroupEntry<'_> {
    w::BindGroupEntry {
        binding: 0,
        resource: params.as_entire_binding(),
    }
}

fn view(binding: u32, texture: &w::TextureView) -> w::BindGroupEntry<'_> {
    w::BindGroupEntry {
        binding,
        resource: w::BindingResource::TextureView(texture),
    }
}

#[test]
fn first_reflection_reuses_warm_lens() -> anyhow::Result<()> {
    let r = crate::renderer::Renderer::headless()?;
    let d = r.device();
    let size = w::Extent3d {
        width: 96,
        height: 64,
        depth_or_array_layers: 1,
    };
    let mut cache = None;
    Pass::prepare(&mut cache, d, size, false, None);
    let pass = cache.as_mut().unwrap();
    assert!(pass.mirror.is_none());
    pass.previous = Some(Mat4::IDENTITY);
    let original = pass.pipeline.clone();
    Pass::prepare(&mut cache, d, size, true, None);
    let pass = cache.as_mut().unwrap();
    assert_eq!(original, pass.pipeline);
    assert!(pass.previous.is_none());
    let mirror = pass.mirror.clone().unwrap();
    pass.previous = Some(Mat4::IDENTITY);
    for planar in [false, true] {
        Pass::prepare(&mut cache, d, size, planar, None);
        let pass = cache.as_ref().unwrap();
        assert_eq!(Some(&mirror), pass.mirror.as_ref());
        assert_eq!(pass.previous, Some(Mat4::IDENTITY));
    }
    Pass::prepare(
        &mut cache,
        d,
        w::Extent3d { width: 128, ..size },
        false,
        None,
    );
    let resized = cache.unwrap();
    assert!(resized.mirror.is_none());
    assert!(resized.previous.is_none());
    assert_eq!(original, resized.pipeline);
    Ok(())
}
