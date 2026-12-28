//! Large HUD picture sets tiled across texture-array layers when exceeding device limits, checked on real pixels.
//! Set GW_ART_PREVIEWS to a directory to keep art-set.png.
use glam::{Mat4, UVec2, Vec2, Vec3, vec2};
use image::{Rgba, RgbaImage};
use std::{collections::HashSet, sync::LazyLock, time::Duration};
use world_viewer::{
    action_strip::{Slot, Strip},
    font::{FONT, Type},
    landscape::{Camera, Canvas, Landscape},
    overlay::{Overlay, srgb},
    renderer::Renderer,
    sprites::{Clip, Mode, Region, Sprite},
    widgets::{
        ArtBook, Buttons, Rect, Theme,
        guide::{Group, Guide},
    },
};

static HEADING: LazyLock<Type> = LazyLock::new(|| Type::new(FONT, 24.));
static SMALL: LazyLock<Type> = LazyLock::new(|| Type::new(FONT, 15.));
static PREVIEW_HEADING: LazyLock<Type> = LazyLock::new(|| Type::new(FONT, 20.));
static PREVIEW_SMALL: LazyLock<Type> = LazyLock::new(|| Type::new(FONT, 13.));
static TINY: LazyLock<Type> = LazyLock::new(|| Type::new(FONT, 10.));

fn theme() -> Theme {
    Theme {
        surface: [0.02, 0.03, 0.05],
        raised: [0.06, 0.08, 0.12],
        border: [0.18, 0.22, 0.28],
        accent: [0.92, 0.72, 0.28],
        text: [0.91, 0.89, 0.84],
        muted: [0.42, 0.46, 0.52],
        positive: [0.22, 0.78, 0.42],
        heading: &HEADING,
        small: &SMALL,
    }
}

fn plain_maps() -> [[&'static [u8]; 3]; 6] {
    let png = |pixel: [u8; 4]| -> &'static [u8] {
        let mut out = std::io::Cursor::new(Vec::new());
        RgbaImage::from_pixel(512, 512, Rgba(pixel))
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner().leak()
    };
    [[
        png([40, 44, 50, 255]),
        png([128, 128, 255, 255]),
        png([255, 220, 0, 255]),
    ]; 6]
}

fn ground() -> (Vec<[f32; 9]>, Vec<u32>) {
    let v = [[-20., -20.], [20., -20.], [-20., 20.], [20., 20.]]
        .map(|[x, z]| [x, 0., z, 0.1, 0.1, 0.1, 0., x, z]);
    (v.to_vec(), vec![0, 2, 1, 1, 2, 3])
}

fn near(pixel: [u8; 4], rgb: [u8; 3]) -> bool {
    pixel[3] == 255 && (0..3).all(|i| pixel[i].abs_diff(rgb[i]) <= 2)
}

fn fnv1a_vertices(vertices: &[[f32; 9]]) -> (usize, u64) {
    let bytes: &[u8] = bytemuck::cast_slice(vertices);
    let mut h = 0xcbf29ce484222325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    (vertices.len(), h)
}

fn linear_to_srgb_u8(c: f32) -> u8 {
    let c = c.clamp(0., 1.);
    let s = if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1. / 2.4) - 0.055
    };
    (s * 255.).round() as u8
}

