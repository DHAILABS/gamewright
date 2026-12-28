//! Lower-detail stand-in models for small instances, checked on real pixels.
//! Set GW_DETAIL_PREVIEWS to a directory to keep stand-ins.png.
use glam::{Mat4, Vec2, Vec3};
use gw_assets::skin::Skin;
use image::{Rgba, RgbaImage};
use serde_json::json;
use world_viewer::{
    landscape::{Animator, Batch, Camera, Landscape, PixelHit, Sample, Sight},
    paint::{Look, Paint, Surface, Wrap},
    palette::{Haze, Origin, Palette},
    renderer::Renderer,
};

type Maps = [[&'static [u8]; 3]; 6];

fn png(pixel: impl Fn(u32, u32) -> [u8; 4]) -> &'static [u8] {
    let mut out = std::io::Cursor::new(Vec::new());
    RgbaImage::from_fn(512, 512, |x, y| Rgba(pixel(x, y)))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner().leak()
}
fn plain() -> Maps {
    let albedo = png(|_, _| [137, 137, 137, 255]);
    let normal = png(|_, _| [128, 128, 255, 255]);
    let arm = png(|_, _| [255, 220, 0, 255]);
    [[albedo, normal, arm]; 6]
}
fn ground(half: i32, step: i32, shade: f32) -> (Vec<[f32; 9]>, Vec<u32>) {
    let side = (2 * half / step + 1) as u32;
    let mut vertices = vec![];
    for z in 0..side {
        for x in 0..side {
            let (px, pz) = ((x as i32 * step - half) as f32, (z as i32 * step - half) as f32);
            vertices.push([px, 0., pz, shade, shade, shade, 0., px, pz]);
        }
    }
    let mut indices = vec![];
    for z in 0..side - 1 {
        for x in 0..side - 1 {
            let a = z * side + x;
            indices.extend([a, a + side, a + 1, a + 1, a + side, a + side + 1]);
        }
    }
    (vertices, indices)
}
fn cube_at(offset: Vec3, size: Vec3, color: [f32; 3]) -> Vec<[f32; 6]> {
    let corner = |i: usize| {
        offset
            + Vec3::new(
                if i & 1 == 0 { -0.5 } else { 0.5 } * size.x,
                if i & 2 == 0 { 0. } else { size.y },
                if i & 4 == 0 { -0.5 } else { 0.5 } * size.z,
            )
    };
    let faces = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    let mut mesh = Vec::with_capacity(36);
    for face in faces {
        for i in [0, 1, 2, 0, 2, 3] {
            let p = corner(face[i]);
            mesh.push([p.x, p.y, p.z, color[0], color[1], color[2]]);
        }
    }
    mesh
}
fn cube(size: Vec3, color: [f32; 3]) -> Vec<[f32; 6]> {
    cube_at(Vec3::ZERO, size, color)
}
fn cube_uv() -> Vec<[f32; 2]> {
    let quad = [[0., 1.], [0., 0.], [1., 0.], [0., 1.], [1., 0.], [1., 1.]];
    quad.into_iter().cycle().take(36).collect()
}
fn cube_normals() -> Vec<[f32; 3]> {
    let face_n = [
        [0., 0., -1.],
        [0., 0., 1.],
        [0., -1., 0.],
        [0., 1., 0.],
        [-1., 0., 0.],
        [1., 0., 0.],
    ];
    let mut out = Vec::with_capacity(36);
    for n in face_n {
        out.extend([n; 6]);
    }
    out
}
/// A subdivided box with the same bounding sphere as `cube(size)` and `12 * steps * steps` triangles.
fn subdivided_box(size: Vec3, steps: u32, color: [f32; 3]) -> Vec<[f32; 6]> {
    let mut mesh = Vec::with_capacity((6 * steps * steps * 6) as usize);
    let quad = |mesh: &mut Vec<[f32; 6]>, o: Vec3, u: Vec3, v: Vec3| {
        for j in 0..steps {
            let (v0, v1) = (j as f32 / steps as f32, (j + 1) as f32 / steps as f32);
            for i in 0..steps {
                let (u0, u1) = (i as f32 / steps as f32, (i + 1) as f32 / steps as f32);
                let a = o + u * u0 + v * v0;
                let b = o + u * u1 + v * v0;
                let c = o + u * u1 + v * v1;
                let d = o + u * u0 + v * v1;
                for p in [a, b, c, a, c, d] {
                    mesh.push([p.x, p.y, p.z, color[0], color[1], color[2]]);
                }
            }
        }
    };
    let (hx, hy, hz) = (size.x * 0.5, size.y, size.z * 0.5);
    quad(&mut mesh, Vec3::new(-hx, 0., hz), Vec3::X * size.x, Vec3::Y * hy);
    quad(&mut mesh, Vec3::new(hx, 0., -hz), -Vec3::X * size.x, Vec3::Y * hy);
    quad(&mut mesh, Vec3::new(-hx, 0., -hz), Vec3::Z * size.z, Vec3::Y * hy);
    quad(&mut mesh, Vec3::new(hx, 0., hz), -Vec3::Z * size.z, Vec3::Y * hy);
    quad(&mut mesh, Vec3::new(-hx, hy, hz), Vec3::X * size.x, -Vec3::Z * size.z);
    quad(&mut mesh, Vec3::new(-hx, 0., -hz), Vec3::X * size.x, Vec3::Z * size.z);
    mesh
}
/// A round-crowned tree: cylinder trunk and sphere crown. Total triangles:
/// `2 * trunk_sides + 2 * (crown_rings - 1) * crown_sectors`.
fn round_tree(
    trunk_sides: u32,
    crown_rings: u32,
    crown_sectors: u32,
    trunk_color: [f32; 3],
    crown_color: [f32; 3],
) -> Vec<[f32; 6]> {
    use std::f32::consts::{PI, TAU};
    let mut mesh = Vec::with_capacity(
        (trunk_sides * 6 + (crown_rings - 1) * crown_sectors * 6) as usize,
    );
    let (tr, th) = (0.45f32, 3.8f32);
    for s in 0..trunk_sides {
        let a0 = TAU * s as f32 / trunk_sides as f32;
        let a1 = TAU * (s + 1) as f32 / trunk_sides as f32;
        let (s0, c0) = a0.sin_cos();
        let (s1, c1) = a1.sin_cos();
        let p0 = Vec3::new(tr * c0, 0., tr * s0);
        let p1 = Vec3::new(tr * c1, 0., tr * s1);
        let p2 = Vec3::new(tr * c1, th, tr * s1);
        let p3 = Vec3::new(tr * c0, th, tr * s0);
        for p in [p0, p2, p1, p0, p3, p2] {
            mesh.push([p.x, p.y, p.z, trunk_color[0], trunk_color[1], trunk_color[2]]);
        }
    }
    let (cy, cr) = (5.4f32, 2.6f32);
    let point = |r: u32, s: u32| {
        let phi = PI * r as f32 / crown_rings as f32;
        let theta = TAU * s as f32 / crown_sectors as f32;
        let (sp, cp) = phi.sin_cos();
        let (st, ct) = theta.sin_cos();
        Vec3::new(sp * ct * cr, cy + cp * cr, sp * st * cr)
    };
    let shade = |p: Vec3| {
        let t = ((p.y - (cy - cr)) / (2. * cr)).clamp(0., 1.);
        let k = 0.82 + 0.28 * t;
        [crown_color[0] * k, crown_color[1] * k, crown_color[2] * k]
    };
    let mut push_tri = |a: Vec3, b: Vec3, c: Vec3| {
        for p in [a, b, c] {
            let col = shade(p);
            mesh.push([p.x, p.y, p.z, col[0], col[1], col[2]]);
        }
    };
    for r in 0..crown_rings {
        for s in 0..crown_sectors {
            let a = point(r, s);
            let b = point(r + 1, s);
            let c = point(r + 1, s + 1);
            let d = point(r, s + 1);
            if r == 0 {
                push_tri(a, c, b);
            } else if r + 1 == crown_rings {
                push_tri(a, d, b);
            } else {
                push_tri(a, c, b);
                push_tri(a, d, c);
            }
        }
    }
    mesh
}
/// Box-crowned tree stand-in: 24 triangles (12 trunk + 12 crown).
fn box_tree(trunk_color: [f32; 3], crown_color: [f32; 3]) -> Vec<[f32; 6]> {
    let mut mesh = cube_at(Vec3::ZERO, Vec3::new(0.85, 3.6, 0.85), trunk_color);
    mesh.extend(cube_at(Vec3::new(0., 3.1, 0.), Vec3::new(4.6, 4.6, 4.6), crown_color));
    mesh
}
fn mesh_radius(mesh: &[[f32; 6]]) -> f32 {
    mesh.iter()
        .map(|v| Vec3::from_slice(v).length_squared())
        .fold(0., f32::max)
        .sqrt()
}
fn mean(image: &RgbaImage, x: u32, y: u32, half: i32) -> [f32; 3] {
    let (w, h) = (image.width() as i32, image.height() as i32);
    let mut sum = [0.; 3];
    let mut count = 0.0f32;
    for dy in -half..=half {
        for dx in -half..=half {
            let (px, py) = (x as i32 + dx, y as i32 + dy);
            if px >= 0 && py >= 0 && px < w && py < h {
                let p = image.get_pixel(px as u32, py as u32).0;
                for c in 0..3 {
                    sum[c] += p[c] as f32;
                }
                count += 1.;
            }
        }
    }
    sum.map(|v| v / count.max(1.))
}
fn luma(rgb: [f32; 3]) -> f32 {
    (rgb[0] + rgb[1] + rgb[2]) / 3.
}
fn look_sampled(
    r: &Renderer,
    scene: &Landscape,
    models: &[Batch],
    player: Vec3,
    eye: Vec3,
    at: Vec3,
) -> anyhow::Result<(RgbaImage, Sample)> {
    let sight = Sight {
        eye,
        forward: (at - eye).normalize(),
    };
    let mut sample = Sample::default();
    scene.draw_sampled(r, None, player, Camera::Walk { sight, models }, &mut sample, |_| {});
    Ok((r.readback()?, sample))
}
fn keep(name: &str, image: &RgbaImage) {
    if let Some(dir) = std::env::var_os("GW_DETAIL_PREVIEWS") {
        image.save(std::path::Path::new(&dir).join(name)).unwrap();
    }
}
fn project(eye: Vec3, at: Vec3, near: f32, far: f32, p: Vec3, size: (u32, u32)) -> (u32, u32) {
    let proj = Mat4::perspective_rh(Sight::FOV_Y, 1008. / 630., near, far);
    let view = Mat4::look_to_rh(eye, (at - eye).normalize(), Vec3::Y);
    let clip = proj * view * p.extend(1.);
    assert!(clip.w > 0., "behind camera: {p}");
    let ndc = clip.truncate() / clip.w;
    assert!(ndc.x.abs() < 0.98 && ndc.y.abs() < 0.98, "outside frame: {p} -> {ndc}");
    let x = ((ndc.x * 0.5 + 0.5) * size.0 as f32).round() as u32;
    let y = ((0.5 - ndc.y * 0.5) * size.1 as f32).round() as u32;
    (x, y)
}
fn focal_px(height: u32) -> f32 {
    let proj = Mat4::perspective_rh(Sight::FOV_Y, 1008. / 630., Sight::NEAR, Sight::REACH);
    0.5 * proj.y_axis.y * height as f32
}
fn open_plain(r: &Renderer, half: i32, step: i32) -> Landscape {
    let (vertices, indices) = ground(half, step, 1.);
    let mut scene = Landscape::configured(r, &vertices, &indices, &plain(), false, true);
    scene.draw_distance = 1200.;
    scene.palette.haze = Haze {
        near: 2000.,
        far: 4000.,
        ..Haze::default()
    };
    scene
}
fn solid_surface(r: &Renderer, rgba: [u8; 4]) -> Surface {
    let img = RgbaImage::from_pixel(8, 8, Rgba(rgba));
    let paint = Paint::new(r, &img, [Wrap::Clamp; 2]);
    Surface::new(
        r,
        &Look {
            base: Some(&paint),
            ..Default::default()
        },
    )
}
fn mix32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}
/// Minimal 1-joint, 1-triangle skinned model so `Animator::new` gives a batch with `radius: None`.
fn minimal_skin() -> Skin {
    let mut bin = Vec::new();
    let mut push = |bytes: &[u8]| {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let offset = bin.len();
        bin.extend_from_slice(bytes);
        json!({"buffer": 0, "byteOffset": offset, "byteLength": bytes.len()})
    };
    let floats = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    let views = vec![
        push(&floats(&[-0.1, 0., 0., 0.1, 0., 0., 0., 0.2, 0.])),
        push(&floats(&[0., 0., 1., 0., 0., 1., 0., 0., 1.])),
        push(&[0u8; 3 * 8]),
        push(&floats(&[1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0.])),
        push(&[0u32, 1, 2].into_iter().flat_map(u32::to_le_bytes).collect::<Vec<_>>()),
        push(&floats(&Mat4::IDENTITY.to_cols_array())),
    ];
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0, 1]}],
        "nodes": [{"mesh": 0, "skin": 0}, {"name": "root"}],
        "skins": [{"joints": [1], "inverseBindMatrices": 5}],
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": 0, "NORMAL": 1, "JOINTS_0": 2, "WEIGHTS_0": 3},
            "indices": 4
        }]}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [-0.1, 0., 0.], "max": [0.1, 0.2, 0.]},
            {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5123, "count": 3, "type": "VEC4"},
            {"bufferView": 3, "componentType": 5126, "count": 3, "type": "VEC4"},
            {"bufferView": 4, "componentType": 5125, "count": 3, "type": "SCALAR"},
            {"bufferView": 5, "componentType": 5126, "count": 1, "type": "MAT4"}
        ],
        "bufferViews": views,
        "buffers": [{"byteLength": bin.len()}]
    });
    let mut text = doc.to_string().into_bytes();
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let mut glb = Vec::new();
    glb.extend(b"glTF");
    glb.extend(2u32.to_le_bytes());
    glb.extend((28 + text.len() as u32 + bin.len() as u32).to_le_bytes());
    glb.extend((text.len() as u32).to_le_bytes());
    glb.extend(b"JSON");
    glb.extend(text);
    glb.extend((bin.len() as u32).to_le_bytes());
    glb.extend(b"BIN\0");
    glb.extend(bin);
    let mut skin = Skin::default();
    skin.append(&glb, |_, c| c).unwrap();
    skin
}

