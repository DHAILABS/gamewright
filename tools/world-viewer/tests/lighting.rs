//! Local lights and the optional post-processing chain, checked on real pixels.
//! Set GW_LIGHT_PREVIEWS to a directory to keep the frames and timings.
use glam::{Vec2, Vec3, Vec4};
use image::RgbaImage;
use world_viewer::{
    landscape::{Batch, Camera, Landscape, Sight},
    lights::Light,
    particles::{Effect, Flame},
    post::{Bloom, Settings, Tonemap},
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
fn cobbles() -> Maps {
    let stone = |x: u32, y: u32| {
        let row = y / 64;
        let x = x + (row % 2) * 32;
        let mortar = x % 64 < 5 || y % 64 < 5;
        let seed = (x / 64).wrapping_mul(73) ^ row.wrapping_mul(151);
        (mortar, (seed.wrapping_mul(2654435761) >> 24) as u8 % 48)
    };
    let albedo = png(|x, y| match stone(x, y) {
        (true, _) => [58, 54, 50, 255],
        (false, tone) => [118 + tone, 112 + tone, 104 + tone, 255],
    });
    let normal = png(|_, _| [128, 128, 255, 255]);
    let arm = png(|x, y| [if stone(x, y).0 { 120 } else { 255 }, 200, 0, 255]);
    [[albedo, normal, arm]; 6]
}
/// `shade` is the vertex colour. At night it scales the unlit ground.
fn ground(half: i32, shade: f32) -> (Vec<[f32; 9]>, Vec<u32>) {
    let side = (2 * half / 2 + 1) as u32;
    let mut vertices = vec![];
    for z in 0..side {
        for x in 0..side {
            let (px, pz) = ((x as i32 * 2 - half) as f32, (z as i32 * 2 - half) as f32);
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
    // Sits on the ground, centred on the origin.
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
fn brightness(image: &RgbaImage, x: u32, y: u32) -> u32 {
    image.get_pixel(x, y).0[..3].iter().map(|c| *c as u32).sum()
}
fn total(image: &RgbaImage, columns: std::ops::Range<u32>) -> u64 {
    let mut sum = 0;
    for y in 0..image.height() {
        for x in columns.clone() {
            sum += brightness(image, x, y) as u64
        }
    }
    sum
}
fn keep(name: &str, image: &RgbaImage) {
    if let Some(dir) = std::env::var_os("GW_LIGHT_PREVIEWS") {
        image.save(std::path::Path::new(&dir).join(name)).unwrap();
    }
}

#[test]
fn a_light_ends_at_its_range_and_a_spot_stays_in_its_cone() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let (vertices, indices) = ground(40, 0.2);
    let mut scene = Landscape::configured(&r, &vertices, &indices, &plain(), false, true);
    let camera = Camera::Walk {
        sight: Sight::overhead(Vec3::ZERO, 0., 30.),
        models: &[],
    };
    let mut shot = |lights: Vec<Light>| -> anyhow::Result<RgbaImage> {
        scene.lights = lights;
        scene.draw(&r, None, Vec3::ZERO, camera, |_| {});
        r.readback()
    };
    let unlit = shot(vec![])?;
    let (cx, cy) = (unlit.width() / 2, unlit.height() / 2);
    // 17.5 pixels per metre from 30 m up. A 6 m range ends 105 pixels out.
    let point = shot(vec![Light::point(Vec3::new(0., 2., 0.), 6., Vec3::splat(3.))])?;
    keep("overhead-point.png", &point);
    assert!(brightness(&point, cx, cy) > brightness(&unlit, cx, cy) + 60);
    let row: Vec<u32> = (0..100).step_by(4).map(|dx| brightness(&point, cx + dx, cy)).collect();
    assert!(row.windows(2).all(|w| w[1] <= w[0] + 1), "fades outward {row:?}");
    for dx in [112, 150, 300, 480] {
        for x in [cx - dx, cx + dx] {
            assert_eq!(point.get_pixel(x, cy), unlit.get_pixel(x, cy), "{dx} px out");
        }
    }
    let (left, right) = (0..cx - 4, cx + 4..point.width());
    let side = |image: &RgbaImage, columns| total(image, columns) as f64;
    let balance = side(&point, left.clone()) / side(&point, right.clone());
    assert!((balance - 1.).abs() < 0.01, "a point light is even: {balance}");

    let aim = Vec3::new(1., -1., 0.);
    let cone = Light::spot(Vec3::new(0., 5., 0.), aim, 14., Vec3::splat(40.), [0.2, 0.35]);
    let spot = shot(vec![cone])?;
    keep("overhead-spot.png", &spot);
    assert_eq!(total(&spot, left.clone()), total(&unlit, left), "nothing behind the cone");
    assert!(total(&spot, right.clone()) > total(&unlit, right) + 200_000);
    // The beam centre lands 5 m east of the lamp.
    let hit = cx + (5. * 17.5) as u32;
    assert!(brightness(&spot, hit, cy) > brightness(&unlit, hit, cy) + 60);

    // Sixty-five lights exceed the per-frame limit. The scene still draws,
    // and the one farthest from the player is the one left out.
    let many: Vec<Light> = (0..65)
        .map(|i| Light::point(Vec3::new(i as f32 * 0.375 - 12., 1., 3.), 2.5, Vec3::splat(0.8)))
        .collect();
    let crowded = shot(many.clone())?;
    let nearest = shot(many[..64].to_vec())?;
    assert!(crowded == nearest, "the 65th light was dropped");
    assert!(nearest != shot(many[..63].to_vec())?, "the 64th light is drawn");
    Ok(())
}

struct Stage {
    scene: Landscape,
    models: Vec<Batch>,
}
const LANTERNS: usize = 6;
fn lantern(i: usize) -> Vec3 {
    let turn = i as f32 / LANTERNS as f32 * std::f32::consts::TAU + 0.4;
    Vec3::new(turn.cos() * 7., 3.5, turn.sin() * 7.)
}
/// A small courtyard at night: pillars with lanterns, a statue under a spot, a wall and crates.
fn courtyard(r: &Renderer, msaa: bool, lit: bool) -> Stage {
    let (vertices, indices) = ground(60, 0.07);
    let mut scene = Landscape::configured(r, &vertices, &indices, &cobbles(), msaa, true);
    let place = |mesh: Vec<[f32; 6]>, at: &[[f32; 5]]| {
        let mut batch = Batch::new(r, &mesh);
        batch.place(r, at);
        batch
    };
    let posts: Vec<[f32; 5]> = (0..LANTERNS)
        .map(lantern)
        .map(|p| [p.x, 0., p.z, 1., 0.3])
        .collect();
    let lamps: Vec<[f32; 5]> = posts.iter().map(|p| [p[0], 3.2, p[2], 1., 0.3]).collect();
    let models = vec![
        place(cube(Vec3::new(0.5, 3.2, 0.5), [0.42, 0.40, 0.38]), &posts),
        place(cube(Vec3::splat(0.34), [1., 0.72, 0.36]), &lamps),
        place(cube(Vec3::new(2.4, 0.6, 2.4), [0.36, 0.36, 0.38]), &[[0., 0., 0., 1., 0.]]),
        place(cube(Vec3::new(0.8, 2.6, 0.8), [0.78, 0.76, 0.72]), &[[0., 0.6, 0., 1., 0.6]]),
        place(cube(Vec3::new(16., 3.6, 0.5), [0.33, 0.30, 0.28]), &[[0., 0., -10., 1., 0.]]),
        place(
            cube(Vec3::splat(1.), [0.46, 0.30, 0.16]),
            &[[4.5, 0., 4., 1., 0.2], [5.4, 0., 5.1, 0.8, 1.1], [4.7, 1., 4.2, 0.7, 0.5]],
        ),
    ];
    scene.night = true;
    scene.twilight = 1.;
    scene.key_direction = Vec3::new(-0.4, 0.8, 0.45);
    if lit {
        scene.lights = (0..LANTERNS)
            .map(|i| Light::point(lantern(i), 10., Vec3::new(12., 7.5, 3.5)))
            .collect();
        let above = Vec3::new(0., 9., 3.);
        scene.lights.push(Light::spot(
            above,
            Vec3::new(0., 1.6, 0.) - above,
            16.,
            Vec3::new(36., 44., 60.),
            [0.2, 0.36],
        ));
        scene.lights.push(Light::point(Vec3::new(5.2, 0.6, 3.2), 4., Vec3::new(5., 0.5, 0.3)));
        // A glowing core in each lantern. Brighter than white, so it blooms.
        let flame = Effect {
            velocity: Vec3::ZERO,
            acceleration: Vec3::ZERO,
            spread: 0.,
            scatter: 0.,
            life: 100.,
            radius: [0.26; 2],
            color: Vec4::new(14., 8., 3., 1.),
        };
        for i in 0..LANTERNS {
            scene.particles.burst(lantern(i) + Vec3::Y * 0.3, flame, 1);
        }
        scene.particles.advance(0.01);
    }
    Stage { scene, models }
}
const PLAYER: Vec3 = Vec3::new(0., 0., 2.);
fn view() -> Sight {
    let eye = Vec3::new(9., 5.5, 15.);
    Sight {
        eye,
        forward: (Vec3::new(0., 1.6, 0.) - eye).normalize(),
    }
}
fn frame(r: &Renderer, stage: &Stage, hud: bool) -> anyhow::Result<RgbaImage> {
    let camera = Camera::Walk {
        sight: view(),
        models: &stage.models,
    };
    stage.scene.draw(r, None, PLAYER, camera, |ui| {
        if hud {
            ui.rect(Vec2::new(40., 40.), Vec2::new(260., 64.), [1.; 3], 1.);
            ui.text(Vec2::new(56., 58.), "Courtyard", [0.; 3]);
        }
    });
    r.readback()
}
fn worst(a: &RgbaImage, b: &RgbaImage) -> u8 {
    a.as_raw().iter().zip(b.as_raw()).map(|(x, y)| x.abs_diff(*y)).max().unwrap()
}

#[test]
fn post_chain_matches_the_plain_frame_until_asked_to_change_it() -> anyhow::Result<()> {
    let plain = Renderer::headless()?;
    let unlit = frame(&plain, &courtyard(&plain, true, false), false)?;
    let lit = frame(&plain, &courtyard(&plain, true, true), false)?;
    keep("night-unlit.png", &unlit);
    keep("night-lights.png", &lit);
    assert!(total(&lit, 0..lit.width()) * 10 > total(&unlit, 0..unlit.width()) * 12);
    // A plain 8-bit target clamps a translucent colour before blending it.
    // The comparison leaves the brighter-than-white flames out for that reason.
    let mut flameless = courtyard(&plain, false, true);
    flameless.scene.particles.clear();
    let reference = frame(&plain, &flameless, true)?;

    let mut r = Renderer::headless()?;
    r.enable_post(Settings::default());
    // Single sample: the plain target clamps each sample before the resolve.
    let mut stage = courtyard(&r, false, true);
    stage.scene.particles.clear();
    let neutral = frame(&r, &stage, true)?;
    assert!(worst(&neutral, &reference) <= 2, "neutral differs by {}", worst(&neutral, &reference));
    let stage = courtyard(&r, false, true);
    let neutral = frame(&r, &stage, true)?;

    let bloom = Settings {
        bloom: Some(Bloom::default()),
        ..Default::default()
    };
    *r.post_settings().unwrap() = bloom;
    let glowing = frame(&r, &stage, true)?;
    // The HUD is drawn after the chain. A white panel neither blooms nor dims.
    let scale = glowing.width() as f32 / 1008.;
    let panel = |x: f32, y: f32| ((x * scale) as u32, (y * scale) as u32);
    for (x, y) in [panel(60., 50.), panel(280., 96.), panel(170., 72.)] {
        assert_eq!(glowing.get_pixel(x, y), reference.get_pixel(x, y), "HUD pixel {x},{y}");
    }
    let (ex, ey) = panel(310., 72.);
    let beside = brightness(&glowing, ex, ey) as i32 - brightness(&neutral, ex, ey) as i32;
    assert!(beside.abs() <= 6, "the panel does not glow onto the scene ({beside})");
    assert!(total(&glowing, 0..glowing.width()) > total(&neutral, 0..neutral.width()));
    // Bloom never darkens, and its light stays near the bright sources.
    let mut gain = vec![];
    for (a, b) in glowing.pixels().zip(neutral.pixels()) {
        assert!(a.0.iter().zip(b.0).all(|(x, y)| x.saturating_add(1) >= y));
        gain.push(a.0[..3].iter().zip(b.0).map(|(x, y)| x.saturating_sub(y) as u32).sum::<u32>());
    }
    let (width, mut rows) = (glowing.width() as usize, gain.chunks(glowing.width() as usize));
    let strongest = *gain.iter().max().unwrap();
    assert!(strongest > 40, "lantern halo gained only {strongest}");
    let bottom: u32 = *rows.next_back().unwrap().iter().max().unwrap();
    assert!(bottom * 4 < strongest, "glow reaching the frame edge: {bottom} of {strongest}");
    assert_eq!(gain.len() % width, 0);

    let look = Settings {
        exposure: 1.15,
        tonemap: Tonemap::Aces,
        bloom: Some(Bloom {
            threshold: 1.,
            knee: 0.6,
            strength: 0.8,
        }),
        saturation: 1.08,
        contrast: 1.05,
        vignette: 0.3,
    };
    let stage = courtyard(&r, true, true);
    *r.post_settings().unwrap() = look;
    let graded = frame(&r, &stage, false)?;
    keep("night-post.png", &graded);
    let clipped = |image: &RgbaImage| image.pixels().filter(|p| p.0[..3] == [255; 3]).count();
    assert!(clipped(&graded) * 2 < clipped(&lit).max(1), "the tone curve keeps highlight detail");
    let corner = |image: &RgbaImage| brightness(image, 3, image.height() - 3);
    *r.post_settings().unwrap() = Settings { vignette: 0., ..look };
    assert!(corner(&frame(&r, &stage, false)?) > corner(&graded), "vignette darkens corners");

    // Changing the frame size rebuilds the HDR and bloom targets.
    let mut stage = stage;
    stage.scene.resize(&mut r, 640, 400);
    assert_eq!(frame(&r, &stage, false)?.dimensions(), (640, 400));
    stage.scene.resize(&mut r, 2016, 1260);
    let large = frame(&r, &stage, false)?;
    assert_eq!(large.dimensions(), (2016, 1260));
    keep("night-post-2016.png", &large);
    Ok(())
}

/// Wall time per offscreen frame with the queue drained, on whatever adapter is present.
#[test]
#[ignore = "timing run. Use --ignored --nocapture on an idle machine"]
fn cost_of_lights_and_post() -> anyhow::Result<()> {
    let measure = |r: &Renderer, stage: &Stage| -> anyhow::Result<f64> {
        let camera = Camera::Walk {
            sight: view(),
            models: &stage.models,
        };
        let mut samples = vec![];
        for i in 0..70 {
            let start = std::time::Instant::now();
            stage.scene.draw(r, None, PLAYER, camera, |_| {});
            r.device().poll(wgpu::Maintain::Wait);
            if i >= 10 {
                samples.push(start.elapsed().as_secs_f64() * 1000.);
            }
        }
        samples.sort_by(f64::total_cmp);
        Ok(samples[samples.len() / 2])
    };
    let mut report = serde_json::Map::new();
    for (width, height) in [(1920, 1200), (3440, 1440)] {
        let mut plain = Renderer::headless()?;
        plain.resize_frame(width, height);
        let unlit = measure(&plain, &courtyard(&plain, true, false))?;
        let lit = measure(&plain, &courtyard(&plain, true, true))?;
        // The same eight with two of them casting shadows, then sixty-four lights
        // spread over the yard, then the yard as a room with fog.
        let mut stage = courtyard(&plain, true, true);
        stage.scene.lights[0] = stage.scene.lights[0].shadowed();
        stage.scene.lights[7] = stage.scene.lights[7].shadowed();
        let shadows = measure(&plain, &stage)?;
        let mut stage = courtyard(&plain, true, true);
        stage.scene.lights = (0..64)
            .map(|i| {
                let at = Vec3::new((i % 8) as f32 * 5. - 17.5, 3.2, (i / 8) as f32 * 5. - 17.5);
                Light::point(at, 8., Vec3::new(6., 3.8, 1.8))
            })
            .collect();
        let many = measure(&plain, &stage)?;
        // The same sixty-four as lantern posts along streets, 20 m apart.
        stage.scene.lights = (0..64)
            .map(|i| {
                let at = Vec3::new((i % 8) as f32 * 20. - 70., 3.2, (i / 8) as f32 * 20. - 70.);
                Light::point(at, 8., Vec3::new(6., 3.8, 1.8))
            })
            .collect();
        let town = measure(&plain, &stage)?;
        let mut stage = courtyard(&plain, true, true);
        let room = world_viewer::landscape::Interior::new(Vec3::splat(0.01), Vec3::splat(0.15));
        stage.scene.interior = Some(room.with_fog(world_viewer::landscape::Fog::Density {
            color: Vec3::splat(0.01),
            per_metre: 0.05,
        }));
        let indoors = measure(&plain, &stage)?;
        eprintln!(
            "{width}x{height} two of the eight casting shadows {shadows:.2}, 64 lights {many:.2}, \
             64 spread over a town {town:.2}, as a foggy room {indoors:.2}"
        );
        let mut r = Renderer::headless()?;
        r.resize_frame(width, height);
        r.enable_post(Settings::default());
        let stage = courtyard(&r, true, true);
        let neutral = measure(&r, &stage)?;
        r.post_settings().unwrap().bloom = Some(Bloom::default());
        r.post_settings().unwrap().tonemap = Tonemap::Aces;
        let full = measure(&r, &stage)?;
        eprintln!(
            "{width}x{height} 4x MSAA median ms: no lights {unlit:.2}, 8 lights {lit:.2}, \
             HDR neutral {neutral:.2}, bloom and tone curve {full:.2} on {}",
            plain.info.name
        );
        report.insert(
            format!("{width}x{height}"),
            serde_json::json!({"unlit_ms": unlit, "lights_ms": lit, "hdr_ms": neutral, "bloom_ms": full,
                "shadows_ms": shadows, "many_lights_ms": many, "town_lights_ms": town, "interior_ms": indoors, "adapter": plain.info.name}),
        );
    }
    if let Some(dir) = std::env::var_os("GW_LIGHT_PREVIEWS") {
        std::fs::write(
            std::path::Path::new(&dir).join("lighting-cost.json"),
            serde_json::to_vec_pretty(&report)?,
        )?;
    }
    Ok(())
}

fn linear(c: u8) -> f32 {
    let c = c as f32 / 255.;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}
#[test]
fn a_room_has_its_own_background_light_and_air() -> anyhow::Result<()> {
    use world_viewer::atmosphere::{Fall, Sample};
    use world_viewer::landscape::{Fog, Interior};
    use world_viewer::overlay::srgb;
    let r = Renderer::headless()?;
    let outside = frame(&r, &courtyard(&r, false, true), false)?;
    let mut stage = courtyard(&r, false, true);
    let background = Vec3::from(srgb(0x17141a));
    let ambient = Vec3::from(srgb(0x9b96a3)) * 0.5;
    let room = Interior::new(background, ambient);
    // Sky, a far strip of floor, the statue's lit side and the floor at the camera's feet.
    let (sky, far, statue, near) = ((500, 60), (100, 262), (497, 300), (500, 600));
    let at = |image: &RgbaImage, (x, y): (u32, u32)| image.get_pixel(x, y).0;
    let shot = |stage: &mut Stage, room: Option<Interior>| -> anyhow::Result<RgbaImage> {
        stage.scene.interior = room;
        frame(&r, stage, false)
    };

    // Burning lanterns: a flame on each post, and the light each one gives.
    let mut flames: Vec<Flame> =
        (0..LANTERNS).map(|i| Flame::new(lantern(i) + Vec3::Y * 0.1, 0.5)).collect();
    stage.scene.particles.clear();
    for _ in 0..90 {
        stage.scene.particles.advance(1. / 60.);
        for flame in &mut flames {
            flame.tick(&mut stage.scene.particles, 1. / 60.);
        }
    }
    assert!(stage.scene.particles.alive() <= LANTERNS * Flame::MOST && stage.scene.particles.dropped() == 0);
    stage.scene.lights.drain(..LANTERNS);
    stage.scene.lights.extend(flames.iter().map(|f| f.light(10., Vec3::new(12., 7.5, 3.5))));

    // The background is the colour asked for, to the digit, and lamps still light the room.
    let lamps = shot(&mut stage, Some(room))?;
    assert_eq!(at(&lamps, sky), [0x17, 0x14, 0x1a, 255]);
    let thick = Fog::Density { color: background, per_metre: 0.06 };
    let chamber = shot(&mut stage, Some(room.with_fog(thick)))?;
    keep("interior.png", &chamber);
    // Each post carries a flame: a warm, bright body above the lamp housing that
    // is not there once the particles are gone.
    stage.scene.particles.clear();
    let bare = shot(&mut stage, Some(room))?;
    for (x, y) in [(372, 288), (286, 256), (409, 238), (566, 236), (703, 250), (684, 282)] {
        let fire = (0..18 * 22)
            .map(|i| (x - 9 + i % 18, y - 16 + i / 18))
            .filter(|&place| {
                let [r, g, b, _] = at(&lamps, place);
                at(&bare, place) != at(&lamps, place) && r > 200 && g > 110 && r > b.saturating_add(40)
            })
            .count();
        assert!(fire >= 12, "{fire} flame pixels at {x} {y}");
    }
    stage.scene.lights.clear();
    let dark = shot(&mut stage, Some(room))?;
    assert!(brightness(&lamps, 560, 350) > brightness(&dark, 560, 350) + 60, "lantern light on the floor");

    // Ambient light is a colour and a strength: twice as much is twice as bright, on
    // models and on textured ground, and a green room shows no red or blue anywhere.
    let twice = shot(&mut stage, Some(Interior::new(background, ambient * 2.)))?;
    for place in [statue, near] {
        let (one, two) = (at(&dark, place), at(&twice, place));
        for c in 0..3 {
            let ratio = linear(two[c]) / linear(one[c]);
            assert!((ratio - 2.).abs() < 0.12, "{place:?} channel {c}: {one:?} {two:?}");
        }
    }
    let green = shot(&mut stage, Some(Interior::new(Vec3::ZERO, Vec3::new(0., 0.6, 0.))))?;
    assert!(green.pixels().all(|p| p.0[0] == 0 && p.0[2] == 0));
    assert!(at(&green, statue)[1] > 150 && at(&green, near)[1] > 40);

    // The time of day and the weather stay outside.
    stage.scene.night = false;
    stage.scene.twilight = 0.3;
    stage.scene.atmosphere.set(Sample {
        cloud: 1.,
        fog: 0.8,
        rate_mm_h: 12.,
        kind: Fall::Rain,
        wind: Vec2::new(3., 1.),
    }).map_err(anyhow::Error::msg)?;
    stage.scene.atmosphere.advance(0.5);
    assert!(shot(&mut stage, Some(room))? == dark, "night, dusk and rain do not come in");
    // Nor does the sun, unless the room lets a share of it in.
    stage.scene.key_direction = Vec3::new(0.7, 0.5, 0.5);
    assert!(shot(&mut stage, Some(room))? == dark);
    let mut windowed = room;
    windowed.sun = 0.6;
    let sunny = shot(&mut stage, Some(windowed))?;
    // The statue's sunward face and the open floor brighten. The posts cast shadows.
    for (x, y) in [(512, 300), near] {
        assert!(brightness(&sunny, x, y) > brightness(&dark, x, y) + 40, "{x} {y}");
    }
    assert_eq!(at(&sunny, (352, 392)), at(&dark, (352, 392)), "in a post's shadow");
    assert_eq!(at(&sunny, sky), at(&dark, sky));

    // Fog between two distances: untouched before the first, nothing but fog after the second.
    let red = Vec3::new(0.3, 0., 0.);
    let banded = shot(&mut stage, Some(room.with_fog(Fog::Between { color: red, start: 16., end: 24. })))?;
    assert_eq!(at(&banded, near), at(&dark, near));
    assert_eq!(at(&banded, far), [149, 0, 0, 255]);
    assert_eq!(at(&banded, sky), at(&dark, sky), "the background is not fogged");
    // Fog by density thickens with distance and never quite hides a surface.
    let dense = shot(&mut stage, Some(room.with_fog(Fog::Density { color: red, per_metre: 0.06 })))?;
    // The fog has no green, so the green that is left says how much surface still shows.
    let shows = |place| linear(at(&dense, place)[1]) / linear(at(&dark, place)[1]);
    let (near_shows, statue_shows, far_shows) = (shows(near), shows(statue), shows(far));
    assert!(near_shows < 0.9 && near_shows > statue_shows + 0.1, "{near_shows} {statue_shows}");
    assert!(statue_shows > far_shows + 0.1 && far_shows > 0.02, "{statue_shows} {far_shows}");

    // Leaving the room gives the outdoor frame back exactly.
    let mut again = courtyard(&r, false, true);
    shot(&mut again, Some(room.with_fog(thick)))?;
    assert!(shot(&mut again, None)? == outside);
    Ok(())
}

#[test]
fn a_chosen_light_casts_the_shadows_of_models() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let (vertices, indices) = ground(40, 0.2);
    let mut scene = Landscape::configured(&r, &vertices, &indices, &plain(), false, true);
    scene.night = true;
    let place = |mesh: Vec<[f32; 6]>, at: &[[f32; 5]]| {
        let mut batch = Batch::new(&r, &mesh);
        batch.place(&r, at);
        batch
    };
    let grey = [0.5; 3];
    // Four posts taller than the light, a low box beyond one of them, a box in
    // the open, a small slab hanging under the light, and a post each for two more lights.
    let ring = [[4., 0., 0., 1., 0.], [-4., 0., 0., 1., 0.], [0., 0., 4., 1., 0.], [0., 0., -4., 1., 0.]];
    let far_posts = [[-12., 0., -6., 1., 0.], [14., 0., 11.5, 1., 0.]];
    let models = vec![
        place(cube(Vec3::new(0.6, 3., 0.6), grey), &[ring.as_slice(), &far_posts].concat()),
        place(cube(Vec3::new(1., 0.5, 1.), grey), &[[7., 0., 0., 1., 0.], [-2.5, 0., 2.5, 1., 0.]]),
        place(cube(Vec3::new(0.5, 0.2, 0.5), grey), &[[0.6, 0.9, 0.3, 1., 0.]]),
    ];
    let lamp = Light::point(Vec3::new(0., 2., 0.), 14., Vec3::splat(9.));
    let shot = |scene: &mut Landscape, models: &[Batch], lights: &[Light]| -> anyhow::Result<RgbaImage> {
        scene.lights = lights.to_vec();
        let camera = Camera::Walk {
            sight: Sight::overhead(Vec3::ZERO, 0., 30.),
            models,
        };
        scene.draw(&r, None, Vec3::ZERO, camera, |_| {});
        r.readback()
    };
    let unlit = shot(&mut scene, &models, &[])?;
    let open = shot(&mut scene, &models, &[lamp])?;
    let cast = shot(&mut scene, &models, &[lamp.shadowed()])?;
    keep("overhead-shadows.png", &cast);
    // 17.5 pixels per metre from 30 m up, +x to the right and +z down the frame.
    let (cx, cy) = (unlit.width() as f32 / 2., unlit.height() as f32 / 2.);
    let at = |image: &RgbaImage, x: f32, z: f32| {
        image.get_pixel((cx + x * 17.5).round() as u32, (cy + z * 17.5).round() as u32).0
    };
    // Behind each post, seen from the light, the floor is as dark as with no light at all.
    for (x, z) in [(6., 0.), (-6., 0.), (0., 6.), (0., -6.)] {
        assert_eq!(at(&cast, x, z), at(&unlit, x, z), "behind the post at {x} {z}");
        assert!(at(&open, x, z)[0] > at(&unlit, x, z)[0] + 8);
    }
    // The slab hanging under the light shades the floor below and beyond it.
    assert_eq!(at(&cast, 1.2, 0.6), at(&unlit, 1.2, 0.6));
    // A box top inside a post's shadow is dark. The box in the open is lit evenly,
    // casts its own short shadow, and the floor past that shadow is lit again.
    assert_eq!(at(&cast, 7.1, 0.), at(&unlit, 7.1, 0.));
    for (dx, dz) in [(-0.3, -0.3), (0., 0.), (0.3, 0.3), (-0.3, 0.3), (0.3, -0.3)] {
        let (x, z) = (-2.54 + dx, 2.54 + dz);
        assert_eq!(at(&cast, x, z), at(&open, x, z), "the box top at {x} {z}");
    }
    assert_eq!(at(&cast, -3.4, 3.4), at(&unlit, -3.4, 3.4));
    assert_eq!(at(&cast, -4.6, 4.6), at(&open, -4.6, 4.6));
    // Everywhere a shadow does not fall, the frame is the one without shadows.
    let changed = cast.pixels().zip(open.pixels()).filter(|(a, b)| a != b).count();
    let darker = cast.pixels().zip(open.pixels()).all(|(a, b)| a.0[0] <= b.0[0]);
    assert!(darker && changed > 3000 && changed < 60_000, "{changed}");
    for (x, z) in [(3., 3.), (-5., -3.), (2., -2.), (-2., 0.), (0., -2.5)] {
        assert_eq!(at(&cast, x, z), at(&open, x, z), "open floor at {x} {z}");
    }

    // A rectangular emitter uses the same centre shadow cube. Its full
    // shape still lights an unoccluded patch of ground.
    let panel = world_viewer::lights::RectLight::new(
        Vec3::Y * 2., Vec3::NEG_Y, Vec3::Z, Vec2::splat(2.), 14., Vec3::splat(120.),
    );
    scene.rect_lights.push(panel);
    let panel_open = shot(&mut scene, &models, &[])?;
    scene.rect_lights[0] = panel.shadowed();
    let panel_cast = shot(&mut scene, &models, &[])?;
    assert!(at(&panel_open, 6., 0.)[0] > at(&unlit, 6., 0.)[0] + 8);
    assert_eq!(at(&panel_cast, 6., 0.), at(&unlit, 6., 0.));
    assert_eq!(at(&panel_cast, 3., 3.), at(&panel_open, 3., 3.));
    scene.rect_lights.clear();

    // A shadow follows its caster: without the ring of posts their shadows are gone.
    let mut moved = models;
    moved[0].place(&r, &far_posts);
    let after = shot(&mut scene, &moved, &[lamp.shadowed()])?;
    assert_eq!(at(&after, 6., 0.), at(&shot(&mut scene, &moved, &[lamp])?, 6., 0.));
    assert!(at(&after, 6., 0.)[0] > at(&unlit, 6., 0.)[0] + 8);

    // Two lights cast shadows in one frame. A third lights the scene without them.
    let second = Light::point(Vec3::new(-12., 2., -8.), 8., Vec3::splat(9.));
    let third = Light::point(Vec3::new(14., 2., 9.), 8., Vec3::splat(9.));
    let one = shot(&mut scene, &moved, &[lamp.shadowed()])?;
    let two = shot(&mut scene, &moved, &[lamp.shadowed(), second.shadowed()])?;
    let two_open = shot(&mut scene, &moved, &[lamp.shadowed(), second])?;
    assert_eq!(at(&two, -12., -4.5), at(&one, -12., -4.5), "behind the second light's post");
    assert!(at(&two_open, -12., -4.5)[0] > at(&one, -12., -4.5)[0] + 8);
    assert!(at(&two, -12., -9.5)[0] > at(&one, -12., -9.5)[0] + 8, "its other side is lit");
    let three = shot(&mut scene, &moved, &[lamp.shadowed(), second.shadowed(), third.shadowed()])?;
    let third_open = shot(&mut scene, &moved, &[lamp.shadowed(), second.shadowed(), third])?;
    assert!(three == third_open, "the third light casts no shadow");
    assert!(at(&three, 14., 13.5)[0] > at(&two, 14., 13.5)[0] + 8);
    // With the player beside it, the third light is one of the two that do.
    scene.lights = vec![lamp.shadowed(), second.shadowed(), third.shadowed()];
    let camera = Camera::Walk {
        sight: Sight::overhead(Vec3::ZERO, 0., 30.),
        models: &moved,
    };
    scene.draw(&r, None, Vec3::new(14., 0., 9.), camera, |_| {});
    let beside = r.readback()?;
    assert_eq!(at(&beside, 14., 13.5), at(&one, 14., 13.5), "behind the third light's post");
    assert!(at(&beside, -12., -4.5)[0] > at(&one, -12., -4.5)[0] + 8, "the second no longer casts");

    // A hearth on the floor of a dark chamber: the picture for the visual history.
    use world_viewer::landscape::{Fog, Interior};
    let mut stage = courtyard(&r, false, false);
    let dark = Vec3::from(world_viewer::overlay::srgb(0x17141a));
    let room = Interior::new(dark, Vec3::from(world_viewer::overlay::srgb(0x9b96a3)) * 0.12);
    stage.scene.interior = Some(room.with_fog(Fog::Density { color: dark, per_metre: 0.03 }));
    let mut hearth = Flame::new(Vec3::new(-1.5, 0., 3.6), 0.9);
    for _ in 0..90 {
        stage.scene.particles.advance(1. / 60.);
        hearth.tick(&mut stage.scene.particles, 1. / 60.);
    }
    let fire = hearth.light(20., Vec3::new(40., 22., 9.));
    stage.scene.lights = vec![fire];
    let even = frame(&r, &stage, false)?;
    stage.scene.lights = vec![fire.shadowed()];
    let shaded = frame(&r, &stage, false)?;
    keep("hearth-shadows.png", &shaded);
    let dimmer = shaded.pixels().zip(even.pixels()).filter(|(a, b)| a.0[0].saturating_add(6) < b.0[0]).count();
    let brighter = shaded.pixels().zip(even.pixels()).filter(|(a, b)| a.0[0] > b.0[0].saturating_add(1)).count();
    assert!(dimmer > 20_000 && brighter == 0, "{dimmer} {brighter}");
    Ok(())
}

/// The mean colour of the nine by nine pixels around a point, in 8-bit levels.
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
/// Open ground under a clear midday sky, with the sun behind the viewer's left shoulder.
fn open_air(r: &Renderer, wet: bool) -> Landscape {
    let (mut vertices, indices) = ground(60, 1.);
    if wet {
        // A metre of still water over everything.
        vertices.iter_mut().for_each(|v| v[6] = -3.);
    }
    let mut scene = Landscape::configured(r, &vertices, &indices, &plain(), false, true);
    scene.key_direction = Vec3::new(0., 0.4, 1.);
    scene
}
fn look(r: &Renderer, scene: &Landscape, models: &[Batch], eye: Vec3, at: Vec3) -> anyhow::Result<RgbaImage> {
    let sight = Sight {
        eye,
        forward: (at - eye).normalize(),
    };
    scene.draw(r, None, Vec3::ZERO, Camera::Walk { sight, models }, |_| {});
    r.readback()
}

#[test]
fn the_game_sets_the_colours_of_sun_fill_sky_and_haze() -> anyhow::Result<()> {
    use world_viewer::{atmosphere::Sample, palette::{Fill, Palette}};
    let r = Renderer::headless()?;
    let mut scene = open_air(&r, false);
    let shaded = |size: Vec3, y: f32, grey: f32| {
        let mut batch = Batch::new(&r, &cube(size, [grey; 3]));
        batch.place(&r, &[[0., y, 0., 1., 0.]]);
        [batch]
    };
    let block = |size: Vec3, y: f32| shaded(size, y, 1.);
    // The middle of the frame, a little above the horizon, and the top of the sky.
    let (centre, low, high) = ((504, 315), (504, 298), (504, 8));
    let at = |image: &RgbaImage, (x, y): (u32, u32)| mean(image, x, y);
    let black = Vec3::ZERO;
    let (level, wall_at) = (Vec3::new(0., 2., 6.), Vec3::new(0., 2., 0.));
    let default = Palette::default();

    // A wall that faces the viewer and the sun.
    let wall = block(Vec3::new(4., 4., 0.2), 0.);
    let [r0, g0, b0] = at(&look(&r, &scene, &wall, level, wall_at)?, centre);
    assert!(r0 > 200. && (r0 - g0).abs() < 3. && (g0 - b0).abs() < 3., "{r0} {g0} {b0}");
    scene.palette = Palette {
        model_sun: Vec3::new(1.2, 0., 0.),
        model_fill: Fill::even(black),
        ..default
    };
    let [red, green, blue] = at(&look(&r, &scene, &wall, level, wall_at)?, centre);
    assert!(red > 200. && green < 4. && blue < 4., "{red} {green} {blue}");

    // Fill alone: green from the sky, magenta from the ground.
    let fill = Fill {
        above: Vec3::new(0., 0.8, 0.),
        below: Vec3::new(0.8, 0., 0.8),
    };
    scene.palette = Palette {
        model_sun: black,
        model_fill: fill,
        ..default
    };
    let [red, green, blue] = at(&look(&r, &scene, &wall, level, wall_at)?, centre);
    assert!((red - green).abs() < 3. && (green - blue).abs() < 3. && green > 120., "upright: {red} {green} {blue}");
    let slab = block(Vec3::new(4., 0.5, 4.), 0.);
    let [red, green, blue] = at(&look(&r, &scene, &slab, Vec3::new(0., 6., 3.), Vec3::new(0., 0.5, 0.))?, centre);
    assert!(green > 200. && red < 4. && blue < 4., "top: {red} {green} {blue}");
    let roof = block(Vec3::new(4., 0.5, 4.), 4.);
    let [red, green, blue] = at(&look(&r, &scene, &roof, Vec3::new(0., 0.3, 2.), Vec3::new(0., 4., 0.))?, centre);
    assert!(green < 4. && red > 200. && blue > 200., "underside: {red} {green} {blue}");

    // The ground has its own sun and fill.
    let (above, down) = (Vec3::new(0., 6., 3.), Vec3::ZERO);
    let [r0, g0, b0] = at(&look(&r, &scene, &[], above, down)?, centre);
    assert!(r0 > 60. && g0 > 60. && b0 > 60., "{r0} {g0} {b0}");
    scene.palette = Palette {
        ground_sun: Vec3::new(1.2, 0., 0.),
        ground_fill: Fill::even(black),
        ..default
    };
    let [red, green, blue] = at(&look(&r, &scene, &[], above, down)?, centre);
    assert!(red > 60. && green < 25. && blue < 25., "{red} {green} {blue}");
    scene.palette = Palette {
        ground_sun: black,
        ground_fill: fill,
        ..default
    };
    // The sun's small grey glint on the ground is not the palette's to colour.
    let [red, green, blue] = at(&look(&r, &scene, &[], above, down)?, centre);
    assert!(green > 100. && red < 20. && blue < 20., "{red} {green} {blue}");

    // The sky by day, at dusk and at night.
    scene.palette = Palette {
        zenith: Vec3::new(0., 0., 1.),
        horizon: Vec3::new(1., 0., 0.),
        dusk: Vec3::new(0., 1., 0.),
        night_horizon: Vec3::new(0.6, 0.6, 0.),
        night_zenith: Vec3::new(0., 0.6, 0.6),
        ..default
    };
    let day = look(&r, &scene, &[], level, wall_at)?;
    let ([lr, lg, lb], [hr, hg, hb]) = (at(&day, low), at(&day, high));
    assert!(lr > 200. && lg < 4. && lr > 2. * lb, "low by day: {lr} {lg} {lb}");
    assert!(hb > 200. && hg < 4. && hb > 1.5 * hr, "high by day: {hr} {hg} {hb}");
    scene.twilight = 0.5;
    let dusk = look(&r, &scene, &[], level, wall_at)?;
    let ([lr, lg, lb], [hr, hg, hb]) = (at(&dusk, low), at(&dusk, high));
    assert!(lg > 200. && lg > 2. * lr && lg > 2. * lb, "low at dusk: {lr} {lg} {lb}");
    assert!(hb > hr + 40., "high at dusk with no dusk sky: {hr} {hg} {hb}");
    scene.palette.dusk_zenith = Some(Vec3::new(1., 0., 0.));
    let [hr, _, hb] = at(&look(&r, &scene, &[], level, wall_at)?, high);
    assert!(hr > 200. && hr > hb + 100., "high at dusk: {hr} {hb}");
    scene.twilight = 1.;
    let night = look(&r, &scene, &[], level, wall_at)?;
    let ([lr, lg, lb], [hr, hg, hb]) = (at(&night, low), at(&night, high));
    assert!(lr > 150. && lr > lb + 60. && (lr - lg).abs() < 40., "low at night: {lr} {lg} {lb}");
    assert!(hb > 150. && hb > hr + 60. && hg > 150., "high at night: {hr} {hg} {hb}");

    // What night does to the lit scene.
    scene.palette = Palette {
        night_tint: Vec3::new(1., 0., 0.),
        ..default
    };
    let [red, green, blue] = at(&look(&r, &scene, &wall, level, wall_at)?, centre);
    assert!(red > 200. && green < 4. && blue < 4., "{red} {green} {blue}");
    scene.twilight = 0.;

    // Fog takes the air's colour, and cloud mutes as much as the game says.
    scene.palette = Palette {
        air: Vec3::new(0., 1., 0.),
        ..default
    };
    let fog = Sample {
        fog: 1.,
        ..Sample::default()
    };
    scene.atmosphere.set(fog).map_err(anyhow::Error::msg)?;
    let [red, green, blue] = at(&look(&r, &scene, &[], level, wall_at)?, (504, 335));
    assert!(green > 230. && red < 20. && blue < 20., "{red} {green} {blue}");
    let cloud = Sample {
        cloud: 1.,
        ..Sample::default()
    };
    scene.atmosphere.set(cloud).map_err(anyhow::Error::msg)?;
    // A grey wall, so full sun stays below display white.
    let wall = shaded(Vec3::new(4., 4., 0.2), 0., 0.3);
    let mut lit = |cloud_mute: f32| -> anyhow::Result<f32> {
        scene.palette = Palette { cloud_mute, ..default };
        // Past the tone curve of the display: compare in linear light.
        Ok(linear(at(&look(&r, &scene, &wall, level, wall_at)?, centre)[1] as u8))
    };
    let (usual, none, all) = (lit(0.29)?, lit(0.)?, lit(1.)?);
    assert!((usual / none - 0.71).abs() < 0.03 && all < 0.01, "{usual} {none} {all}");

    // Still water mirrors the sky it is told to.
    let mut pond = open_air(&r, true);
    let (bank, out) = (Vec3::new(0., 3., 6.), Vec3::ZERO);
    let [r0, g0, b0] = at(&look(&r, &pond, &[], bank, out)?, centre);
    pond.palette.water_sky = Vec3::new(4., 0., 0.);
    let [red, green, blue] = at(&look(&r, &pond, &[], bank, out)?, centre);
    assert!(red > r0 + 40. && green < g0 && blue < b0, "{r0} {g0} {b0} then {red} {green} {blue}");
    Ok(())
}

/// How far a colour is from another, in levels.
fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    Vec3::from(a).distance(Vec3::from(b))
}
#[test]
fn the_game_sets_how_far_the_haze_reaches_and_how_far_it_draws() -> anyhow::Result<()> {
    use world_viewer::palette::{Curve, Haze, Origin, Palette};
    let r = Renderer::headless()?;
    let mut scene = open_air(&r, false);
    let default = Palette::default();
    let centre = (504, 315);
    // A dark-brown wall that faces the viewer, wide enough to fill the middle of the frame from far off.
    let brown = [0.2, 0.12, 0.07];
    let wall = |z: f32, size: f32| {
        let mut batch = Batch::new(&r, &cube(Vec3::new(size, size, 0.2), brown));
        batch.place(&r, &[[0., 0., z, 1., 0.]]);
        [batch]
    };
    // From `back` metres behind the player, who stands at the origin, at a wall `z` metres ahead of them.
    let seen = |scene: &Landscape, z: f32, back: f32| -> anyhow::Result<[f32; 3]> {
        let models = wall(-z, 4. + (z + back) * 0.3);
        let eye = Vec3::new(0., 2., back);
        // A little above the middle: a far wall's foot is on the horizon, with sky under it where the ground has ended.
        Ok(mean(&look(&r, scene, &models, eye, eye - Vec3::Z)?, centre.0, centre.1 - 20))
    };
    // The palette's day horizon, as the display shows it.
    let horizon = [212., 227., 232.];
    let near = seen(&scene, 4., 6.)?;
    assert!(near[0] > near[2] + 40., "brown up close: {near:?}");

    // Today: at 45 m the brown wall is a quarter of the way to the horizon's blue-grey, and at 90 m nearly there.
    let (pale, lost) = (seen(&scene, 45., 6.)?, seen(&scene, 90., 6.)?);
    assert!(pale[2] > near[2] + 35. && apart(pale, near) > 50., "{pale:?} from {near:?}");
    assert!(lost[2] > lost[0] && apart(lost, horizon) < 20., "{lost:?}");
    // With the haze pushed out, it keeps its colour.
    let clear = Haze {
        near: 150.,
        far: 1500.,
        ..Haze::default()
    };
    scene.palette.haze = clear;
    let kept = seen(&scene, 45., 6.)?;
    assert!(apart(kept, near) < 4., "{kept:?} against {near:?}");

    // Strength: at the far distance and beyond, the wall is that share of the way to the horizon.
    let hazed = |near: f32, far: f32, strength: f32, curve: Curve| Palette {
        haze: Haze { near, far, strength, curve, origin: Origin::Player },
        ..default
    };
    // All of the haze is the horizon's colour, whatever the wall's own.
    scene.palette = hazed(10., 40., 1., Curve::Smooth);
    let whole = seen(&scene, 60., 6.)?;
    assert!(apart(whole, horizon) < 3., "{whole:?}");
    let share = |scene: &Landscape, z: f32| -> anyhow::Result<f32> {
        let c = seen(scene, z, 6.)?;
        // In linear light, along the line from the wall's own colour to the horizon's.
        let l = |c: [f32; 3]| Vec3::new(linear(c[0] as u8), linear(c[1] as u8), linear(c[2] as u8));
        let (from, to) = (l(near), l(whole));
        Ok((l(c) - from).dot(to - from) / (to - from).length_squared())
    };
    scene.palette = hazed(10., 40., 0.5, Curve::Smooth);
    let half = share(&scene, 60.)?;
    scene.palette = hazed(10., 40., 0., Curve::Smooth);
    let none = share(&scene, 60.)?;
    assert!((half - 0.5).abs() < 0.04 && none.abs() < 0.03, "{half} {none}");

    // The curve: a quarter of the way from near to far.
    let mut quarter = vec![];
    for curve in [Curve::Smooth, Curve::Linear, Curve::Exponential] {
        scene.palette = hazed(10., 110., 1., curve);
        quarter.push(share(&scene, 35.)?);
        assert!((quarter.last().unwrap() - scene.palette.haze.at(35.)).abs() < 0.05, "{curve:?} {quarter:?}");
    }
    assert!(quarter[0] < quarter[1] - 0.05 && quarter[1] < quarter[2] - 0.2, "{quarter:?}");

    // Where the distance is from. The camera stands 60 m behind the player and the wall 5 m in front of the camera.
    scene.palette = default;
    let by_player = seen(&scene, -55., 60.)?;
    scene.palette.haze.origin = Origin::Camera;
    let by_camera = seen(&scene, -55., 60.)?;
    assert!(apart(by_player, near) > 50. && apart(by_camera, near) < 4., "{by_player:?} {by_camera:?} {near:?}");
    // And the other way: a wall beside the player is clear from the player and hazed from a far camera.
    let beside = seen(&scene, 0., 60.)?;
    scene.palette.haze.origin = Origin::Player;
    let own = seen(&scene, 0., 60.)?;
    assert!(apart(beside, near) > 50. && apart(own, near) < 4., "{beside:?} {own:?}");

    // Night's tint, all of it, half and none, on a grey wall close by.
    scene.twilight = 1.;
    let mut night = |amount: f32| -> anyhow::Result<f32> {
        scene.palette = Palette { night_tint_amount: amount, ..default };
        let mut batch = Batch::new(&r, &cube(Vec3::new(4., 4., 0.2), [0.3; 3]));
        batch.place(&r, &[[0., 0., 0., 1., 0.]]);
        let [red, _, blue] = mean(&look(&r, &scene, &[batch], Vec3::new(0., 2., 6.), Vec3::new(0., 2., 0.))?, 504, 315);
        Ok(linear(blue as u8) / linear(red as u8))
    };
    let (all, some, off) = (night(1.)?, night(0.5)?, night(0.)?);
    assert!((all - 0.5 / 0.18).abs() < 0.25 && (off - 1.).abs() < 0.05 && some > off + 0.1 && some < all - 0.5, "{all} {some} {off}");
    scene.twilight = 0.;

    // Cloud and fog thin out when the game says so. A wall 100 m off under full cloud, then in half fog.
    scene.palette = Palette { haze: Haze { near: 700., far: 900., ..Haze::default() }, ..default };
    let overcast = world_viewer::atmosphere::Sample { cloud: 1., ..Default::default() };
    let foggy = world_viewer::atmosphere::Sample { fog: 0.5, ..Default::default() };
    // How much of the wall's own colour is left, in linear light, against the air's.
    let mut left = |sample, set: fn(&mut Palette), air: f32| -> anyhow::Result<f32> {
        scene.atmosphere.set(sample).map_err(anyhow::Error::msg)?;
        set(&mut scene.palette);
        // No light taken by the cloud or rain, and black air, so the red that is left is the wall's.
        (scene.palette.cloud_mute, scene.palette.rain_mute) = (0., 0.);
        scene.palette.air = Vec3::splat(air);
        let c = seen(&scene, 100., 6.)?;
        Ok(linear(c[0] as u8) / linear(near[0] as u8))
    };
    // 104.5 m of air from the eye: e^(-0.003 x 104.5) is 0.73, and a third of that density leaves 0.90.
    let usual = left(overcast, |_| {}, 0.)?;
    let thin = left(overcast, |p| p.cloud_density = 0.001, 0.)?;
    let none = left(overcast, |p| p.cloud_density = 0., 0.)?;
    assert!((usual - 0.731).abs() < 0.03 && (thin - 0.901).abs() < 0.03 && (none - 1.).abs() < 0.02, "{usual} {thin} {none}");
    // Half fog is a quarter of the density: 0.02875 a metre hides the wall, and a tenth of it leaves 0.74.
    let thick = left(foggy, |p| p.cloud_density = 0.003, 0.)?;
    let light = left(foggy, |p| p.fog_density = 0.0115, 0.)?;
    assert!(thick < 0.08 && (light - 0.74).abs() < 0.03, "{thick} {light}");
    let _ = left;
    scene.atmosphere.set(Default::default()).map_err(anyhow::Error::msg)?;

    // The draw distance: a wall 600 m off is past the usual 240 m, and inside 800 m.
    scene.palette = Palette { haze: Haze { near: 700., far: 900., ..Haze::default() }, ..default };
    let unseen = seen(&scene, 600., 6.)?;
    scene.draw_distance = 800.;
    let far = seen(&scene, 600., 6.)?;
    assert!(unseen[2] > unseen[0] + 15. && apart(far, near) < 3., "{unseen:?} {far:?}");
    // Nothing odd asked for nothing odd: a distance that is no number draws as far as usual.
    scene.draw_distance = f32::NAN;
    assert!(apart(seen(&scene, 600., 6.)?, unseen) < 1. && apart(seen(&scene, 200., 6.)?, near) < 6.);
    Ok(())
}
/// A street of brown-roofed houses running away from the viewer, as the engine
/// always hazed it and with the haze pushed out to where a game with long views wants it.
#[test]
fn preview_of_the_haze_distances() -> anyhow::Result<()> {
    use world_viewer::palette::{Haze, Origin};
    let mut r = Renderer::headless()?;
    r.resize_frame(960, 600);
    let grass = png(|x, y| {
        let seed = (x / 16).wrapping_mul(73) ^ (y / 16).wrapping_mul(151);
        let tone = (seed.wrapping_mul(2654435761) >> 24) as u8 % 24;
        [62 + tone, 118 + tone, 44 + tone / 2, 255]
    });
    let maps: Maps = [[grass, png(|_, _| [128, 128, 255, 255]), png(|_, _| [255, 230, 0, 255])]; 6];
    // Flat grass for 2 km around, in 40 m squares.
    let side = 101u32;
    let mut vertices = vec![];
    for z in 0..side {
        for x in 0..side {
            let (px, pz) = (x as f32 * 40. - 2000., z as f32 * 40. - 2000.);
            vertices.push([px, 0., pz, 1., 1., 1., 0., px, pz]);
        }
    }
    let mut indices = vec![];
    for z in 0..side - 1 {
        for x in 0..side - 1 {
            let a = z * side + x;
            indices.extend([a, a + side, a + 1, a + 1, a + side, a + side + 1]);
        }
    }
    let mut scene = Landscape::configured(&r, &vertices, &indices, &maps, true, true);
    scene.key_direction = Vec3::new(-0.4, 0.8, 0.45);
    // A house every 30 m, in eight rows, out to 600 m.
    let street: Vec<[f32; 5]> = (0..20)
        .flat_map(|i| (0..8).map(move |row| [row as f32 * 30. - 105., 0., -8. - 30. * i as f32, 1., 0.]))
        .collect();
    let raised = |y: f32| street.iter().map(|p| [p[0], y, p[2], p[3], p[4]]).collect::<Vec<_>>();
    let place = |size: Vec3, color: [f32; 3], at: &[[f32; 5]]| {
        let mut batch = Batch::new(&r, &cube(size, color));
        batch.place(&r, at);
        batch
    };
    let models = [
        place(Vec3::new(6., 4., 7.), [0.8, 0.72, 0.56], &street),
        place(Vec3::new(6.8, 1.4, 7.8), [0.2, 0.12, 0.07], &raised(4.)),
    ];
    let (eye, at) = (Vec3::new(0., 14., 22.), Vec3::new(0., 0., -90.));
    let mut sheet = RgbaImage::new(1920, 600);
    let before = look(&r, &scene, &models, eye, at)?;
    scene.palette.haze = Haze {
        near: 150.,
        far: 1500.,
        origin: Origin::Camera,
        ..Haze::default()
    };
    scene.draw_distance = 1600.;
    let after = look(&r, &scene, &models, eye, at)?;
    image::imageops::replace(&mut sheet, &before, 0, 0);
    image::imageops::replace(&mut sheet, &after, 960, 0);
    keep("haze.png", &sheet);
    // Brown roofs: pixels a good deal redder than blue. The usual haze leaves the near few rows of houses.
    let brown = |frame: &RgbaImage| frame.pixels().filter(|p| p.0[0] as i32 > p.0[2] as i32 + 40 && p.0[1] < 140).count();
    let (few, many) = (brown(&before), brown(&after));
    assert!(few > 2000 && many > few + few / 4, "{few} {many}");
    Ok(())
}

/// A hearth in a dark hall under a warm filmic grade with bloom, three times: the
/// flame as it always was, the same with its body at half, and the deep fire.
#[test]
fn a_fire_keeps_the_colours_the_game_gives_it_under_a_grade() -> anyhow::Result<()> {
    use world_viewer::landscape::{Fog, Interior};
    let mut r = Renderer::headless()?;
    r.resize_frame(640, 480);
    r.enable_post(Settings {
        exposure: 1.12,
        tonemap: Tonemap::Aces,
        bloom: Some(Bloom { threshold: 0.75, knee: 0.4, strength: 0.6 }),
        saturation: 1.3,
        contrast: 1.07,
        vignette: 0.26,
    });
    let (vertices, indices) = ground(20, 0.07);
    let mut scene = Landscape::configured(&r, &vertices, &indices, &cobbles(), false, true);
    let dark = Vec3::from(world_viewer::overlay::srgb(0x17141a));
    let room = Interior::new(dark, Vec3::from(world_viewer::overlay::srgb(0x9b96a3)) * 0.12);
    scene.interior = Some(room.with_fog(Fog::Density { color: dark, per_metre: 0.03 }));
    // A ring of hearth stones, two logs across it and a wall behind.
    let place = |size: Vec3, color: [f32; 3], at: &[[f32; 5]]| {
        let mut batch = Batch::new(&r, &cube(size, color));
        batch.place(&r, at);
        batch
    };
    let stones: Vec<[f32; 5]> = (0..9)
        .map(|i| i as f32 / 9. * std::f32::consts::TAU)
        .map(|turn| [turn.cos() * 0.85, 0., turn.sin() * 0.85, 1., -turn])
        .collect();
    let models = [
        place(Vec3::new(0.42, 0.3, 0.5), [0.4, 0.38, 0.36], &stones),
        place(Vec3::new(1.1, 0.16, 0.18), [0.3, 0.18, 0.1], &[[0., 0., 0., 1., 0.5], [0., 0.12, 0., 1., -0.7]]),
        place(Vec3::new(9., 3.4, 0.4), [0.46, 0.36, 0.26], &[[0., 0., -3., 1., 0.]]),
    ];
    let eye = Vec3::new(0.5, 1.05, 2.5);
    let mut shot = |set: fn(Flame) -> Flame| -> anyhow::Result<RgbaImage> {
        scene.particles.clear();
        let mut hearth = set(Flame::new(Vec3::new(0., 0.15, 0.), 0.9));
        for _ in 0..90 {
            scene.particles.advance(1. / 60.);
            hearth.tick(&mut scene.particles, 1. / 60.);
        }
        scene.lights = vec![hearth.light(12., Vec3::new(3.2, 1.6, 0.55)).shadowed()];
        look(&r, &scene, &models, eye, Vec3::new(0., 0.55, 0.))
    };
    let usual = shot(|f| f)?;
    let dimmed = shot(|mut f| {
        f.color *= 0.5;
        f
    })?;
    let deep = shot(Flame::embers)?;
    let mut sheet = RgbaImage::new(1920, 480);
    for (i, frame) in [&usual, &dimmed, &deep].into_iter().enumerate() {
        image::imageops::replace(&mut sheet, frame, i as i64 * 640, 0);
    }
    keep("hearth-fire.png", &sheet);
    // Around the flame: pixels that have gone pale (bright, with blue near red) and pixels that are fire-coloured.
    let count = |frame: &RgbaImage, wanted: fn([i32; 3]) -> bool| {
        let mut n = 0;
        for y in 60..330 {
            for x in 180..460 {
                let [red, green, blue, _] = frame.get_pixel(x, y).0;
                n += wanted([red as i32, green as i32, blue as i32]) as u32;
            }
        }
        n
    };
    let pale = |[red, green, blue]: [i32; 3]| red > 200 && green > 180 && blue > 120;
    let fire = |[red, green, blue]: [i32; 3]| red > 180 && green < red - 60 && blue < 90;
    let report = [&usual, &dimmed, &deep].map(|f| (count(f, pale), count(f, fire)));
    // The usual flame has a pale heart, and a body at half does not cure it. The deep fire has none.
    assert!(report[0].0 > 1500 && report[1].0 > 800, "{report:?}");
    assert!(report[2].0 == 0 && report[2].1 > 4000 && report[2].1 > report[0].1, "{report:?}");
    Ok(())
}

/// A brighter look, for the picture: a warmer sun, a blue fill from the sky and a
/// warm one from the ground, a clearer sky, a gold and rose dusk and a bluer night.
fn brighter() -> world_viewer::palette::Palette {
    use world_viewer::palette::Palette;
    let horizon = Vec3::new(0.55, 0.75, 0.95);
    Palette {
        zenith: Vec3::new(0.06, 0.3, 0.75),
        horizon,
        dusk: Vec3::new(1.0, 0.62, 0.2),
        dusk_zenith: Some(Vec3::new(0.62, 0.3, 0.46)),
        night_zenith: Vec3::new(0.012, 0.03, 0.11),
        night_horizon: Vec3::new(0.05, 0.11, 0.24),
        night_tint: Vec3::new(0.2, 0.34, 0.66),
        air: horizon,
        night_air: Vec3::new(0.03, 0.06, 0.12),
        cloud_mute: 0.18,
        water_sky: Vec3::new(0.1, 0.4, 0.85),
        ..Palette::default()
    }
    .with_sun(Vec3::new(1.75, 1.5, 1.1))
    .with_fill(Vec3::new(0.52, 0.7, 0.95), Vec3::new(0.62, 0.52, 0.4))
}
#[test]
fn preview_of_a_brighter_palette() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(640, 400);
    // Grass with a pond, two houses, a hedge, a banner and a pale statue.
    let grass = png(|x, y| {
        let seed = (x / 16).wrapping_mul(73) ^ (y / 16).wrapping_mul(151);
        let tone = (seed.wrapping_mul(2654435761) >> 24) as u8 % 24;
        [62 + tone, 118 + tone, 44 + tone / 2, 255]
    });
    let maps: Maps = [[grass, png(|_, _| [128, 128, 255, 255]), png(|_, _| [255, 230, 0, 255])]; 6];
    let (mut vertices, indices) = ground(60, 1.);
    for v in &mut vertices {
        if Vec2::new(v[0] - 8., v[2] - 9.).length() < 5. {
            v[6] = -2.8;
        }
    }
    let mut scene = Landscape::configured(&r, &vertices, &indices, &maps, true, true);
    let place = |size: Vec3, color: [f32; 3], at: &[[f32; 5]]| {
        let mut batch = Batch::new(&r, &cube(size, color));
        batch.place(&r, at);
        batch
    };
    let models = [
        place(Vec3::new(5., 3., 4.), [0.86, 0.78, 0.6], &[[-3., 0., -2., 1., 0.3]]),
        place(Vec3::new(5.6, 0.6, 4.6), [0.72, 0.16, 0.1], &[[-3., 3., -2., 1., 0.3]]),
        place(Vec3::new(4., 2.6, 4.), [0.5, 0.56, 0.7], &[[5., 0., -5., 1., -0.4]]),
        place(Vec3::new(4.6, 0.6, 4.6), [0.8, 0.45, 0.12], &[[5., 2.6, -5., 1., -0.4]]),
        place(Vec3::new(1.2, 1.1, 1.2), [0.16, 0.42, 0.14], &[[-7., 0., 4., 1., 0.], [-5.6, 0., 4.4, 1., 0.5], [-4.2, 0., 4.9, 1., 1.]]),
        place(Vec3::new(0.16, 4., 0.16), [0.4, 0.3, 0.2], &[[2., 0., 3., 1., 0.]]),
        place(Vec3::new(1.4, 1., 0.06), [0.95, 0.75, 0.1], &[[2.7, 2.9, 3., 1., 0.]]),
        place(Vec3::new(0.7, 2.2, 0.7), [0.88, 0.86, 0.82], &[[0.5, 0., 6., 1., 0.6]]),
    ];
    let eye = Vec3::new(8.5, 4., 13.5);
    let hours = [
        (Vec3::new(-0.4, 0.8, 0.45), 0.),
        (Vec3::new(-0.85, 0.2, 0.35), 0.5),
        (Vec3::new(-0.4, 0.8, 0.45), 1.),
    ];
    // A game moves the sun's colour with its clock. The brighter look's evening sun is orange.
    let evening = brighter().with_sun(Vec3::new(1.8, 1.05, 0.5));
    let mut sheet = RgbaImage::new(1920, 800);
    let mut frames = vec![];
    for row in 0..2 {
        for (column, (sun, twilight)) in hours.into_iter().enumerate() {
            (scene.key_direction, scene.twilight) = (sun, twilight);
            scene.palette = match (row, column) {
                (0, _) => Default::default(),
                (_, 1) => evening,
                _ => brighter(),
            };
            let frame = look(&r, &scene, &models, eye, Vec3::new(0., 1.6, 0.))?;
            image::imageops::replace(&mut sheet, &frame, column as i64 * 640, row as i64 * 400);
            frames.push(frame);
        }
    }
    keep("palette.png", &sheet);
    // The brighter noon sky is a stronger blue, and its dusk horizon is gold where the old one is red.
    let blue = |frame: &RgbaImage| {
        let [red, _, blue] = mean(frame, 60, 10);
        blue - red
    };
    assert!(blue(&frames[3]) > blue(&frames[0]) + 25., "{} {}", blue(&frames[3]), blue(&frames[0]));
    let ([_, old, _], [_, new, _]) = (mean(&frames[1], 60, 120), mean(&frames[4], 60, 120));
    assert!(new > old + 30., "{old} {new}");
    Ok(())
}

