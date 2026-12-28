//! Long views: near plane and pixel/texel size culling, checked on real pixels.
//! Set GW_DISTANCE_PREVIEWS to a directory to keep long-view.png.
use glam::{Mat4, Vec2, Vec3};
use gw_assets::skin::Skin;
use image::RgbaImage;
use serde_json::json;
use world_viewer::{
    landscape::{Animator, Batch, Camera, Landscape, Sample, Sight},
    palette::{Haze, Origin, Palette},
    renderer::Renderer,
};

type Maps = [[&'static [u8]; 3]; 6];

fn png(pixel: impl Fn(u32, u32) -> [u8; 4]) -> &'static [u8] {
    let mut out = std::io::Cursor::new(Vec::new());
    RgbaImage::from_fn(512, 512, |x, y| image::Rgba(pixel(x, y)))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner().leak()
}
/// One even grey surface, so a brightness change can only come from light.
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
fn cube(size: Vec3, color: [f32; 3]) -> Vec<[f32; 6]> {
    let corner = |i: usize| {
        Vec3::new(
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
    let mut mesh = vec![];
    for face in faces {
        for i in [0, 1, 2, 0, 2, 3] {
            let p = corner(face[i]);
            mesh.push([p.x, p.y, p.z, color[0], color[1], color[2]]);
        }
    }
    mesh
}
fn mean(image: &RgbaImage, x: u32, y: u32) -> [f32; 3] {
    let mut sum = [0.; 3];
    for dy in 0..9 {
        for dx in 0..9 {
            let p = image.get_pixel(x + dx - 4, y + dy - 4).0;
            for c in 0..3 {
                sum[c] += p[c] as f32 / 81.;
            }
        }
    }
    sum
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
    if let Some(dir) = std::env::var_os("GW_DISTANCE_PREVIEWS") {
        image.save(std::path::Path::new(&dir).join(name)).unwrap();
    }
}
fn project_near(eye: Vec3, at: Vec3, near: f32, far: f32, p: Vec3, size: (u32, u32)) -> (u32, u32) {
    let proj = Mat4::perspective_rh(1.08, 1008. / 630., near, far);
    let view = Mat4::look_to_rh(eye, (at - eye).normalize(), Vec3::Y);
    let clip = proj * view * p.extend(1.);
    assert!(clip.w > 0., "behind camera: {p}");
    let ndc = clip.truncate() / clip.w;
    assert!(ndc.x.abs() < 0.98 && ndc.y.abs() < 0.98, "outside frame: {p} -> {ndc}");
    let x = ((ndc.x * 0.5 + 0.5) * size.0 as f32).round() as u32;
    let y = ((0.5 - ndc.y * 0.5) * size.1 as f32).round() as u32;
    (x, y)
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
/// A large flat rectangular slab subdivided so vertices sample depth across its face.
fn flat_slab(width: f32, height: f32, cols: u32, rows: u32, color: [f32; 3]) -> Vec<[f32; 6]> {
    let mut mesh = Vec::with_capacity((cols * rows * 6) as usize);
    for r in 0..rows {
        let y0 = height * r as f32 / rows as f32;
        let y1 = height * (r + 1) as f32 / rows as f32;
        for c in 0..cols {
            let x0 = width * (c as f32 / cols as f32 - 0.5);
            let x1 = width * ((c + 1) as f32 / cols as f32 - 0.5);
            for [x, y] in [[x0, y0], [x1, y0], [x1, y1], [x0, y0], [x1, y1], [x0, y1]] {
                mesh.push([x, y, 0., color[0], color[1], color[2]]);
            }
        }
    }
    mesh
}
fn mix32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}
/// A faceted boulder centred on its origin so its bounding diameter equals `2 * radius`.
fn boulder(radius: f32, rings: u32, sectors: u32, color: [f32; 3]) -> Vec<[f32; 6]> {
    use std::f32::consts::{PI, TAU};
    let point = |r: u32, s: u32| {
        let phi = PI * r as f32 / rings as f32;
        let theta = TAU * s as f32 / sectors as f32;
        let (sp, cp) = phi.sin_cos();
        let (st, ct) = theta.sin_cos();
        Vec3::new(sp * ct, cp, sp * st) * radius
    };
    let mut mesh = Vec::with_capacity((rings * sectors * 6) as usize);
    for r in 0..rings {
        for s in 0..sectors {
            let (a, b, c, d) = (point(r, s), point(r + 1, s), point(r + 1, s + 1), point(r, s + 1));
            for p in [a, b, c, a, c, d] {
                mesh.push([p.x, p.y, p.z, color[0], color[1], color[2]]);
            }
        }
    }
    mesh
}
/// A subdivided stone block within `cube(size)` bounds so its bounding sphere is unchanged
/// while carrying a prop-like triangle count.
fn stone_block(size: Vec3, steps: u32, color: [f32; 3]) -> Vec<[f32; 6]> {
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
fn place_box(r: &Renderer, size: Vec3, color: [f32; 3], at: &[[f32; 5]]) -> Batch {
    let mut batch = Batch::new(r, &cube(size, color));
    batch.place(r, at);
    batch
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
fn the_defaults_draw_what_they_always_drew() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = open_plain(&r, 400, 10);
    scene.key_direction = Vec3::new(-0.8, 0.45, 0.1).normalize();
    let models = [
        // Two near props inside the 24 m sun square, plus one behind the camera at z = +45 m.
        place_box(
            &r,
            Vec3::new(1.4, 3.5, 1.4),
            [0.65, 0.55, 0.45],
            &[[-2., 0., -8., 1., 0.], [3., 0., -16., 1., 0.3], [0., 0., 45., 1., 0.]],
        ),
        // Two mid/far buildings and one tiny 0.3 m stone at 260 m, all in view.
        place_box(
            &r,
            Vec3::new(5., 4., 5.),
            [0.72, 0.68, 0.60],
            &[[-10., 0., -90., 1., 0.1], [14., 0., -240., 1., -0.2]],
        ),
        place_box(&r, Vec3::splat(0.3), [0.8, 0.3, 0.2], &[[2., 0., -260., 1., 0.]]),
    ];
    let (eye, at) = (Vec3::new(0., 7., 10.), Vec3::new(0., 1., -60.));
    let sight = Sight {
        eye,
        forward: (at - eye).normalize(),
    };
    scene.draw(&r, None, Vec3::ZERO, Camera::Walk { sight, models: &models }, |_| {});
    let untouched = r.readback()?;

    for (near, cull, label) in [
        (0.06, 0., "explicit defaults"),
        (f32::NAN, f32::NAN, "NaN fallback"),
        (f32::INFINITY, -3., "infinity and negative clamp"),
    ] {
        scene.near_distance = near;
        scene.cull_below_pixels = cull;
        let (frame, sample) = look_sampled(&r, &scene, &models, Vec3::ZERO, eye, at)?;
        assert!(frame == untouched, "{label} differed from untouched default");
        // Five instances are in front of the camera (one is behind at z = +45 m);
        // two are inside the default 24 m sun map; none are skipped.
        assert_eq!(sample.visible_instances, 5, "{label}: visible_instances");
        assert_eq!(sample.skipped_instances, 0, "{label}: skipped_instances");
        assert_eq!(sample.sun_instances, 2, "{label}: sun_instances");
        assert_eq!(sample.skipped_sun_instances, 0, "{label}: skipped_sun_instances");
    }
    Ok(())
}

#[test]
fn a_closer_near_plane_stops_far_surfaces_flickering() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = open_plain(&r, 1100, 50);
    // Sun from behind the camera so the front-facing slabs are brightly lit in their own colours.
    scene.key_direction = Vec3::new(0., 0.45, 0.9).normalize();

    // Two large flat slabs 0.3 m apart in depth around 900 m, angled in yaw so depth
    // crosses dozens of 32-bit float steps across the slab (~0.8 m per step at near = 0.06).
    let yaw = 0.35f32;
    let normal = Vec3::new(-yaw.sin(), 0., yaw.cos());
    let front_at = Vec3::new(0., 2., -900.);
    let back_at = front_at - normal * 0.3;
    let place_slab = |color: [f32; 3], p: Vec3| {
        let mut b = Batch::new(&r, &flat_slab(280., 160., 56, 16, color));
        b.place(&r, &[[p.x, p.y, p.z, 1., yaw]]);
        b
    };
    // Hidden red slab first, front green slab second: wherever both quantize to the same
    // depth value, CompareFunction::Less rejects the front slab and reveals red stripes.
    let slabs = [
        place_slab([0.95, 0.04, 0.04], back_at),
        place_slab([0.04, 0.90, 0.08], front_at),
    ];
    let (eye, at) = (Vec3::new(0., 82., 0.), Vec3::new(0., 82., -900.));

    let count_slab_colours = |frame: &RgbaImage, near: f32| {
        let size = frame.dimensions();
        let (x0, y0) = project_near(eye, at, near, 1200., Vec3::new(-95., 135., -900.), size);
        let (x1, y1) = project_near(eye, at, near, 1200., Vec3::new(95., 30., -900.), size);
        let (mut hidden_red, mut front_green) = (0usize, 0usize);
        for y in y0.min(y1)..=y0.max(y1) {
            for x in x0.min(x1)..=x0.max(x1) {
                let [red, green, blue, _] = frame.get_pixel(x, y).0;
                if red > 140 && red > green.saturating_add(70) && red > blue.saturating_add(70) {
                    hidden_red += 1;
                } else if green > 140 && green > red.saturating_add(70) && green > blue.saturating_add(60) {
                    front_green += 1;
                }
            }
        }
        (hidden_red, front_green)
    };

    let (default_frame, _) = look_sampled(&r, &scene, &slabs, Vec3::ZERO, eye, at)?;
    let (red_default, green_default) = count_slab_colours(&default_frame, 0.06);
    assert!(
        red_default > 300 && green_default > 300,
        "expected mixed/striped slab colours at near 0.06: hidden_red={red_default}, front_green={green_default}"
    );

    scene.near_distance = 0.5;
    let (near05_frame, _) = look_sampled(&r, &scene, &slabs, Vec3::ZERO, eye, at)?;
    let (red_05, green_05) = count_slab_colours(&near05_frame, 0.5);
    assert_eq!(red_05, 0, "hidden back slab leaked {red_05} pixels at near 0.5");
    assert!(green_05 > 1200, "front slab missing at near 0.5: {green_05}");

    // Near clipping behaviour with near_distance = 0.5:
    // an object 1.0 m in front of the eye still draws; one at 0.3 m is clipped.
    let near_eye = Vec3::new(0., 2., 0.);
    let near_at = Vec3::new(0., 2., -10.);
    let (empty, _) = look_sampled(&r, &scene, &[], Vec3::ZERO, near_eye, near_at)?;
    let (cx, cy) = (empty.width() / 2, empty.height() / 2);

    // 1.0 m in front of eye (z in -1.1..-0.9, y in 1.9..2.1): clearly visible at near 0.5.
    let at_1m = [place_box(&r, Vec3::splat(0.2), [0.95, 0.08, 0.08], &[[0., 1.9, -1.0, 1., 0.]])];
    let (frame_1m, sample_1m) = look_sampled(&r, &scene, &at_1m, Vec3::ZERO, near_eye, near_at)?;
    let p_1m = frame_1m.get_pixel(cx, cy).0;
    assert!(
        sample_1m.visible_instances == 1 && p_1m[0] > 160 && p_1m[0] > p_1m[1].saturating_add(80),
        "1 m object must draw at near 0.5: {p_1m:?}"
    );

    // 0.3 m in front of eye: wide enough (1 m) that its bounding sphere encloses the eye and
    // crosses z = -0.5, so the GPU near plane itself clips the triangles at z = -0.32..-0.28.
    let at_03m = [place_box(
        &r,
        Vec3::new(1.0, 1.0, 0.04),
        [0.95, 0.08, 0.08],
        &[[0., 1.5, -0.3, 1., 0.]],
    )];
    scene.near_distance = 0.06;
    let (visible_03m, _) = look_sampled(&r, &scene, &at_03m, Vec3::ZERO, near_eye, near_at)?;
    let p_vis = visible_03m.get_pixel(cx, cy).0;
    assert!(p_vis[0] > 160 && p_vis[0] > p_vis[1].saturating_add(80), "0.3 m card draws at near 0.06: {p_vis:?}");

    scene.near_distance = 0.5;
    let (clipped_03m, _) = look_sampled(&r, &scene, &at_03m, Vec3::ZERO, near_eye, near_at)?;
    assert_eq!(
        clipped_03m.get_pixel(cx, cy),
        empty.get_pixel(cx, cy),
        "0.3 m object must be clipped by near_distance = 0.5"
    );
    Ok(())
}

#[test]
fn things_too_small_to_see_are_skipped_and_nothing_else() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = open_plain(&r, 1000, 20);
    scene.near_distance = 0.25;
    scene.draw_distance = 950.;
    scene.key_direction = Vec3::new(-0.6, 0.65, 0.45).normalize();

    let (eye, at) = (Vec3::new(0., 3.2, 8.), Vec3::new(0., 1.2, -120.));

    // Many 0.3 m stones from ~7 m to ~800 m from the eye, scattered across the frustum.
    let mut stones = vec![];
    for i in 0..320usize {
        let z = 1.5 - i as f32 * 2.48;
        let dist_z = eye.z - z;
        let half_span = (dist_z * 0.42).min(260.);
        // Golden-ratio horizontal scatter keeps stones separated across screen x.
        let u = ((i as f32 * 0.61803395) % 1.0) * 2. - 1.;
        let x = u * half_span;
        stones.push([x, 0., z, 1., (i % 7) as f32 * 0.3]);
    }
    // Houses at 600 to 800 m: all cover ~8-11 pixels at 1008x630 and must stay visible.
    let houses = [
        [-75., 0., -600., 1., 0.1],
        [65., 0., -635., 1., -0.2],
        [-45., 0., -680., 1., 0.25],
        [45., 0., -720., 1., -0.15],
        [-90., 0., -760., 1., 0.05],
        [85., 0., -800., 1., -0.1],
    ];
    // A skinned batch (`radius` is None) scaled tiny at 750 m: must never be skipped.
    let skin = minimal_skin();
    let (animator, mut unculled_skin) = Animator::new(&r, &skin);
    animator.update(&r, &skin.matrices(|_| glam::Quat::IDENTITY));
    unculled_skin.place(&r, &[[0., 0., -750., 0.05, 0.]]);

    let house_batch = place_box(&r, Vec3::new(6.4, 4.8, 7.2), [0.86, 0.78, 0.62], &houses);
    let models = [
        place_box(&r, Vec3::splat(0.3), [0.80, 0.28, 0.18], &stones),
        house_batch,
        unculled_skin,
    ];
    let without_stones = [place_box(&r, Vec3::new(6.4, 4.8, 7.2), [0.86, 0.78, 0.62], &houses)];

    scene.cull_below_pixels = 0.;
    let (bare_frame, _) = look_sampled(&r, &scene, &without_stones, Vec3::ZERO, eye, at)?;
    let (unculled, s_off) = look_sampled(&r, &scene, &models, Vec3::ZERO, eye, at)?;
    assert_eq!(s_off.visible_instances, stones.len() + houses.len() + 1);
    assert_eq!(s_off.skipped_instances, 0);

    scene.cull_below_pixels = 2.;
    let (_, s_houses) = look_sampled(&r, &scene, &without_stones, Vec3::ZERO, eye, at)?;
    assert_eq!(s_houses.visible_instances, houses.len(), "every house must be drawn");
    assert_eq!(s_houses.skipped_instances, 0, "no house may be skipped");

    let (culled, s_on) = look_sampled(&r, &scene, &models, Vec3::ZERO, eye, at)?;
    assert_eq!(s_on.visible_instances + s_on.skipped_instances, s_off.visible_instances);
    // Threshold for a 0.3 m cube (r = 0.3674 m) at 630 px height is ~193 m:
    // stones past ~195 m (~360 of the 480 stones) are skipped; near stones, all 6 houses
    // and the radius-None skinned batch are drawn.
    assert!(
        s_on.skipped_instances >= 220 && s_on.visible_instances > 70 + houses.len(),
        "unexpected counts: visible={}, skipped={}",
        s_on.visible_instances,
        s_on.skipped_instances
    );

    // Near region (lower third of the frame, stones ~5..30 m away): confirm near stones actually
    // cover many pixels there, and assert the culled frame matches byte for byte.
    let (w, h) = unculled.dimensions();
    let near_y = 430..h;
    let mut near_stone_pixels = 0usize;
    for y in near_y {
        for x in 0..w {
            if unculled.get_pixel(x, y) != bare_frame.get_pixel(x, y) {
                near_stone_pixels += 1;
            }
            assert_eq!(
                culled.get_pixel(x, y),
                unculled.get_pixel(x, y),
                "near pixel ({x}, {y}) changed when culling < 2 px"
            );
        }
    }
    assert!(near_stone_pixels > 1500, "near region must contain visible stones ({near_stone_pixels})");

    // Full-frame difference: only sub-pixel far stones past ~193 m were skipped, so at most a
    // few isolated pixels may differ across the entire 635,040-pixel image.
    let mut diff_pixels = 0usize;
    for (a, b) in unculled.pixels().zip(culled.pixels()) {
        if a != b {
            diff_pixels += 1;
        }
    }
    assert!(
        diff_pixels <= 96,
        "expected at most a few isolated pixel differences, got {diff_pixels}"
    );
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            if unculled.get_pixel(x, y) != culled.get_pixel(x, y) {
                let mut changed_neighbours = 0;
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        let (nx, ny) = ((x as i32 + dx) as u32, (y as i32 + dy) as u32);
                        if (dx != 0 || dy != 0) && unculled.get_pixel(nx, ny) != culled.get_pixel(nx, ny) {
                            changed_neighbours += 1;
                        }
                    }
                }
                assert!(
                    changed_neighbours <= 1,
                    "non-isolated cluster of {changed_neighbours} changed neighbours at ({x}, {y})"
                );
            }
        }
    }

    // Never skip a radius-None batch or an instance the eye is inside of, even at max threshold 64.
    scene.cull_below_pixels = 64.;
    let mut skin_only = Batch::new(&r, &cube(Vec3::splat(0.3), [0.5; 3]));
    // Eye is at (0, 3.2, 8), inside this 0.3 m cube centered at (0, 3.05, 8) (y in 3.05..3.35).
    skin_only.place(&r, &[[0., 3.05, 8., 1., 0.]]);
    let (tiny_anim, mut tiny_skin) = Animator::new(&r, &skin);
    tiny_anim.update(&r, &skin.matrices(|_| glam::Quat::IDENTITY));
    tiny_skin.place(&r, &[[0., 0., -750., 0.05, 0.]]);
    let (_, s_protected) = look_sampled(&r, &scene, &[skin_only, tiny_skin], Vec3::ZERO, eye, at)?;
    assert_eq!(s_protected.visible_instances, 2);
    assert_eq!(s_protected.skipped_instances, 0);
    Ok(())
}