#[test]
fn no_stand_in_draws_what_it_always_drew() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = open_plain(&r, 400, 10);
    scene.key_direction = Vec3::new(-0.6, 0.55, 0.6).normalize();
    scene.shadow_reach = 200.;
    let red_surface = solid_surface(&r, [220, 60, 40, 255]);

    let make_scene = |threshold: Option<f32>| -> Vec<Batch> {
        let mut plain_b = Batch::new(&r, &cube(Vec3::splat(3.), [0.85, 0.25, 0.20]));
        let mut smooth_b = Batch::new(&r, &cube(Vec3::splat(3.), [0.20, 0.78, 0.30]))
            .smooth(&r, &cube_normals())
            .unwrap();
        let mut painted_b = Batch::new(&r, &cube(Vec3::splat(3.), [1., 1., 1.]))
            .paint(&r, &cube_uv(), &[(0..36, Some(red_surface.clone()))])
            .unwrap();
        if let Some(px) = threshold {
            // Stand-ins have bright blue colour and dummy placements that must be ignored.
            let dummy = |r: &Renderer| {
                let mut s = Batch::new(r, &cube(Vec3::splat(5.), [0.05, 0.15, 0.95]));
                s.place(r, &[[0., 0., -8., 1., 0.]]);
                s
            };
            plain_b = plain_b.with_stand_in(dummy(&r), px);
            smooth_b = smooth_b.with_stand_in(dummy(&r), px);
            painted_b = painted_b.with_stand_in(dummy(&r), px);
            assert_eq!(plain_b.stand_ins(), 0);
            assert_eq!(smooth_b.stand_ins(), 0);
            assert_eq!(painted_b.stand_ins(), 0);
        }
        plain_b.place(&r, &[[-8., 0., -20., 1., 0.1], [-12., 0., -140., 1., 0.2]]);
        smooth_b.place(&r, &[[0., 0., -22., 1., -0.1], [0., 0., -145., 1., 0.3]]);
        painted_b.place(&r, &[[8., 0., -24., 1., 0.2], [12., 0., -150., 1., -0.2]]);
        vec![plain_b, smooth_b, painted_b]
    };

    let (eye, at) = (Vec3::new(0., 8., 10.), Vec3::new(0., 1., -80.));
    let base_models = make_scene(None);
    let (base_frame, base_sample) = look_sampled(&r, &scene, &base_models, Vec3::ZERO, eye, at)?;
    assert_eq!(base_sample.visible_instances, 6);
    assert_eq!(base_sample.stand_in_instances, 0);
    assert_eq!(base_sample.sun_stand_in_instances, 0);

    for (px, label) in [(0., "below_pixels = 0"), (f32::NAN, "NaN"), (-10., "negative")] {
        let models = make_scene(Some(px));
        let (frame, sample) = look_sampled(&r, &scene, &models, Vec3::ZERO, eye, at)?;
        assert!(frame == base_frame, "{label} differed from scene with no stand-ins");
        assert_eq!(sample.visible_instances, base_sample.visible_instances, "{label}");
        assert_eq!(sample.visible_triangles, base_sample.visible_triangles, "{label}");
        assert_eq!(sample.shadow_triangles, base_sample.shadow_triangles, "{label}");
        assert_eq!(sample.stand_in_instances, 0, "{label}");
        assert_eq!(sample.sun_stand_in_instances, 0, "{label}");
    }

    // Non-falling thresholds are ignored; overhead camera draws full mesh even with active stand-ins.
    let mut with_ignored = Batch::new(&r, &subdivided_box(Vec3::splat(3.), 2, [0.9, 0.2, 0.2]))
        .with_stand_in(Batch::new(&r, &cube(Vec3::splat(3.), [0.1, 0.2, 0.9])), 60.)
        .with_stand_in(Batch::new(&r, &cube(Vec3::splat(3.), [0.1, 0.9, 0.2])), 60.)
        .with_stand_in(Batch::new(&r, &cube(Vec3::splat(3.), [0.9, 0.9, 0.1])), 90.);
    assert_eq!(with_ignored.stand_ins(), 1, "non-falling stand-ins must be ignored");
    with_ignored.place(&r, &[[0., 0., -10., 1., 0.]]);
    let overhead = Sight::overhead(Vec3::new(0., 0., -10.), 0., 160.);
    let mut ov_sample = Sample::default();
    scene.draw_sampled(
        &r,
        None,
        Vec3::ZERO,
        Camera::Walk {
            sight: overhead,
            models: &[with_ignored],
        },
        &mut ov_sample,
        |_| {},
    );
    assert_eq!(ov_sample.visible_instances, 1);
    assert_eq!(ov_sample.stand_in_instances, 0, "overhead camera must use full mesh");
    assert_eq!(ov_sample.sun_stand_in_instances, 0, "overhead sun pass must use full mesh");
    assert_eq!(ov_sample.visible_triangles, 48);
    Ok(())
}