#[test]
fn seasonal_layers_and_directional_probe_change_scene_pixels() -> anyhow::Result<()> {
    use world_viewer::landscape::surface::{Probe, Surface};
    let r = Renderer::headless()?;
    let mut stage = courtyard(&r, false, true);
    let original = frame(&r, &stage, false)?;
    let probe = Probe::bake(Vec3::ZERO, 50., |_, dir| Vec3::new(1. + dir.y, 0.25, 0.1)).unwrap();
    assert!(probe.faces[2].x > probe.faces[3].x);
    for (name, settings) in [
        (
            "probe",
            Surface {
                probe,
                indirect: 0.6,
                reflection: 0.8,
                ..Default::default()
            },
        ),
        (
            "rain",
            Surface {
                wetness: 1.,
                ..Default::default()
            },
        ),
        (
            "winter",
            Surface {
                snow: 1.,
                frost_line: -1.,
                mist: 0.028,
                mist_level: 1.,
                ..Default::default()
            },
        ),
        (
            "weathering",
            Surface {
                damage: 1.,
                ..Default::default()
            },
        ),
    ] {
        stage.scene.surface = settings;
        let changed = frame(&r, &stage, false)?;
        assert!(worst(&original, &changed) > 4, "{name}");
        keep(&format!("{name}.png"), &changed);
    }
    stage.scene.surface = Default::default();
    assert_eq!(worst(&original, &frame(&r, &stage, false)?), 0);
    Ok(())
}

