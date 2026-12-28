//! Single-pass world paths. Only the textured tier builds a terrain colour array.
use super::*;

pub(super) const SOURCE: &str = concat!(include_str!("compact.wgsl"), include_str!("machines.wgsl"));

pub(super) struct Pipelines {
    pub(super) machines: w::TextureView,
    atlas: w::TextureView,
    terrain: w::RenderPipeline,
    albedo: Option<crate::materials::albedo::Ground>,
    model: [w::RenderPipeline; 4],
    cue: w::RenderPipeline,
    group: w::BindGroup,
    globals: w::BindGroupLayout,
}

impl Pipelines {
    pub(super) fn new(
        r: &Renderer,
        camera: &w::Buffer,
        maps: &[[&[u8]; 3]; 6],
        multisample: bool,
    ) -> Result<Self, String> {
        let albedo = r
            .is_lightweight()
            .then(|| crate::materials::albedo::Ground::new(r, maps))
            .transpose()?;
        let d = r.device();
        let shader = d.create_shader_module(w::ShaderModuleDescriptor { label: Some("compact"), source: w::ShaderSource::Wgsl(SOURCE.into()) });
        let globals = d.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some("compact globals"),
            entries: &[machines::layout(),
                w::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: w::ShaderStages::VERTEX_FRAGMENT,
                    ty: w::BindingType::Buffer {
                        ty: w::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                w::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: w::ShaderStages::FRAGMENT,
                    ty: w::BindingType::Texture {
                        sample_type: w::TextureSampleType::Float { filterable: true },
                        view_dimension: w::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                w::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: w::ShaderStages::FRAGMENT,
                    ty: w::BindingType::Sampler(w::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let atlas = decals::cue_atlas(r, &[]);
        let machines = machines::empty(d);
        let group = Self::bind(d, &globals, camera, &atlas, &machines);
        let make = |vs: &str, fs: &str, buffers: &[w::VertexBufferLayout]| {
            let mut groups = vec![&globals];
            if fs == "textured_ground" {
                groups.push(&albedo.as_ref().unwrap().layout);
            }
            if fs == "coverage" || fs == "textured" {
                groups.push(r.paint.layout(d));
            }
            let layout = d.create_pipeline_layout(&w::PipelineLayoutDescriptor {
                label: Some(vs),
                bind_group_layouts: &groups,
                push_constant_ranges: &[],
            });
            d.create_render_pipeline(&w::RenderPipelineDescriptor {
                label: Some(vs),
                layout: Some(&layout),
                vertex: w::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    buffers,
                    compilation_options: Default::default(),
                },
                fragment: Some(w::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    targets: &[Some(w::ColorTargetState {
                        format: COLOR,
                        blend: (fs == "hint").then_some(w::BlendState::ALPHA_BLENDING),
                        write_mask: w::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                depth_stencil: Some(w::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: fs != "hint",
                    depth_compare: w::CompareFunction::GreaterEqual,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                primitive: Default::default(),
                multisample: w::MultisampleState {
                    count: if multisample { Multisample::COUNT } else { 1 },
                    ..Default::default()
                },
                multiview: None,
                cache: None,
            })
        };
        fn layout(stride: u64, attributes: &[w::VertexAttribute]) -> w::VertexBufferLayout<'_> {
            w::VertexBufferLayout {
                array_stride: stride,
                step_mode: w::VertexStepMode::Vertex,
                attributes,
            }
        }
        let terrain = make(
            "ground",
            if albedo.is_some() {
                "textured_ground"
            } else {
                "land"
            },
            &[layout(
                36,
                &w::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x3],
            )],
        );
        let attrs = w::vertex_attr_array![0=>Float32x3,1=>Float32x3];
        let vertex = layout(24, &attrs);
        let instances = w::VertexBufferLayout {
            array_stride: 4 * super::ROW as u64,
            step_mode: w::VertexStepMode::Instance,
            attributes: &w::vertex_attr_array![2=>Float32x3,3=>Float32x3,4=>Float32x3,6=>Float32x3,8=>Float32,10=>Float32x3,13=>Float32x2],
        };
        let normal = layout(12, &w::vertex_attr_array![7=>Float32x3]);
        let uv = layout(20, &w::vertex_attr_array![5=>Float32x4]);
        let model = std::array::from_fn(|i| {
            let mut inputs = vec![vertex.clone(), instances.clone()];
            if i >= 2 {
                inputs.push(uv.clone());
            }
            if i % 2 == 1 {
                inputs.push(normal.clone());
            }
            make(
                ["plain", "smooth_model", "painted", "rounded"][i],
                if i < 2 {
                    "solid"
                } else if albedo.is_some() {
                    "textured"
                } else {
                    "coverage"
                },
                &inputs,
            )
        });
        let cue = make(
            "cue",
            "hint",
            &[layout(
                40,
                &w::vertex_attr_array![0=>Float32x3,1=>Float32x2,2=>Float32x4,3=>Float32],
            )],
        );
        Ok(Self {
            terrain,
            albedo,
            model,
            cue,
            group,
            globals, machines, atlas,
        })
    }
    pub(super) fn update_material(
        &self,
        r: &Renderer,
        index: usize,
        m: &crate::materials::Prepared,
    ) -> Result<(), String> {
        if let Some(a) = &self.albedo {
            a.update(r, index, m)?;
        }
        Ok(())
    }

    fn bind(
        d: &w::Device,
        globals: &w::BindGroupLayout,
        camera: &w::Buffer,
        atlas: &w::TextureView,
        movements: &w::TextureView,
    ) -> w::BindGroup {
        let sampler = d.create_sampler(&w::SamplerDescriptor {
            mag_filter: w::FilterMode::Linear,
            min_filter: w::FilterMode::Linear,
            mipmap_filter: w::FilterMode::Linear,
            ..Default::default()
        });
        d.create_bind_group(&w::BindGroupDescriptor {
            label: Some("compact camera and cues"),
            layout: globals,
            entries: &[machines::entry(movements),
                w::BindGroupEntry {
                    binding: 0,
                    resource: camera.as_entire_binding(),
                },
                w::BindGroupEntry {
                    binding: 1,
                    resource: w::BindingResource::TextureView(atlas),
                },
                w::BindGroupEntry {
                    binding: 2,
                    resource: w::BindingResource::Sampler(&sampler),
                },
            ],
        })
    }

    pub(super) fn set_decals(&mut self, r: &Renderer, camera: &w::Buffer, atlas: w::TextureView) {
        self.group = Self::bind(r.device(), &self.globals, camera, &atlas, &self.machines);
        self.atlas = atlas;
    }

    pub(super) fn set_machines(&mut self, d: &w::Device, camera: &w::Buffer, view: w::TextureView) {
        self.group = Self::bind(d, &self.globals, camera, &self.atlas, &view);
        self.machines = view;
    }

    fn models(&self, pass: &mut w::RenderPass, batches: &[Batch], visible: &VisibleBatches) {
        let Some(instances) = &visible.buffer else {
            return;
        };
        pass.set_vertex_buffer(1, instances.slice(..));
        for run in &visible.runs {
            let b = mesh_for(batches, run);
            if run.range.is_empty() || b.count == 0 {
                continue;
            }
            pass.set_vertex_buffer(0, b.mesh.slice(..));
            if let Some(index) = &b.indices {
                pass.set_index_buffer(index.slice(..), w::IndexFormat::Uint32);
            }
            let draw = |pass: &mut w::RenderPass,
                        span: std::ops::Range<u32>,
                        mask: Option<(&crate::paint::Surface, &super::Stretch)>| {
                let span = span.start..span.end.min(b.count);
                if span.is_empty() {
                    return;
                }
                let k = 2 * usize::from(mask.is_some()) + usize::from(b.normals.is_some());
                pass.set_pipeline(&self.model[k]);
                pass.set_bind_group(0, &self.group, &[]);
                if let Some((s, uv)) = mask {
                    pass.set_bind_group(1, &s.group, &[]);
                    pass.set_vertex_buffer(2, uv.slice(..));
                }
                if let Some(n) = &b.normals {
                    pass.set_vertex_buffer(if mask.is_some() { 3 } else { 2 }, n.slice(..));
                }
                if b.indices.is_some() {
                    pass.draw_indexed(span, 0, run.range.clone());
                } else {
                    pass.draw(span, run.range.clone());
                }
            };
            if let Some(p) = &b.painted {
                for (range, s) in &p.sections {
                    draw(
                        pass,
                        range.clone(),
                        (s.cutout || self.albedo.is_some()).then_some((s, &p.uv)),
                    );
                }
            } else {
                draw(pass, 0..b.count, None);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &self,
        land: &Landscape,
        r: &Renderer,
        target: Option<&w::Texture>,
        player: Vec3,
        proj: Mat4,
        view: Mat4,
        camera: Camera<'_>,
        cutaway: Option<[f32; 4]>,
        streams: &mut Streams,
        models: Option<&[Batch]>,
        visible: Option<&VisibleBatches>,
        ui: &crate::overlay::Overlay,
        hud: Option<&w::Buffer>,
        mut sample: Option<&mut Sample>,
    ) {
        let vp = proj * view;
        let eye = match camera {
            Camera::Walk { sight, .. } => sight.eye,
            Camera::Scene { rig, .. } => rig.eye(),
            Camera::Map { .. } => Vec3::ZERO,
        };
        let pal = land.palette;
        let room = land.interior.filter(|_| land.interior_cover.is_none());
        let air = room.map_or(if land.night { pal.night_air } else { pal.air }, |i| {
            i.background
        });
        let ambient = room.map_or(pal.model_fill.above, |i| i.ambient);
        let key = land.key_direction.normalize_or(Vec3::Y);
        let haze = pal.haze;
        let mut data = [[0f32; 4]; 26 + crate::vfx::decal::FLOATS / 4];
        land.vfx.decals(
            bytemuck::cast_slice_mut(&mut data[26..]),
            vp,
            &land.decal_ids,
        );
        data[..4].copy_from_slice(&vp.to_cols_array_2d());
        data[4] = [player.x, player.z, 0., 0.];
        data[5] = eye.extend(land.water_seconds).to_array();
        data[6] = key.extend(land.twilight.clamp(0., 1.)).to_array();
        data[7] = ambient
            .extend((haze.far - haze.near).max(1.).recip())
            .to_array();
        data[8] = (pal.model_sun * room.map_or(1., |i| i.sun))
            .extend(haze.strength.clamp(0., 1.))
            .to_array();
        data[9] = air.extend(haze.near).to_array();
        data[10] = land.terrain_bands.unwrap_or_default();
        data[16][2] = if self.albedo.is_some() { 1. } else { 0. };
        if let Some(cutaway) = cutaway {
            data[16][1] = land.cutaway_amount;
            data[17] = cutaway;
        }
        let mut cues: Vec<[f32; 10]> = vec![];
        if let Camera::Walk { sight, .. } = camera {
            let screen = target.map_or(r.extent(), w::Texture::size);
            let cuts = cuts::uniforms(
                land.window,
                land.roof_cut,
                player,
                sight,
                vp,
                [r.extent().width, r.extent().height],
                [screen.width, screen.height],
            );
            data[11..16].copy_from_slice(bytemuck::cast_slice(&cuts));
            let right = view.row(0).truncate();
            let up = view.row(1).truncate();
            let reduced = land.access.reduced_motion;
            let mut far = crate::effects::EffectMesh::default();
            land.vfx.smoke_quads(view, proj, reduced, &mut far);
            let mesh = land.effects.build_mesh(eye, right, up, 0, reduced);
            let corners = |mesh: &crate::effects::EffectMesh| -> Vec<_> {
                mesh.indices.iter().map(|&i| mesh.vertices[i as usize]).collect()
            };
            for (v, mode) in corners(&far).into_iter().map(|v| (v, v.mode_layer[0]))
                .chain(corners(&mesh).into_iter().map(|v| (v, -1.)))
            {
                let [x, y, z] = v.pos;
                let [u, vv] = v.uv;
                let [red, g, b, a] = v.color;
                cues.push([x, y, z, u, vv, red, g, b, a, mode]);
            }
            let mut quad = |p: Vec3, x: Vec3, y: Vec3, mode: f32, [red, g, b, a]: [f32; 4]| {
                for [u, v] in [[0., 0.], [1., 0.], [1., 1.], [0., 0.], [1., 1.], [0., 1.]] {
                    let q = p + x * (u * 2. - 1.) + y * (v * 2. - 1.);
                    cues.push([q.x, q.y, q.z, u, v, red, g, b, a, mode]);
                }
            };
            for [p, x, y, color] in land.vfx.instances(view, proj, reduced) {
                quad(
                    Vec3::from_slice(&p),
                    Vec3::from_slice(&x),
                    Vec3::from_slice(&y),
                    p[3],
                    color,
                );
            }
            if !reduced {
                // A handful of deterministic motes per field block replaces the dense GPU field.
                let mut fields = Vec::new();
                land.vfx.fields(vp, &mut fields);
                for [origin, drift, [spread, cycle, curl, radius], color] in fields {
                    for i in 0..3 {
                        let seed = (drift[3] % 997.) * 0.618 + i as f32 * 2.0944;
                        let u = (origin[3] / cycle + seed).fract();
                        let (sin, cos) = (seed + std::f32::consts::TAU * u).sin_cos();
                        let p = Vec3::from_slice(&origin)
                            + Vec3::from_slice(&drift) * (cycle * u)
                            + Vec3::new(cos, sin * 0.3, sin) * (spread * 0.6 + curl * u);
                        let size = radius * (4. * u * (1. - u));
                        quad(p, right * size, up * size, 1., color);
                    }
                }
                for p in land.particles.instances(eye, sight.forward) {
                    quad(
                        Vec3::from_slice(&p),
                        right * p[3],
                        up * p[3],
                        1.,
                        p[4..].try_into().unwrap(),
                    );
                }
            }
        }
        if let Some((p, rad, color)) = land.lamp {
            data[18] = p.extend(rad).to_array();
            data[19] = color.extend(0.).to_array();
        }
        for (i, c) in land.tile_tints.iter().enumerate() {
            data[20 + i] = c.extend(1.).to_array();
        }
        data[19][3] = land.wheel_seconds;
        r.queue()
            .write_buffer(&land.camera, 0, bytemuck::cast_slice(&data));
        let effects = streams
            .effects_v
            .upload(r, "compact cues", bytemuck::cast_slice(&cues));
        if let Some(s) = sample.as_deref_mut() {
            *s = Sample {
                paint: s.paint,
                atlas: s.atlas,
                vertices: s.vertices,
                glyphs: s.glyphs,
                reuse_shadow: s.reuse_shadow,
                flat_models: s.flat_models,
                ..Default::default()
            };
            if let Some(v) = visible {
                s.visible_instances = v.placements.len();
                s.visible_triangles = v.triangles;
                s.skipped_instances = v.skipped;
                s.stand_in_instances = v.stand_in_instances;
            }
        }
        let clear = w::Color {
            r: air.x as f64,
            g: air.y as f64,
            b: air.z as f64,
            a: 1.,
        };
        r.paint_split(
            target,
            &land.msaa.borrow(),
            clear,
            r.native_for(target),
            true,
            |pass| {
                if land.count > 0 && !land.inside_terrain {
                    pass.set_pipeline(&self.terrain);
                    pass.set_bind_group(0, &self.group, &[]);
                    if let Some(a) = &self.albedo {
                        pass.set_bind_group(1, &a.group, &[]);
                    }
                    let count = land.draw_ground_mesh(pass, Some(vp));
                    if let Some(s) = sample.as_deref_mut() {
                        s.terrain_triangles = count;
                    }
                }
                if let (Some(b), Some(v)) = (models, visible) {
                    self.models(pass, b, v);
                }
                if let Some(buffer) = &effects {
                    pass.set_pipeline(&self.cue);
                    pass.set_bind_group(0, &self.group, &[]);
                    pass.set_vertex_buffer(0, buffer.slice(..));
                    pass.draw(0..cues.len() as u32, 0..1);
                }
            },
            |pass| {
                if let Some(buffer) = hud {
                    pass.set_pipeline(r.canvas_pipeline(target, &land.overlay));
                    pass.set_bind_group(0, &land.icons, &[]);
                    pass.set_bind_group(1, land.map_picture(), &[]);
                    pass.set_vertex_buffer(0, buffer.slice(..));
                    ui.submit(pass, r.hud_extent(target));
                }
            },
        );
    }
}

#[test]
fn minimum_skips_optional_assets_and_passes() {
    let mut r = Renderer::headless_compact().unwrap();
    r.enable_post(Default::default());
    assert!(r.is_compact() && r.post_settings().is_none());
    eprintln!("{} {:?}", r.info.name, r.info.backend);
    let maps = [[b"bad".as_slice(); 3]; 6];
    let vertices = [
        [-2., 0., -2., 1., 0., 0., 0., 0., 0.],
        [2., 0., -2., 1., 0., 0., 0., 0., 0.],
        [0., 0., 2., 1., 0., 0., 0., 0., 0.],
    ];
    let mut l = Landscape::try_configured(&r, &vertices, &[0, 2, 1], &maps, true, true).unwrap();
    assert!(l.full.is_none());
    assert_eq!(l.samples(), 1);
    assert_eq!(l.shadow_cascades(), 0);
    l.terrain_shadows = true;
    let mut s = Sample::default();
    l.draw_sampled(
        &r,
        None,
        Vec3::ZERO,
        Camera::Walk {
            sight: Sight::shoulder(Vec3::ZERO, 0., -0.3, 5.),
            models: &[],
        },
        &mut s,
        |_| {},
    );
    assert_eq!(s.shadow_triangles, 0);
    assert_eq!(s.terrain_triangles, 1);
    let image = r.readback().unwrap();
    assert!(image.pixels().any(|p| p[0] > 30 && p[1] < 10));
}

#[test]
fn compact_masks_share_and_survive_missing_art() {
    use crate::paint::{load, mask_fallbacks, tile_stats};
    let r = Renderer::headless_compact().unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(320, 64, image::Rgba([0, 0, 0, 0]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let mut t = gw_assets::Texture {
        bytes: png.into_inner(),
        wrap: [gw_assets::Wrap::Repeat; 2],
    };
    let mut m = gw_assets::Material {
        base: Some(0),
        normal: Some(5),
        ..Default::default()
    };
    let surfaces = |m: &gw_assets::Material, t: &gw_assets::Texture| {
        load(&r, std::slice::from_ref(m), std::slice::from_ref(t))
            .unwrap()
            .remove(0)
    };
    assert!(!surfaces(&m, &t).cutout);
    assert_eq!(tile_stats(&r).uploads, 0);
    m.cutoff = Some(0.5);
    let mask = surfaces(&m, &t);
    let copy = surfaces(&m, &t);
    assert!(mask.cutout && copy.cutout);
    assert_eq!(tile_stats(&r).uploads, 1);
    assert!(crate::paint::resident_tile_bytes(&r) <= 128 * 128 * 6);
    let l = Landscape::try_configured(&r, &[], &[], &[[&[]; 3]; 6], false, false).unwrap();
    let draw = |surface| {
        let mut actor = Batch::new(
            &r,
            &[
                [-2., 0., 0., 0., 1., 0.],
                [2., 0., 0., 0., 1., 0.],
                [0., 3., 0., 0., 1., 0.],
            ],
        )
        .smooth(&r, &[[0., 0., 1.]; 3])
        .unwrap()
        .paint(&r, &[[0.5, 0.5]; 3], &[(0..3, Some(surface))])
        .unwrap();
        actor.place(&r, &[[0., 0., 0., 1., 0.]]);
        l.draw(
            &r,
            None,
            Vec3::ZERO,
            Camera::Walk {
                sight: Sight {
                    eye: Vec3::new(0., 1., 4.),
                    forward: -Vec3::Z,
                },
                models: &[actor],
            },
            |_| {},
        );
        let image = r.readback().unwrap();
        *image.get_pixel(image.width() / 2, image.height() / 2)
    };
    t.bytes = vec![0];
    let solid = surfaces(&m, &t);
    assert!(!solid.cutout);
    assert_eq!(mask_fallbacks(&r), 1);
    let a = draw(mask);
    let b = draw(solid);
    assert_ne!(a, b);
    assert!(b[1] > b[0]);
    drop(copy);
    assert_eq!(tile_stats(&r).resident, 0);
}

#[test]
fn compact_projected_combat_cues() {
    let r = Renderer::headless_compact().unwrap();
    let vertices = [
        [-5., -0.5, -5., 0.28, 0.28, 0.28, 0., 0., 0.],
        [5., -0.5, -5., 0.28, 0.28, 0.28, 0., 0., 0.],
        [-5., 0.5, 5., 0.28, 0.28, 0.28, 0., 0., 0.],
        [5., 0.5, 5., 0.28, 0.28, 0.28, 0., 0., 0.],
    ];
    let mut l = Landscape::try_configured(
        &r,
        &vertices,
        &[0, 2, 1, 2, 3, 1],
        &[[&[]; 3]; 6],
        false,
        false,
    )
    .unwrap();
    let image = |name: &str| {
        if let Ok(dir) = std::env::var("GW_CUE_ART") {
            return image::open(std::path::Path::new(&dir).join(name))
                .unwrap()
                .into_rgba8();
        }
        image::RgbaImage::from_fn(512, 512, |x, y| {
            let d = (x as f32 - 256.).hypot(y as f32 - 256.);
            image::Rgba([
                255,
                255,
                255,
                if (177. ..198.).contains(&d) { 255 } else { 0 },
            ])
        })
    };
    let ring = image("hero_target.png");
    let hit = image("fireball.png");
    let pictures = [
        (
            "hero",
            ring.as_raw().as_slice(),
            ring.width(),
            ring.height(),
        ),
        ("hit", hit.as_raw().as_slice(), hit.width(), hit.height()),
    ];
    l.decal_images(&r, &pictures).unwrap();
    let fx=l.parse_effect(r#"{"advanced":{"decals":[{"pattern":{"image":"hero"},"radius":0.9,"depth":0.32,"life":0,"fade":0}]}}"#).unwrap();
    let impact=l.parse_effect(r#"{"advanced":{"decals":[{"pattern":{"image":"hit"},"radius":0.8,"life":0.2,"fade":0.1}]}}"#).unwrap();
    let draw = |l: &Landscape, name: &str| {
        let eye = Vec3::new(0., 4., 3.);
        l.draw(
            &r,
            None,
            Vec3::ZERO,
            Camera::Walk {
                sight: Sight {
                    eye,
                    forward: -eye.normalize(),
                },
                models: &[],
            },
            |_| {},
        );
        let im = r.readback().unwrap();
        if let Ok(dir) = std::env::var("GW_CUE_PROOF") {
            im.save(std::path::Path::new(&dir).join(format!("{name}.png")))
                .unwrap();
        }
        im
    };
    let base = draw(&l, "00-base");
    let id = l.vfx.play(&fx, Vec3::ZERO, -Vec3::X, 1).unwrap();
    let target = draw(&l, "01-target");
    assert!(l.vfx.decal_color(id, 0, glam::vec4(3.6, 0.085, 0.042, 1.)));
    let pulse = draw(&l, "02-pulse");
    let count = |a: &image::RgbaImage, b: &image::RgbaImage| {
        a.pixels().zip(b.pixels()).filter(|(p, q)| p != q).count()
    };
    let red = pulse
        .pixels()
        .zip(base.pixels())
        .filter(|(p, q)| p != q && p[0].saturating_sub(p[1]) > 40)
        .count();
    let changed = count(&target, &base);
    assert!(
        changed > 500 && red > 100 && count(&target, &pulse) > 500,
        "changed={changed} red={red}"
    );
    l.decal_images(&r, &[pictures[1], pictures[0]]).unwrap();
    assert!(draw(&l, "03-rebind") == pulse);
    l.vfx.play(&impact, Vec3::ZERO, Vec3::X, 2).unwrap();
    let hit = count(&draw(&l, "04-hit"), &pulse);
    assert!(hit > 500);
    eprintln!("target pixels {changed}, pulse red {red}, impact pixels {hit}");
    l.vfx.advance(0.3);
    assert!(draw(&l, "05-expired") == pulse);
    l.vfx.stop(id, true);
    assert!(draw(&l, "06-clear") == base);
    l.vfx.play(&fx, Vec3::ZERO, Vec3::Y, 3).unwrap();
    assert!(draw(&l, "07-above") == base);
}

#[test]
fn compact_hot_materials_keep_hue_and_detail() {
    let r = Renderer::headless_compact().unwrap();
    let mut l = Landscape::try_configured(&r, &[], &[], &[[&[]; 3]; 6], false, false).unwrap();
    l.palette.model_fill.above = Vec3::ONE;
    l.palette.model_sun = Vec3::ZERO;
    let draw = |scale: f32| {
        let mut b = Batch::new(
            &r,
            &[
                [-2., 0., 0., scale, scale * 0.9, scale * 0.8],
                [2., 0., 0., scale, scale * 0.9, scale * 0.8],
                [0., 3., 0., scale, scale * 0.9, scale * 0.8],
            ],
        );
        b.place(&r, &[[0., 0., 0., 1., 0.]]);
        l.draw(
            &r,
            None,
            Vec3::ZERO,
            Camera::Walk {
                sight: Sight {
                    eye: Vec3::new(0., 1., 4.),
                    forward: -Vec3::Z,
                },
                models: &[b],
            },
            |_| {},
        );
        let im = r.readback().unwrap();
        im.get_pixel(im.width() / 2, im.height() / 2).0
    };
    let mid = draw(0.5);
    let hot = draw(1.4);
    let bright = draw(2.8);
    eprintln!("linear 0.5 / 1.4 / 2.8 at center {mid:?} {hot:?} {bright:?}");
    assert!((186..=190).contains(&mid[0]));
    assert!(mid[0] < hot[0] && hot[0] < bright[0] && bright[0] <= 250);
    for p in [hot, bright] {
        assert!(p[0] > p[1] && p[1] > p[2]);
    }
}

#[test]
fn lightweight_samples_color_only_and_keeps_cutouts() {
    let mut r = Renderer::headless_lightweight().unwrap();
    assert!(r.is_lightweight() && !r.is_compact());
    let plan = r.plan();
    assert_eq!(
        plan.target_floor_bytes,
        u64::from(plan.extent[0]) * u64::from(plan.extent[1]) * 8
    );
    r.enable_post(Default::default());
    assert!(r.post_settings().is_none());
    let png = |size, color| {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(size, size, image::Rgba(color))
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    };
    let green = png(256, [2, 204, 12, 255]);
    let maps = [[green.as_slice(), b"unused", b"unused"]; 6];
    let mesh = [
        [-6., 0., -6., 1., 1., 1., 4., 0., 0.],
        [6., 0., -6., 1., 1., 1., 4., 1., 0.],
        [-6., 0., 6., 1., 1., 1., 4., 0., 1.],
        [6., 0., 6., 1., 1., 1., 4., 1., 1.],
    ];
    let l = Landscape::try_configured(&r, &mesh, &[0, 2, 1, 2, 3, 1], &maps, true, true).unwrap();
    assert!(l.full.is_none() && l.samples() == 1 && l.shadow_cascades() == 0);
    let draw = |models: &[Batch], name: &str| {
        let eye = Vec3::new(0., 2., 4.);
        l.draw(
            &r,
            None,
            Vec3::ZERO,
            Camera::Walk {
                sight: Sight {
                    eye,
                    forward: (Vec3::Y - eye).normalize(),
                },
                models,
            },
            |_| {},
        );
        let im = r.readback().unwrap();
        if let Ok(dir) = std::env::var("GW_CUE_PROOF") {
            im.save(std::path::Path::new(&dir).join(format!("10-{name}.png")))
                .unwrap();
        }
        im
    };
    let base = draw(&[], "ground");
    assert!(base.pixels().filter(|p| p[1] > 100 && p[0] < 15).count() > 40000);
    let actor = |alpha| {
        let m = gw_assets::Material {
            base: Some(0),
            normal: Some(1),
            occlusion: Some(1),
            rough: Some(1),
            cutoff: (alpha == 0).then_some(0.4),
            ..Default::default()
        };
        let textures = [png(32, [220, 8, 5, alpha]), b"optional, corrupt".to_vec()].map(|bytes| {
            gw_assets::Texture {
                bytes,
                wrap: [gw_assets::Wrap::Repeat; 2],
            }
        });
        let surfaces = crate::paint::load(&r, &[m], &textures).unwrap();
        let mut b = Batch::new(
            &r,
            &[
                [-1., 0., 0., 1., 1., 1.],
                [1., 0., 0., 1., 1., 1.],
                [0., 2.5, 0., 1., 1., 1.],
            ],
        )
        .paint(
            &r,
            &[[0., 0.], [1., 0.], [0.5, 1.]],
            &[(0..3, Some(surfaces[0].clone()))],
        )
        .unwrap();
        b.place(&r, &[[0., 0., 0., 1., 0.]]);
        b
    };
    let frame = draw(&[actor(255)], "paint");
    let red = frame.pixels().filter(|p| p[0] > 100 && p[1] < 20).count();
    let green = frame.pixels().filter(|p| p[1] > 100 && p[0] < 15).count();
    eprintln!(
        "lightweight red model {red} green terrain {green}, floor {} bytes",
        r.plan().target_floor_bytes
    );
    assert!(red > 10000 && green > 40000);
    assert_eq!(crate::paint::tile_stats(&r).uploads, 1);
    assert!(draw(&[actor(0)], "cutout") == base);
    let blue = png(256, [3, 4, 192, 255]);
    let reload = crate::materials::Prepared::decode([&blue; 3], 256).unwrap();
    assert!(l.update_material(&r, 6, &reload).is_err());
    l.update_material(&r, 4, &reload).unwrap();
    assert!(
        draw(&[], "reloaded")
            .pixels()
            .filter(|p| p[2] > 100 && p[1] < 10)
            .count()
            > 40000
    );
}