#[test]
fn far_instances_use_the_stand_in_and_near_ones_do_not() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = open_plain(&r, 800, 20);
    scene.near_distance = 0.25;
    scene.draw_distance = 800.;
    // Sun behind camera so front faces show clear red vs blue.
    scene.key_direction = Vec3::new(0.15, 0.5, 0.85).normalize();

    let full_mesh = subdivided_box(Vec3::splat(4.), 3, [0.92, 0.10, 0.10]);
    let stand_in_mesh = cube(Vec3::splat(4.), [0.10, 0.18, 0.92]);
    let full_tris = (full_mesh.len() / 3) as u64;
    let stand_in_tris = (stand_in_mesh.len() / 3) as u64;
    let radius = mesh_radius(&full_mesh);

    let threshold = 40.0f32;
    let (eye, at) = (Vec3::new(0., 6., 0.), Vec3::new(0., 2., -200.));
    let expected_switch = 2. * radius * focal_px(r.extent().height) / threshold;

    // 31 instances from 5 m to 600 m (~20 m spacing), fanned across screen x so none occludes another.
    let spacing = 20.0f32;
    let mut placements = Vec::new();
    let mut distances = Vec::new();
    for i in 0..31usize {
        let z = if i == 0 { -5. } else { -(i as f32 * spacing) };
        let lane = (i as f32 / 30. - 0.5) * 0.72;
        let x = if i == 0 { 0. } else { lane * (-z) };
        placements.push([x, 0., z, 1., 0.]);
        distances.push(Vec3::new(x, 0., z).distance(eye));
    }

    let mut batch = Batch::new(&r, &full_mesh)
        .with_stand_in(Batch::new(&r, &stand_in_mesh), threshold);
    assert_eq!(batch.stand_ins(), 1);
    batch.place(&r, &placements);

    let (frame, sample) = look_sampled(&r, &scene, &[batch], Vec3::ZERO, eye, at)?;
    let expected_stand_in = distances.iter().filter(|&&d| d > expected_switch).count();
    let expected_full = placements.len() - expected_stand_in;
    assert_eq!(sample.visible_instances, placements.len());
    assert_eq!(sample.stand_in_instances, expected_stand_in);
    assert_eq!(
        sample.visible_triangles,
        expected_full as u64 * full_tris + expected_stand_in as u64 * stand_in_tris
    );

    // Check pixels of every instance out to 360 m (where cubes are >= 6 px tall on screen).
    let size = frame.dimensions();
    let mut farthest_red = 0.0f32;
    let mut nearest_blue = f32::INFINITY;
    for (p, &d) in placements.iter().zip(&distances) {
        if d > 360. || d < 15. {
            continue;
        }
        let (px, py) = project(eye, at, 0.25, 800., Vec3::new(p[0], 2., p[2]), size);
        let rgb = mean(&frame, px, py, 1);
        if d < expected_switch {
            assert!(
                rgb[0] > rgb[2] + 40.,
                "near instance at d={d:.1} m should be red, got {rgb:?}"
            );
            farthest_red = farthest_red.max(d);
        } else {
            assert!(
                rgb[2] > rgb[0] + 40.,
                "far instance at d={d:.1} m should be blue, got {rgb:?}"
            );
            nearest_blue = nearest_blue.min(d);
        }
    }
    assert!(
        expected_switch - farthest_red <= spacing * 1.15
            && nearest_blue - expected_switch <= spacing * 1.15,
        "switch distance mismatch: expected={expected_switch:.1} m, farthest_red={farthest_red:.1} m, nearest_blue={nearest_blue:.1} m"
    );
    Ok(())
}