#[test]
fn lens_history_focus_and_cuts() -> anyhow::Result<()> {
    use world_viewer::lens::Lens;
    let mut r = Renderer::headless()?;
    r.enable_post(Settings::default());
    for multi in [false, true] {
        let mut stage = courtyard(&r, multi, true);
        let source = frame(&r, &stage, false)?;
        stage.scene.lens = Some(Lens {
            focus_metres: 2.,
            blur_pixels: 8.,
            ..Default::default()
        });
        let soft = frame(&r, &stage, false)?;
        assert!(worst(&source, &soft) > 10);
        keep("focus.png", &soft);
        let now=glam::Affine3A::from_translation(Vec3::Y*1.9);
        let before=glam::Affine3A::from_translation(Vec3::Y*1.9+Vec3::X*0.75);
        let mut moving=Lens{shutter:1.,..Default::default()};
        stage.scene.lens=Some(moving);
        let still=frame(&r,&stage,false)?;
        moving.motion[0]=world_viewer::lens::Motion::rigid(now,before,Vec3::new(0.62,1.31,0.62));
        stage.scene.lens=Some(moving);
        let blurred=frame(&r,&stage,false)?;
        assert!(worst(&still,&blurred)>5);
        assert_eq!(still.get_pixel(4,4),blurred.get_pixel(4,4));
        keep("object-motion.png",&blurred);
        // A cut must suppress the old object's motion even if the caller
        // supplies the same motion field for the first frame after the cut.
        r.reset_history();
        assert_eq!(worst(&still, &frame(&r, &stage, false)?), 0);
        assert_eq!(worst(&blurred, &frame(&r, &stage, false)?), 0);
        stage.scene.lens = Some(Lens {
            temporal: 0.8,
            shutter: 0.5,
            ..Default::default()
        });
        for _ in 0..5 {
            frame(&r, &stage, false)?;
        }
        r.reset_history();
        stage.scene.lens = None;
        assert_eq!(worst(&source, &frame(&r, &stage, false)?), 0);
    }
    Ok(())
}

