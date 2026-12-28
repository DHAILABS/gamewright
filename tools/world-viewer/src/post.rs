//! Optional HDR scene target with bloom, a tone curve and simple grading.
//!
//! Call [`crate::renderer::Renderer::enable_post`] before building a scene
//! renderer. The scene then draws into a 16-bit float target, this chain
//! writes the 8-bit frame, and the HUD is drawn on top untouched.
//! Without it nothing changes: every existing frame stays byte-identical.
pub(crate) mod curve;
use wgpu as w;

pub(crate) const PARAM_FLOATS: usize = 12 + 4*4;

/// Scene pipelines target this format while the chain is enabled.
pub const HDR: w::TextureFormat = w::TextureFormat::Rgba16Float;
const LEVELS: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tonemap {
    /// Cut at white, like the plain 8-bit target.
    #[default]
    Clamp,
    Reinhard,
    /// Filmic curve. Bright areas roll off and keep detail.
    Aces,
}
/// Light spilling from pixels brighter than `threshold` (1.0 is display white).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bloom {
    pub threshold: f32,
    /// Width of the soft transition below the threshold.
    pub knee: f32,
    pub strength: f32,
}
impl Default for Bloom {
    fn default() -> Self {
        Self {
            threshold: 1.,
            knee: 0.5,
            strength: 0.6,
        }
    }
}
/// Darkening where surfaces meet and light from the sky cannot reach: under
/// objects, in corners and folds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Occlusion {
    /// How far around a point other surfaces shade it, in metres. Default 0.6.
    pub radius: f32,
    /// 0 none, 1 the darkest: full occlusion takes this share of the colour. Default 0.6.
    pub strength: f32,
    /// Metres from the eye at which it has faded out. Default 80.
    pub reach: f32,
}
impl Default for Occlusion {
    fn default() -> Self {
        Self {
            radius: 0.6,
            strength: 0.6,
            reach: 80.,
        }
    }
}
impl Occlusion {
    pub(crate) fn clean(&self) -> Self {
        let d = Self::default();
        let safe = |v: f32, low: f32, high: f32, or: f32| {
            if v.is_finite() { v.clamp(low, high) } else { or }
        };
        Self {
            radius: safe(self.radius, 0.05, 8., d.radius),
            strength: safe(self.strength, 0., 1., d.strength),
            reach: safe(self.reach, 1., 4000., d.reach),
        }
    }
}
/// The default is neutral: the frame matches the plain renderer to within rounding.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub exposure: f32,
    pub tonemap: Tonemap,
    pub bloom: Option<Bloom>,
    /// 0 is greyscale, 1 unchanged.
    pub saturation: f32,
    /// 1 unchanged. Pivots on mid grey.
    pub contrast: f32,
    /// 0 off. 1 darkens the corners to black.
    pub vignette: f32,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            exposure: 1.,
            tonemap: Tonemap::Clamp,
            bloom: None,
            saturation: 1.,
            contrast: 1.,
            vignette: 0.,
        }
    }
}
impl Settings {
    fn uniforms(&self) -> [f32; 8] {
        let safe = |v: f32, low: f32, high: f32, or: f32| {
            if v.is_finite() { v.clamp(low, high) } else { or }
        };
        let bloom = self.bloom.unwrap_or(Bloom {
            strength: 0.,
            ..Default::default()
        });
        [
            safe(self.exposure, 0., 64., 1.),
            self.tonemap as u8 as f32,
            safe(bloom.strength, 0., 8., 0.),
            safe(self.saturation, 0., 4., 1.),
            safe(self.contrast, 0.25, 4., 1.),
            safe(self.vignette, 0., 1., 0.),
            safe(bloom.threshold, 0., 64., 1.),
            safe(bloom.knee, 0., 64., 0.5),
        ]
    }
}