#[test]
fn two_stand_ins_step_down() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = open_plain(&r, 500, 20);
    scene.near_distance = 0.25;
    scene.key_direction = Vec3::new(0.1, 0.5, 0.85).normalize();

    let full_mesh = subdivided_box(Vec3::splat(4.), 3, [0.92, 0.10, 0.10]); // 108 tris (red)
    let mid_mesh = subdivided_box(Vec3::splat(4.), 2, [0.10, 0.86, 0.16]); // 48 tris (green)
    let coarse_mesh = cube(Vec3::splat(4.), [0.12, 0.20, 0.92]); // 12 tris (blue)

    let (eye, at) = (Vec3::new(0., 8., 0.), Vec3::new(0., 2., -200.));
    let r_bound = mesh_radius(&full_mesh);
    let f = focal_px(r.extent().height);
    // Thresholds: 110 px (~46.8 m) and 45 px (~114.4 m).
    // Place three instances at 30 m (full), 75 m (middle), and 165 m (coarse).
    let near_p = [-6., 0., -30., 1., 0.];
    let mid_p = [0., 0., -75., 1., 0.];
    let far_p = [18., 0., -165., 1., 0.];
    assert!(2. * r_bound * f / Vec3::from_slice(&near_p).distance(eye) > 110.);
    let mid_px = 2. * r_bound * f / Vec3::from_slice(&mid_p).distance(eye);
    assert!(mid_px < 110. && mid_px > 45.);
    assert!(2. * r_bound * f / Vec3::from_slice(&far_p).distance(eye) < 45.);

    let mut batch = Batch::new(&r, &full_mesh)
        .with_stand_in(Batch::new(&r, &mid_mesh), 110.)
        .with_stand_in(Batch::new(&r, &coarse_mesh), 45.);
    assert_eq!(batch.stand_ins(), 2);
    batch.place(&r, &[near_p, mid_p, far_p]);

    let (frame, sample) = look_sampled(&r, &scene, &[batch], Vec3::ZERO, eye, at)?;
    assert_eq!(sample.visible_instances, 3);
    assert_eq!(sample.stand_in_instances, 2);
    assert_eq!(sample.visible_triangles, 108 + 48 + 12);

    let size = frame.dimensions();
    let (nx, ny) = project(eye, at, 0.25, 1200., Vec3::new(near_p[0], 2., near_p[2]), size);
    let (mx, my) = project(eye, at, 0.25, 1200., Vec3::new(mid_p[0], 2., mid_p[2]), size);
    let (fx, fy) = project(eye, at, 0.25, 1200., Vec3::new(far_p[0], 2., far_p[2]), size);
    let c_near = mean(&frame, nx, ny, 2);
    let c_mid = mean(&frame, mx, my, 2);
    let c_far = mean(&frame, fx, fy, 1);

    assert!(c_near[0] > c_near[1] + 50. && c_near[0] > c_near[2] + 50., "near must be red: {c_near:?}");
    assert!(c_mid[1] > c_mid[0] + 50. && c_mid[1] > c_mid[2] + 50., "middle must be green: {c_mid:?}");
    assert!(c_far[2] > c_far[0] + 40. && c_far[2] > c_far[1] + 40., "far must be blue: {c_far:?}");
    Ok(())
}