#[test]
fn film_band_and_fixed_frame_export() -> anyhow::Result<()> {
    use world_viewer::{film::record, lens::{Lens, TiltShift}};
    let mut r = Renderer::headless()?;
    r.resize_frame(320, 200);
    r.enable_post(Settings::default());
    let mut scene = open_air(&r, false);
    let mut mesh = vec![];
    for i in -100..100 {
        let shade = if i % 2 == 0 { 1. } else { 0.01 };
        for mut v in cube(Vec3::new(0.06, 10., 0.1), [shade; 3]) {
            v[0] += i as f32 * 0.06;
            mesh.push(v);
        }
    }
    let mut stripes = Batch::new(&r, &mesh);
    stripes.place(&r, &[[0.,0.,0.,1.,0.]]);
    let models = [stripes];
    let mut draw = |center, x| {
        scene.lens = Some(Lens {
            tilt_shift: Some(TiltShift { center, ..Default::default() }),
            ..Default::default()
        });
        let eye = Vec3::new(x, 5., 4.);
        look(&r, &scene, &models, eye, eye - Vec3::Z)
    };
    let image = draw(0.5, 0.)?;
    keep("tilt-shift.png", &image);
    let detail = |im: &RgbaImage, y| -> u32 {
        (20..300).map(|x| im[(x,y)][0].abs_diff(im[(x+1,y)][0]) as u32).sum::<u32>()/280
    };
    let sharp = detail(&image, 100);
    assert!(sharp > 25 && sharp > 3*detail(&image, 15) && sharp > 3*detail(&image, 185), "{sharp} {} {}", detail(&image,15), detail(&image,185));
    assert!(detail(&draw(0.075,0.)?, 15) > sharp/2);
    let tmp = tempfile::tempdir()?;
    for name in ["a","b"] {
        record(&tmp.path().join(name), 24, 12..15, |frame, seconds| {
            assert_eq!(seconds, frame as f64/24.);
            draw(0.5, seconds as f32)
        })?;
    }
    let read = |name, i| std::fs::read(tmp.path().join(format!("{name}/frame-{i:06}.png")));
    for i in 12..15 { assert!(read("a",i)? == read("b",i)?); }
    assert!(read("a",12)? != read("a",13)?);
    Ok(())
}