#[test]
fn small_casters_leave_far_shadow_maps_only() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = open_plain(&r, 500, 5);
    scene.near_distance = 0.25;
    scene.shadow_reach = 400.;
    // Low sun from the west: shadows stretch ~2.57x height toward +X.
    scene.key_direction = Vec3::new(-0.9, 0.35, 0.0).normalize();

    let near_stone = place_box(&r, Vec3::splat(0.3), [0.55; 3], &[[0., 0., -10., 1., 0.]]);
    let far_stone = place_box(&r, Vec3::splat(0.3), [0.55; 3], &[[0., 0., -200., 1., 0.]]);
    let far_house = place_box(&r, Vec3::new(6.0, 10.0, 6.0), [0.75, 0.70, 0.60], &[[0., 0., -220., 1., 0.]]);

    // Check the 200 m stone alone first: drawn into the far cascade when off, skipped when on.
    let (near_eye, near_at) = (Vec3::new(0.45, 1.4, -7.8), Vec3::new(0.45, 0., -10.));
    scene.cull_below_pixels = 0.;
    let (_, s_far_stone_off) = look_sampled(&r, &scene, std::slice::from_ref(&far_stone), Vec3::ZERO, near_eye, near_at)?;
    assert_eq!((s_far_stone_off.sun_instances, s_far_stone_off.skipped_sun_instances), (1, 0));

    scene.cull_below_pixels = 2.;
    let (_, s_far_stone_on) = look_sampled(&r, &scene, std::slice::from_ref(&far_stone), Vec3::ZERO, near_eye, near_at)?;
    assert_eq!((s_far_stone_on.sun_instances, s_far_stone_on.skipped_sun_instances), (0, 1));

    // All three casters together:
    // Off: near stone in all 3 cascades (3) + far stone in cascade 2 (1) + far house in cascade 2 (1) = 5.
    // On (2 px/texels): near stone stays in cascade 0 (2.3 cm texel) and cascade 1 (9.6 cm texel),
    // both stones leave cascade 2 (39.1 cm texel, 2 texels = 78.1 cm > 73.5 cm sphere diameter),
    // and the house stays in cascade 2 -> 3 sun instances drawn, 2 skipped.
    let all = [near_stone, far_stone, far_house];
    scene.cull_below_pixels = 0.;
    let (near_ref, s_all_off) = look_sampled(&r, &scene, &all, Vec3::ZERO, near_eye, near_at)?;
    assert_eq!((s_all_off.sun_instances, s_all_off.skipped_sun_instances), (5, 0));

    scene.cull_below_pixels = 2.;
    let (near_culled, s_all_on) = look_sampled(&r, &scene, &all, Vec3::ZERO, near_eye, near_at)?;
    assert_eq!((s_all_on.sun_instances, s_all_on.skipped_sun_instances), (3, 2));

    // 1. The 10 m stone still casts its shadow in the near map.
    let size = near_culled.dimensions();
    let (ns_x, ns_y) = project_near(near_eye, near_at, 0.25, 1200., Vec3::new(0.45, 0., -10.), size);
    let (nl_x, nl_y) = project_near(near_eye, near_at, 0.25, 1200., Vec3::new(0.45, 0., -9.2), size);
    let near_dark = luma(mean(&near_culled, ns_x, ns_y));
    let near_lit = luma(mean(&near_culled, nl_x, nl_y));
    assert!(
        near_lit - near_dark > 24.,
        "10 m stone lost its near shadow: dark={near_dark}, lit={near_lit}"
    );
    assert_eq!(
        near_culled.get_pixel(ns_x, ns_y),
        near_ref.get_pixel(ns_x, ns_y),
        "10 m stone shadow pixel changed under culling"
    );

    // 2. The 220 m house still casts its shadow on the ground from the far cascade.
    let (far_eye, far_at) = (Vec3::new(14., 34., -182.), Vec3::new(14., 0., -220.));
    let (far_frame, _) = look_sampled(&r, &scene, &all, Vec3::ZERO, far_eye, far_at)?;
    let (hs_x, hs_y) = project_near(far_eye, far_at, 0.25, 1200., Vec3::new(14., 0., -220.), size);
    let (hl_x, hl_y) = project_near(far_eye, far_at, 0.25, 1200., Vec3::new(14., 0., -206.), size);
    let house_dark = luma(mean(&far_frame, hs_x, hs_y));
    let house_lit = luma(mean(&far_frame, hl_x, hl_y));
    assert!(
        house_lit - house_dark > 24.,
        "far house lost its shadow under culling: dark={house_dark}, lit={house_lit}"
    );
    Ok(())
}