#[test]
fn a_stand_in_can_be_another_kind() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = open_plain(&r, 500, 20);
    scene.near_distance = 0.25;
    scene.key_direction = Vec3::new(0.1, 0.5, 0.85).normalize();

    let (eye, at) = (Vec3::new(0., 8., 0.), Vec3::new(0., 2., -150.));
    let red_tex = solid_surface(&r, [235, 35, 35, 255]);
    let green_tex = solid_surface(&r, [35, 220, 45, 255]);

    // 1. Painted parent (red textured) with a plain blue stand-in.
    let mut painted = Batch::new(&r, &cube(Vec3::splat(4.), [1., 1., 1.]))
        .paint(&r, &cube_uv(), &[(0..36, Some(red_tex))])
        .unwrap()
        .with_stand_in(Batch::new(&r, &cube(Vec3::splat(4.), [0.12, 0.20, 0.92])), 80.);
    painted.place(&r, &[[-8., 0., -30., 1., 0.], [-20., 0., -140., 1., 0.]]);

    // 2. Smooth parent (green rounded) with a plain yellow stand-in.
    let mut smooth = Batch::new(&r, &cube(Vec3::splat(4.), [0.12, 0.88, 0.16]))
        .smooth(&r, &cube_normals())
        .unwrap()
        .with_stand_in(Batch::new(&r, &cube(Vec3::splat(4.), [0.92, 0.85, 0.10])), 80.);
    smooth.place(&r, &[[8., 0., -30., 1., 0.], [20., 0., -140., 1., 0.]]);

    let (frame, sample) = look_sampled(&r, &scene, &[painted, smooth], Vec3::ZERO, eye, at)?;
    assert_eq!(sample.visible_instances, 4);
    assert_eq!(sample.stand_in_instances, 2);

    let size = frame.dimensions();
    let sample_at = |p: Vec3| {
        let (x, y) = project(eye, at, 0.25, 1200., p, size);
        mean(&frame, x, y, 2)
    };
    let p_near = sample_at(Vec3::new(-8., 2., -30.));
    let p_far = sample_at(Vec3::new(-20., 2., -140.));
    let s_near = sample_at(Vec3::new(8., 2., -30.));
    let s_far = sample_at(Vec3::new(20., 2., -140.));

    assert!(p_near[0] > p_near[2] + 50., "painted near must be red: {p_near:?}");
    assert!(p_far[2] > p_far[0] + 40., "painted far plain stand-in must be blue: {p_far:?}");
    assert!(s_near[1] > s_near[0] + 50., "smooth near must be green: {s_near:?}");
    assert!(
        s_far[0] > s_far[2] + 50. && s_far[1] > s_far[2] + 50.,
        "smooth far plain stand-in must be yellow: {s_far:?}"
    );

    // 3. Plain parent with a painted stand-in (no parent batch is painted): must still bind painted pipeline.
    let mut plain_parent = Batch::new(&r, &cube(Vec3::splat(4.), [0.92, 0.10, 0.10])).with_stand_in(
        Batch::new(&r, &cube(Vec3::splat(4.), [1., 1., 1.]))
            .paint(&r, &cube_uv(), &[(0..36, Some(green_tex))])
            .unwrap(),
        80.,
    );
    plain_parent.place(&r, &[[0., 0., -140., 1., 0.]]);
    let (frame2, sample2) = look_sampled(&r, &scene, &[plain_parent], Vec3::ZERO, eye, at)?;
    assert_eq!(sample2.stand_in_instances, 1);
    let (gx, gy) = project(eye, at, 0.25, 1200., Vec3::new(0., 2., -140.), size);
    let g_col = mean(&frame2, gx, gy, 2);
    assert!(
        g_col[1] > g_col[0] + 40. && g_col[1] > g_col[2] + 40.,
        "painted stand-in on plain parent must draw green: {g_col:?}"
    );
    Ok(())
}

#[test]
fn the_shadow_changes_with_the_object() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = open_plain(&r, 600, 5);
    scene.near_distance = 0.25;
    scene.shadow_reach = 400.;
    // Sun from the west: shadows fall toward +X by ~1.89x height.
    scene.key_direction = Vec3::new(-0.85, 0.45, 0.0).normalize();

    // Tall thin full mesh (1.6 x 16 x 1.6 -> long narrow shadow out to +30 m along X, narrow in Z).
    let full_mesh = subdivided_box(Vec3::new(1.6, 16.0, 1.6), 2, [0.55, 0.50, 0.45]);
    // Wide flat stand-in (4 x 4 x 24 -> shadow reaches x = +2..+9.5 across z = +-12, never x = +18).
    let stand_in_mesh = cube(Vec3::new(4.0, 4.0, 24.0), [0.55, 0.50, 0.45]);
    let full_tris = (full_mesh.len() / 3) as u64;
    let stand_in_tris = (stand_in_mesh.len() / 3) as u64;

    let mut batch = Batch::new(&r, &full_mesh).with_stand_in(Batch::new(&r, &stand_in_mesh), 140.);
    // Near instance at z = -15 (inside 140 px threshold -> full mesh),
    // Far instance at z = -220 (below 140 px threshold -> wide flat stand-in, in cascade 2 only).
    batch.place(&r, &[[0., 0., -15., 1., 0.], [0., 0., -220., 1., 0.]]);

    let player = Vec3::new(0., 0., -100.);
    let (eye, at) = (Vec3::new(10., 48., 44.), Vec3::new(10., 0., -120.));
    let (frame, sample) = look_sampled(&r, &scene, &[batch], player, eye, at)?;

    // Near instance is inside cascades 1 and 2 (2 full casts); far instance is in cascade 2 (1 stand-in cast).
    assert_eq!(sample.visible_instances, 2);
    assert_eq!(sample.stand_in_instances, 1);
    assert_eq!(sample.sun_instances, 3);
    assert_eq!(sample.sun_stand_in_instances, 1);
    assert_eq!(sample.shadow_triangles, 2 * full_tris + stand_in_tris);

    let size = frame.dimensions();
    let ground_luma = |p: Vec3| {
        let (x, y) = project(eye, at, 0.25, 1200., p, size);
        luma(mean(&frame, x, y, 1))
    };

    // Near instance (full tall pole): long shadow reaches x=+18, z=-15; side ground x=+6.5, z=-23 is lit.
    let near_long = ground_luma(Vec3::new(18., 0., -15.));
    let near_side = ground_luma(Vec3::new(6.5, 0., -23.));
    assert!(
        near_side - near_long > 24.,
        "near instance should cast tall thin shadow: long={near_long:.1}, side={near_side:.1}"
    );

    // Far instance (wide flat stand-in): x=+18, z=-220 is LIT (no tall shadow); side ground x=+6.5, z=-212 is DARK!
    let far_long = ground_luma(Vec3::new(18., 0., -220.));
    let far_side = ground_luma(Vec3::new(6.5, 0., -212.));
    assert!(
        far_long - far_side > 24.,
        "far instance should cast wide flat stand-in shadow: long={far_long:.1}, side={far_side:.1}"
    );

    // A caster behind the camera still follows eye distance for its shadow stand-in.
    let mut behind = Batch::new(&r, &full_mesh).with_stand_in(Batch::new(&r, &stand_in_mesh), 140.);
    behind.place(&r, &[[0., 0., 220., 1., 0.]]);
    let (_, s_behind) = look_sampled(&r, &scene, &[behind], Vec3::new(0., 0., 100.), eye, at)?;
    assert_eq!(s_behind.visible_instances, 0);
    assert!(
        s_behind.sun_instances >= 1 && s_behind.sun_stand_in_instances == s_behind.sun_instances,
        "caster behind camera must use stand-in shadow by eye distance: {s_behind:?}"
    );
    Ok(())
}