// Twelve courses in reverse authoring order, sharing a mesh.
fn tower() -> Vec<u8> {
    use serde_json::json;
    let mesh = cube(Vec3::new(2., 0.45, 2.), [1.; 3]);
    let mut bin = vec![];
    for tri in mesh.as_chunks::<3>().0 {
        let a = Vec3::from_slice(&tri[0]);
        let n = (Vec3::from_slice(&tri[1]) - a)
            .cross(Vec3::from_slice(&tri[2]) - a)
            .normalize();
        for v in tri {
            for f in v[..3].iter().chain(n.as_ref()) {
                bin.extend(f.to_le_bytes());
            }
        }
    }
    let mut nodes = (0..12)
        .rev()
        .map(|i| json!({"mesh":0,"name":format!("course{i}"),"translation":[0,i as f32*0.5,0]}))
        .collect::<Vec<_>>();
    nodes.push(json!({"name":"wheel","children":[0,1,2]}));
    let mut header=json!({
        "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":std::iter::once(12).chain(3..12).collect::<Vec<_>>()}],"nodes":nodes,
        "meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1}}]}],
        "buffers":[{"byteLength":bin.len()}],"bufferViews":[{"buffer":0,"byteLength":bin.len(),"byteStride":24}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":36,"type":"VEC3","min":[-1,0,-1],"max":[1,0.45,1]},
        {"bufferView":0,"byteOffset":12,"componentType":5126,"count":36,"type":"VEC3"}]
    }).to_string().into_bytes();
    while !header.len().is_multiple_of(4) {
        header.push(b' ');
    }
    let mut out = b"glTF".to_vec();
    for n in [
        2,
        (28 + header.len() + bin.len()) as u32,
        header.len() as u32,
    ] {
        out.extend(n.to_le_bytes());
    }
    out.extend(b"JSON");
    out.extend(header);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    out
}