struct Level {
    view: w::TextureView,
    /// Reads this level.
    group: w::BindGroup,
}
pub(crate) struct AoInput<'a> {
    pub(crate) settings: Occlusion,
    pub(crate) projection: glam::Mat4,
    pub(crate) depth: &'a w::TextureView,
    pub(crate) depth_id: u64,
}
struct AoTargets {
    half_depth: w::TextureView,
    ao_a: w::TextureView,
    ao_b: w::TextureView,
    depth_group: w::BindGroup,
    ssao_group: w::BindGroup,
    blur_h_group: w::BindGroup,
    blur_v_group: w::BindGroup,
}
struct Ao {
    depth_format: w::TextureFormat,
    params: w::Buffer,
    depth_layout: w::BindGroupLayout,
    ssao_layout: w::BindGroupLayout,
    blur_layout: w::BindGroupLayout,
    scene_layout: w::BindGroupLayout,
    shrink: w::RenderPipeline,
    ssao: w::RenderPipeline,
    blur_h: w::RenderPipeline,
    blur_v: w::RenderPipeline,
    targets: AoTargets,
    depth_cache: std::cell::RefCell<Option<(u64, w::BindGroup)>>,
}
impl Ao {
    fn new(device: &w::Device, size: w::Extent3d, depth_format: w::TextureFormat) -> Self {
        let shader = device.create_shader_module(w::include_wgsl!("ao.wgsl"));
        let uniform_entry = w::BindGroupLayoutEntry {
            binding: 0,
            visibility: w::ShaderStages::FRAGMENT,
            ty: w::BindingType::Buffer {
                ty: w::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let tex_entry = |binding, filterable| w::BindGroupLayoutEntry {
            binding,
            visibility: w::ShaderStages::FRAGMENT,
            ty: w::BindingType::Texture {
                sample_type: w::TextureSampleType::Float { filterable },
                view_dimension: w::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let depth_layout = device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some("ao depth"),
            entries: &[uniform_entry],
        });
        let ssao_layout = device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some("ao ssao"),
            entries: &[uniform_entry, tex_entry(1, false)],
        });
        let blur_layout = device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some("ao blur"),
            entries: &[uniform_entry, tex_entry(1, false), tex_entry(2, true)],
        });
        let scene_layout = device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some("ao scene depth"),
            entries: &[tex_entry(0, false)],
        });
        let pipe = |entry: &str, layouts: &[&w::BindGroupLayout], format: w::TextureFormat| {
            let pl = device.create_pipeline_layout(&w::PipelineLayoutDescriptor {
                label: Some(entry),
                bind_group_layouts: layouts,
                push_constant_ranges: &[],
            });
            device.create_render_pipeline(&w::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&pl),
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
                    targets: &[Some(w::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: w::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        let params = device.create_buffer(&w::BufferDescriptor {
            label: Some("ao params"),
            size: 160,
            usage: w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let targets = Self::make_targets(device, size, depth_format, &params, &depth_layout, &ssao_layout, &blur_layout);
        Self {
            depth_format,
            shrink: pipe("fs_depth", &[&depth_layout, &scene_layout], depth_format),
            ssao: pipe("fs_ssao", &[&ssao_layout], w::TextureFormat::R8Unorm),
            blur_h: pipe("fs_blur_h", &[&blur_layout], w::TextureFormat::R8Unorm),
            blur_v: pipe("fs_blur_v", &[&blur_layout], w::TextureFormat::R8Unorm),
            params,
            depth_layout,
            ssao_layout,
            blur_layout,
            scene_layout,
            targets,
            depth_cache: std::cell::RefCell::new(None),
        }
    }
    fn ao_step(size: w::Extent3d) -> u32 {
        let pixels = u64::from(size.width) * u64::from(size.height);
        if pixels > 3_500_000 {
            4
        } else if pixels > 1_500_000 {
            3
        } else {
            2
        }
    }
    fn ao_size(size: w::Extent3d) -> (u32, u32, u32) {
        let step = Self::ao_step(size);
        (
            size.width.div_ceil(step).max(1),
            size.height.div_ceil(step).max(1),
            step,
        )
    }
    fn make_targets(
        device: &w::Device,
        size: w::Extent3d,
        depth_format: w::TextureFormat,
        params: &w::Buffer,
        depth_layout: &w::BindGroupLayout,
        ssao_layout: &w::BindGroupLayout,
        blur_layout: &w::BindGroupLayout,
    ) -> AoTargets {
        let tex = |width, height, format| {
            device
                .create_texture(&w::TextureDescriptor {
                    label: Some("ao"),
                    size: w::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: w::TextureDimension::D2,
                    format,
                    usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let (hw, hh, _) = Self::ao_size(size);
        let half_depth = tex(hw, hh, depth_format);
        let ao_a = tex(hw, hh, w::TextureFormat::R8Unorm);
        let ao_b = tex(hw, hh, w::TextureFormat::R8Unorm);
        let depth_group = device.create_bind_group(&w::BindGroupDescriptor {
            label: Some("ao depth"),
            layout: depth_layout,
            entries: &[w::BindGroupEntry {
                binding: 0,
                resource: params.as_entire_binding(),
            }],
        });
        let ssao_group = device.create_bind_group(&w::BindGroupDescriptor {
            label: Some("ao ssao"),
            layout: ssao_layout,
            entries: &[
                w::BindGroupEntry {
                    binding: 0,
                    resource: params.as_entire_binding(),
                },
                w::BindGroupEntry {
                    binding: 1,
                    resource: w::BindingResource::TextureView(&half_depth),
                },
            ],
        });
        let blur_group = |src: &w::TextureView| {
            device.create_bind_group(&w::BindGroupDescriptor {
                label: Some("ao blur"),
                layout: blur_layout,
                entries: &[
                    w::BindGroupEntry {
                        binding: 0,
                        resource: params.as_entire_binding(),
                    },
                    w::BindGroupEntry {
                        binding: 1,
                        resource: w::BindingResource::TextureView(&half_depth),
                    },
                    w::BindGroupEntry {
                        binding: 2,
                        resource: w::BindingResource::TextureView(src),
                    },
                ],
            })
        };
        let blur_h_group = blur_group(&ao_a);
        let blur_v_group = blur_group(&ao_b);
        AoTargets {
            half_depth,
            ao_a,
            ao_b,
            depth_group,
            ssao_group,
            blur_h_group,
            blur_v_group,
        }
    }
    fn resize(&mut self, device: &w::Device, size: w::Extent3d) {
        self.depth_cache.borrow_mut().take();
        self.targets = Self::make_targets(
            device,
            size,
            self.depth_format,
            &self.params,
            &self.depth_layout,
            &self.ssao_layout,
            &self.blur_layout,
        );
    }
    fn run(
        &self,
        device: &w::Device,
        queue: &w::Queue,
        encoder: &mut w::CommandEncoder,
        size: w::Extent3d,
        input: &AoInput<'_>,
    ) {
        let cfg = input.settings.clean();
        let (hw, hh, step) = Self::ao_size(size);
        let inv = input.projection.inverse();
        let mut buf = [0f32; 40];
        buf[..16].copy_from_slice(&input.projection.to_cols_array());
        buf[16..32].copy_from_slice(&inv.to_cols_array());
        buf[32..36].copy_from_slice(&[cfg.radius, cfg.strength, cfg.reach, step as f32]);
        buf[36..40].copy_from_slice(&[size.width as f32, size.height as f32, hw as f32, hh as f32]);
        queue.write_buffer(&self.params, 0, bytemuck::cast_slice(&buf));

        let mut cache = self.depth_cache.borrow_mut();
        if cache.as_ref().is_none_or(|(id, _)| *id != input.depth_id) {
            let group = device.create_bind_group(&w::BindGroupDescriptor {
                label: Some("ao scene depth"),
                layout: &self.scene_layout,
                entries: &[w::BindGroupEntry {
                    binding: 0,
                    resource: w::BindingResource::TextureView(input.depth),
                }],
            });
            *cache = Some((input.depth_id, group));
        }
        let scene_depth = &cache.as_ref().unwrap().1;

        let draw = |encoder: &mut w::CommandEncoder,
                    view: &w::TextureView,
                    pipeline: &w::RenderPipeline,
                    g0: &w::BindGroup,
                    g1: Option<&w::BindGroup>| {
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("ao"),
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: w::Operations {
                        load: w::LoadOp::Clear(w::Color::BLACK),
                        store: w::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, g0, &[]);
            if let Some(g1) = g1 {
                pass.set_bind_group(1, g1, &[]);
            }
            pass.draw(0..3, 0..1);
        };

        draw(encoder, &self.targets.half_depth, &self.shrink, &self.targets.depth_group, Some(scene_depth));
        draw(encoder, &self.targets.ao_a, &self.ssao, &self.targets.ssao_group, None);
        draw(encoder, &self.targets.ao_b, &self.blur_h, &self.targets.blur_h_group, None);
        draw(encoder, &self.targets.ao_a, &self.blur_v, &self.targets.blur_v_group, None);
    }
}
pub(crate) struct Post {
    pub(crate) settings: Settings,
    pub(crate) scene: w::TextureView,
    size: w::Extent3d,
    params: w::Buffer,
    layout: w::BindGroupLayout,
    sampler: w::Sampler,
    bright: w::RenderPipeline,
    down: w::RenderPipeline,
    up: w::RenderPipeline,
    last: w::RenderPipeline,
    scene_group: w::BindGroup,
    final_group: w::BindGroup,
    levels: Vec<Level>,
    ao: Ao,
}
impl Post {
    pub(crate) fn new(device: &w::Device, size: w::Extent3d, output: w::TextureFormat, backend: w::Backend) -> Self {
        let shader = device.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("post.wgsl"),
            source: w::ShaderSource::Wgsl(crate::landscape::environment::OFF.specialize(
                include_str!("post.wgsl").into())),
        });
        let texture = |binding| w::BindGroupLayoutEntry {
            binding,
            visibility: w::ShaderStages::FRAGMENT,
            ty: w::BindingType::Texture {
                sample_type: w::TextureSampleType::Float { filterable: true },
                view_dimension: w::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some("post"),
            entries: &[
                w::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: w::ShaderStages::FRAGMENT,
                    ty: w::BindingType::Buffer {
                        ty: w::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture(1),
                w::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: w::ShaderStages::FRAGMENT,
                    ty: w::BindingType::Sampler(w::SamplerBindingType::Filtering),
                    count: None,
                },
                texture(3),
                texture(4),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            label: Some("post"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = |entry: &str, format, blend| {
            post_pipeline(device, &pipeline_layout, &shader, entry, format, blend)
        };
        let add = w::BlendComponent {
            src_factor: w::BlendFactor::One,
            dst_factor: w::BlendFactor::One,
            operation: w::BlendOperation::Add,
        };
        let params = device.create_buffer(&w::BufferDescriptor {
            label: Some("post"),
            size: (PARAM_FLOATS*4) as u64,
            usage: w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&w::SamplerDescriptor {
            mag_filter: w::FilterMode::Linear,
            min_filter: w::FilterMode::Linear,
            ..Default::default()
        });
        // Downlevel GL forbids render attachments with 32-bit float channels.
        let depth_format = if backend == w::Backend::Gl {
            w::TextureFormat::R16Float
        } else {
            w::TextureFormat::R32Float
        };
        let ao = Ao::new(device, size, depth_format);
        let (scene, scene_group, final_group, levels) =
            Self::targets(device, size, &layout, &params, &sampler, &ao.targets.ao_a);
        Self {
            settings: Settings::default(),
            bright: pipeline("fs_bright", HDR, None),
            down: pipeline("fs_down", HDR, None),
            up: pipeline(
                "fs_up",
                HDR,
                Some(w::BlendState {
                    color: add,
                    alpha: add,
                }),
            ),
            last: pipeline("fs_final", output, None),
            scene,
            size,
            scene_group,
            final_group,
            levels,
            params,
            layout,
            sampler,
            ao,
        }
    }
    fn targets(
        device: &w::Device,
        size: w::Extent3d,
        layout: &w::BindGroupLayout,
        params: &w::Buffer,
        sampler: &w::Sampler,
        ao_full: &w::TextureView,
    ) -> (w::TextureView, w::BindGroup, w::BindGroup, Vec<Level>) {
        let target = |width: u32, height: u32| {
            device
                .create_texture(&w::TextureDescriptor {
                    label: Some("post"),
                    size: w::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: w::TextureDimension::D2,
                    format: HDR,
                    usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let group = |source: &w::TextureView, glow: &w::TextureView| {
            device.create_bind_group(&w::BindGroupDescriptor {
                label: Some("post"),
                layout,
                entries: &[
                    w::BindGroupEntry {
                        binding: 0,
                        resource: params.as_entire_binding(),
                    },
                    w::BindGroupEntry {
                        binding: 1,
                        resource: w::BindingResource::TextureView(source),
                    },
                    w::BindGroupEntry {
                        binding: 2,
                        resource: w::BindingResource::Sampler(sampler),
                    },
                    w::BindGroupEntry {
                        binding: 3,
                        resource: w::BindingResource::TextureView(glow),
                    },
                    w::BindGroupEntry {
                        binding: 4,
                        resource: w::BindingResource::TextureView(ao_full),
                    },
                ],
            })
        };
        let scene = target(size.width, size.height);
        // The first level is a quarter of the frame: the bright pass reads a
        // 4x4 block per pixel, and full-size blur passes are what a laptop GPU
        // cannot afford. Halve from there until a level is thinner than eight pixels.
        let mut views = vec![];
        let (mut width, mut height) = (size.width, size.height);
        while views.len() < LEVELS {
            let step = if views.is_empty() { 4 } else { 2 };
            (width, height) = (width / step, height / step);
            if width.min(height) < 8 && !views.is_empty() {
                break;
            }
            views.push(target(width.max(1), height.max(1)));
        }
        // The bright pass writes level 0, so it must not also bind it.
        let scene_group = group(&scene, &scene);
        let final_group = group(&scene, &views[0]);
        let levels = views
            .iter()
            .map(|view| Level {
                view: view.clone(),
                group: group(view, view),
            })
            .collect();
        (scene, scene_group, final_group, levels)
    }
    pub(crate) fn resize(&mut self, device: &w::Device, size: w::Extent3d) {
        self.size = size;
        self.ao.resize(device, size);
        (self.scene, self.scene_group, self.final_group, self.levels) =
            Self::targets(device, size, &self.layout, &self.params, &self.sampler, &self.ao.targets.ao_a);
    }
    /// Read the HDR scene and write the finished 8-bit frame into `output`.
    pub(crate) fn run(
        &self,
        device: &w::Device,
        queue: &w::Queue,
        encoder: &mut w::CommandEncoder,
        output: &w::TextureView,
        settings: Settings,
        curve: Option<&[[f32;4];4]>,
        ao: Option<AoInput<'_>>,
        smooth: bool,
    ) {
        let ao_strength = match &ao {
            Some(input) => {
                let strength = input.settings.clean().strength;
                if strength > 0. {
                    self.ao.run(device, queue, encoder, self.size, input);
                }
                strength
            }
            None => 0.,
        };
        let base = settings.uniforms();
        let mut uniforms = [0f32; PARAM_FLOATS];
        uniforms[..8].copy_from_slice(&base);
        uniforms[8] = ao_strength;
        uniforms[10] = f32::from(smooth);
        if let Some(segments) = curve {
            uniforms[9] = 1.;
            uniforms[12..].copy_from_slice(segments.as_flattened());
        }
        queue.write_buffer(&self.params, 0, bytemuck::cast_slice(&uniforms));
        let pass = |encoder: &mut w::CommandEncoder,
                    view: &w::TextureView,
                    keep: bool,
                    pipeline: &w::RenderPipeline,
                    group: &w::BindGroup| {
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("post"),
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: w::Operations {
                        load: if keep {
                            w::LoadOp::Load
                        } else {
                            w::LoadOp::Clear(w::Color::BLACK)
                        },
                        store: w::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        };
        if settings.bloom.is_some_and(|b| b.strength > 0.) {
            pass(encoder, &self.levels[0].view, false, &self.bright, &self.scene_group);
            for i in 1..self.levels.len() {
                pass(encoder, &self.levels[i].view, false, &self.down, &self.levels[i - 1].group);
            }
            for i in (1..self.levels.len()).rev() {
                pass(encoder, &self.levels[i - 1].view, true, &self.up, &self.levels[i].group);
            }
        }
        pass(encoder, output, false, &self.last, &self.final_group);
    }
}

#[cfg(test)]
#[test]
fn bad_settings_fall_back_to_neutral_values() {
    let neutral = Settings::default().uniforms();
    assert_eq!(neutral, [1., 0., 0., 1., 1., 0., 1., 0.5]);
    let broken = Settings {
        exposure: f32::NAN,
        saturation: f32::INFINITY,
        contrast: -3.,
        vignette: 7.,
        tonemap: Tonemap::Aces,
        bloom: Some(Bloom {
            threshold: f32::NAN,
            knee: -1.,
            strength: 100.,
        }),
    };
    assert_eq!(broken.uniforms(), [1., 2., 8., 1., 0.25, 1., 1., 0.]);
}
#[cfg(test)]
#[test]
fn bad_occlusion_falls_back_to_defaults_and_clamps() {
    let broken = Occlusion {
        radius: f32::NAN,
        strength: f32::INFINITY,
        reach: f32::NEG_INFINITY,
    };
    assert_eq!(broken.clean(), Occlusion::default());
    let low = Occlusion {
        radius: -2.,
        strength: -0.5,
        reach: 0.,
    };
    assert_eq!(low.clean(), Occlusion { radius: 0.05, strength: 0., reach: 1. });
    let high = Occlusion {
        radius: 50.,
        strength: 4.,
        reach: 10000.,
    };
    assert_eq!(high.clean(), Occlusion { radius: 8., strength: 1., reach: 4000. });
}

impl Settings {
    /// Ease the current exposure toward a target. Keep this Settings value between frames.
    pub fn ease_exposure(&mut self, target: f32, dt: f32, half_life: f32) {
        if !target.is_finite() || !dt.is_finite() || dt <= 0. || !half_life.is_finite() {
            return;
        }
        let goal = target.clamp(0., 64.);
        self.exposure = if half_life <= 0. || !self.exposure.is_finite() {
            goal
        } else {
            goal + (self.exposure - goal) * (-dt / half_life).exp2()
        };
    }
}
#[test]
fn exposure_half_life() {
    let mut s = Settings { exposure: 0.82, ..Default::default() };
    for _ in 0..22 { s.ease_exposure(0.92, 0.01, 0.22); }
    assert!((s.exposure - 0.87).abs() < 1e-6);
}

fn post_pipeline(
    device: &w::Device,
    pipeline_layout: &w::PipelineLayout,
    shader: &w::ShaderModule,
    entry: &str,
    format: w::TextureFormat,
    blend: Option<w::BlendState>,
) -> w::RenderPipeline {
    device.create_render_pipeline(&w::RenderPipelineDescriptor {
        label: Some(entry),
        layout: Some(pipeline_layout),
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
            targets: &[Some(w::ColorTargetState {
                format,
                blend,
                write_mask: w::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview: None,
        cache: None,
    })
}

impl Post {
    pub(crate) fn grade(&mut self, d: &w::Device, code: Option<&str>) -> Result<(), String> {
        const BASE: &str = include_str!("post.wgsl");
        let mut src = BASE.to_owned();
        if let Some(code) = code {
            if code.len() > 65536 {
                return Err("grade exceeds 64 KiB".into());
            }
            let offset = src
                .rfind("return vec4f(c,1.);")
                .expect("post colour output");
            src.insert_str(offset, "c=gw_grade(c,p.uv);\n");
            src.push_str(code);
        }
        let layout = d.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            label: Some("custom post"),
            bind_group_layouts: &[&self.layout],
            push_constant_ranges: &[],
        });
        d.push_error_scope(w::ErrorFilter::Validation);
        let module = d.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("game grade"),
            source: w::ShaderSource::Wgsl(src.into()),
        });
        if let Some(err) = pollster::block_on(d.pop_error_scope()) {
            return Err(err.to_string());
        }
        d.push_error_scope(w::ErrorFilter::Validation);
        let candidate = post_pipeline(
            d,
            &layout,
            &module,
            "fs_final",
            crate::renderer::COLOR,
            None,
        );
        if let Some(err) = pollster::block_on(d.pop_error_scope()) {
            return Err(err.to_string());
        }
        self.last = candidate;
        Ok(())
    }
}
#[test]
fn invalid_grade_preserves_pipeline() -> anyhow::Result<()> {
    let mut r = crate::renderer::Renderer::headless()?;
    assert!(r.set_grade(None).is_err());
    r.enable_post(Settings::default());
    r.set_grade(Some(
        "fn gw_grade(c:vec3f, uv:vec2f)->vec3f {return c.bgr;}",
    ))
    .unwrap();
    assert!(r.set_grade(Some("fn gw_grade(bad input)")).is_err());
    r.set_grade(None).unwrap();
    Ok(())
}