#[test]
fn culling_still_wins_and_skinned_batches_are_left_alone() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = open_plain(&r, 1000, 20);
    scene.near_distance = 0.25;
    scene.draw_distance = 950.;
    scene.cull_below_pixels = 2.;

    let (eye, at) = (Vec3::new(0., 4., 10.), Vec3::new(0., 1., -200.));
    // 0.3 m stones from 10 m to 700 m: < 2 px past ~193 m; < 40 px past ~9.7 m.
    let placements: Vec<[f32; 5]> = (0..120)
        .map(|i| {
            let z = -(i as f32 * 5.8);
            let x = ((i % 7) as f32 - 3.) * 2.5;
            [x, 0., z, 1., 0.]
        })
        .collect();

    let mut plain_stones = Batch::new(&r, &subdivided_box(Vec3::splat(0.3), 2, [0.7, 0.3, 0.2]));
    plain_stones.place(&r, &placements);
    let (_, s_no_si) = look_sampled(&r, &scene, &[plain_stones], Vec3::ZERO, eye, at)?;

    let mut with_si = Batch::new(&r, &subdivided_box(Vec3::splat(0.3), 2, [0.7, 0.3, 0.2]))
        .with_stand_in(Batch::new(&r, &cube(Vec3::splat(0.3), [0.2, 0.3, 0.8])), 40.);
    with_si.place(&r, &placements);
    let (_, s_with_si) = look_sampled(&r, &scene, &[with_si], Vec3::ZERO, eye, at)?;

    assert!(s_no_si.skipped_instances > 60, "expected far stones skipped");
    assert_eq!(s_with_si.skipped_instances, s_no_si.skipped_instances, "cull_below_pixels must still win");
    assert_eq!(s_with_si.visible_instances, s_no_si.visible_instances);
    assert!(
        s_with_si.stand_in_instances > 0 && s_with_si.stand_in_instances <= s_with_si.visible_instances,
        "kept small instances should use stand-in: {s_with_si:?}"
    );

    // Skinned batch (`radius: None`) ignores `with_stand_in`, and a normal batch ignores a skinned stand-in.
    let skin = minimal_skin();
    let (anim1, skin_parent) = Animator::new(&r, &skin);
    anim1.update(&r, &skin.matrices(|_| glam::Quat::IDENTITY));
    let mut skin_parent = skin_parent.with_stand_in(Batch::new(&r, &cube(Vec3::splat(1.), [0.2, 0.2, 0.8])), 400.);
    assert_eq!(skin_parent.stand_ins(), 0, "skinned batch must ignore with_stand_in");
    skin_parent.place(&r, &[[0., 0., -300., 1., 0.]]);

    let (anim2, skin_as_si) = Animator::new(&r, &skin);
    anim2.update(&r, &skin.matrices(|_| glam::Quat::IDENTITY));
    let mut rigid_parent = Batch::new(&r, &cube(Vec3::splat(2.), [0.8, 0.2, 0.2])).with_stand_in(skin_as_si, 400.);
    assert_eq!(rigid_parent.stand_ins(), 0, "skinned batch cannot be a stand-in");
    rigid_parent.place(&r, &[[0., 0., -300., 1., 0.]]);

    let (_, s_skin) = look_sampled(&r, &scene, &[skin_parent, rigid_parent], Vec3::ZERO, eye, at)?;
    assert_eq!(s_skin.stand_in_instances, 0);
    assert_eq!(s_skin.sun_stand_in_instances, 0);
    Ok(())
}

#[test]
fn turning_in_place_never_switches_a_mesh() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = open_plain(&r, 400, 20);
    scene.near_distance = 0.25;
    scene.shadow_reach = 250.;

    let full_mesh = subdivided_box(Vec3::splat(4.), 2, [0.9, 0.2, 0.2]);
    let radius = mesh_radius(&full_mesh);
    let threshold = 40.0f32;
    let switch_d = 2. * radius * focal_px(r.extent().height) / threshold;

    // Eye at (0, 2, 0); place one instance 0.5 m inside the threshold and one 0.5 m outside.
    let eye = Vec3::new(0., 2., 0.);
    let inside_z = -((switch_d - 0.5).powi(2) - 4.).sqrt();
    let outside_z = -((switch_d + 0.5).powi(2) - 4.).sqrt();
    let mut batch = Batch::new(&r, &full_mesh)
        .with_stand_in(Batch::new(&r, &cube(Vec3::splat(4.), [0.2, 0.2, 0.9])), threshold);
    batch.place(&r, &[[0., 0., inside_z, 1., 0.], [0., 0., outside_z, 1., 0.]]);

    let mut baseline = None;
    for step in -20..=20 {
        let yaw = step as f32 * 0.018;
        let sight = Sight {
            eye,
            forward: Vec3::new(yaw.sin(), -0.01, -yaw.cos()).normalize(),
        };
        let mut s = Sample::default();
        scene.draw_sampled(
            &r,
            None,
            Vec3::ZERO,
            Camera::Walk {
                sight,
                models: std::slice::from_ref(&batch),
            },
            &mut s,
            |_| {},
        );
        let counts = (
            s.visible_instances,
            s.stand_in_instances,
            s.visible_triangles,
            s.sun_stand_in_instances,
        );
        assert_eq!(s.visible_instances, 2, "yaw={yaw}");
        assert_eq!(s.stand_in_instances, 1, "yaw={yaw}");
        if let Some(first) = baseline {
            assert_eq!(counts, first, "mesh switched while turning at yaw={yaw}");
        } else {
            baseline = Some(counts);
        }
    }
    Ok(())
}

#[test]
fn picking_reports_the_parent_batch() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = open_plain(&r, 400, 20);
    scene.near_distance = 0.25;
    let (eye, at) = (Vec3::new(0., 6., 0.), Vec3::new(0., 2., -120.));

    let mut decoy = Batch::new(&r, &cube(Vec3::splat(2.), [0.5, 0.5, 0.5])).named("decoy");
    decoy.place(&r, &[[-30., 0., -30., 1., 0.]]);

    let full_mesh = subdivided_box(Vec3::splat(4.), 3, [0.9, 0.2, 0.2]); // 108 tris
    let stand_in_mesh = cube(Vec3::splat(4.), [0.2, 0.2, 0.9]); // 12 tris
    let mut target = Batch::new(&r, &full_mesh)
        .named("oak-prop")
        .with_stand_in(Batch::new(&r, &stand_in_mesh).named("stand-in-ignored"), 80.);
    // Mix near (full) and far (stand-in) instances to verify original instance indices.
    let instances = [
        [-6., 0., -28., 1., 0.],  // 0: near (full)
        [-14., 0., -135., 1., 0.], // 1: far (stand-in)
        [6., 0., -32., 1., 0.],   // 2: near (full)
        [14., 0., -140., 1., 0.], // 3: far (stand-in)
    ];
    target.place(&r, &instances);

    let models = [decoy, target];
    let (frame, sample) = look_sampled(&r, &scene, &models, Vec3::ZERO, eye, at)?;
    assert_eq!(sample.stand_in_instances, 2);

    let size = frame.dimensions();
    let (near_x, near_y) = project(eye, at, 0.25, 1200., Vec3::new(6., 2., -32.), size);
    let (far_x, far_y) = project(eye, at, 0.25, 1200., Vec3::new(14., 2., -140.), size);

    match scene.inspect_pixel(&r, &models, [near_x, near_y])? {
        PixelHit::Model {
            source,
            batch,
            instance,
            triangles,
            ..
        } => {
            assert_eq!(source.as_deref(), Some("oak-prop"));
            assert_eq!(batch, 1);
            assert_eq!(instance, 2);
            assert_eq!(triangles, 108);
        }
        other => panic!("expected near model hit, got {other:?}"),
    }
    match scene.inspect_pixel(&r, &models, [far_x, far_y])? {
        PixelHit::Model {
            source,
            batch,
            instance,
            triangles,
            ..
        } => {
            assert_eq!(source.as_deref(), Some("oak-prop"));
            assert_eq!(batch, 1);
            assert_eq!(instance, 3);
            assert_eq!(triangles, 12);
        }
        other => panic!("expected stand-in model hit, got {other:?}"),
    }
    Ok(())
}