#[test]
fn film_assembly_scrubs_and_matches_static_geometry() -> anyhow::Result<()> {
    if let Some(dir) = std::env::var_os("GW_ARCHIVE_SHOT") {
        archive_shot(std::path::Path::new(&dir))?;
    }
    use world_viewer::landscape::assembly::{Assembly, Motion, Order, Start};
    let mut r = Renderer::headless()?;
    r.resize_frame(480, 300);
    let mut scene = open_air(&r, false);
    scene.key_direction = Vec3::new(1., 1., 0.5);
    let bytes = tower();
    let (mut anim, mut batch) = Assembly::new(
        &r,
        &bytes,
        Order::Height,
        1.,
        Motion {
            duration: 1.,
            ..Default::default()
        },
    )?;
    let position = [[0., 0., 0., 1., 0.]];
    batch.place(&r, &position);
    let draw = |models: &[Batch]| look(&r, &scene, models, Vec3::new(6., 5., 10.), Vec3::Y * 3.);
    let pose = |anim: &mut Assembly, batch: &mut Batch, t| -> anyhow::Result<RgbaImage> {
        anim.sample(&r, batch, t)?;
        draw(std::slice::from_ref(batch))
    };
    let blank = draw(&[])?;
    assert!(pose(&mut anim, &mut batch, 0.)? == blank);
    let mid = pose(&mut anim, &mut batch, 7.5)?;
    keep("assembly-mid.png", &mid);
    let end = pose(&mut anim, &mut batch, 12.)?;
    keep("assembly-end.png", &end);
    assert!(end != mid && mid != blank);
    assert!(pose(&mut anim, &mut batch, 7.5)? == mid);
    let mut model = gw_assets::rigid::import_painted(&bytes).map_err(anyhow::Error::msg)?;
    let reference = |model: &gw_assets::rigid::Painted| -> anyhow::Result<RgbaImage> {
        let mut fixed = Batch::painted(&r, model)?
            .smooth(&r, &model.normals)
            .map_err(anyhow::Error::msg)?;
        fixed.place(&r, &position);
        draw(&[fixed])
    };
    assert!(reference(&model)? == end);
    let (mut gear, mut wheel) =
        Assembly::grouped(&r, &bytes, &["wheel"], Order::Height, 0., Motion::default())?;
    wheel.place(&r, &position);
    assert_eq!(gear.parts().len(), 10);
    let index = gear
        .parts()
        .iter()
        .position(|p| p.name() == "wheel")
        .unwrap();
    gear.parts_mut()[index].rotate(Vec3::Y, 0.7)?;
    let turning = pose(&mut gear, &mut wheel, 12.)?;
    assert!(turning != end);
    keep("assembly-wheel.png", &turning);
    gear.parts_mut()[index].transform = glam::Affine3A::from_translation(Vec3::Y);
    assert!(pose(&mut gear, &mut wheel, 13.)? != turning);
    gear.parts_mut()[index].transform = glam::Affine3A::IDENTITY;
    assert!(pose(&mut gear, &mut wheel, 12.)? == end);
    assert!(
        Assembly::grouped(
            &r,
            &bytes,
            &["wheel", "course11"],
            Order::Height,
            0.,
            Motion::default()
        )
        .is_err()
    );
    // Independent static reference: seven complete, eighth at half scale, top four absent.
    model.mesh.drain(..4 * 36);
    for v in &mut model.mesh[..36] {
        let p = Vec3::from_slice(v) * 0.5 + Vec3::Y * (3.725 * 0.5);
        v[..3].copy_from_slice(&p.to_array());
    }
    assert!(reference(&model)? == mid);
    let names = (0..12)
        .rev()
        .map(|i| format!("course{i}"))
        .collect::<Vec<_>>();
    let mut order = names.iter().map(String::as_str).collect::<Vec<_>>();
    let (mut ordered, mut other) =
        Assembly::new(&r, &bytes, Order::Names(&order), 1., Motion::default())?;
    assert_eq!(ordered.parts()[0].name(), "course11");
    other.place(&r, &position);
    ordered.parts_mut()[0].motion.start = Start::Offset(Vec3::X * 2.);
    ordered.parts_mut()[1].motion.start = Start::Below(1.);
    assert!(pose(&mut ordered, &mut other, 0.)? != blank);
    assert!(pose(&mut ordered, &mut other, 12.)? == end);
    order[0] = order[1];
    assert!(Assembly::new(&r, &bytes, Order::Names(&order), 1., Motion::default()).is_err());
    Ok(())
}

/// Fly through the open roof of the archive as the gate is fitted.
fn archive_shot(dir: &std::path::Path) -> anyhow::Result<()> {
    use world_viewer::{
        film::record,
        landscape::assembly::{Assembly, Motion, Order, Start},
        lens::{Lens, TiltShift},
    };
    let mut r = Renderer::headless()?;
    r.resize_frame(1280, 720);
    r.enable_post(Settings {
        tonemap: Tonemap::Aces,
        bloom: Some(Bloom::default()),
        vignette: 0.46,
        ..Default::default()
    });
    let mut scene = open_air(&r, false);
    scene.key_direction = Vec3::new(-0.7, 0.65, 0.8);
    use world_viewer::palette::Fill;
    scene.palette.ground_sun = Vec3::new(0.015, 0.036, 0.075);
    scene.palette.ground_fill = Fill::even(Vec3::new(0.005, 0.01, 0.02));
    scene.palette.model_sun = Vec3::new(0.24, 0.38, 0.58);
    scene.palette.model_fill = Fill::even(Vec3::new(0.04, 0.065, 0.115));
    let (mut building, mut batch) = Assembly::new(
        &r,
        include_bytes!("../src/bin/room/archive.glb"),
        Order::Height,
        0.,
        Motion::default(),
    )?;
    batch.place(&r, &[[0., 0.14, 0., 1., 0.]]);
    for (i, part) in building.parts_mut().iter_mut().enumerate() {
        let name = part.name();
        let delay = match name {
            "stone_floor" | "inlay" => -1.,
            "roof" | "ceiling_light" => 4.4,
            "entrance_masonry" => 1.2,
            _ if name.contains("board") => 2.55 + 0.18 * part.center().x * 5.,
            _ if name.starts_with("entrance_") => 3.35 + 0.065 * (i % 12) as f32,
            _ => 0.03 * (i % 36) as f32,
        };
        let start = if name.ends_with("wall") || name.contains("masonry") {
            Start::Below(0.1)
        } else if name.contains("board") {
            Start::Offset(Vec3::new(part.center().x * 2., -2.4, 0.42))
        } else {
            Start::Grow
        };
        part.motion = Motion {
            delay,
            start,
            duration: 0.82,
            arc: 0.,
        };
    }
    record(dir, 30, 0..180, |_, seconds| {
        let t = seconds as f32;
        let k = t / 6.;
        let ease = k * k * (3. - 2. * k);
        let eye = Vec3::new(
            -1.9 + 2.25 * ease,
            1.74 + 7. * (1. - ease).powi(3),
            4.65 - 2.3 * ease,
        );
        let target = Vec3::new(0., 0.55 + 0.83 * ease, 0.);
        scene.lens = Some(Lens {
            tilt_shift: Some(TiltShift {
                center: 0.55 - 0.05 * ease,
                width: 0.28 + 0.2 * ease,
                angle_deg: -6. * (1. - ease),
                blur_pixels: 10.,
                saturation: 1.1,
                contrast: 1.02,
            }),
            ..Default::default()
        });
        building.sample(&r, &mut batch, t)?;
        let light = |x| {
            Light::point(
                Vec3::new(x, 2., 0.62),
                4.,
                Vec3::new(2.6, 1.05, 0.26) * ((t - 2.6) * 0.7).clamp(0., 1.),
            )
        };
        scene.lights = vec![
            light(-1.35),
            light(1.35),
            Light::point(Vec3::new(0., 2., 2.5), 5., Vec3::new(0.14, 0.26, 0.55)),
        ];
        look(&r, &scene, std::slice::from_ref(&batch), eye, target)
    })
}

#[test]
fn streamed_terrain_handoffs_have_no_holes_or_duplicate_uploads() -> anyhow::Result<()> {
    use glam::DVec2;
    use gw_assets::queue::UploadBudget;
    use world_viewer::landscape::terrain::TerrainStream;
    let mut r = Renderer::headless()?;
    r.resize_frame(400, 250);
    let mut land = open_air(&r, false);
    let mut stream = TerrainStream::new(16., vec![1, 2], 0, 3, |p| {
        let local = p.rem_euclid(DVec2::splat(16.));
        (
            (local.x * std::f64::consts::TAU / 16.).sin() as f32 * 0.6
                + (local.y * std::f64::consts::TAU / 16.).cos() as f32 * 0.5,
            0,
        )
    })
    .map_err(anyhow::Error::msg)?;
    let mut baseline = None;
    for (index, x) in [0., 16., 16., 16_000_000_000.].into_iter().enumerate() {
        let eye = DVec2::new(x + 8., 8.);
        let before = stream.origin();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !stream
            .poll(&r, &mut land, eye, &mut UploadBudget::new(2))
            .map_err(anyhow::Error::msg)?
        {
            assert_ne!(index, 3, "prefetched view should publish immediately");
            assert_eq!(stream.origin(), before);
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        if index == 2 {
            let next = DVec2::new(16_000_000_008., 8.);
            let mut admitted = 0;
            while admitted < 25 {
                let mut budget = UploadBudget::new(2);
                assert!(
                    stream
                        .poll_with_lookahead(&r, &mut land, eye, Some(next), &mut budget)
                        .map_err(anyhow::Error::msg)?
                );
                admitted += budget.admitted;
                assert_eq!(stream.origin(), before);
                assert!(std::time::Instant::now() < deadline);
                std::thread::yield_now();
            }
        }
        assert_eq!(stream.uploads(), [1, 2, 2, 3][index]);
        assert_eq!(stream.local(eye), Vec2::splat(8.));
        let view = look(
            &r,
            &land,
            &[],
            Vec3::new(8., 18., 8.),
            Vec3::new(8., 0., 7.99),
        )?;
        if let Some(reference) = &baseline {
            assert!(&view == reference);
        } else {
            keep("streamed-terrain.png", &view);
            baseline = Some(view);
        }
    }
    Ok(())
}

#[test]
fn overlapping_probes_normalize_and_relight() -> anyhow::Result<()> {
    use world_viewer::landscape::surface::{Bounce, Probe};
    let r = Renderer::headless()?;
    let mut stage = courtyard(&r, false, true);
    let mut a = Probe::bake(Vec3::ZERO, 60., |_, _| Vec3::ZERO).unwrap();
    let sample = |o, d| {
        Some(Bounce {
            point: o + d,
            normal: Vec3::Y,
            albedo: Vec3::ONE,
            emission: Vec3::ZERO,
        })
    };
    let light = |probe: &mut Probe, colour| {
        probe
            .relight(Vec3::Y, colour, Vec3::ZERO, sample, |_, _| true)
            .map_err(anyhow::Error::msg)
    };
    stage.scene.surface.indirect = 1.;
    stage.scene.surface.reflection = 0.8;
    let dark = frame(&r, &stage, false)?;
    light(&mut a, Vec3::X * 5.)?;
    stage.scene.surface.probe = a;
    let red = frame(&r, &stage, false)?;
    assert!(worst(&red, &dark) > 10);
    stage.scene.probes[0] = a;
    let twice = frame(&r, &stage, false)?;
    assert!(worst(&twice, &red) <= 1);
    light(&mut stage.scene.probes[0], Vec3::Z * 5.)?;
    let mixed = frame(&r, &stage, false)?;
    assert!(worst(&mixed, &red) > 10);
    stage.scene.probes[0].center = Vec3::X * 1000.;
    assert!(red == frame(&r, &stage, false)?);
    stage.scene.probes[0].center = Vec3::X * 3.;
    stage.scene.probes[0].radius = 8.;
    keep("probe-blend.png", &frame(&r, &stage, false)?);
    a.relight(Vec3::Y, Vec3::X * 5., Vec3::ZERO, sample, |_, _| false)
        .unwrap();
    assert!(a.faces.iter().all(|&v| v == Vec3::ZERO));
    Ok(())
}

#[test]
fn soft_cascades_and_ground_highlights_are_independent() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut stage = courtyard(&r, false, false);
    stage.scene.night = false;
    stage.scene.twilight = 0.;
    stage.scene.shadow_reach = 160.;
    let hard = frame(&r, &stage, false)?;
    stage.scene.shadow_softness = 2.5;
    let soft = frame(&r, &stage, false)?;
    let changed = hard
        .pixels()
        .zip(soft.pixels())
        .filter(|(a, b)| a[0].abs_diff(b[0]) > 4)
        .count();
    assert!(changed > 50 && changed < 70_000, "changed {changed}");
    stage.scene.physical_ground = true;
    let glossy = frame(&r, &stage, false)?;
    assert!(worst(&soft, &glossy) > 3);
    keep("soft-cascades.png", &glossy);
    stage.scene.physical_ground = false;
    stage.scene.shadow_softness = 0.;
    assert!(hard == frame(&r, &stage, false)?);
    Ok(())
}