fn srgb_u8_to_linear(rgb: [u8; 3]) -> glam::Vec3 {
    let ch = rgb.map(|v| {
        let c = v as f32 / 255.;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    glam::Vec3::from_array(ch)
}

/// True when `pixel` is an 8-bit sRGB encoding of some linear blend `(1 - t) * a + t * b`.
fn on_linear_segment(pixel: [u8; 4], a: [u8; 3], b: [u8; 3]) -> bool {
    if pixel[3] != 255 {
        return false;
    }
    let p = srgb_u8_to_linear([pixel[0], pixel[1], pixel[2]]);
    let la = srgb_u8_to_linear(a);
    let lb = srgb_u8_to_linear(b);
    let ab = lb - la;
    let len2 = ab.length_squared();
    let t = if len2 > 1e-10 {
        ((p - la).dot(ab) / len2).clamp(0., 1.)
    } else {
        0.
    };
    let expected = la + ab * t;
    let rgb = [
        linear_to_srgb_u8(expected.x),
        linear_to_srgb_u8(expected.y),
        linear_to_srgb_u8(expected.z),
    ];
    (0..3).all(|i| pixel[i].abs_diff(rgb[i]) <= 2)
}

/// Bijective assignment of 1,300 distinct RGB colours from a 12×12×12 lattice (step 20, 20..=240).
fn unique_color(slot: usize) -> [u8; 3] {
    // 12^3 - 1 = 1727 = 11 * 157; 499 is coprime to 1727, spreading consecutive indices far apart.
    let n = ((slot * 499) % 1727) + 1;
    let r = 20 + ((n % 12) as u8) * 20;
    let g = 20 + (((n / 12) % 12) as u8) * 20;
    let b = 20 + (((n / 144) % 12) as u8) * 20;
    [r, g, b]
}

fn bordered_picture(side: u32, centre: [u8; 3], border: [u8; 3]) -> RgbaImage {
    RgbaImage::from_fn(side, side, |x, y| {
        let edge = x == 0 || y == 0 || x + 1 == side || y + 1 == side;
        let [r, g, b] = if edge { border } else { centre };
        Rgba([r, g, b, 255])
    })
}

/// Rich asymmetric pattern so any shift, flip, crop or filter drift alters pixels.
fn patterned_picture(side: u32, index: usize) -> RgbaImage {
    let base = unique_color(index * 2);
    let accent = unique_color(index * 2 + 1);
    let notch = [
        255 - base[0] / 2,
        40 + (index as u8).wrapping_mul(53) % 190,
        40 + (index as u8).wrapping_mul(97) % 190,
    ];
    RgbaImage::from_fn(side, side, |x, y| {
        let rgb = if x == 0 || y == 0 || x + 1 == side || y + 1 == side {
            accent
        } else if x < 5 && y < 5 {
            notch
        } else if (x + y + (index as u32 % 7)).is_multiple_of(5) {
            [accent[0], base[1], accent[2]]
        } else if ((x / 4) ^ (y / 4) ^ (index as u32)) & 1 == 0 {
            base
        } else {
            [
                ((u16::from(base[0]) + u16::from(accent[0])) / 2) as u8,
                ((u16::from(base[1]) + u16::from(notch[1])) / 2) as u8,
                ((u16::from(base[2]) + u16::from(accent[2])) / 2) as u8,
            ]
        };
        Rgba([rgb[0], rgb[1], rgb[2], 255])
    })
}

/// Distinct 64×64 glyph emblem: outer frame, corner ticks, orientation pip and a 5×5 stroke rune.
fn glyph_picture(index: usize) -> RgbaImage {
    // Give the 4 cells of each 2×2 tiled layer strongly contrasting palettes.
    let palettes: [([u8; 3], [u8; 3], [u8; 3]); 6] = [
        ([34, 24, 16], [242, 194, 98], [255, 238, 190]),
        ([16, 34, 44], [92, 206, 238], [210, 248, 255]),
        ([38, 18, 26], [236, 108, 134], [255, 214, 224]),
        ([18, 36, 24], [104, 218, 142], [214, 252, 224]),
        ([30, 20, 44], [182, 132, 244], [234, 218, 255]),
        ([40, 28, 16], [244, 152, 82], [255, 226, 196]),
    ];
    let (bg, frame, ink) = palettes[(index % 4 + (index / 4) * 3) % palettes.len()];
    // Build a non-empty 25-bit pattern unique across all 650 indices.
    let code = ((index as u32).wrapping_mul(0x9E3779B9) ^ ((index as u32) * 7919 + 0x15A5))
        & 0x01FF_FFFF
        | (1 << (index % 25))
        | (1 << 12);

    RgbaImage::from_fn(64, 64, |x, y| {
        let on_outer = !(2..62).contains(&x) || !(2..62).contains(&y);
        let on_inner_gap = !on_outer && (!(5..59).contains(&x) || !(5..59).contains(&y));
        let corner_tick = !(8..56).contains(&x)
            && !(8..56).contains(&y)
            && (!(4..60).contains(&x) || !(4..60).contains(&y));
        // Top-left orientation pip inside the margin so mirroring or rotation is obvious.
        let top_left_pip = (6..11).contains(&x) && (6..11).contains(&y);

        let rune = if (12..52).contains(&x) && (12..52).contains(&y) {
            let gx = (x - 12) / 8;
            let gy = (y - 12) / 8;
            let lx = (x - 12) % 8;
            let ly = (y - 12) % 8;
            let bit = (code >> (gy * 5 + gx)) & 1 != 0;
            let right = gx < 4 && ((code >> (gy * 5 + gx + 1)) & 1 != 0);
            let down = gy < 4 && ((code >> ((gy + 1) * 5 + gx)) & 1 != 0);
            let node = bit && (1..7).contains(&lx) && (1..7).contains(&ly);
            let h_bridge = bit && right && lx >= 5 && (2..6).contains(&ly);
            let v_bridge = bit && down && ly >= 5 && (2..6).contains(&lx);
            node || h_bridge || v_bridge
        } else {
            false
        };

        let rgb = if on_outer || corner_tick {
            frame
        } else if top_left_pip || rune {
            ink
        } else if on_inner_gap {
            [bg[0] / 2, bg[1] / 2, bg[2] / 2]
        } else {
            bg
        };
        Rgba([rgb[0], rgb[1], rgb[2], 255])
    })
}

#[test]
fn a_set_that_fits_is_drawn_as_before() -> anyhow::Result<()> {
    // Verify standalone Overlay vertex baselines recorded before any tiling edits.
    let mut standalone = Overlay::new(Mat4::IDENTITY);
    standalone.icon(vec2(24., 36.), vec2(64., 64.), 17);
    assert_eq!(fnv1a_vertices(standalone.vertices()), (6, 0xb6fdcbc9de0d0fdb));

    let mut standalone = Overlay::new(Mat4::IDENTITY);
    standalone.draw_sprite(Sprite::centered(
        Region::layer(23),
        vec2(120., 80.),
        vec2(48., 48.),
    ));
    assert_eq!(fnv1a_vertices(standalone.vertices()), (6, 0xfb7ab63b723f3b47));

    let mut standalone = Overlay::new(Mat4::IDENTITY);
    standalone.draw_sprite(Sprite::centered(
        Region::cell(7, UVec2::new(64, 64), UVec2::new(2, 2), 3).unwrap(),
        vec2(200., 140.),
        vec2(32., 32.),
    ));
    assert_eq!(fnv1a_vertices(standalone.vertices()), (6, 0x40db826ff33011e5));

    let mut r = Renderer::headless()?;
    r.resize_frame(1008, 630);
    let (v, idx) = ground();
    let mut scene = Landscape::configured(&r, &v, &idx, &plain_maps(), false, true);
    scene.interface_scale = 1080. / 630.;
    let camera = Camera::Map {
        heading: 0.,
        span: 40.,
    };
    let pictures: Vec<RgbaImage> = (0..40).map(|i| patterned_picture(64, i)).collect();
    let banner = RgbaImage::new(1, 1);
    let device_limit = r.device().limits().max_texture_array_layers;
    assert!(device_limit >= 40);

    let paint_all = |ui: &mut Overlay,
                     icon_hash: &mut (usize, u64),
                     sprite_hash: &mut (usize, u64)| {
        // Record single-picture vertices emitted on the Landscape-supplied Overlay first.
        ui.icon(vec2(24., 36.), vec2(64., 64.), 17);
        *icon_hash = fnv1a_vertices(ui.vertices());
        ui.draw_sprite(Sprite::centered(
            Region::layer(23),
            vec2(120., 80.),
            vec2(48., 48.),
        ));
        *sprite_hash = fnv1a_vertices(&ui.vertices()[6..]);

        // Clear over them with the full 40-picture sheet (8 × 5 grid at native 64×64).
        ui.rect(Vec2::ZERO, vec2(1008., 630.), [0.01, 0.015, 0.02], 1.);
        for i in 0..40u32 {
            let col = (i % 8) as f32;
            let row = (i / 8) as f32;
            let at = vec2(24. + col * 76., 24. + row * 76.);
            if i.is_multiple_of(2) {
                ui.icon(at, vec2(64., 64.), i);
            } else {
                ui.draw_sprite(Sprite::centered(
                    Region::layer(i),
                    at + vec2(32., 32.),
                    vec2(64., 64.),
                ));
            }
        }
    };

    let mut captured_vertices = Vec::new();
    scene.set_art(&r, &pictures, &banner);
    let (mut icon_a, mut sprite_a) = ((0, 0), (0, 0));
    scene.draw(&r, None, Vec3::ZERO, camera, |ui| {
        paint_all(ui, &mut icon_a, &mut sprite_a);
        captured_vertices = ui.vertices().to_vec();
    });
    let frame_default = r.readback()?;
    assert_eq!(icon_a, (6, 0xb6fdcbc9de0d0fdb));
    assert_eq!(sprite_a, (6, 0xfb7ab63b723f3b47));

    // Render the exact same 40-picture vertices through the verbatim pre-change canvas.wgsl
    // (before `icon_grid` and `cell` existed) and confirm byte-identical pixels on the GPU.
    let frame_pre_change_shader =
        render_with_pre_change_canvas_wgsl(&r, &pictures, &banner, &captured_vertices)?;
    assert!(
        frame_default == frame_pre_change_shader,
        "1x1 icon_grid canvas.wgsl differed from pre-change canvas.wgsl"
    );

    scene.set_art_within(&r, &pictures, &banner, device_limit);
    let (mut icon_b, mut sprite_b) = ((0, 0), (0, 0));
    scene.draw(&r, None, Vec3::ZERO, camera, |ui| {
        paint_all(ui, &mut icon_b, &mut sprite_b);
    });
    let frame_within = r.readback()?;
    assert_eq!(icon_b, (6, 0xb6fdcbc9de0d0fdb));
    assert_eq!(sprite_b, (6, 0xfb7ab63b723f3b47));
    assert!(
        frame_default == frame_within,
        "set_art and set_art_within(.., device_limit) differed"
    );

    // Passing a limit above the device's clamps to the device limit and stays byte-identical.
    scene.set_art_within(&r, &pictures, &banner, u32::MAX);
    let (mut icon_c, mut sprite_c) = ((0, 0), (0, 0));
    scene.draw(&r, None, Vec3::ZERO, camera, |ui| {
        paint_all(ui, &mut icon_c, &mut sprite_c);
    });
    assert!(frame_default == r.readback()?);
    assert_eq!(icon_c, icon_a);
    assert_eq!(sprite_c, sprite_a);

    // Also respect OpenGL's extra padding layer for square multiple-of-six arrays at count == limit.
    scene.set_art(&r, &pictures[..6], &banner);
    scene.draw(&r, None, Vec3::ZERO, camera, |ui| {
        ui.rect(Vec2::ZERO, vec2(1008., 630.), [0.; 3], 1.);
        for i in 0..6u32 {
            ui.icon(vec2(20. + i as f32 * 72., 20.), vec2(64., 64.), i);
        }
    });
    let six_default = r.readback()?;
    scene.set_art_within(&r, &pictures[..6], &banner, 6);
    scene.draw(&r, None, Vec3::ZERO, camera, |ui| {
        ui.rect(Vec2::ZERO, vec2(1008., 630.), [0.; 3], 1.);
        for i in 0..6u32 {
            ui.icon(vec2(20. + i as f32 * 72., 20.), vec2(64., 64.), i);
        }
    });
    assert!(six_default == r.readback()?, "GL 6-layer square boundary differed");
    Ok(())
}

/// Draw `vertices` with the verbatim pre-change `canvas.wgsl` (no `icon_grid` uniform or `cell` varying).
fn render_with_pre_change_canvas_wgsl(
    r: &Renderer,
    layers: &[RgbaImage],
    banner: &RgbaImage,
    vertices: &[[f32; 9]],
) -> anyhow::Result<RgbaImage> {
    use wgpu::{self as w, util::DeviceExt};
    use world_viewer::renderer::{COLOR, DEPTH, Multisample};

    const PRE_CHANGE_WGSL: &str = r#"
struct UiVertex { @builtin(position) clip:vec4f, @location(0) p:vec3f, @location(1) color:vec3f, @location(2) uv:vec3f }
@vertex fn vs_ui(@location(0) p:vec3f,@location(1) color:vec3f,@location(2) uv:vec3f)->UiVertex {
    return UiVertex(vec4f(p.xy,0.,1.),p,color,uv);
}
@group(0) @binding(5) var icons:texture_2d_array<f32>;
@group(0) @binding(6) var icon_filter:sampler;
@group(0) @binding(7) var coverage:texture_2d<f32>;
@group(0) @binding(8) var artwork:texture_2d<f32>;
@group(1) @binding(0) var overview:texture_2d<f32>;
@fragment fn fs_ui(v:UiVertex)->@location(0) vec4f {
    if v.p.z< -3.5 {
        if abs(v.color.x)+abs(v.color.y)>v.color.z || any(abs(v.uv.xy-0.5)>vec2f(0.5)){return vec4f(0.);}
        return textureSampleLevel(overview,icon_filter,v.uv.xy,0.);
    }
    if v.p.z< -2.5 {return textureSampleLevel(artwork,icon_filter,v.uv.xy,0.);}
    if v.p.z< -1.5 {return vec4f(v.color,textureSampleLevel(coverage,icon_filter,v.uv.xy,0.).r);}
    if v.p.z<0. {
        let pixel=textureSampleLevel(icons,icon_filter,v.uv.xy,i32(round(v.uv.z)),0.);
        return pixel * vec4f(v.color,-v.p.z);
    }
    return vec4f(v.color,v.p.z);
}
"#;
    let d = r.device();
    let shader = d.create_shader_module(w::ShaderModuleDescriptor {
        label: Some("pre-change canvas.wgsl"),
        source: w::ShaderSource::Wgsl(PRE_CHANGE_WGSL.into()),
    });
    let pipeline = d.create_render_pipeline(&w::RenderPipelineDescriptor {
        label: Some("pre-change 2D canvas"),
        layout: None,
        vertex: w::VertexState {
            module: &shader,
            entry_point: Some("vs_ui"),
            compilation_options: Default::default(),
            buffers: &[w::VertexBufferLayout {
                array_stride: 36,
                step_mode: w::VertexStepMode::Vertex,
                attributes: &w::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x3],
            }],
        },
        fragment: Some(w::FragmentState {
            module: &shader,
            entry_point: Some("fs_ui"),
            compilation_options: Default::default(),
            targets: &[Some(w::ColorTargetState {
                format: COLOR,
                blend: Some(w::BlendState::ALPHA_BLENDING),
                write_mask: w::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: Some(w::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: false,
            depth_compare: w::CompareFunction::Always,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: w::MultisampleState {
            count: 1,
            ..Default::default()
        },
        multiview: None,
        cache: None,
    });
    let (width, height) = layers[0].dimensions();
    let icons_tex = d.create_texture(&w::TextureDescriptor {
        label: None,
        size: w::Extent3d {
            width,
            height,
            depth_or_array_layers: layers.len() as u32,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        format: COLOR,
        usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (i, img) in layers.iter().enumerate() {
        let mut dest = icons_tex.as_image_copy();
        dest.origin.z = i as u32;
        r.queue().write_texture(
            dest,
            img.as_raw(),
            w::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            w::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    }
    let icons_view = icons_tex.create_view(&w::TextureViewDescriptor {
        dimension: Some(w::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let coverage = d.create_texture_with_data(
        r.queue(),
        &w::TextureDescriptor {
            label: None,
            size: w::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: w::TextureFormat::R8Unorm,
            usage: w::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        w::util::TextureDataOrder::LayerMajor,
        &[0u8],
    );
    let art = d.create_texture_with_data(
        r.queue(),
        &w::TextureDescriptor {
            label: None,
            size: w::Extent3d {
                width: banner.width(),
                height: banner.height(),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: COLOR,
            usage: w::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        w::util::TextureDataOrder::LayerMajor,
        banner.as_raw(),
    );
    let overview = d.create_texture_with_data(
        r.queue(),
        &w::TextureDescriptor {
            label: None,
            size: w::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: w::TextureFormat::Rgba8Unorm,
            usage: w::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        w::util::TextureDataOrder::LayerMajor,
        &[0u8; 4],
    );
    let sampler = d.create_sampler(&w::SamplerDescriptor {
        mag_filter: w::FilterMode::Linear,
        min_filter: w::FilterMode::Linear,
        ..Default::default()
    });
    let g0 = d.create_bind_group(&w::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            w::BindGroupEntry {
                binding: 5,
                resource: w::BindingResource::TextureView(&icons_view),
            },
            w::BindGroupEntry {
                binding: 6,
                resource: w::BindingResource::Sampler(&sampler),
            },
            w::BindGroupEntry {
                binding: 7,
                resource: w::BindingResource::TextureView(
                    &coverage.create_view(&Default::default()),
                ),
            },
            w::BindGroupEntry {
                binding: 8,
                resource: w::BindingResource::TextureView(&art.create_view(&Default::default())),
            },
        ],
    });
    let g1 = d.create_bind_group(&w::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(1),
        entries: &[w::BindGroupEntry {
            binding: 0,
            resource: w::BindingResource::TextureView(&overview.create_view(&Default::default())),
        }],
    });
    let vb = d.create_buffer_init(&w::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(vertices),
        usage: w::BufferUsages::VERTEX,
    });
    let msaa = Multisample::with_format(d, r.extent(), false, COLOR);
    r.paint(None, &msaa, |pass| {
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &g0, &[]);
        pass.set_bind_group(1, &g1, &[]);
        pass.set_vertex_buffer(0, vb.slice(..));
        pass.draw(0..vertices.len() as u32, 0..1);
    });
    r.readback()
}

#[test]
fn a_set_too_big_for_one_array_draws_every_picture() -> anyhow::Result<()> {
    const COUNT: usize = 650;
    let centres: Vec<[u8; 3]> = (0..COUNT).map(unique_color).collect();
    let borders: Vec<[u8; 3]> = (0..COUNT).map(|i| unique_color(COUNT + i)).collect();
    let mut seen = HashSet::with_capacity(COUNT * 2);
    for &c in centres.iter().chain(&borders) {
        assert!(seen.insert(c), "duplicate colour {c:?}");
    }
    let pictures: Vec<RgbaImage> = (0..COUNT)
        .map(|i| bordered_picture(64, centres[i], borders[i]))
        .collect();

    let mut r = Renderer::headless()?;
    r.resize_frame(1008, 630);
    let (v, idx) = ground();
    let mut scene = Landscape::configured(&r, &v, &idx, &plain_maps(), false, true);
    scene.interface_scale = 1080. / 630.;
    let camera = Camera::Map {
        heading: 0.,
        span: 40.,
    };
    scene.set_art_within(&r, &pictures, &RgbaImage::new(1, 1), 256);

    // 1. Draw all 650 pictures at native 64×64 size (15 × 9 = 135 per frame across 5 frames).
    let cols = 15usize;
    let rows = 9usize;
    let per_frame = cols * rows;
    for start in (0..COUNT).step_by(per_frame) {
        let end = (start + per_frame).min(COUNT);
        scene.draw(&r, None, Vec3::ZERO, camera, |ui| {
            ui.rect(Vec2::ZERO, vec2(1008., 630.), [0.; 3], 1.);
            for (slot, pic) in (start..end).enumerate() {
                let x = 8. + (slot % cols) as f32 * 66.;
                let y = 8. + (slot / cols) as f32 * 66.;
                ui.icon(vec2(x, y), vec2(64., 64.), pic as u32);
            }
        });
        let img = r.readback()?;
        for (slot, pic) in (start..end).enumerate() {
            let x0 = 8 + (slot % cols) as u32 * 66;
            let y0 = 8 + (slot / cols) as u32 * 66;
            let want_c = [centres[pic][0], centres[pic][1], centres[pic][2], 255];
            let want_b = [borders[pic][0], borders[pic][1], borders[pic][2], 255];
            assert_eq!(
                img.get_pixel(x0 + 32, y0 + 32).0,
                want_c,
                "picture {pic} centre mismatch"
            );
            // Check every pixel along all four 1-texel border edges and corners.
            for d in 0..64 {
                assert_eq!(
                    img.get_pixel(x0 + d, y0).0,
                    want_b,
                    "picture {pic} top edge at +{d}"
                );
                assert_eq!(
                    img.get_pixel(x0 + d, y0 + 63).0,
                    want_b,
                    "picture {pic} bottom edge at +{d}"
                );
                assert_eq!(
                    img.get_pixel(x0, y0 + d).0,
                    want_b,
                    "picture {pic} left edge at +{d}"
                );
                assert_eq!(
                    img.get_pixel(x0 + 63, y0 + d).0,
                    want_b,
                    "picture {pic} right edge at +{d}"
                );
            }
        }
    }

    // 2. Draw pictures from all cell corners/positions across layers at 0.5×, 1.5× and 3× scale.
    // With 650 pictures in 256 layers (2×2 per layer), each block of 4 consecutive indices
    // shares one texture layer in cells (0,0), (1,0), (0,1), (1,1).
    let sample_indices = [0usize, 1, 2, 3, 4, 5, 255, 256, 257, 510, 511, 649];
    for group in sample_indices.chunks(4) {
        scene.draw(&r, None, Vec3::ZERO, camera, |ui| {
            ui.rect(Vec2::ZERO, vec2(1008., 630.), [0.; 3], 1.);
            for (k, &pic) in group.iter().enumerate() {
                let x = 20. + k as f32 * 244.;
                // 0.5× (32×32), 1.5× (96×96), 3× (192×192) stacked vertically with clear gaps.
                ui.icon(vec2(x, 20.), vec2(32., 32.), pic as u32);
                ui.icon(vec2(x, 76.), vec2(96., 96.), pic as u32);
                ui.icon(vec2(x, 196.), vec2(192., 192.), pic as u32);
            }
        });
        let img = r.readback()?;
        for (k, &pic) in group.iter().enumerate() {
            let x0 = 20 + k as u32 * 244;
            let c = centres[pic];
            let b = borders[pic];
            let want_c = [c[0], c[1], c[2], 255];

            // Collect every neighbour that shares this picture's 2×2 layer (and adjacent indices).
            let layer_base = (pic / 4) * 4;
            let mut neighbour_colors = Vec::new();
            for other in (layer_base..layer_base + 4)
                .chain([pic.saturating_sub(1), pic + 1])
                .filter(|&o| o < COUNT && o != pic)
            {
                neighbour_colors.push(centres[other]);
                neighbour_colors.push(borders[other]);
            }

            for (label, y0, side) in [("0.5x", 20u32, 32u32), ("1.5x", 76, 96), ("3x", 196, 192)] {
                let mid = img.get_pixel(x0 + side / 2, y0 + side / 2).0;
                assert_eq!(mid, want_c, "picture {pic} at {label} centre {mid:?} != {want_c:?}");

                for py in y0..y0 + side {
                    for px in x0..x0 + side {
                        let got = img.get_pixel(px, py).0;
                        for &nb in &neighbour_colors {
                            assert!(
                                !near(got, nb),
                                "picture {pic} at {label} ({px},{py}) showed neighbour {nb:?}: {got:?}"
                            );
                        }
                        assert!(
                            on_linear_segment(got, c, b),
                            "picture {pic} at {label} ({px},{py}) left own [centre, border] blend: {got:?} (centre={c:?}, border={b:?})"
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn tiled_and_untiled_agree() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(1008, 630);
    assert!(
        r.device().limits().max_texture_array_layers >= 300,
        "test machine needs >= 300 array layers to compare untiled against tiled"
    );
    let (v, idx) = ground();
    let mut scene = Landscape::configured(&r, &v, &idx, &plain_maps(), false, true);
    scene.interface_scale = 1080. / 630.;
    let camera = Camera::Map {
        heading: 0.,
        span: 40.,
    };
    let pictures: Vec<RgbaImage> = (0..300).map(|i| patterned_picture(32, i)).collect();
    let banner = RgbaImage::new(1, 1);

    let paint_300 = |ui: &mut Overlay| {
        ui.rect(Vec2::ZERO, vec2(1008., 630.), [0.015, 0.02, 0.03], 1.);
        for i in 0..300u32 {
            let col = (i % 30) as f32;
            let row = (i / 30) as f32;
            let at = vec2(10. + col * 33., 16. + row * 33.);
            if i % 3 == 2 {
                ui.draw_sprite(Sprite::centered(
                    Region::layer(i),
                    at + vec2(16., 16.),
                    vec2(32., 32.),
                ));
            } else {
                ui.icon(at, vec2(32., 32.), i);
            }
        }
    };

    scene.set_art_within(&r, &pictures, &banner, 2048);
    scene.draw(&r, None, Vec3::ZERO, camera, paint_300);
    let untiled = r.readback()?;

    scene.set_art_within(&r, &pictures, &banner, 64);
    scene.draw(&r, None, Vec3::ZERO, camera, paint_300);
    let tiled = r.readback()?;

    assert!(
        untiled == tiled,
        "300 native-size pictures differed between limit 2048 (one array) and limit 64 (tiled)"
    );
    Ok(())
}

#[test]
#[should_panic(expected = "do not fit within 2 texture layers of up to ")]
fn too_many_pictures_fail_with_a_plain_message() {
    let r = Renderer::headless().unwrap();
    let limits = r.device().limits();
    let side = limits.max_texture_dimension_2d;
    let max_layers = limits.max_texture_array_layers as usize;

    assert_eq!(
        Landscape::art_capacity(&r, 64, 64),
        (side / 64) as usize * (side / 64) as usize * max_layers
    );
    assert_eq!(
        Landscape::art_capacity(&r, 100, 50),
        (side / 100) as usize * (side / 50) as usize * max_layers
    );
    assert_eq!(Landscape::art_capacity(&r, side, side), max_layers);
    assert_eq!(Landscape::art_capacity(&r, side + 1, 64), 0);
    assert_eq!(Landscape::art_capacity(&r, 64, side + 1), 0);
    assert_eq!(Landscape::art_capacity(&r, 0, 64), 0);
    assert_eq!(Landscape::art_capacity(&r, 64, 0), 0);

    // Pictures of (side / 2 + 1) cannot share a layer (2 * w > side), so 1 fits per layer:
    // capacity is max_layers on the full device, and at most 2 when capped to 2 layers.
    let half_plus = side / 2 + 1;
    assert_eq!(Landscape::art_capacity(&r, half_plus, half_plus), max_layers);

    let (v, idx) = ground();
    let mut scene = Landscape::configured(&r, &v, &idx, &plain_maps(), false, true);
    scene.interface_scale = 1080. / 630.;
    let three: Vec<RgbaImage> = (0..3).map(|_| RgbaImage::new(half_plus, half_plus)).collect();
    scene.set_art_within(&r, &three, &RgbaImage::new(1, 1), 2);
}

#[test]
fn widgets_that_draw_pictures_follow() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(1008, 630);
    let (v, idx) = ground();
    let mut scene = Landscape::configured(&r, &v, &idx, &plain_maps(), false, true);
    scene.interface_scale = 1080. / 630.;
    let camera = Camera::Map {
        heading: 0.,
        span: 40.,
    };
    let t = theme();

    // 200 pictures with max_layers = 32 forces a 3×3 tiled grid across 23 layers.
    let colours: Vec<[u8; 3]> = (0..200).map(unique_color).collect();
    let mut pictures: Vec<RgbaImage> = colours
        .iter()
        .map(|&[cr, cg, cb]| RgbaImage::from_pixel(64, 64, Rgba([cr, cg, cb, 255])))
        .collect();

    // Give picture 173 four distinct 32×32 quadrants to test sub-rectangle Sprite / Region::cell draws.
    let quad_colors = [
        [235, 45, 55],
        [45, 220, 90],
        [55, 125, 245],
        [240, 205, 45],
    ];
    pictures[173] = RgbaImage::from_fn(64, 64, |x, y| {
        let q = usize::from(x >= 32) + usize::from(y >= 32) * 2;
        let [cr, cg, cb] = quad_colors[q];
        Rgba([cr, cg, cb, 255])
    });

    // Also include an ArtBook nine-slice frame in `banner` alongside the tiled `icons` set.
    let frame_art = RgbaImage::from_fn(24, 24, |x, y| {
        if !(4..20).contains(&x) || !(4..20).contains(&y) {
            Rgba([250, 190, 60, 255])
        } else {
            Rgba([30, 55, 85, 255])
        }
    });
    let book = ArtBook::new(&[frame_art]);
    scene.set_art_within(&r, &pictures, &book.pixels, 32);

    // 1. widgets::guide::Guide draws its header emblem by picture index via Overlay::icon.
    let guide = Guide {
        title: "Controls",
        language: "English",
        close: "Close",
        footer: "Press F1 at any time",
        groups: [
            Group {
                title: "Movement",
                rows: vec![("WASD", "Walk")],
            },
            Group {
                title: "Panels",
                rows: vec![("Esc", "Back")],
            },
        ],
    };
    for &icon_idx in &[0usize, 37, 128, 199] {
        scene.draw(&r, None, Vec3::ZERO, camera, |ui| {
            guide.draw(ui, &t, icon_idx as u32, None);
        });
        let img = r.readback()?;
        // Guide draws its 42×42 icon at (105, 105).
        let got = img.get_pixel(126, 126).0;
        assert!(
            near(got, colours[icon_idx]),
            "Guide icon {icon_idx} showed {got:?}, expected {:?}",
            colours[icon_idx]
        );
    }

    // 2. sprites::Sprite / Region::layer / Region::cell / Clip + ArtBook nine-slice & Strip face image.
    let clip = Clip::new(
        vec![Region::layer(15), Region::layer(94), Region::layer(188)],
        Duration::from_millis(100),
        Mode::Loop,
    )
    .unwrap();

    let mut buttons = Buttons::from_theme(&t);
    buttons.normal.image = Some(book.image(0, 4., 4.));
    scene.buttons = Some(buttons);
    let slots = [Slot {
        action: 0u8,
        key: "1",
        title: "Strike",
        hint: "",
        available_at: 0,
        enabled: true,
    }];
    let strip = Strip {
        bounds: Rect::new(40., 420., 180., 48.),
        slots: &slots,
        now: 0,
    };

    scene.draw(&r, None, Vec3::ZERO, camera, |ui| {
        ui.rect(Vec2::ZERO, vec2(1008., 630.), [0.; 3], 1.);
        for q in 0..4u32 {
            let region = Region::cell(173, UVec2::splat(64), UVec2::splat(2), q).unwrap();
            ui.draw_sprite(Sprite::centered(
                region,
                vec2(60. + q as f32 * 80., 80.),
                vec2(48., 48.),
            ));
        }
        for (step, ms) in [0u64, 100, 200].into_iter().enumerate() {
            let region = clip.at(Duration::from_millis(ms));
            let mut sp = Sprite::centered(
                region,
                vec2(60. + step as f32 * 90., 200.),
                vec2(56., 56.),
            );
            sp.angle = std::f32::consts::FRAC_PI_2;
            ui.draw_sprite(sp);
        }
        book.nine_slice(ui, 0, Rect::new(40., 300., 160., 60.), 4., 4.);
        strip.draw(ui, &t, None);
    });
    let img = r.readback()?;
    for (q, &expected) in quad_colors.iter().enumerate() {
        let cx = 60 + q as u32 * 80;
        let got = img.get_pixel(cx, 80).0;
        assert!(
            near(got, expected),
            "tiled sprite sub-cell {q} got {got:?}, expected {expected:?}"
        );
        // Check near the sub-cell's outer edge at 1.5× upscale (48 px for 32 texels) for no bleed.
        for (ex, ey) in [(cx - 22, 80), (cx + 22, 80), (cx, 80 - 22), (cx, 80 + 22)] {
            let edge = img.get_pixel(ex, ey).0;
            assert!(
                near(edge, expected),
                "tiled sprite sub-cell {q} edge ({ex},{ey}) bled: {edge:?} != {expected:?}"
            );
        }
    }
    for (step, &idx) in [15usize, 94, 188].iter().enumerate() {
        let got = img.get_pixel(60 + step as u32 * 90, 200).0;
        assert!(
            near(got, colours[idx]),
            "Clip step {step} (picture {idx}) got {got:?}, expected {:?}",
            colours[idx]
        );
    }
    // ArtBook nine-slice and Strip Face::image still draw their banner texture cleanly.
    assert!(near(img.get_pixel(42, 302).0, [250, 190, 60]));
    assert!(near(img.get_pixel(120, 330).0, [30, 55, 85]));
    let sb = strip.bounds_of(0).unwrap();
    assert!(near(
        img.get_pixel(sb.at.x as u32 + 2, sb.at.y as u32 + 2).0,
        [250, 190, 60]
    ));

    // 3. Canvas (standalone 2D pass) also accepts picture sets up to Landscape::art_capacity.
    let mut canvas = Canvas::new(&r, &pictures, false)?;
    canvas.interface_scale = 1080. / 630.;
    canvas.draw(&r, None, |ui| {
        ui.rect(Vec2::ZERO, vec2(1008., 630.), [0.; 3], 1.);
        ui.icon(vec2(40., 40.), vec2(64., 64.), 199);
    });
    assert!(near(r.readback()?.get_pixel(72, 72).0, colours[199]));
    Ok(())
}

#[test]
fn preview_of_a_large_picture_set() -> anyhow::Result<()> {
    const COUNT: usize = 650;
    let pictures: Vec<RgbaImage> = (0..COUNT).map(glyph_picture).collect();

    let mut r = Renderer::headless()?;
    r.resize_frame(960, 600);
    let (v, idx) = ground();
    let mut scene = Landscape::configured(&r, &v, &idx, &plain_maps(), true, true);
    scene.interface_scale = 1080. / 630.;
    let camera = Camera::Map {
        heading: 0.,
        span: 40.,
    };
    scene.set_art_within(&r, &pictures, &RgbaImage::new(1, 1), 256);

    let t = Theme {
        surface: srgb(0x1D2835),
        raised: srgb(0x2A3A4D),
        border: srgb(0x4A6178),
        accent: srgb(0xF0C36D),
        text: srgb(0xEFECE4),
        muted: srgb(0x8899AA),
        positive: srgb(0x52C47C),
        heading: &PREVIEW_HEADING,
        small: &PREVIEW_SMALL,
    };

    // 32 columns × 21 rows (20 full rows of 32 + 10 on row 20 = 650 pictures).
    let cols = 32usize;
    let origin_x = 68.0f32;
    let origin_y = 84.0f32;
    let pitch_x = 28.5f32;
    let pitch_y = 25.2f32;
    let tile = 22.0f32;

    scene.draw(&r, None, Vec3::ZERO, camera, |ui| {
        Rect::new(0., 0., 1008., 630.).shade(ui, srgb(0x141D27), srgb(0x0B1016));
        let card = Rect::new(14., 12., 980., 606.);
        t.panel(ui, card);
        card.inset(2.).paint(ui, srgb(0x0E151D), 1.);
        Rect::new(16., 14., 976., 44.).shade(ui, srgb(0x1C2836), srgb(0x0E151D));

        ui.label(
            vec2(28., 42.),
            "HUD picture set — 650 × 64×64 pictures within 256 layers (2×2 per layer, 163 layers)",
            t.heading,
            t.accent,
        );
        t.rule(ui, vec2(26., 58.), 956.);

        for col in 0..cols {
            let cx = origin_x + col as f32 * pitch_x + tile * 0.5;
            t.center(
                ui,
                vec2(cx, 76.),
                &format!("{col:02}"),
                &TINY,
                if col.is_multiple_of(4) { t.accent } else { t.muted },
            );
        }

        let rows = COUNT.div_ceil(cols);
        for row in 0..rows {
            let y = origin_y + row as f32 * pitch_y;
            if row.is_multiple_of(2) {
                Rect::new(24., y - 1.5, 960., tile + 3.).paint(ui, srgb(0x15202B), 0.65);
            }
            t.right(
                ui,
                vec2(origin_x - 8., y + tile * 0.5 + 4.),
                &format!("{:03}", row * cols),
                &TINY,
                t.muted,
            );
        }

        for i in 0..COUNT {
            let col = i % cols;
            let row = i / cols;
            let x = origin_x + col as f32 * pitch_x;
            let y = origin_y + row as f32 * pitch_y;
            ui.icon(vec2(x, y), Vec2::splat(tile), i as u32);
        }
    });

    let sheet = r.readback()?;
    assert_eq!(sheet.dimensions(), (960, 600));

    // Verify every one of the 650 rendered cells has visible glyph/frame contrast on the sheet.
    let sx = 960. / 1008.;
    let sy = 600. / 630.;
    for i in 0..COUNT {
        let col = i % cols;
        let row = i / cols;
        let x0 = ((origin_x + col as f32 * pitch_x) * sx).round() as u32;
        let y0 = ((origin_y + row as f32 * pitch_y) * sy).round() as u32;
        let w = (tile * sx).round() as u32;
        let h = (tile * sy).round() as u32;
        let mut brightest = 0u8;
        for py in y0..y0 + h {
            for px in x0..x0 + w {
                let p = sheet.get_pixel(px, py).0;
                brightest = brightest.max(p[0]).max(p[1]).max(p[2]);
            }
        }
        assert!(brightest > 140, "cell {i} failed to render visibly on preview sheet");
    }

    if let Some(dir) = std::env::var_os("GW_ART_PREVIEWS")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_dir())
    {
        sheet.save(dir.join("art-set.png"))?;
    }
    Ok(())
}