/// Side-by-side 1920x600 preview (`stand-ins.png`): round-crowned trees out to 600 m with
/// far sun shadows and a 60 px stand-in threshold. Left: matching colours as a game shows it;
/// right: stand-ins tinted so the switch band is obvious.
#[test]
fn preview_of_stand_ins() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(960, 600);
    let grass = png(|x, y| {
        let seed = (x / 16).wrapping_mul(73) ^ (y / 16).wrapping_mul(151);
        let tone = (seed.wrapping_mul(2654435761) >> 24) as u8 % 24;
        [62 + tone, 118 + tone, 44 + tone / 2, 255]
    });
    let maps: Maps = [[grass, png(|_, _| [128, 128, 255, 255]), png(|_, _| [255, 230, 0, 255])]; 6];
    let (vertices, indices) = ground(900, 25, 1.);
    let mut scene = Landscape::configured(&r, &vertices, &indices, &maps, true, true);
    scene.key_direction = Vec3::new(-0.82, 0.38, 0.24).normalize();
    scene.near_distance = 0.25;
    scene.draw_distance = 720.;
    scene.shadow_reach = 400.;
    scene.palette = Palette {
        zenith: Vec3::new(0.08, 0.30, 0.72),
        horizon: Vec3::new(0.62, 0.76, 0.90),
        haze: Haze {
            near: 180.,
            far: 950.,
            strength: 0.65,
            origin: Origin::Camera,
            ..Haze::default()
        },
        ..Palette::default()
    }
    .with_sun(Vec3::new(1.65, 1.42, 1.05))
    .with_fill(Vec3::new(0.48, 0.62, 0.84), Vec3::new(0.45, 0.42, 0.34));

    let mut trees = Vec::with_capacity(550);
    for i in 0..550u32 {
        let h1 = mix32(i * 3 + 1);
        let h2 = mix32(i * 3 + 2);
        let h3 = mix32(i * 3 + 3);
        let t = (i as f32 + 0.5) / 550.;
        let z = -14. - t * 580.;
        let span = 26. + (-z) * 0.68;
        let u = (h1 >> 8) as f32 / 16_777_216. - 0.5;
        let x = u * 2. * span;
        let s = 0.82 + ((h2 >> 24) % 6) as f32 * 0.08;
        let yaw = ((h3 >> 16) & 255) as f32 * 0.024;
        trees.push([x, 0., z, s, yaw]);
    }

    let trunk_col = [0.30, 0.19, 0.11];
    let crown_col = [0.16, 0.42, 0.14];
    let full_mesh = round_tree(8, 11, 16, trunk_col, crown_col); // 336 tris
    let natural_si = box_tree(trunk_col, crown_col); // 24 tris
    let tinted_si = box_tree([0.45, 0.20, 0.10], [0.95, 0.48, 0.12]); // 24 tris, bright amber tint

    let mut natural_batch = Batch::new(&r, &full_mesh)
        .with_stand_in(Batch::new(&r, &natural_si), 60.);
    natural_batch.place(&r, &trees);

    let mut tinted_batch = Batch::new(&r, &full_mesh)
        .with_stand_in(Batch::new(&r, &tinted_si), 60.);
    tinted_batch.place(&r, &trees);

    let eye = Vec3::new(6., 18., 22.);
    let sight = Sight {
        eye,
        forward: (Vec3::new(0., 3., -150.) - eye).normalize(),
    };

    let render_half = |batch: &Batch, title: &str| -> anyhow::Result<(RgbaImage, Sample)> {
        let models = std::slice::from_ref(batch);
        let mut probe = Sample::default();
        scene.draw_sampled(&r, None, Vec3::ZERO, Camera::Walk { sight, models }, &mut probe, |_| {});
        let full_drawn = probe.visible_instances - probe.stand_in_instances;
        let caption = format!(
            "{title}: {full_drawn} full, {} stand-in, {} triangles",
            probe.stand_in_instances, probe.visible_triangles
        );
        let mut sample = Sample::default();
        scene.draw_sampled(
            &r,
            None,
            Vec3::ZERO,
            Camera::Walk { sight, models },
            &mut sample,
            |ui| {
                ui.rect(Vec2::new(16., 582.), Vec2::new(976., 34.), [0.015, 0.02, 0.03], 0.82);
                ui.text(Vec2::new(28., 604.), &caption, [0.95, 0.95, 0.92]);
            },
        );
        Ok((r.readback()?, sample))
    };

    let (left, s_left) = render_half(&natural_batch, "Game view (60 px)")?;
    let (right, s_right) = render_half(&tinted_batch, "Stand-ins tinted")?;

    let mut sheet = RgbaImage::new(1920, 600);
    image::imageops::replace(&mut sheet, &left, 0, 0);
    image::imageops::replace(&mut sheet, &right, 960, 0);
    keep("stand-ins.png", &sheet);

    assert_eq!(s_left.visible_instances, s_right.visible_instances);
    assert_eq!(s_left.stand_in_instances, s_right.stand_in_instances);
    assert_eq!(s_left.visible_triangles, s_right.visible_triangles);
    assert!(s_left.stand_in_instances > 100, "expected many stand-in trees: {s_left:?}");
    assert!(
        s_left.visible_instances - s_left.stand_in_instances > 20,
        "expected near full-detail trees: {s_left:?}"
    );
    let full_only_tris = s_left.visible_instances as u64 * (full_mesh.len() / 3) as u64;
    assert!(
        s_left.visible_triangles * 3 < full_only_tris,
        "expected large triangle reduction: {} vs {full_only_tris}",
        s_left.visible_triangles
    );
    // The tint must visibly change the far band (upper mid-frame) while leaving near foreground intact.
    let mut tinted_pixels = 0usize;
    for y in 180..420 {
        for x in 0..960 {
            let a = left.get_pixel(x, y).0;
            let b = right.get_pixel(x, y).0;
            if b[0] > a[0].saturating_add(30) {
                tinted_pixels += 1;
            }
        }
    }
    assert!(tinted_pixels > 500, "expected tinted stand-in band, got {tinted_pixels} pixels");
    Ok(())
}