#[test]
fn culling_does_not_pop_as_the_camera_turns_or_moves() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = open_plain(&r, 400, 20);
    scene.near_distance = 0.25;
    scene.cull_below_pixels = 2.;
    let stone = [place_box(&r, Vec3::splat(0.3), [0.6; 3], &[[0., 0., -200., 1., 0.]])];

    // Walk straight toward the stone in 0.25 m steps across the ~193.1 m threshold
    // (from 213 m down to 173 m): it must appear once and stay visible.
    let mut drawn = Vec::with_capacity(161);
    for step in 0..=160 {
        let z = 13. - step as f32 * 0.25;
        let sight = Sight {
            eye: Vec3::new(0., 1.6, z),
            forward: (Vec3::new(0., 0.15, -200.) - Vec3::new(0., 1.6, z)).normalize(),
        };
        let mut s = Sample::default();
        scene.draw_sampled(&r, None, Vec3::ZERO, Camera::Walk { sight, models: &stone }, &mut s, |_| {});
        drawn.push(s.visible_instances);
    }
    assert_eq!(*drawn.first().unwrap(), 0, "must start culled outside threshold");
    assert_eq!(*drawn.last().unwrap(), 1, "must end visible inside threshold");
    let transitions = drawn.windows(2).filter(|w| w[0] != w[1]).count();
    assert_eq!(transitions, 1, "stone flickered across steps: {drawn:?}");

    // Turn the camera in yaw while standing still just inside (191.5 m) and just outside (194.5 m)
    // the threshold: distance to the eye does not depend on view angle, so visibility never pops.
    for (z, expected) in [(-8.5, 1usize), (-5.5, 0usize)] {
        let eye = Vec3::new(0., 1.6, z);
        for turn in -20..=20 {
            let yaw = turn as f32 * 0.018;
            let sight = Sight {
                eye,
                forward: Vec3::new(yaw.sin(), -0.008, -yaw.cos()).normalize(),
            };
            let mut s = Sample::default();
            scene.draw_sampled(&r, None, Vec3::ZERO, Camera::Walk { sight, models: &stone }, &mut s, |_| {});
            assert_eq!(s.visible_instances, expected, "popped at z={z}, yaw={yaw}");
        }
    }
    Ok(())
}