#[test]
fn lake_fog_and_contact_respect_depth() -> anyhow::Result<()> {
    use world_viewer::lens::{Contact, Lens, Mist, Water};
    let mut r = Renderer::headless()?;
    r.enable_post(Settings::default());
    let mut stage = courtyard(&r, false, false);
    stage.scene.night = false;
    stage.scene.twilight = 0.;
    let draw = |s: &mut Stage, l: Lens| {
        s.scene.lens = Some(l);
        frame(&r, s, false)
    };
    let mut lens = Lens::default();
    let dry = draw(&mut stage, lens)?;
    lens.contact = Contact {
        direction: Vec3::new(1., 0.5, -1.),
        reach: 0.8,
    };
    let shadow = draw(&mut stage, lens)?;
    let darker = shadow
        .pixels()
        .zip(dry.pixels())
        .filter(|(a, b)| a[0] < b[0])
        .count();
    assert!(darker > 10 && darker < 90000, "darker {darker}");
    keep("contact.png", &shadow);
    let contact = lens.contact;
    lens.contact = Default::default();
    let mut water = Water {
        level: 0.33,
        reflection: 0.,
        refraction: 0.,
        ..Default::default()
    };
    lens.water = Some(water);
    let still = draw(&mut stage, lens)?;
    assert!(worst(&still, &dry) > 20);
    water.refraction = 1.;
    lens.water = Some(water);
    let bent = draw(&mut stage, lens)?;
    assert!(worst(&still, &bent) > 6);
    water.reflection = 1.;
    lens.water = Some(water);
    let lake = draw(&mut stage, lens)?;
    assert!(worst(&lake, &bent) > 12);
    keep("lake.png", &lake);
    water.planar = true;
    lens.water = Some(water);
    let reflected = draw(&mut stage, lens)?;
    assert!(worst(&lake, &reflected) > 10);
    keep("mirror.png", &reflected);
    // Far outside the band the blur must still include water and contact shadows.
    let band = world_viewer::lens::TiltShift {
        center: 0.05,
        width: 0.04,
        blur_pixels: 14.,
        ..Default::default()
    };
    lens.tilt_shift = Some(band);
    let wet_blur = draw(&mut stage, lens)?;
    keep("mirror-band.png", &wet_blur);
    lens.water = None;
    let dry_blur = draw(&mut stage, lens)?;
    lens.contact = contact;
    let shadow_blur = draw(&mut stage, lens)?;
    lens.contact = Default::default();
    assert!(shadow_blur.rows().zip(dry_blur.rows()).skip(dry.height() as usize / 2)
        .flat_map(|(a, b)| a.zip(b)).any(|(a, b)| a[0] < b[0]));
    let lower_delta = |a: &RgbaImage, b: &RgbaImage| -> u64 {
        a.enumerate_pixels()
            .filter(|(_, y, _)| *y > a.height() * 3 / 4)
            .map(|(x, y, c)| {
                c.0.iter()
                    .zip(b.get_pixel(x, y).0)
                    .map(|(v, w)| u64::from(v.abs_diff(w)))
                    .sum::<u64>()
            })
            .sum()
    };
    let reference = lower_delta(&reflected, &dry);
    assert!(reference > 10000 && lower_delta(&wet_blur, &dry_blur) > reference / 3);
    lens.tilt_shift = None;
    water.planar = false;
    water.seconds = 2.;
    lens.water = Some(water);
    assert!(worst(&lake, &draw(&mut stage, lens)?) > 10);
    water.level = 40.;
    lens.water = Some(water);
    let deep = draw(&mut stage, lens)?;
    assert!(deep.get_pixel(500, 100)[2] > deep.get_pixel(500, 100)[0]);
    lens.water = None;
    lens.mist[1] = Mist {
        centre: Vec3::Y * 1.8,
        radius: 5.,
        radiance: Vec3::new(1.5, 0.7, 0.18),
        density: 0.7,
        axis: Vec3::new(0.5, 1., 0.),
        beam_radius: 0.6,
    };
    let shaft = draw(&mut stage, lens)?;
    assert!(worst(&shaft, &dry) > 30);
    assert_eq!(shaft.get_pixel(0, 0), dry.get_pixel(0, 0));
    keep("shaft.png", &shaft);
    lens.tilt_shift = Some(band);
    let shaft_blur = draw(&mut stage, lens)?;
    assert!(worst(&shaft_blur, &dry_blur) > 20);
    lens.tilt_shift = None;
    lens.mist[1].centre = Vec3::NEG_Y * 10.;
    assert!(dry == draw(&mut stage, lens)?);
    Ok(())
}

#[test]
#[ignore = "requires the three generated Wilderness trees"]
fn wind_moves_branches_and_responds_to_a_passing_actor() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut s = open_air(&r,false);
    let mut trees = vec![];
    for (i,name) in ["ridge_spruce","basin_pine","young_spruce"].iter().enumerate(){
        let read=|suffix:&str| -> anyhow::Result<Batch>{
            Batch::vegetation(&r,&std::fs::read(format!("../../captures/wilderness/{name}/{name}{suffix}.glb"))?)
        };
        let mut tree=read("")?.with_stand_in(read("_far")?,90.);
        tree.place(&r,&[[(i as f32-1.)*4.,0.,-1.,1.,0.],[(i as f32-1.)*32.,0.,-145.,1.,1.]]);
        trees.push(tree);
    }
    let draw=|s:&Landscape|look(&r,s,&trees,Vec3::new(0.,5.,14.),Vec3::new(0.,6.,0.));
    let still=draw(&s)?;
    s.breeze.wind=Vec2::X*0.85;
    s.breeze.seconds=1.5;
    let moved=draw(&s)?;
    assert!(worst(&still,&moved)>16);
    s.trim_sun_shadows = false;
    assert_eq!(worst(&moved, &draw(&s)?), 0);
    s.trim_sun_shadows = true;
    s.breeze.tint=Vec3::new(2.5,0.65,0.22);
    let autumn=draw(&s)?;
    assert!(worst(&moved,&autumn)>10);
    s.breeze.centre=Vec3::new(-4.,4.,-1.);
    s.breeze.push=1.;
    s.breeze.radius=4.;
    assert!(worst(&autumn,&draw(&s)?)>10);
    keep("trees.png",&moved);
    keep("autumn.png",&autumn);
    Ok(())
}

#[test]
fn climate_changes_the_sky_and_pools_on_flat_ground() -> anyhow::Result<()> {
    use world_viewer::atmosphere::{Climate,Sky};
    let r=Renderer::headless()?;
    let mut s=open_air(&r,false);
    let sun=Sky::at(55.,10.,16.,10.);
    sun.apply(&mut s);
    let eye=Vec3::Y*2.;
    let noon=look(&r,&s,&[],eye,eye+sun.sun)?;
    s.celestial=None;
    let clear=look(&r,&s,&[],eye,eye+sun.sun)?;
    assert!(worst(&noon,&clear)>20);
    keep("sun.png",&noon);
    let moon=Sky::at(55.,0.,0.,14.76);
    moon.apply(&mut s);
    let night=look(&r,&s,&[],eye,eye+moon.moon)?;
    keep("moon.png",&night);
    s.celestial=None;
    assert!(worst(&night,&look(&r,&s,&[],eye,eye+moon.moon)?)>20);
    sun.apply(&mut s);
    let mut c=Climate{water:8.,..Default::default()};
    c.apply(&mut s);
    let at=Vec3::NEG_Z*5.;
    let wet=look(&r,&s,&[],eye,at)?;
    s.puddles=0.;
    assert!(worst(&wet,&look(&r,&s,&[],eye,at)?)>6);
    c.strike(1.);
    c.apply(&mut s);
    assert!(worst(&wet,&look(&r,&s,&[],eye,at)?)>24);
    s.access.reduced_motion=true;
    assert!(wet==look(&r,&s,&[],eye,at)?);
    keep("puddles.png",&wet);
    Ok(())
}

#[test]
fn offline_terrain_and_large_materials() -> anyhow::Result<()> {
    use world_viewer::landscape::terrain::bake;
    let mut r = Renderer::headless()?;
    r.resize_frame(480, 300);
    let make = |pixel| -> anyhow::Result<Vec<u8>> {
        let mut bytes = std::io::Cursor::new(vec![]);
        RgbaImage::from_pixel(1024, 1024, image::Rgba(pixel))
            .write_to(&mut bytes, image::ImageFormat::Png)?;
        Ok(bytes.into_inner())
    };
    let tiles = [
        make([28, 166, 96, 255])?,
        make([128, 128, 255, 255])?,
        make([255, 189, 0, 255])?,
    ];
    let maps = [tiles.each_ref().map(Vec::as_slice); 6];
    let (v, i) = ground(8, 1.);
    let mut s =
        Landscape::try_configured(&r, &v, &i, &maps, false, false).map_err(anyhow::Error::msg)?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("land.gwt");
    bake(&path, &v, &i)?;
    let draw = |s: &Landscape| look(&r, s, &[], Vec3::new(0., 3., 4.), Vec3::ZERO);
    let expected = draw(&s)?;
    let p = expected.get_pixel(240, 150);
    assert!(p[1] > p[0]);
    s.replace(&r, &[[0.; 9]; 3], &[0, 1, 2]);
    assert!(draw(&s)? != expected);
    s.replace_baked(&r, path)?;
    assert!(draw(&s)? == expected);
    keep("baked-land.png", &expected);
    s.night = true;
    s.palette.night_zenith = Vec3::ZERO;
    s.palette.night_horizon = Vec3::ZERO;
    s.night_sky = Some(Default::default());
    let sky = |s: &Landscape| look(&r, s, &[], Vec3::Y * 2., Vec3::new(0., 3., -1.));
    let void = sky(&s)?;
    assert!(void.pixels().all(|p| p.0[..3] == [0; 3]));
    s.palette.night_zenith = Vec3::new(0.012, 0.03, 0.25);
    let blue = sky(&s)?;
    assert!(blue.get_pixel(240, 60)[2] > 50);
    s.night_sky.as_mut().unwrap().stars = 1.;
    let stars = sky(&s)?;
    assert!(worst(&stars, &blue) > 40);
    keep("film-night.png", &stars);
    s.night_sky.as_mut().unwrap().band = Vec3::X;
    assert!(worst(&stars, &sky(&s)?) > 10);
    Ok(())
}

#[test]
fn overlapping_puffs_blend_by_view_depth_or_birth_order() -> anyhow::Result<()> {
    use world_viewer::particles::Particles;
    let mut r = Renderer::headless()?;
    r.resize_frame(320, 200);
    let mut scene = open_air(&r, false);
    scene.particles = Particles::new(12_000, 1);
    let puff = |color| Effect {
        spread: 0.,
        velocity: Vec3::ZERO,
        scatter: 0.,
        acceleration: Vec3::ZERO,
        life: 1.,
        radius: [0.7; 2],
        color,
    };
    let near = (Vec3::Y + Vec3::Z, puff(Vec4::new(1., 0., 0., 0.65)));
    let far = (Vec3::Y, puff(Vec4::new(0., 0., 1., 0.65)));
    let mut sample = |puffs: &[(Vec3, Effect)], sort: bool| -> anyhow::Result<_> {
        scene.particles.clear();
        scene.particles.set_depth_sort(sort);
        for &(at, fx) in puffs {
            scene.particles.steady(at, fx, 1);
        }
        let image = look(&r, &scene, &[], Vec3::new(0., 1., 5.), Vec3::Y)?;
        Ok(image.get_pixel(160, 100).0)
    };
    let sorted = sample(&[near, far], true)?;
    assert_eq!(sorted, sample(&[far, near], true)?);
    assert!(sorted[2] > sample(&[near], true)?[2]);
    let unsorted = sample(&[near, far], false)?;
    assert!(sorted[0] > unsorted[0] && sorted[2] < unsorted[2]);
    scene.particles.clear();
    assert_eq!(scene.particles.limit(), 12_000);
    assert_eq!(scene.particles.steady(near.0, near.1, 12_001), 12_000);
    assert_eq!(scene.particles.alive(), 12_000);
    Ok(())
}

#[test]
fn ground_tints_match_per_vertex_and_per_tile() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(800, 450);
    // Duplicate the seam so the same cobbles have a crisp tint boundary.
    let (half, indices) = ground(10, 1.);
    let blue = Vec3::new(0.08, 0.38, 1.);
    let mut vertices = vec![];
    let mut triangles = vec![];
    for side in [-1., 1.] {
        let start = vertices.len() as u32;
        triangles.extend(indices.iter().map(|i| start + i));
        for mut v in half.clone() {
            v[0] += side * 10.;
            if side > 0. {
                v[3..6].copy_from_slice(&blue.to_array());
                v[6] = 3.;
            }
            vertices.push(v);
        }
    }
    let mut scene = Landscape::configured(&r, &vertices, &triangles, &cobbles(), false, false);
    let draw = |s: &Landscape| look(&r, s, &[], Vec3::new(0., 3., 3.), Vec3::ZERO);
    let original = draw(&scene)?;
    scene.ground_vertex_tint = true;
    let tinted = draw(&scene)?;
    keep("ground-tints.png", &tinted);
    let mut changed = 0;
    for (x, y, p) in tinted.enumerate_pixels() {
        let q = original.get_pixel(x, y);
        if x < 399 {
            assert_eq!(p, q);
        } else if q[0].saturating_sub(p[0]) > 30 && p[2] > p[0] && p[2] == q[2] {
            changed += 1;
        }
    }
    assert!(changed > 100_000, "{changed}");
    scene.ground_vertex_tint = false;
    scene.tile_tints[3] = blue;
    assert!(worst(&tinted, &draw(&scene)?) <= 1);
    scene.tile_tints[3] = Vec3::new(f32::NAN, -1., 1.);
    assert!(original == draw(&scene)?);
    scene.night = true;
    for physical in [false, true] {
        scene.physical_ground = physical;
        scene.ground_vertex_tint = false;
        let night = draw(&scene)?;
        scene.ground_vertex_tint = true;
        assert!(night == draw(&scene)?);
    }
    Ok(())
}

#[test]
fn trimmed_sun_maps_match_full_maps_with_reflection_and_local_shadows() -> anyhow::Result<()> {
    use world_viewer::lens::{Lens, Water};
    let mut r = Renderer::headless()?;
    r.resize_frame(480, 300);
    r.enable_post(Settings::default());
    let timed = r.enable_capture_timing();
    let mut stage = courtyard(&r, false, false);
    use world_viewer::paint::{Look, Paint, Surface, Wrap};
    let leaves = RgbaImage::from_fn(16, 16, |x, y| {
        image::Rgba([85, 135, 78, if (x / 4 + y / 4) % 2 == 0 { 0 } else { 255 }])
    });
    let paint = Paint::new(&r, &leaves, [Wrap::Repeat; 2]);
    let surface = Surface::new(&r, &Look {
        base: Some(&paint), cutoff: Some(0.5), ..Default::default()
    });
    let mesh = cube(Vec3::new(4., 7., 0.2), [1.; 3]);
    let uv: Vec<_> = mesh.iter().map(|v| [v[0], v[1]]).collect();
    let mut screen = Batch::new(&r, &mesh)
        .paint(&r, &uv, &[(0..mesh.len() as u32, Some(surface))])
        .map_err(anyhow::Error::msg)?;
    screen.place(&r, &[[3., 0., -5., 1., 0.], [10., 0., 16., 1., 0.3], [0., 0., -40., 3., 0.]]);
    stage.models.push(screen);
    stage.scene.night = false;
    stage.scene.twilight = 0.;
    stage.scene.shadow_reach = 180.;
    stage.scene.shadow_softness = 2.;
    stage.scene.lights = [-2., 2.].map(|x| {
        Light::point(Vec3::new(x, 4., 2.), 16., Vec3::splat(5.)).shadowed()
    }).to_vec();
    stage.scene.lens = Some(Lens {
        water: Some(Water { level: 0.3, reflection: 1., planar: true, ..Default::default() }),
        ..Default::default()
    });
    assert_eq!(stage.scene.shadow_cascades(), 3);
    let draw = |stage: &Stage| -> anyhow::Result<RgbaImage> {
        let image = frame(&r, stage, false)?;
        let timing = r.finish_capture();
        assert_eq!(timing.is_some(), timed);
        if let Some(t) = timing {
            // Only the trimmed cutout needs a different receiver mask per eye.
            if stage.scene.trim_sun_shadows {
                assert_eq!(t.shadow_passes_skipped, 0);
            } else {
                assert_eq!(t.shadow_passes_skipped, 3 + 2 * 6);
                assert_eq!(t.shadow_ms, Some(0.));
                assert_eq!(t.cascades_ms, Some(0.));
                assert_eq!(t.local_shadows_ms, Some(0.));
            }
            assert!(t.shadow_ms.is_some() && t.cascades_ms.is_some());
            assert!(t.reflection_ms.is_some() && t.local_shadows_ms.is_some());
            assert!(t.scene_ms.is_some() && t.post_ms.is_some() && t.hud_ms.is_some());
        }
        Ok(image)
    };
    for light in [Vec3::new(-0.4, 0.8, 0.45), Vec3::new(0.8, 0.3, -0.5)] {
        stage.scene.key_direction = light.normalize();
        stage.scene.trim_sun_shadows = false;
        let full = draw(&stage)?;
        stage.scene.trim_sun_shadows = true;
        assert_eq!(worst(&full, &draw(&stage)?), 0);
    }
    stage.scene.shadow_reach = 24.;
    stage.scene.lights.clear();
    stage.scene.lens = None;
    frame(&r, &stage, false)?;
    let timing = r.finish_capture();
    assert_eq!(timing.is_some(), timed);
    if let Some(t) = timing {
        assert_eq!(t.shadow_passes_skipped, 0);
        assert!(t.shadow_ms.is_some() && t.scene_ms.is_some());
        assert!(t.reflection_ms.is_none() && t.cascades_ms.is_none() && t.local_shadows_ms.is_none());
    }
    Ok(())
}