/// Wall time per offscreen frame at 1920x1200 with 4x MSAA, 6,000 trees of ~1,500 triangles
/// over an 800 m view (`draw_distance` 850, `shadow_reach` 400, `cull_below_pixels` 2).
#[test]
#[ignore = "timing run. Use --release -- --ignored --nocapture on an idle machine"]
fn cost_of_stand_ins() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(1920, 1200);
    let (vertices, indices) = ground(1000, 30, 1.);
    let mut scene = Landscape::configured(&r, &vertices, &indices, &plain(), true, true);
    scene.key_direction = Vec3::new(-0.84, 0.34, 0.22).normalize();
    scene.near_distance = 0.25;
    scene.draw_distance = 850.;
    scene.shadow_reach = 400.;
    scene.cull_below_pixels = 2.;
    scene.palette.haze = Haze {
        near: 180.,
        far: 1100.,
        origin: Origin::Camera,
        ..Haze::default()
    };

    let mut trees = Vec::with_capacity(6_000);
    for i in 0..6_000u32 {
        let h1 = mix32(i * 3 + 1);
        let h2 = mix32(i * 3 + 2);
        let h3 = mix32(i * 3 + 3);
        let z = -12. - ((h3 >> 8) as f32 / 16_777_216.) * 788.;
        let span = 22. + (-z) * 0.56;
        let u = (h1 >> 8) as f32 / 16_777_216. - 0.5;
        let x = u * 2. * span;
        let s = 0.80 + ((h2 >> 24) % 6) as f32 * 0.08;
        let yaw = ((h2 >> 16) & 255) as f32 * 0.024;
        trees.push([x, 0., z, s, yaw]);
    }

    let trunk_col = [0.30, 0.19, 0.11];
    let crown_col = [0.16, 0.42, 0.14];
    let full_mesh = round_tree(12, 24, 32, trunk_col, crown_col); // 1,496 tris
    let si_mesh = box_tree(trunk_col, crown_col); // 24 tris

    let mut without_si = Batch::new(&r, &full_mesh);
    without_si.place(&r, &trees);

    let mut with_si = Batch::new(&r, &full_mesh).with_stand_in(Batch::new(&r, &si_mesh), 80.);
    with_si.place(&r, &trees);

    let eye = Vec3::new(0., 22., 24.);
    let sight = Sight {
        eye,
        forward: (Vec3::new(0., 3., -160.) - eye).normalize(),
    };
    let modes = [
        ("no stand-in", std::slice::from_ref(&without_si)),
        ("stand-in 80 px", std::slice::from_ref(&with_si)),
    ];

    for _ in 0..8 {
        for &(_, models) in &modes {
            scene.draw(&r, None, Vec3::ZERO, Camera::Walk { sight, models }, |_| {});
            r.device().poll(wgpu::Maintain::Wait);
        }
    }

    let mut timings: [Vec<f64>; 2] = std::array::from_fn(|_| Vec::with_capacity(54));
    let mut counts = [Sample::default(); 2];
    for _round in 0..6 {
        for (idx, &(_, models)) in modes.iter().enumerate() {
            for i in 0..11 {
                let start = std::time::Instant::now();
                scene.draw_sampled(
                    &r,
                    None,
                    Vec3::ZERO,
                    Camera::Walk { sight, models },
                    &mut counts[idx],
                    |_| {},
                );
                r.device().poll(wgpu::Maintain::Wait);
                if i >= 2 {
                    timings[idx].push(start.elapsed().as_secs_f64() * 1000.);
                }
            }
        }
    }
    for (idx, &(label, _)) in modes.iter().enumerate() {
        let samples = &mut timings[idx];
        samples.sort_by(f64::total_cmp);
        let median = samples[samples.len() / 2];
        let p95 = samples[(95 * samples.len()).div_ceil(100) - 1];
        let s = &counts[idx];
        eprintln!(
            "1920x1200 4x MSAA {label:14}: {median:6.2} ms (p95 {p95:6.2} ms), \
             camera {} drawn ({} stand-in, {} skipped), visible_triangles {}, \
             sun {} drawn ({} stand-in, {} skipped), shadow_triangles {} on {}",
            s.visible_instances,
            s.stand_in_instances,
            s.skipped_instances,
            s.visible_triangles,
            s.sun_instances,
            s.sun_stand_in_instances,
            s.skipped_sun_instances,
            s.shadow_triangles,
            r.info.name
        );
    }
    Ok(())
}

#[test]
fn generated_levels_fade_without_holes_and_solid_walls_reject_only_hidden_props() -> anyhow::Result<()> {
    use world_viewer::landscape::detail::{Occluder, simplify};
    let r = Renderer::headless()?;
    let mut scene = open_plain(&r, 100, 5);
    scene.key_direction = Vec3::new(0.15, 0.5, 0.85).normalize();
    let red = subdivided_box(Vec3::splat(4.), 12, [0.92, 0.1, 0.1]);
    let low = simplify(&red, 4).unwrap();
    assert!(low.len() < red.len()/3);
    assert_eq!(simplify(&red, 4).unwrap(), low);
    assert!(simplify(&red[1..], 2).is_err());
    let eye = Vec3::new(0., 2., 0.);
    let at = Vec3::new(0., 2., -20.);
    let px = 2. * mesh_radius(&red) * focal_px(r.extent().height) / eye.distance(at);
    let mut model = Batch::auto_lod(&r, &red, 4, px + 10.).unwrap().fade_pixels(20.);
    model.place(&r, &[[0., 2., -20., 1., 0.]]);
    let (_, stats) = look_sampled(&r, &scene, &[model], Vec3::ZERO, eye, at)?;
    // Inside the band the model itself stays: a version comes where the band ends.
    assert_eq!(stats.visible_triangles, (red.len()/3) as u64);
    let blue = cube(Vec3::splat(4.), [0.1, 0.1, 0.92]);
    let mut mixed = Batch::new(&r, &red)
        .with_stand_in(Batch::new(&r, &blue), px*0.99);
    mixed.place(&r, &[[0., 2., -20., 1., 0.]]);
    let mixed = [mixed];
    // Blue and red pixels in the middle of the wall. Nothing else may show there.
    let look = |eye: Vec3| -> anyhow::Result<[usize; 2]> {
        let (frame, _) = look_sampled(&r, &scene, &mixed, Vec3::ZERO, eye, at)?;
        let mut count = [0,0];
        for x in 0..16 {
            for y in 0..16 {
                let p = frame.get_pixel(frame.width()/2+x,frame.height()/2-24+y).0;
                assert!(p[0].abs_diff(p[2]) > 30, "unexpected hole {p:?}");
                count[usize::from(p[0] > p[2])] += 1;
            }
        }
        Ok(count)
    };
    assert_eq!(look(eye)?, [0, 256]);
    // Two metres back, then standing still: the wall is closed all through the change, and it ends.
    let start = std::time::Instant::now();
    while start.elapsed().as_secs_f32() < 0.4 { look(eye + Vec3::Z * 2.)?; }
    assert_eq!(look(eye + Vec3::Z * 2.)?, [256, 0]);
    let mut wall = Batch::new(&r, &cube(Vec3::new(9., 8., 0.5),[0.7;3]));
    wall.place(&r, &[[0., -2., -10., 1., 0.]]);
    let mut props = Batch::new(&r, &blue);
    props.place(&r, &[[0., 2., -20., 1., 0.], [8., 2., -20., 1., 0.], [0.,2.,-6.,0.3,0.]]);
    let models = [wall, props];
    let (before, prev) = look_sampled(&r, &scene, &models, Vec3::ZERO, eye, at)?;
    scene.occluders.push(Occluder::new(Vec3::new(0.,2.,-10.),Vec3::X*4.4,Vec3::Y*3.9).unwrap());
    let (after, now) = look_sampled(&r, &scene, &models, Vec3::ZERO, eye, at)?;
    assert_eq!(prev.visible_instances, now.visible_instances+1);
    assert_eq!(prev.shadow_triangles, now.shadow_triangles);
    assert!(before == after);
    Ok(())
}