/// Side-by-side 1920x600 preview (`long-view.png`): wide village and stones out to 800 m,
/// culling off on the left and cull_below_pixels = 2 on the right, with captions.
#[test]
fn preview_of_long_view_cost() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(960, 600);
    let grass = png(|x, y| {
        let seed = (x / 16).wrapping_mul(73) ^ (y / 16).wrapping_mul(151);
        let tone = (seed.wrapping_mul(2654435761) >> 24) as u8 % 24;
        [62 + tone, 118 + tone, 44 + tone / 2, 255]
    });
    let maps: Maps = [[grass, png(|_, _| [128, 128, 255, 255]), png(|_, _| [255, 230, 0, 255])]; 6];
    let (vertices, indices) = ground(1200, 30, 1.);
    let mut scene = Landscape::configured(&r, &vertices, &indices, &maps, true, true);
    scene.key_direction = Vec3::new(-0.84, 0.34, 0.22).normalize();
    scene.near_distance = 0.25;
    scene.draw_distance = 900.;
    scene.shadow_reach = 400.;
    scene.palette = Palette {
        zenith: Vec3::new(0.08, 0.30, 0.72),
        horizon: Vec3::new(0.62, 0.76, 0.90),
        haze: Haze {
            near: 180.,
            far: 1200.,
            strength: 0.72,
            origin: Origin::Camera,
            ..Haze::default()
        },
        ..Palette::default()
    }
    .with_sun(Vec3::new(1.65, 1.42, 1.05))
    .with_fill(Vec3::new(0.48, 0.62, 0.84), Vec3::new(0.45, 0.42, 0.34));

    let mut houses = vec![];
    let mut roofs = vec![];
    let mut ridges = vec![];
    let mut towers = vec![];
    let mut trunks = vec![];
    let mut crowns = vec![];
    for row in 0..26 {
        let z = -14. - row as f32 * 29.;
        for col in -6i32..=6 {
            if col == 0 && row % 3 != 1 {
                continue;
            }
            let hash = ((row as u32).wrapping_mul(73) ^ ((col + 16) as u32).wrapping_mul(151))
                .wrapping_mul(2654435761)
                >> 24;
            let x = col as f32 * 24. + ((hash % 7) as f32 - 3.) * 1.8;
            let yaw = ((hash % 5) as f32 - 2.) * 0.14;
            if row % 6 == 2 && (col == -1 || col == 2) {
                towers.push([x, 0., z, 1., yaw]);
            } else if hash.is_multiple_of(3) {
                let s = 0.85 + (hash % 5) as f32 * 0.1;
                trunks.push([x, 0., z, s, yaw]);
                crowns.push([x, 4.2 * s, z, s, yaw]);
            } else {
                houses.push([x, 0., z, 1., yaw]);
                roofs.push([x, 4.2, z, 1., yaw]);
                ridges.push([x, 5.4, z, 1., yaw]);
            }
        }
    }
    let mut grey_stones = vec![];
    let mut brown_stones = vec![];
    for i in 0..8_000u32 {
        let h1 = mix32(i * 2 + 1);
        let h2 = mix32(i * 2 + 2);
        let h3 = mix32(i.wrapping_add(50_000));
        let vz = (h3 >> 8) as f32 / 16_777_216.;
        let z = -6. - vz * 790.;
        let span = 22. + (-z) * 0.55;
        let u = (h1 >> 8) as f32 / 16_777_216. - 0.5;
        let x = u * 2. * span;
        let s = 0.85 + ((h2 >> 24) % 5) as f32 * 0.08;
        let yaw = ((h2 >> 16) & 255) as f32 * 0.024;
        if i % 2 == 0 {
            grey_stones.push([x, 0., z, s, yaw]);
        } else {
            brown_stones.push([x, 0., z, s, yaw]);
        }
    }
    let mut grey_batch = Batch::new(&r, &stone_block(Vec3::splat(0.30), 4, [0.54, 0.53, 0.50]));
    grey_batch.place(&r, &grey_stones);
    let mut brown_batch = Batch::new(&r, &stone_block(Vec3::splat(0.28), 4, [0.44, 0.37, 0.29]));
    brown_batch.place(&r, &brown_stones);
    let models = [
        place_box(&r, Vec3::new(6.2, 4.2, 7.4), [0.82, 0.75, 0.62], &houses),
        place_box(&r, Vec3::new(7.0, 1.2, 8.2), [0.36, 0.17, 0.11], &roofs),
        place_box(&r, Vec3::new(4.2, 1.1, 7.8), [0.28, 0.13, 0.08], &ridges),
        place_box(&r, Vec3::new(3.4, 15.0, 3.4), [0.64, 0.62, 0.58], &towers),
        place_box(&r, Vec3::new(0.7, 4.5, 0.7), [0.30, 0.19, 0.11], &trunks),
        place_box(&r, Vec3::new(4.2, 3.8, 4.2), [0.17, 0.40, 0.15], &crowns),
        grey_batch,
        brown_batch,
    ];

    let eye = Vec3::new(8., 15., 22.);
    let sight = Sight {
        eye,
        forward: (Vec3::new(2., 2., -140.) - eye).normalize(),
    };
    let camera = Camera::Walk { sight, models: &models };

    // Interleave timing rounds so concurrent GPU load affects both modes evenly.
    let mut times = [Vec::with_capacity(6), Vec::with_capacity(6)];
    let mut samples = [Sample::default(); 2];
    for round in 0..7 {
        for (idx, cull) in [0., 2.].into_iter().enumerate() {
            scene.cull_below_pixels = cull;
            let start = std::time::Instant::now();
            scene.draw_sampled(&r, None, Vec3::ZERO, camera, &mut samples[idx], |_| {});
            r.device().poll(wgpu::Maintain::Wait);
            if round > 0 {
                times[idx].push(start.elapsed().as_secs_f64() * 1000.);
            }
        }
    }
    let render_half = |scene: &mut Landscape, idx: usize, cull: f32, title: &str| -> anyhow::Result<(RgbaImage, Sample)> {
        let mut t = times[idx].clone();
        t.sort_by(f64::total_cmp);
        let ms = t[t.len() / 2];
        scene.cull_below_pixels = cull;
        let mut sample = samples[idx];
        // The time is printed and not drawn, so the kept picture is the same on every run.
        println!("{title}: {ms:.2} ms/frame in this debug run");
        let caption = format!(
            "{title}: {} instances drawn, {} into the sun's shadow maps",
            sample.visible_instances, sample.sun_instances
        );
        scene.draw_sampled(&r, None, Vec3::ZERO, camera, &mut sample, |ui| {
            // Keep both variable captions entirely below the compared scene in frame pixels.
            let at = ui.pixel(Vec2::new(12., 554.));
            ui.rect(at, ui.layout().pixel(Vec2::new(936., 34.)), [0.015, 0.02, 0.03], 0.82);
            ui.text(ui.pixel(Vec2::new(24., 576.)), &caption, [0.95, 0.95, 0.92]);
        });
        Ok((r.readback()?, sample))
    };

    let (left, s_left) = render_half(&mut scene, 0, 0., "Culling off")?;
    let (right, s_right) = render_half(&mut scene, 1, 2., "Cull below 2 px")?;

    let mut sheet = RgbaImage::new(1920, 600);
    image::imageops::replace(&mut sheet, &left, 0, 0);
    image::imageops::replace(&mut sheet, &right, 960, 0);
    keep("long-view.png", &sheet);

    assert!(
        s_right.visible_instances * 2 < s_left.visible_instances,
        "expected most far stones culled: left={}, right={}",
        s_left.visible_instances,
        s_right.visible_instances
    );
    // Above the caption strip (y < 545), the two halves should look virtually identical.
    let mut differing = 0usize;
    let total_scene_pixels = 960 * 545;
    for y in 0..545 {
        for x in 0..960 {
            let a = left.get_pixel(x, y).0;
            let b = right.get_pixel(x, y).0;
            if a.iter().zip(b).any(|(u, v)| u.abs_diff(v) > 4) {
                differing += 1;
            }
        }
    }
    assert!(
        differing * 200 < total_scene_pixels,
        "halves differed perceptibly in {differing} of {total_scene_pixels} scene pixels"
    );
    Ok(())
}