#[test]
fn live_gpu_trace_tracks_optional_passes_per_draw() -> anyhow::Result<()> {
    use std::time::Instant;
    use world_viewer::{
        lens::{Lens, Water},
        renderer::COLOR,
        timing::FrameTrace,
    };

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("trace.jsonl");
    let mut trace = FrameTrace::open(&path, true)?;
    let mut r = Renderer::headless()?;
    r.resize_frame(320, 200);
    let timed = r.enable_live_timing();
    assert_eq!(timed, r.enable_capture_timing());
    let target = r.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("live trace target"),
        size: r.extent(),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: COLOR,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    // Without the HDR chain the scene and HUD share one render pass.
    trace.begin(Instant::now());
    let plain = world_viewer::renderer::Multisample::with_format(r.device(), r.extent(), false, COLOR);
    r.paint_layers(Some(&target), &plain, |_| {}, |_| {});
    r.trace_gpu(&mut trace);
    trace.presented([Instant::now(); 4], r.extent(), "walk");
    r.enable_post(Settings::default());
    let mut stage = courtyard(&r, false, false);
    stage.scene.night = false;
    let camera = Camera::Walk {
        sight: view(),
        models: &stage.models,
    };
    for i in 1..=4 {
        trace.begin(Instant::now());
        let extra = i % 2 == 1;
        stage.scene.shadow_reach = if extra { 180. } else { 24. };
        stage.scene.lights.clear();
        if extra {
            stage.scene.lights.extend(
                [-2., 2.]
                    .map(|x| Light::point(Vec3::new(x, 4., 2.), 16., Vec3::splat(5.)).shadowed()),
            );
        }
        stage.scene.lens = extra.then_some(Lens {
            water: Some(Water {
                level: 0.3,
                reflection: 1.,
                planar: true,
                ..Default::default()
            }),
            ..Default::default()
        });
        // Preview draws on the same device must not enter the live draw's totals.
        if i == 2 {
            stage.scene.draw(&r, None, PLAYER, camera, |_| {});
            assert_eq!(r.finish_capture().is_some(), timed);
        }
        stage.scene.draw(&r, Some(&target), PLAYER, camera, |_| {});
        // Drain once at test teardown so that all pending draws can be checked.
        if i == 4 {
            r.device().poll(wgpu::Maintain::Wait);
        }
        r.trace_gpu(&mut trace);
        trace.presented([Instant::now(); 4], r.extent(), "walk");
    }
    drop(trace);
    let report: serde_json::Value = serde_json::from_reader(std::fs::File::open(path)?)?;
    let first = &report["first_draw"]["detail"];
    assert_eq!(first["gpu_scene_ms"].is_number(), timed);
    for key in ["gpu_hud_ms", "gpu_post_ms", "gpu_shadow_ms"] {
        assert!(first[key].is_null());
    }
    let rows = report["timeline"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    for (i, row) in rows.iter().enumerate() {
        let detail = &row["detail"];
        let shared = i % 2 == 0;
        // The reflected draws share three sun maps and two local cubemaps.
        let skipped = if shared { 3 + 2 * 6 } else { 0 };
        assert_eq!(detail["gpu_shadow_passes_skipped"].as_u64(), timed.then_some(skipped));
        assert_eq!(detail["gpu_shadow_ms"].is_number(), timed);
        if timed && shared {
            for key in ["gpu_shadow_ms", "gpu_cascades_ms", "gpu_local_shadows_ms"] {
                assert_eq!(detail[key].as_f64(), Some(0.), "{key} {row}");
            }
        }
    }
    for key in [
        "gpu_main_ms",
        "gpu_scene_ms",
        "gpu_scale_ms",
        "gpu_shadow_ms",
        "gpu_post_ms",
        "gpu_hud_ms",
    ] {
        assert_eq!(report[key].is_object(), timed, "{key} {report}");
        if timed {
            assert_eq!(report[key]["samples"], 4, "{key} {report}");
        }
    }
    for key in [
        "gpu_cascades_ms",
        "gpu_local_shadows_ms",
        "gpu_reflection_ms",
    ] {
        for (i, row) in rows.iter().enumerate() {
            assert_eq!(
                row["detail"][key].is_number(),
                timed && i % 2 == 0,
                "{key} {row}"
            );
        }
        if timed {
            assert_eq!(report[key]["samples"], 2, "{key} {report}");
        }
    }
    Ok(())
}

#[test]
fn screen_space_indirect_tracks_visible_emission() -> anyhow::Result<()> {
    use world_viewer::{
        lens::{Indirect, IndirectResolution, Lens},
        paint::{Look, Surface},
    };
    let mut r = Renderer::headless()?;
    r.resize_frame(385, 241);
    r.enable_post(Settings::default());
    let (vertices, indices) = ground(20, 0.4);
    let maps = plain();
    let panel = |rgb: [f32; 3]| {
        let paint = Surface::new(
            &r,
            &Look {
                glow_color: rgb,
                ..Default::default()
            },
        );
        let mut batch = Batch::new(&r, &cube(Vec3::new(2., 1.8, 0.1), [0.01; 3]))
            .paint(&r, &[[0.; 2]; 36], &[(0..36, Some(paint))])
            .map_err(anyhow::Error::msg)?;
        batch.place(&r, &[[0., 0.12, 0., 1., 0.]]);
        Ok::<_, anyhow::Error>(batch)
    };
    let red = panel([5., 0., 0.])?;
    let blue = panel([0., 0., 5.])?;
    let mut screen = Batch::new(&r, &cube(Vec3::new(3., 0.85, 0.20), [0.01; 3]));
    screen.place(&r, &[[0., 0., 0.68, 1., 0.]]);
    let barrier = [panel([5., 0., 0.])?, screen];
    for multi in [false, true] {
        let mut scene = Landscape::configured(&r, &vertices, &indices, &maps, multi, true);
        let mut draw = |indirect: Option<Indirect>, models: &[Batch]| {
            scene.lens = Some(Lens {
                indirect,
                ..Default::default()
            });
            look(&r, &scene, models, Vec3::new(0., 2.4, 5.), Vec3::Y * 0.75)
        };
        let on = Some(Indirect {
            strength: 1.,
            ..Default::default()
        });
        let models = std::slice::from_ref(&red);
        let off = draw(None, models)?;
        let warm = draw(on, models)?;
        let cool = draw(on, std::slice::from_ref(&blue))?;
        let blocked = draw(on, &barrier)?;
        keep("bounce-off.png", &off);
        keep("bounce-red.png", &warm);
        keep("bounce-blue.png", &cool);
        keep("bounce-barrier.png", &blocked);
        let floor = |image: &RgbaImage| mean(image, 192, 170);
        let neutral = floor(&off);
        let gain = floor(&warm)[0] - neutral[0];
        assert!(gain > 16., "no red bounce, MSAA={multi}");
        assert!(floor(&cool)[2] - neutral[2] > 16.);
        assert!((floor(&warm)[2] - neutral[2]).abs() < 4.);
        assert!((floor(&cool)[0] - neutral[0]).abs() < 4.);
        let behind = draw(None, &barrier)?;
        assert!((floor(&blocked)[0] - floor(&behind)[0]).abs() < gain * 0.25);
        assert_eq!(off.get_pixel(192, 20), warm.get_pixel(192, 20), "sky");
        let short = draw(
            Some(Indirect {
                radius: 0.2,
                ..Default::default()
            }),
            models,
        )?;
        assert!((floor(&short)[0] - neutral[0]).abs() < 2.);
        let dim = draw(
            Some(Indirect {
                max_radiance: 0.15,
                ..Default::default()
            }),
            models,
        )?;
        assert!(floor(&dim)[0] - neutral[0] < gain * 0.2);
        let quarter = Some(Indirect {
            resolution: IndirectResolution::Quarter,
            strength: 1.,
            ..Default::default()
        });
        let cheaper = draw(quarter, models)?;
        let cheap_gain = floor(&cheaper)[0] - neutral[0];
        assert!(
            cheap_gain > 0.45 * gain,
            "quarter bounce {cheap_gain}, half {gain}"
        );
        let occluded = draw(quarter, &barrier)?;
        assert!((floor(&occluded)[0] - floor(&behind)[0]).abs() < cheap_gain * 0.35);
        assert!(
            draw(on, models)? == warm,
            "changing resolution altered the result"
        );
        let mut moving = panel([5., 0., 0.])?;
        moving.place(&r, &[[2., 0.12, 0., 1., 0.]]);
        let moved = draw(on, &[moving])?;
        assert!(floor(&moved)[0] - neutral[0] < gain * 0.3);
        assert!(mean(&moved, 274, 170)[0] > mean(&warm, 274, 170)[0] + 10.);
        assert!(draw(on, models)? == warm, "bounce must not accumulate");
        for strength in [0., -0.1, f32::NAN] {
            let invalid = Indirect {
                strength,
                ..Default::default()
            };
            assert!(draw(Some(invalid), models)? == off);
        }
        assert!(draw(None, models)? == off);
        // Even with temporal resolve the floor must not retain the previous glow.
        let mut temporal = |lights: &[Batch]| {
            scene.lens = Some(Lens {
                temporal: 0.9,
                indirect: on,
                ..Default::default()
            });
            look(&r, &scene, lights, Vec3::new(0., 2.4, 5.), Vec3::Y * 0.75)
        };
        r.reset_history();
        let empty = temporal(&[])?;
        assert!(floor(&temporal(models)?)[0] - neutral[0] > 16.);
        assert!((floor(&temporal(&[])?)[0] - floor(&empty)[0]).abs() < 1.);
    }
    Ok(())
}

#[test]
fn baked_emitter_survives_offscreen_and_stays_inside_its_room() -> anyhow::Result<()> {
    use glam::vec3;
    use world_viewer::landscape::bake::{BakeScene, Lighting, Triangle};
    let r = Renderer::headless()?;
    let mut stage = courtyard(&r, false, false);
    stage.scene.surface.indirect = 0.;
    stage.scene.surface.wetness = 0.75;
    stage.scene.surface.reflection = 1.;
    // A luminous ceiling exists in the static bake only. No matching object
    // is drawn into the screen, so screen-space tracing cannot supply it.
    let ceiling = Triangle {
        vertices: [vec3(-40., 8., -30.), vec3(40., 8., -30.), vec3(0., 8., 60.)],
        emission: vec3(0.25, 2., 5.),
        albedo: Vec3::ZERO,
    };
    let scene = BakeScene::new(vec![ceiling]).unwrap();
    let light = Lighting {
        toward_sun: Vec3::Y,
        sunlight: Vec3::ZERO,
        sky: Vec3::ZERO,
        bounces: 1,
    };
    let original = frame(&r, &stage, false)?;
    let bake = |at| {
        scene
            .bake(at, vec3(9., 5., 12.), light)
            .map_err(anyhow::Error::msg)
    };
    let center = vec3(0., 1., 0.);
    let capture = bake(center)?;
    assert!(
        stage
            .scene
            .set_baked_probe(8, Some(capture.clone()))
            .is_err()
    );
    stage
        .scene
        .set_baked_probe(7, Some(capture.clone()))
        .unwrap();
    let reflection = frame(&r, &stage, false)?;
    assert!(worst(&original, &reflection) > 12);
    stage.scene.surface.reflection = 0.;
    assert_eq!(original, frame(&r, &stage, false)?);
    stage.scene.surface.indirect = 1.;
    let diffuse = frame(&r, &stage, false)?;
    assert!(worst(&original, &diffuse) > 12);
    assert!(worst(&diffuse, &reflection) > 5);
    stage.scene.surface.reflection = 1.;
    stage.scene.set_baked_probe(7, None).unwrap();
    assert_eq!(original, frame(&r, &stage, false)?);
    stage
        .scene
        .set_baked_probe(0, Some(bake(Vec3::X * 80.)?))
        .unwrap();
    assert_eq!(original, frame(&r, &stage, false)?);
    stage.scene.set_baked_probe(0, Some(capture)).unwrap();
    keep("static-probe.png", &frame(&r, &stage, false)?);
    stage.scene.surface.probe = Default::default();
    assert_eq!(original, frame(&r, &stage, false)?);
    Ok(())
}

#[test]
fn opaque_screen_reflections_obey_receiver_bounds_and_normal() -> anyhow::Result<()> {
    use world_viewer::lens::{Lens, ScreenReflection};
    let mut r = Renderer::headless()?;
    r.enable_post(Settings::default());
    let mut stage = courtyard(&r, false, true);
    stage.scene.particles.clear();
    let mut draw = |reflection| {
        stage.scene.lens = Some(Lens { reflection, ..Default::default() });
        frame(&r, &stage, false)
    };
    let original = draw(None)?;
    let mut area = ScreenReflection {
        center: Vec3::ZERO,
        half_size: Vec3::new(14., 0.12, 15.),
        normal: Some(Vec3::Y),
        reach: 20.,
        strength: 1.,
        roughness: 0.,
    };
    let sharp = draw(Some(area))?;
    assert!(worst(&original, &sharp) > 12);
    keep("polished-floor.png", &sharp);
    area.roughness = 0.8;
    assert!(worst(&sharp, &draw(Some(area))?) > 5);
    area.normal = Some(-Vec3::Y);
    assert_eq!(original, draw(Some(area))?);
    area.normal = None;
    area.center = Vec3::X * 500.;
    assert_eq!(original, draw(Some(area))?);
    area.center = Vec3::ZERO;
    area.reach = f32::NAN;
    assert_eq!(original, draw(Some(area))?);
    Ok(())
}