/// Wall time per offscreen frame at 1920x1200 with 4x MSAA, 30,000 small props and 600 houses
/// across an 800 m view (`draw_distance` 850, `shadow_reach` 400).
#[test]
#[ignore = "timing run. Use --release -- --ignored --nocapture on an idle machine"]
fn cost_of_long_views() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(1920, 1200);
    let (vertices, indices) = ground(1000, 30, 1.);
    let mut scene = Landscape::configured(&r, &vertices, &indices, &plain(), true, true);
    scene.key_direction = Vec3::new(-0.84, 0.34, 0.22).normalize();
    scene.near_distance = 0.25;
    scene.draw_distance = 850.;
    scene.shadow_reach = 400.;
    scene.palette.haze = Haze {
        near: 180.,
        far: 1100.,
        origin: Origin::Camera,
        ..Haze::default()
    };

    let mut houses = Vec::with_capacity(600);
    for i in 0..600u32 {
        let row = i / 20;
        let col = (i % 20) as i32 - 10;
        let h = i.wrapping_mul(2654435761);
        let z = -18. - row as f32 * 26.;
        let span = 28. + (-z) * 0.52;
        let x = (col as f32 + 0.5) / 10. * span + (((h >> 24) % 9) as f32 - 4.) * 1.5;
        let yaw = ((h >> 16) & 255) as f32 * 0.024;
        houses.push([x, 0., z, 1., yaw]);
    }
    let mut stones_a = Vec::with_capacity(15_000);
    let mut stones_b = Vec::with_capacity(15_000);
    for i in 0..30_000u32 {
        let h1 = mix32(i * 3 + 1);
        let h2 = mix32(i * 3 + 2);
        let h3 = mix32(i * 3 + 3);
        let z = -5. - ((h3 >> 8) as f32 / 16_777_216.) * 795.;
        let span = 18. + (-z) * 0.58;
        let u = (h1 >> 8) as f32 / 16_777_216. - 0.5;
        let x = u * 2. * span;
        let s = 0.85 + ((h2 >> 24) % 5) as f32 * 0.07;
        let yaw = ((h2 >> 16) & 255) as f32 * 0.024;
        if i % 2 == 0 {
            stones_a.push([x, 0.13 * s, z, s, yaw]);
        } else {
            stones_b.push([x, 0.12 * s, z, s, yaw]);
        }
    }

    let mut batch_a = Batch::new(&r, &boulder(0.15, 8, 12, [0.52, 0.50, 0.48]));
    batch_a.place(&r, &stones_a);
    let mut batch_b = Batch::new(&r, &boulder(0.14, 8, 12, [0.44, 0.38, 0.32]));
    batch_b.place(&r, &stones_b);
    let models = [
        place_box(&r, Vec3::new(6.2, 4.5, 7.2), [0.78, 0.72, 0.60], &houses),
        batch_a,
        batch_b,
    ];
    let eye = Vec3::new(0., 16., 20.);
    let sight = Sight {
        eye,
        forward: (Vec3::new(0., 2., -150.) - eye).normalize(),
    };
    let camera = Camera::Walk { sight, models: &models };

    for _ in 0..10 {
        scene.draw(&r, None, Vec3::ZERO, camera, |_| {});
        r.device().poll(wgpu::Maintain::Wait);
    }
    let settings = [0., 1.5, 3.];
    let mut timings: [Vec<f64>; 3] = std::array::from_fn(|_| Vec::with_capacity(54));
    let mut counts = [Sample::default(); 3];
    for _round in 0..6 {
        for (idx, &cull) in settings.iter().enumerate() {
            scene.cull_below_pixels = cull;
            for i in 0..11 {
                let start = std::time::Instant::now();
                scene.draw_sampled(&r, None, Vec3::ZERO, camera, &mut counts[idx], |_| {});
                r.device().poll(wgpu::Maintain::Wait);
                if i >= 2 {
                    timings[idx].push(start.elapsed().as_secs_f64() * 1000.);
                }
            }
        }
    }
    for (idx, &cull) in settings.iter().enumerate() {
        let samples = &mut timings[idx];
        samples.sort_by(f64::total_cmp);
        let median = samples[samples.len() / 2];
        let p95 = samples[(95 * samples.len()).div_ceil(100) - 1];
        let s = &counts[idx];
        eprintln!(
            "1920x1200 4x MSAA cull {cull:3.1} px: {median:5.2} ms (p95 {p95:5.2} ms), \
             camera {} drawn / {} skipped, sun {} drawn / {} skipped, shadow_triangles {} on {}",
            s.visible_instances,
            s.skipped_instances,
            s.sun_instances,
            s.skipped_sun_instances,
            s.shadow_triangles,
            r.info.name
        );
    }
    Ok(())
}
