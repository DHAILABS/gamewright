//! World-space ability effects: beams, ribbon trails, sprite sheets and arcs,
//! checked on real pixels. Set GW_EFFECT_PREVIEWS to a directory to keep ability-effects.png.
use glam::{Mat4, Vec2, Vec3, Vec4};
use image::{Rgba, RgbaImage};
use std::f32::consts::{FRAC_PI_4, PI, TAU};
use world_viewer::{
    effects::{Arc, Beam, Blend, Facing, Fill, Ramp, Sprite, Trail},
    landscape::{Batch, Camera, Landscape, Sight},
    lights::Light,
    palette::{Fill as SkyFill, Haze, Origin, Palette},
    post::{Bloom, Occlusion, Settings, Tonemap},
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

fn dark_ground() -> Maps {
    let albedo = png(|_, _| [28, 28, 32, 255]);
    let normal = png(|_, _| [128, 128, 255, 255]);
    let arm = png(|_, _| [255, 230, 0, 255]);
    [[albedo, normal, arm]; 6]
}

fn plain_grey() -> Maps {
    let albedo = png(|_, _| [165, 165, 165, 255]);
    let normal = png(|_, _| [128, 128, 255, 255]);
    let arm = png(|_, _| [255, 220, 0, 255]);
    [[albedo, normal, arm]; 6]
}

fn cobbles() -> Maps {
    let stone = |x: u32, y: u32| {
        let row = y / 64;
        let sx = x + (row % 2) * 32;
        let mortar = sx % 64 < 5 || y % 64 < 5;
        let seed = (sx / 64).wrapping_mul(73) ^ row.wrapping_mul(151);
        let tone = (seed.wrapping_mul(2654435761) >> 24) as u8 % 38;
        let moss = (seed.wrapping_mul(1597334677) >> 24).is_multiple_of(9);
        (mortar, tone, moss)
    };
    let albedo = png(|x, y| match stone(x, y) {
        (true, _, _) => [48, 46, 44, 255],
        (false, tone, true) => [78 + tone / 2, 92 + tone / 2, 74 + tone / 3, 255],
        (false, tone, false) => [102 + tone, 98 + tone, 92 + tone, 255],
    });
    let normal = png(|x, y| {
        let row = y / 64;
        let sx = (x + (row % 2) * 32) % 64;
        let sy = y % 64;
        let nx = if sx < 7 {
            96
        } else if sx > 60 {
            160
        } else {
            128
        };
        let ny = if sy < 7 {
            96
        } else if sy > 60 {
            160
        } else {
            128
        };
        [nx, ny, 250, 255]
    });
    let arm = png(|x, y| [if stone(x, y).0 { 130 } else { 255 }, 215, 0, 255]);
    [[albedo, normal, arm]; 6]
}

fn ground(half: i32, step: i32, shade: f32) -> (Vec<[f32; 9]>, Vec<u32>) {
    let side = (2 * half / step + 1) as u32;
    let mut vertices = vec![];
    for z in 0..side {
        for x in 0..side {
            let (px, pz) = (
                (x as i32 * step - half) as f32,
                (z as i32 * step - half) as f32,
            );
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

/// Box sitting on y = 0, centred in x and z.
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

/// Append a box translated by `offset` (bottom centred at `offset`) into `mesh`.
fn add_box(mesh: &mut Vec<[f32; 6]>, offset: Vec3, size: Vec3, color: [f32; 3]) {
    for mut v in cube(size, color) {
        v[0] += offset.x;
        v[1] += offset.y;
        v[2] += offset.z;
        mesh.push(v);
    }
}

fn place(r: &Renderer, size: Vec3, color: [f32; 3], at: &[[f32; 5]]) -> Batch {
    let mut batch = Batch::new(r, &cube(size, color));
    batch.place(r, at);
    batch
}

fn dark_stage(r: &Renderer) -> Landscape {
    let (vertices, indices) = ground(80, 4, 1.);
    let mut scene = Landscape::configured(r, &vertices, &indices, &dark_ground(), false, true);
    scene.palette = Palette {
        ground_sun: Vec3::ZERO,
        model_sun: Vec3::ZERO,
        ground_fill: SkyFill::even(Vec3::splat(0.05)),
        model_fill: SkyFill::even(Vec3::splat(0.05)),
        zenith: Vec3::splat(0.01),
        horizon: Vec3::splat(0.01),
        haze: Haze {
            near: 200.,
            far: 400.,
            origin: Origin::Camera,
            ..Haze::default()
        },
        ..Palette::default()
    };
    scene
}

fn look(
    r: &Renderer,
    scene: &Landscape,
    models: &[Batch],
    eye: Vec3,
    at: Vec3,
) -> anyhow::Result<RgbaImage> {
    let sight = Sight {
        eye,
        forward: (at - eye).normalize(),
    };
    scene.draw(r, None, Vec3::ZERO, Camera::Walk { sight, models }, |_| {});
    r.readback()
}

fn look_sight(
    r: &Renderer,
    scene: &Landscape,
    models: &[Batch],
    sight: Sight,
) -> anyhow::Result<RgbaImage> {
    scene.draw(r, None, Vec3::ZERO, Camera::Walk { sight, models }, |_| {});
    r.readback()
}

fn project_sight(sight: Sight, far: f32, p: Vec3, size: (u32, u32)) -> (f32, f32) {
    let proj = Mat4::perspective_rh(Sight::FOV_Y, 1008. / 630., Sight::NEAR, far);
    let view = Mat4::look_to_rh(sight.eye, sight.forward, Vec3::Y);
    let clip = proj * view * p.extend(1.);
    assert!(clip.w > 0., "behind camera: {p}");
    let ndc = clip.truncate() / clip.w;
    let x = (ndc.x * 0.5 + 0.5) * size.0 as f32;
    let y = (0.5 - ndc.y * 0.5) * size.1 as f32;
    (x, y)
}

fn project(eye: Vec3, at: Vec3, far: f32, p: Vec3, size: (u32, u32)) -> (u32, u32) {
    let sight = Sight {
        eye,
        forward: (at - eye).normalize(),
    };
    let (x, y) = project_sight(sight, far, p, size);
    (x.round() as u32, y.round() as u32)
}

fn mean_rgb(img: &RgbaImage, cx: u32, cy: u32, half: u32) -> [f32; 3] {
    let mut sum = [0.; 3];
    let mut n = 0.;
    for y in cy.saturating_sub(half)..=(cy + half).min(img.height() - 1) {
        for x in cx.saturating_sub(half)..=(cx + half).min(img.width() - 1) {
            let p = img.get_pixel(x, y).0;
            for c in 0..3 {
                sum[c] += p[c] as f32;
            }
            n += 1.;
        }
    }
    [sum[0] / n, sum[1] / n, sum[2] / n]
}

fn luma(rgb: [f32; 3]) -> f32 {
    (rgb[0] + rgb[1] + rgb[2]) / 3.
}

fn keep(name: &str, image: &RgbaImage) {
    if let Some(dir) = std::env::var_os("GW_EFFECT_PREVIEWS") {
        image.save(std::path::Path::new(&dir).join(name)).unwrap();
    }
}

#[test]
fn nothing_alive_changes_nothing() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let (vertices, indices) = ground(40, 2, 1.);
    let mut scene = Landscape::configured(&r, &vertices, &indices, &plain_grey(), false, true);
    let wall = place(&r, Vec3::new(4., 3., 0.5), [0.5, 0.5, 0.5], &[[0., 0., -6., 1., 0.]]);
    let models = [wall];
    let (eye, at) = (Vec3::new(0., 2., 4.), Vec3::new(0., 1.2, -6.));

    let base = look(&r, &scene, &models, eye, at)?;
    let totals_before = scene.stream_totals();
    let again = look(&r, &scene, &models, eye, at)?;
    assert_eq!(base.as_raw(), again.as_raw());
    assert_eq!(totals_before, scene.stream_totals());

    // Spawn all four kinds, draw, then clear(): frame must be byte-identical to base.
    scene.effects.beam(Beam {
        from: Vec3::new(-2., 1.5, -2.),
        to: Vec3::new(2., 1.5, -2.),
        ..Default::default()
    });
    let tid = scene
        .effects
        .trail(Trail::default(), Vec3::new(-1., 1., -2.))
        .unwrap();
    scene.effects.trail_to(tid, Vec3::new(1., 1., -2.));
    scene.effects.sprite(Sprite {
        at: Vec3::new(0., 1.5, -2.),
        ..Default::default()
    });
    scene.effects.arc(Arc {
        from: Vec3::new(-2., 1., -2.),
        to: Vec3::new(2., 1., -2.),
        ..Default::default()
    });
    let with_fx = look(&r, &scene, &models, eye, at)?;
    assert_ne!(with_fx.as_raw(), base.as_raw());

    scene.effects.clear();
    assert_eq!(scene.effects.alive(), 0);
    let after_clear = look(&r, &scene, &models, eye, at)?;
    assert_eq!(after_clear.as_raw(), base.as_raw());

    // Spawn again, end the trail, advance past every lifetime, verify byte-identical.
    scene.effects.beam(Beam {
        from: Vec3::new(-2., 1.5, -2.),
        to: Vec3::new(2., 1.5, -2.),
        life: 0.3,
        ..Default::default()
    });
    let tid = scene
        .effects
        .trail(Trail { point_life: 0.3, ..Default::default() }, Vec3::new(-1., 1., -2.))
        .unwrap();
    scene.effects.trail_to(tid, Vec3::new(1., 1., -2.));
    scene.effects.end_trail(tid);
    scene.effects.sprite(Sprite {
        at: Vec3::new(0., 1.5, -2.),
        life: 0.3,
        ..Default::default()
    });
    scene.effects.arc(Arc {
        from: Vec3::new(-2., 1., -2.),
        to: Vec3::new(2., 1., -2.),
        travel: 0.3,
        trail: Trail { point_life: 0.3, ..Default::default() },
        ..Default::default()
    });
    scene.advance(1.0);
    assert_eq!(scene.effects.alive(), 0);
    let after_death = look(&r, &scene, &models, eye, at)?;
    assert_eq!(after_death.as_raw(), base.as_raw());
    Ok(())
}

#[test]
fn a_beam_joins_two_points_and_faces_the_eye() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = dark_stage(&r);
    let from = Vec3::new(-3., 1.5, 0.);
    let to = Vec3::new(3., 1.5, 0.);
    let width = 0.6;
    let id = scene
        .effects
        .beam(Beam {
            from,
            to,
            width: [width, width],
            along: Ramp {
                from: Vec4::new(1., 0.05, 0.05, 1.),
                to: Vec4::new(0.05, 0.05, 1., 1.),
            },
            over_life: Ramp {
                from: Vec4::ONE,
                to: Vec4::new(1., 1., 1., 0.),
            },
            life: 1.0,
            fill: Fill::Soft,
            blend: Blend::Add,
        })
        .unwrap();

    // Three views: side, overhead (above), and slanted.
    let views = [
        (
            "side",
            Sight {
                eye: Vec3::new(0., 1.5, 8.),
                forward: Vec3::NEG_Z,
            },
            scene.draw_distance,
        ),
        ("above", Sight::overhead(Vec3::new(0., 1.5, 0.), 0., 10.), 2048.),
        (
            "slant",
            Sight {
                eye: Vec3::new(4., 5., 7.),
                forward: (Vec3::new(0., 1.5, 0.) - Vec3::new(4., 5., 7.)).normalize(),
            },
            scene.draw_distance,
        ),
    ];

    for (label, sight, far) in views {
        let img = look_sight(&r, &scene, &[], sight)?;
        let size = (img.width(), img.height());
        let p0 = project_sight(sight, far, from, size);
        let p1 = project_sight(sight, far, to, size);
        let seg = Vec2::new(p1.0 - p0.0, p1.1 - p0.1);
        let seg_len = seg.length();
        let perp = Vec2::new(-seg.y, seg.x) / seg_len;

        // Projected pixel width at midpoint.
        let mid_w = from.lerp(to, 0.5);
        let dist = sight.eye.distance(mid_w);
        let focal = 0.5 * size.1 as f32 / (0.5 * Sight::FOV_Y).tan();
        let expected_px = width * focal / dist;

        let mid = Vec2::new(0.5 * (p0.0 + p1.0), 0.5 * (p0.1 + p1.1));
        let mut lit_width = 0u32;
        for step in -60..=60 {
            let pt = mid + perp * step as f32;
            let (x, y) = (pt.x.round() as u32, pt.y.round() as u32);
            let p = img.get_pixel(x, y).0;
            if p[0].max(p[1]).max(p[2]) > 45 {
                lit_width += 1;
            }
        }
        assert!(
            (lit_width as f32) > expected_px * 0.55 && (lit_width as f32) < expected_px * 1.45,
            "{label}: lit width {lit_width} px vs expected {expected_px:.1} px"
        );

        // Red near `from`, blue near `to`.
        let near_from = project_sight(sight, far, from.lerp(to, 0.1), size);
        let near_to = project_sight(sight, far, from.lerp(to, 0.9), size);
        let c_from = mean_rgb(&img, near_from.0.round() as u32, near_from.1.round() as u32, 2);
        let c_to = mean_rgb(&img, near_to.0.round() as u32, near_to.1.round() as u32, 2);
        assert!(
            c_from[0] > c_from[2] + 80.,
            "{label}: expected red at `from`, got {c_from:?}"
        );
        assert!(
            c_to[2] > c_to[0] + 80.,
            "{label}: expected blue at `to`, got {c_to:?}"
        );

        // Well off the segment must stay dark.
        let far_off = mid + perp * (expected_px * 1.6 + 16.);
        let bg = mean_rgb(&img, far_off.x.round() as u32, far_off.y.round() as u32, 2);
        assert!(luma(bg) < 35., "{label}: stray light off beam: {bg:?}");
    }

    // Degenerate view: looking straight down the beam draws no stray pixels.
    let straight_sight = Sight {
        eye: Vec3::new(-8., 1.5, 0.),
        forward: Vec3::X,
    };
    let with_straight = look_sight(&r, &scene, &[], straight_sight)?;
    let mut empty = dark_stage(&r);
    let without = look_sight(&r, &empty, &[], straight_sight)?;
    assert_eq!(
        with_straight.as_raw(),
        without.as_raw(),
        "looking straight down the beam must draw no stray pixels"
    );

    // `over_life` fades the beam.
    let side_sight = views[0].1;
    let bright = look_sight(&r, &scene, &[], side_sight)?;
    let mid_px = project(side_sight.eye, side_sight.eye + side_sight.forward, scene.draw_distance, Vec3::new(0., 1.5, 0.), (bright.width(), bright.height()));
    let b0 = luma(mean_rgb(&bright, mid_px.0, mid_px.1, 2));
    scene.advance(0.6);
    let faded = look_sight(&r, &scene, &[], side_sight)?;
    let b1 = luma(mean_rgb(&faded, mid_px.0, mid_px.1, 2));
    assert!(b1 < b0 * 0.7 && b1 > 30., "beam did not fade: {b0:.1} -> {b1:.1}");

    // `set_beam` moves the beam to a new height.
    assert!(scene.effects.set_beam(id, Vec3::new(-3., 3.2, 0.), Vec3::new(3., 3.2, 0.)));
    let moved = look_sight(&r, &scene, &[], side_sight)?;
    let old_luma = luma(mean_rgb(&moved, mid_px.0, mid_px.1, 2));
    let new_px = project(side_sight.eye, side_sight.eye + side_sight.forward, scene.draw_distance, Vec3::new(0., 3.2, 0.), (moved.width(), moved.height()));
    let new_luma = luma(mean_rgb(&moved, new_px.0, new_px.1, 2));
    assert!(old_luma < 35., "old beam spot stayed lit: {old_luma:.1}");
    assert!(new_luma > 80., "moved beam spot not lit: {new_luma:.1}");

    // Reduced motion stops sheet scrolling on beams.
    let stripe_sheet = RgbaImage::from_fn(64, 16, |x, _| {
        if x < 32 {
            Rgba([255, 255, 255, 255])
        } else {
            Rgba([0, 0, 0, 0])
        }
    });
    empty.set_effect_sheets(&r, &[stripe_sheet]);
    empty.access.reduced_motion = true;
    empty.effects.beam(Beam {
        from,
        to,
        width: [0.8, 0.8],
        over_life: Ramp::default(),
        life: 2.0,
        fill: Fill::Sheet {
            layer: 0,
            cols: 1,
            rows: 1,
            frames: 1,
            scroll: 2.0,
        },
        blend: Blend::Add,
        ..Default::default()
    });
    let s0 = look_sight(&r, &empty, &[], side_sight)?;
    empty.advance(0.25);
    let s1 = look_sight(&r, &empty, &[], side_sight)?;
    assert_eq!(s0.as_raw(), s1.as_raw(), "reduced_motion must stop beam sheet scrolling");
    Ok(())
}

#[test]
fn a_trail_follows_a_moving_point_and_fades_at_the_tail() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = dark_stage(&r);
    let radius = 2.6;
    let point_life = 0.45;
    let on_circle = |t: f32| {
        let a = t * TAU;
        Vec3::new(a.cos() * radius, 0.8, a.sin() * radius)
    };
    let id = scene
        .effects
        .trail(
            Trail {
                point_life,
                width: [0.65, 0.08],
                along: Ramp {
                    from: Vec4::new(1., 0.9, 0.4, 1.),
                    to: Vec4::new(0.4, 0.1, 0.05, 0.),
                },
                fill: Fill::Soft,
                blend: Blend::Add,
            },
            on_circle(0.),
        )
        .unwrap();

    for i in 1..=60 {
        let t = i as f32 / 60.;
        assert!(scene.effects.trail_to(id, on_circle(t)));
        scene.advance(1. / 60.);
    }

    let sight = Sight::overhead(Vec3::new(0., 0.8, 0.), 0., 11.);
    let img = look_sight(&r, &scene, &[], sight)?;
    let size = (img.width(), img.height());

    // Measure radial thickness & brightness near the head (t = 0.97), mid-tail (t = 0.78),
    // and expired half of circle (t = 0.25), plus the circle centre.
    let sample_at = |t: f32| {
        let p = on_circle(t);
        let (x, y) = project_sight(sight, 2048., p, size);
        luma(mean_rgb(&img, x.round() as u32, y.round() as u32, 2))
    };
    let radial_width = |t: f32| -> u32 {
        let p = on_circle(t);
        let dir = Vec3::new(p.x, 0., p.z).normalize();
        let a = project_sight(sight, 2048., p - dir * 0.6, size);
        let b = project_sight(sight, 2048., p + dir * 0.6, size);
        let mut lit = 0u32;
        for s in 0..=40 {
            let f = s as f32 / 40.;
            let x = (a.0 + (b.0 - a.0) * f).round() as u32;
            let y = (a.1 + (b.1 - a.1) * f).round() as u32;
            let px = img.get_pixel(x, y).0;
            if px[0].max(px[1]).max(px[2]) > 45 {
                lit += 1;
            }
        }
        lit
    };

    let head_luma = sample_at(0.97);
    let mid_luma = sample_at(0.75);
    let expired_luma = sample_at(0.25);
    let center_px = project_sight(sight, 2048., Vec3::new(0., 0.8, 0.), size);
    let center_luma = luma(mean_rgb(&img, center_px.0.round() as u32, center_px.1.round() as u32, 3));

    assert!(head_luma > 140., "head too dim: {head_luma:.1}");
    assert!(
        head_luma > mid_luma + 25. && mid_luma > 45.,
        "expected brighter head than mid-tail: head={head_luma:.1} mid={mid_luma:.1}"
    );
    assert!(expired_luma < 35., "point older than point_life still visible: {expired_luma:.1}");
    assert!(center_luma < 35., "centre of circle should be dark: {center_luma:.1}");

    let w_head = radial_width(0.96);
    let w_tail = radial_width(0.68);
    assert!(w_head > w_tail, "expected wider head ({w_head}) than tail ({w_tail})");

    // `end_trail`: shortens partway, then fades to nothing and frees the slot.
    assert!(scene.effects.end_trail(id));
    scene.advance(point_life * 0.55);
    let half_ended = look_sight(&r, &scene, &[], sight)?;
    let mid_px = project_sight(sight, 2048., on_circle(0.75), size);
    assert!(
        luma(mean_rgb(&half_ended, mid_px.0.round() as u32, mid_px.1.round() as u32, 2)) < 35.,
        "older segment should have faded after end_trail"
    );
    assert_eq!(scene.effects.alive(), 1);

    scene.advance(point_life * 0.6);
    assert_eq!(scene.effects.alive(), 0);
    let empty_img = look_sight(&r, &scene, &[], sight)?;
    let head_px = project_sight(sight, 2048., on_circle(0.97), size);
    assert!(luma(mean_rgb(&empty_img, head_px.0.round() as u32, head_px.1.round() as u32, 2)) < 35.);
    Ok(())
}

#[test]
fn a_sprite_plays_its_sheet() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = dark_stage(&r);

    // 4x2 sheet of 8 distinct flat sRGB colours (32x32 per cell => 128x64 image).
    let palette: [[u8; 3]; 8] = [
        [240, 30, 30],   // 0: red
        [30, 235, 30],   // 1: green
        [30, 60, 245],   // 2: blue
        [240, 230, 30],  // 3: yellow
        [30, 230, 235],  // 4: cyan
        [235, 40, 235],  // 5: magenta
        [245, 130, 25],  // 6: orange
        [245, 245, 245], // 7: white
    ];
    let sheet = RgbaImage::from_fn(128, 64, |x, y| {
        let cell = ((y / 32) * 4 + (x / 32)) as usize;
        let [cr, cg, cb] = palette[cell];
        Rgba([cr, cg, cb, 255])
    });
    scene.set_effect_sheets(&r, &[sheet]);

    let eye = Vec3::new(0., 1.5, 6.);
    let at = Vec3::new(0., 1.5, 0.);
    let center = Vec3::new(0., 1.5, 0.);

    scene.effects.sprite(Sprite {
        at: center,
        size: [1.0, 2.4],
        rotation: 0.,
        spin: 0.,
        over_life: Ramp::default(),
        life: 0.8,
        fill: Fill::Sheet {
            layer: 0,
            cols: 4,
            rows: 2,
            frames: 8,
            scroll: 0.,
        },
        blend: Blend::Alpha,
        facing: Facing::Camera,
    });

    let mut widths = vec![];
    for (frame, &want) in palette.iter().enumerate() {
        if frame > 0 {
            scene.advance(0.1);
        }
        let img = look(&r, &scene, &[], eye, at)?;
        let (cx, cy) = project(eye, at, scene.draw_distance, center, (img.width(), img.height()));
        let got = mean_rgb(&img, cx, cy, 3);
        for c in 0..3 {
            assert!(
                (got[c] - want[c] as f32).abs() < 28.,
                "frame {frame} channel {c}: got {got:?}, expected {want:?}"
            );
        }
        // Measure horizontal span across center row.
        let span = (0..img.width())
            .filter(|&x| {
                let p = img.get_pixel(x, cy).0;
                p[0].max(p[1]).max(p[2]) > 80
            })
            .count();
        widths.push(span);
    }
    assert!(
        widths[7] > widths[0] * 2,
        "sprite did not grow from size[0] to size[1]: {widths:?}"
    );

    // Rotation turns the sprite (check diagonal corner lights up at 45 deg when not lit at 0 deg)
    // and reduced_motion stops `spin`.
    scene.effects.clear();
    let bar = RgbaImage::from_fn(64, 64, |x, y| {
        if (24..40).contains(&x) && (4..60).contains(&y) {
            Rgba([255, 255, 255, 255])
        } else {
            Rgba([0, 0, 0, 0])
        }
    });
    scene.set_effect_sheets(&r, &[bar]);
    scene.effects.sprite(Sprite {
        at: center,
        size: [2.2, 2.2],
        rotation: 0.,
        spin: FRAC_PI_4 * 2., // 90 deg/s
        over_life: Ramp::default(),
        life: 2.0,
        fill: Fill::Sheet {
            layer: 0,
            cols: 1,
            rows: 1,
            frames: 1,
            scroll: 0.,
        },
        blend: Blend::Alpha,
        facing: Facing::Camera,
    });
    let r0 = look(&r, &scene, &[], eye, at)?;
    let (cx, cy) = project(eye, at, scene.draw_distance, center, (r0.width(), r0.height()));
    assert!(luma(mean_rgb(&r0, cx, cy - 55, 2)) > 180., "vertical bar top missing");
    assert!(luma(mean_rgb(&r0, cx + 55, cy, 2)) < 40., "vertical bar side should be dark");

    // With reduced_motion on, advancing must not spin the bar.
    scene.access.reduced_motion = true;
    scene.advance(0.5);
    let r_calm = look(&r, &scene, &[], eye, at)?;
    assert_eq!(r0.as_raw(), r_calm.as_raw(), "reduced_motion must stop sprite spin");

    // Turn reduced_motion off: at age 0.5 and spin = PI/2, angle is 45 deg; advance 0.5 -> 90 deg (horizontal).
    scene.access.reduced_motion = false;
    scene.advance(0.5);
    let r90 = look(&r, &scene, &[], eye, at)?;
    assert!(luma(mean_rgb(&r90, cx + 55, cy, 2)) > 180., "rotated 90 deg bar side missing");
    assert!(luma(mean_rgb(&r90, cx, cy - 55, 2)) < 40., "rotated 90 deg bar top should be dark");

    // Facing::Up lies flat on the ground: square from above, sliver from the side.
    scene.effects.clear();
    let solid = RgbaImage::from_fn(32, 32, |_, _| Rgba([240, 240, 240, 255]));
    scene.set_effect_sheets(&r, &[solid]);
    scene.effects.sprite(Sprite {
        at: Vec3::new(0., 0.1, 0.),
        size: [2.0, 2.0],
        over_life: Ramp::default(),
        life: 2.0,
        fill: Fill::Sheet {
            layer: 0,
            cols: 1,
            rows: 1,
            frames: 1,
            scroll: 0.,
        },
        blend: Blend::Alpha,
        facing: Facing::Up,
        ..Default::default()
    });
    let above_img = look_sight(&r, &scene, &[], Sight::overhead(Vec3::new(0., 0.1, 0.), 0., 8.))?;
    let (ax, ay) = project_sight(
        Sight::overhead(Vec3::new(0., 0.1, 0.), 0., 8.),
        2048.,
        Vec3::new(0., 0.1, 0.),
        (above_img.width(), above_img.height()),
    );
    let (ax, ay) = (ax.round() as u32, ay.round() as u32);
    let above_w = (0..above_img.width()).filter(|&x| above_img.get_pixel(x, ay).0[0] > 150).count();
    let above_h = (0..above_img.height()).filter(|&y| above_img.get_pixel(ax, y).0[0] > 150).count();
    assert!(
        above_w > 80 && above_h > 80 && (above_w as i32 - above_h as i32).abs() < 15,
        "Facing::Up from above should be a square: {above_w}x{above_h}"
    );

    let side_eye = Vec3::new(0., 0.35, 6.);
    let side_at = Vec3::new(0., 0.1, 0.);
    let side_img = look(&r, &scene, &[], side_eye, side_at)?;
    let (sx, sy) = project(side_eye, side_at, scene.draw_distance, Vec3::new(0., 0.1, 0.), (side_img.width(), side_img.height()));
    let side_w = (0..side_img.width()).filter(|&x| side_img.get_pixel(x, sy).0[0] > 150).count();
    let side_h = (0..side_img.height()).filter(|&y| side_img.get_pixel(sx, y).0[0] > 150).count();
    assert!(
        side_w > 100 && side_h < 20 && side_h < side_w / 8,
        "Facing::Up from the side should be a thin sliver: {side_w}x{side_h}"
    );
    Ok(())
}

#[test]
fn an_arc_travels_from_caster_to_ally() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = dark_stage(&r);
    let from = Vec3::new(-4., 1., 0.);
    let to = Vec3::new(4., 1., 0.);
    let rise = 2.6;
    let travel = 1.0;

    let id = scene
        .effects
        .arc(Arc {
            from,
            to,
            rise,
            travel,
            trail: Trail {
                point_life: 0.45,
                width: [0.35, 0.08],
                along: Ramp {
                    from: Vec4::new(0.4, 1.0, 0.5, 1.),
                    to: Vec4::new(0.1, 0.5, 0.2, 0.),
                },
                fill: Fill::Soft,
                blend: Blend::Add,
            },
            head: Some(Sprite {
                size: [0.7, 0.7],
                over_life: Ramp {
                    from: Vec4::new(1., 1., 0.8, 1.),
                    to: Vec4::new(1., 1., 0.8, 1.),
                },
                life: 1.0,
                fill: Fill::Soft,
                blend: Blend::Add,
                ..Default::default()
            }),
        })
        .unwrap();

    let eye = Vec3::new(0., 2.2, 11.);
    let at = Vec3::new(0., 2.0, 0.);

    // t = 0: head at `from`.
    assert!((scene.effects.arc_head(id).unwrap() - from).length() < 1e-5);
    let img0 = look(&r, &scene, &[], eye, at)?;
    let p_from = project(eye, at, scene.draw_distance, from, (img0.width(), img0.height()));
    assert!(luma(mean_rgb(&img0, p_from.0, p_from.1, 2)) > 150., "head missing at t=0");

    // t = 0.5 * travel: head at raised midpoint; ribbon follows parabola, straight line stays dark.
    scene.advance(travel * 0.5);
    let mid = Vec3::new(0., 1. + rise, 0.);
    assert!((scene.effects.arc_head(id).unwrap() - mid).length() < 1e-4);
    let img_mid = look(&r, &scene, &[], eye, at)?;
    let p_mid = project(eye, at, scene.draw_distance, mid, (img_mid.width(), img_mid.height()));
    assert!(luma(mean_rgb(&img_mid, p_mid.0, p_mid.1, 2)) > 150., "head missing at apex");

    let quarter_parabola = from.lerp(to, 0.35) + Vec3::Y * (4. * rise * 0.35 * 0.65);
    let p_q = project(eye, at, scene.draw_distance, quarter_parabola, (img_mid.width(), img_mid.height()));
    assert!(luma(mean_rgb(&img_mid, p_q.0, p_q.1, 2)) > 55., "ribbon missing along parabola");
    let p_straight = project(eye, at, scene.draw_distance, Vec3::new(-1.2, 1., 0.), (img_mid.width(), img_mid.height()));
    assert!(luma(mean_rgb(&img_mid, p_straight.0, p_straight.1, 2)) < 35., "straight line below parabola should be dark");

    // Retarget mid-flight: head does not jump, and arrives at new target.
    let new_to = Vec3::new(4., 3.2, 0.);
    let before_retarget = scene.effects.arc_head(id).unwrap();
    assert!(scene.effects.set_arc_end(id, new_to));
    let after_retarget = scene.effects.arc_head(id).unwrap();
    assert!(
        (after_retarget - before_retarget).length() < 1e-5,
        "head jumped on set_arc_end: {before_retarget} -> {after_retarget}"
    );

    scene.advance(travel * 0.49);
    let near_end = scene.effects.arc_head(id).unwrap();
    assert!(
        (near_end - new_to).length() < 0.2,
        "head did not reach retargeted end: {near_end} vs {new_to}"
    );
    let img_end = look(&r, &scene, &[], eye, at)?;
    let p_new_to = project(eye, at, scene.draw_distance, new_to, (img_end.width(), img_end.height()));
    assert!(luma(mean_rgb(&img_end, p_new_to.0, p_new_to.1, 2)) > 140., "head missing at new_to");

    // Arrival: arc_head becomes None and the ribbon fades out cleanly.
    scene.advance(travel * 0.02);
    assert!(scene.effects.arc_head(id).is_none());
    assert_eq!(scene.effects.alive(), 1);
    scene.advance(0.5);
    assert_eq!(scene.effects.alive(), 0);
    Ok(())
}

#[test]
fn effects_sit_in_the_world() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.enable_post(Settings::default());
    let (vertices, indices) = ground(120, 4, 1.);
    let mut scene = Landscape::configured(&r, &vertices, &indices, &plain_grey(), false, true);
    scene.palette = Palette {
        ground_sun: Vec3::ZERO,
        model_sun: Vec3::ZERO,
        ground_fill: SkyFill::even(Vec3::splat(0.5)),
        model_fill: SkyFill::even(Vec3::splat(0.5)),
        zenith: Vec3::splat(0.05),
        horizon: Vec3::splat(0.05),
        haze: Haze {
            near: 25.,
            far: 180.,
            origin: Origin::Camera,
            ..Haze::default()
        },
        ..Palette::default()
    };

    // Wall at z = -5, beam behind it at z = -7: wall hides the middle, ends stay visible.
    let wall = place(&r, Vec3::new(2.2, 3., 0.4), [0.35, 0.35, 0.35], &[[0., 0., -5., 1., 0.]]);
    let models = [wall];
    let (eye, at) = (Vec3::new(0., 1.5, 4.), Vec3::new(0., 1.5, -6.));

    let wall_only = look(&r, &scene, &models, eye, at)?;
    scene.effects.beam(Beam {
        from: Vec3::new(-3.5, 1.5, -7.),
        to: Vec3::new(3.5, 1.5, -7.),
        width: [0.6, 0.6],
        along: Ramp {
            from: Vec4::new(0., 1., 0., 1.),
            to: Vec4::new(0., 1., 0., 1.),
        },
        over_life: Ramp::default(),
        life: 2.0,
        blend: Blend::Add,
        ..Default::default()
    });
    let behind = look(&r, &scene, &models, eye, at)?;
    let size = (behind.width(), behind.height());
    let mid_px = project(eye, at, scene.draw_distance, Vec3::new(0., 1.5, -5.), size);
    let left_px = project(eye, at, scene.draw_distance, Vec3::new(-2.8, 1.5, -7.), size);
    assert_eq!(
        wall_only.get_pixel(mid_px.0, mid_px.1),
        behind.get_pixel(mid_px.0, mid_px.1),
        "wall in front must hide beam behind it"
    );
    assert!(
        mean_rgb(&behind, left_px.0, left_px.1, 2)[1]
            > mean_rgb(&wall_only, left_px.0, left_px.1, 2)[1] + 80.,
        "unoccluded beam end should be visible"
    );

    // Beam in front of wall (z = -3) draws over it.
    scene.effects.clear();
    scene.effects.beam(Beam {
        from: Vec3::new(-3., 1.5, -3.),
        to: Vec3::new(3., 1.5, -3.),
        width: [0.6, 0.6],
        along: Ramp {
            from: Vec4::new(0., 1., 0., 1.),
            to: Vec4::new(0., 1., 0., 1.),
        },
        over_life: Ramp::default(),
        life: 2.0,
        blend: Blend::Add,
        ..Default::default()
    });
    let in_front = look(&r, &scene, &models, eye, at)?;
    assert!(
        mean_rgb(&in_front, mid_px.0, mid_px.1, 2)[1]
            > mean_rgb(&wall_only, mid_px.0, mid_px.1, 2)[1] + 80.,
        "beam in front of wall must draw over it"
    );

    // Ambient occlusion on: an effect floating in open air does not write depth,
    // so the ground directly under it is left completely unshaded.
    scene.effects.clear();
    r.set_occlusion(Some(Occlusion::default()));
    let ao_eye = Vec3::new(0., 3.2, 6.);
    let ao_at = Vec3::new(0., 0., 0.);
    let ao_clean = look(&r, &scene, &[], ao_eye, ao_at)?;
    scene.effects.sprite(Sprite {
        at: Vec3::new(0., 1.6, 0.),
        size: [2.4, 2.4],
        over_life: Ramp {
            from: Vec4::new(1., 1., 1., 1.),
            to: Vec4::new(1., 1., 1., 1.),
        },
        life: 2.0,
        fill: Fill::Soft,
        blend: Blend::Alpha,
        facing: Facing::Camera,
        ..Default::default()
    });
    let ao_with_fx = look(&r, &scene, &[], ao_eye, ao_at)?;
    let ground_under = project(ao_eye, ao_at, scene.draw_distance, Vec3::new(0., 0., 0.8), size);
    let g_clean = luma(mean_rgb(&ao_clean, ground_under.0, ground_under.1, 4));
    let g_fx = luma(mean_rgb(&ao_with_fx, ground_under.0, ground_under.1, 4));
    assert!(
        (g_clean - g_fx).abs() < 1.5,
        "effect in open air must not cause AO shading on ground below: clean={g_clean:.1} fx={g_fx:.1}"
    );
    r.set_occlusion(None);

    // Haze fades a far beam (both additive and alpha). Restore daytime horizon for alpha haze.
    scene.palette.horizon = Palette::default().horizon;
    scene.palette.zenith = Palette::default().zenith;
    for blend in [Blend::Add, Blend::Alpha] {
        scene.effects.clear();
        let near_z = -12.;
        let far_z = -140.;
        let haze_eye = Vec3::new(0., 2., 0.);
        let haze_at = Vec3::new(0., 2., -50.);
        let bg = look(&r, &scene, &[], haze_eye, haze_at)?;
        scene.effects.beam(Beam {
            from: Vec3::new(-4., 2., near_z),
            to: Vec3::new(-0.5, 2., near_z),
            width: [0.8, 0.8],
            along: Ramp {
                from: Vec4::new(1., 0.1, 0.1, 1.),
                to: Vec4::new(1., 0.1, 0.1, 1.),
            },
            over_life: Ramp::default(),
            life: 2.0,
            blend,
            ..Default::default()
        });
        scene.effects.beam(Beam {
            from: Vec3::new(4., 2., far_z),
            to: Vec3::new(30., 2., far_z),
            width: [9.0, 9.0],
            along: Ramp {
                from: Vec4::new(1., 0.1, 0.1, 1.),
                to: Vec4::new(1., 0.1, 0.1, 1.),
            },
            over_life: Ramp::default(),
            life: 2.0,
            blend,
            ..Default::default()
        });
        let img = look(&r, &scene, &[], haze_eye, haze_at)?;
        let near_px = project(haze_eye, haze_at, scene.draw_distance, Vec3::new(-2.2, 2., near_z), size);
        let far_px = project(haze_eye, haze_at, scene.draw_distance, Vec3::new(17., 2., far_z), size);
        let near_c = mean_rgb(&img, near_px.0, near_px.1, 2);
        let far_c = mean_rgb(&img, far_px.0, far_px.1, 2);
        let near_bg = mean_rgb(&bg, near_px.0, near_px.1, 2);
        let far_bg = mean_rgb(&bg, far_px.0, far_px.1, 2);
        // Red contrast above blue/background must drop dramatically at 140 m.
        let near_redness = (near_c[0] - near_bg[0]).abs() + (near_c[0] - near_c[2]).max(0.);
        let far_redness = (far_c[0] - far_bg[0]).abs() + (far_c[0] - far_c[2]).max(0.);
        assert!(
            far_redness < near_redness * 0.55,
            "{blend:?}: far beam did not fade with haze: near={near_c:?} far={far_c:?}"
        );
    }
    Ok(())
}

#[test]
fn additive_and_alpha_blend_as_named() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let (vertices, indices) = ground(40, 2, 1.);
    let mut scene = Landscape::configured(&r, &vertices, &indices, &plain_grey(), false, true);
    scene.palette = Palette {
        ground_sun: Vec3::ZERO,
        model_sun: Vec3::ZERO,
        ground_fill: SkyFill::even(Vec3::splat(0.45)),
        model_fill: SkyFill::even(Vec3::splat(0.45)),
        haze: Haze {
            near: 200.,
            far: 400.,
            origin: Origin::Camera,
            ..Haze::default()
        },
        ..Palette::default()
    };
    let wall = place(&r, Vec3::new(12., 6., 0.5), [0.5, 0.5, 0.5], &[[0., 0., -8., 1., 0.]]);
    let models = [wall];
    let (eye, at) = (Vec3::new(0., 2., 4.), Vec3::new(0., 2., -8.));
    let base = look(&r, &scene, &models, eye, at)?;
    let size = (base.width(), base.height());

    // Additive white beam on left: only brightens.
    // Alpha black sprite on right: darkens.
    let beam_at = Vec3::new(-2., 2., -4.);
    let dark_at = Vec3::new(2., 2., -4.);
    scene.effects.beam(Beam {
        from: Vec3::new(-3.2, 2., -4.),
        to: Vec3::new(-0.8, 2., -4.),
        width: [0.9, 0.9],
        along: Ramp {
            from: Vec4::new(0.5, 0.5, 0.5, 1.),
            to: Vec4::new(0.5, 0.5, 0.5, 1.),
        },
        over_life: Ramp::default(),
        life: 2.0,
        blend: Blend::Add,
        ..Default::default()
    });
    scene.effects.sprite(Sprite {
        at: dark_at,
        size: [1.8, 1.8],
        over_life: Ramp {
            from: Vec4::new(0., 0., 0., 0.9),
            to: Vec4::new(0., 0., 0., 0.9),
        },
        life: 2.0,
        fill: Fill::Soft,
        blend: Blend::Alpha,
        ..Default::default()
    });
    let blended = look(&r, &scene, &models, eye, at)?;
    let bp = project(eye, at, scene.draw_distance, beam_at, size);
    let dp = project(eye, at, scene.draw_distance, dark_at, size);
    let wall_l = luma(mean_rgb(&base, bp.0, bp.1, 3));
    let beam_l = luma(mean_rgb(&blended, bp.0, bp.1, 3));
    let dark_l = luma(mean_rgb(&blended, dp.0, dp.1, 3));
    assert!(beam_l > wall_l + 40., "additive white beam did not brighten: {wall_l:.1} -> {beam_l:.1}");
    assert!(dark_l < wall_l - 40., "alpha black sprite did not darken: {wall_l:.1} -> {dark_l:.1}");

    // Two overlapping alpha sprites: far one draws first so near one dominates the overlap.
    // Spawn near one FIRST to make sure sorting (not spawn order) decides draw order.
    let solid = RgbaImage::from_fn(16, 16, |_, _| Rgba([255, 255, 255, 255]));
    scene.set_effect_sheets(&r, &[solid]);
    let sheet_fill = Fill::Sheet {
        layer: 0,
        cols: 1,
        rows: 1,
        frames: 1,
        scroll: 0.,
    };
    for (red_near, label) in [(true, "red near"), (false, "blue near")] {
        scene.effects.clear();
        let (red_z, blue_z) = if red_near { (-3., -5.) } else { (-5., -3.) };
        // Always spawn the near one first in slot 0.
        if red_near {
            scene.effects.sprite(Sprite {
                at: Vec3::new(0., 2., red_z),
                size: [2.0, 2.0],
                over_life: Ramp { from: Vec4::new(1., 0., 0., 0.75), to: Vec4::new(1., 0., 0., 0.75) },
                life: 2.0,
                fill: sheet_fill,
                blend: Blend::Alpha,
                ..Default::default()
            });
            scene.effects.sprite(Sprite {
                at: Vec3::new(0., 2., blue_z),
                size: [2.5, 2.5],
                over_life: Ramp { from: Vec4::new(0., 0., 1., 0.75), to: Vec4::new(0., 0., 1., 0.75) },
                life: 2.0,
                fill: sheet_fill,
                blend: Blend::Alpha,
                ..Default::default()
            });
        } else {
            scene.effects.sprite(Sprite {
                at: Vec3::new(0., 2., blue_z),
                size: [2.0, 2.0],
                over_life: Ramp { from: Vec4::new(0., 0., 1., 0.75), to: Vec4::new(0., 0., 1., 0.75) },
                life: 2.0,
                fill: sheet_fill,
                blend: Blend::Alpha,
                ..Default::default()
            });
            scene.effects.sprite(Sprite {
                at: Vec3::new(0., 2., red_z),
                size: [2.5, 2.5],
                over_life: Ramp { from: Vec4::new(1., 0., 0., 0.75), to: Vec4::new(1., 0., 0., 0.75) },
                life: 2.0,
                fill: sheet_fill,
                blend: Blend::Alpha,
                ..Default::default()
            });
        }
        let img = look(&r, &scene, &models, eye, at)?;
        let cp = project(eye, at, scene.draw_distance, Vec3::new(0., 2., -4.), size);
        let c = mean_rgb(&img, cp.0, cp.1, 3);
        if red_near {
            assert!(c[0] > c[2] + 60., "{label}: expected red over blue, got {c:?}");
        } else {
            assert!(c[2] > c[0] + 60., "{label}: expected blue over red, got {c:?}");
        }
    }
    Ok(())
}

/// A channel that is interrupted, an aura that is dispelled, a heal that is cancelled:
/// `end` fades a beam and a sprite out from how they look now, stops an arc's head where
/// it is, and leaves nothing behind.
#[test]
fn ending_early_fades_out_and_frees_the_slot() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let (vertices, indices) = ground(40, 2, 1.);
    let mut scene = Landscape::configured(&r, &vertices, &indices, &plain_grey(), false, true);
    scene.palette = Palette {
        ground_sun: Vec3::ZERO,
        model_sun: Vec3::ZERO,
        ground_fill: SkyFill::even(Vec3::splat(0.45)),
        model_fill: SkyFill::even(Vec3::splat(0.45)),
        haze: Haze {
            near: 200.,
            far: 400.,
            origin: Origin::Camera,
            ..Haze::default()
        },
        ..Palette::default()
    };
    let wall = place(&r, Vec3::new(12., 6., 0.5), [0.2, 0.2, 0.2], &[[0., 0., -8., 1., 0.]]);
    let models = [wall];
    let (eye, at) = (Vec3::new(0., 2., 4.), Vec3::new(0., 2., -8.));
    let empty = look(&r, &scene, &models, eye, at)?;
    let size = (empty.width(), empty.height());
    let steady = Ramp {
        from: Vec4::new(0.5, 0.5, 0.5, 1.),
        to: Vec4::new(0.5, 0.5, 0.5, 1.),
    };
    let beam_at = Vec3::new(-2., 2., -4.);
    let ring_at = Vec3::new(2., 2., -4.);
    let beam = scene
        .effects
        .beam(Beam {
            from: Vec3::new(-3.2, 2., -4.),
            to: Vec3::new(-0.8, 2., -4.),
            width: [0.9, 0.9],
            along: steady,
            over_life: Ramp::default(),
            life: 100.,
            ..Default::default()
        })
        .unwrap();
    let ring = scene
        .effects
        .sprite(Sprite {
            at: ring_at,
            size: [1.8, 1.8],
            over_life: steady,
            life: 100.,
            ..Default::default()
        })
        .unwrap();
    let heal = scene
        .effects
        .arc(Arc {
            from: Vec3::new(-3., 0.5, -5.),
            to: Vec3::new(3., 0.5, -5.),
            rise: 2.,
            travel: 1.,
            ..Default::default()
        })
        .unwrap();
    scene.effects.advance(0.5);
    let bp = project(eye, at, scene.draw_distance, beam_at, size);
    let rp = project(eye, at, scene.draw_distance, ring_at, size);
    let glow = |image: &RgbaImage, p: (u32, u32)| luma(mean_rgb(image, p.0, p.1, 2)) - luma(mean_rgb(&empty, p.0, p.1, 2));
    let full = look(&r, &scene, &models, eye, at)?;
    let (beam_full, ring_full) = (glow(&full, bp), glow(&full, rp));
    assert!(beam_full > 40. && ring_full > 40., "not lit: beam {beam_full:.1}, ring {ring_full:.1}");

    let head = scene.effects.arc_head(heal).expect("the heal is mid-flight");
    assert!(scene.effects.end(beam, 0.4));
    assert!(scene.effects.end(ring, 0.4));
    assert!(scene.effects.end(heal, 0.));
    assert!(scene.effects.arc_head(heal).is_none(), "an ended arc has no head");
    assert!(!scene.effects.end(beam, f32::NAN));
    // Ending twice does not restart the fade.
    scene.effects.advance(0.2);
    assert!(scene.effects.end(beam, 0.4));
    let half = look(&r, &scene, &models, eye, at)?;
    for (name, now, before) in [("beam", glow(&half, bp), beam_full), ("ring", glow(&half, rp), ring_full)] {
        assert!(
            now > before * 0.25 && now < before * 0.75,
            "{name} is not about half faded: {now:.1} of {before:.1}"
        );
    }
    // The arc's ribbon stays where the head stopped and does not run on to the ally.
    let ally = project(eye, at, scene.draw_distance, Vec3::new(3., 0.5, -5.), size);
    assert!(glow(&half, ally).abs() < 2., "the cancelled heal still reached the ally");
    let _ = head;

    scene.effects.advance(0.25);
    assert!(!scene.effects.set_beam(beam, Vec3::ZERO, Vec3::Z), "the beam's id outlived its fade");
    assert!(!scene.effects.set_sprite(ring, Vec3::ZERO));
    scene.effects.advance(2.);
    assert_eq!(scene.effects.alive(), 0);
    assert!(look(&r, &scene, &models, eye, at)? == empty, "something was left behind");

    // Zero seconds removes at once, and a stale id is refused.
    let quick = scene.effects.beam(Beam { life: 100., ..Default::default() }).unwrap();
    assert!(scene.effects.end(quick, 0.));
    assert_eq!(scene.effects.alive(), 0);
    assert!(!scene.effects.end(quick, 0.));
    Ok(())
}

#[test]
fn stepping_does_not_change_the_result() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let sheet = RgbaImage::from_fn(128, 64, |x, y| {
        let cell = (y / 32) * 4 + (x / 32);
        Rgba([(cell * 35 + 40) as u8, (220 - cell * 20) as u8, ((cell * 73) % 255) as u8, 255])
    });
    let (eye, at) = (Vec3::new(0., 2.2, 10.), Vec3::new(0., 1.8, 0.));

    let run = |steps: u32| -> anyhow::Result<RgbaImage> {
        let mut scene = dark_stage(&r);
        scene.set_effect_sheets(&r, std::slice::from_ref(&sheet));
        scene.effects.beam(Beam {
            from: Vec3::new(-4., 1.2, 0.),
            to: Vec3::new(-1., 2.4, 0.),
            width: [0.4, 0.25],
            along: Ramp {
                from: Vec4::new(1., 0.3, 0.1, 1.),
                to: Vec4::new(0.1, 0.6, 1., 1.),
            },
            over_life: Ramp {
                from: Vec4::ONE,
                to: Vec4::new(1., 1., 1., 0.2),
            },
            life: 2.0,
            fill: Fill::Sheet {
                layer: 0,
                cols: 1,
                rows: 1,
                frames: 1,
                scroll: 1.3,
            },
            blend: Blend::Add,
        });
        scene.effects.sprite(Sprite {
            at: Vec3::new(0., 2.0, 0.),
            size: [0.9, 1.8],
            rotation: 0.2,
            spin: 1.7,
            over_life: Ramp::default(),
            life: 2.0,
            fill: Fill::Sheet {
                layer: 0,
                cols: 4,
                rows: 2,
                frames: 8,
                scroll: 0.,
            },
            blend: Blend::Alpha,
            facing: Facing::Camera,
        });
        scene.effects.arc(Arc {
            from: Vec3::new(1., 0.8, 0.),
            to: Vec3::new(4.5, 1.2, 0.),
            rise: 2.0,
            travel: 1.4,
            trail: Trail {
                point_life: 0.55,
                width: [0.35, 0.05],
                along: Ramp {
                    from: Vec4::new(0.4, 1., 0.6, 1.),
                    to: Vec4::new(0.1, 0.4, 0.2, 0.),
                },
                fill: Fill::Soft,
                blend: Blend::Add,
            },
            head: Some(Sprite {
                size: [0.6, 0.6],
                over_life: Ramp::default(),
                life: 1.4,
                fill: Fill::Soft,
                blend: Blend::Add,
                ..Default::default()
            }),
        });
        // Trail fed at fixed times t = 0.0, 0.25, 0.50, 0.75, 1.00 across 4 quarters.
        let waypoints = [
            Vec3::new(-3., 3.0, -1.),
            Vec3::new(-1.5, 3.6, -1.),
            Vec3::new(0.5, 3.2, -1.),
            Vec3::new(2.2, 3.7, -1.),
            Vec3::new(3.5, 3.1, -1.),
        ];
        let tid = scene
            .effects
            .trail(
                Trail {
                    point_life: 0.9,
                    width: [0.4, 0.05],
                    along: Ramp {
                        from: Vec4::new(1., 0.8, 0.2, 1.),
                        to: Vec4::new(0.8, 0.2, 0.1, 0.),
                    },
                    fill: Fill::Soft,
                    blend: Blend::Add,
                },
                waypoints[0],
            )
            .unwrap();
        for q in 0..4 {
            let dt = 0.25 / steps as f32;
            for _ in 0..steps {
                scene.advance(dt);
            }
            scene.effects.trail_to(tid, waypoints[q + 1]);
        }
        look(&r, &scene, &[], eye, at)
    };

    let f1 = run(1)?;
    let f7 = run(7)?;
    let f60 = run(60)?;
    assert_eq!(f1.as_raw(), f7.as_raw(), "1 step vs 7 steps differed");
    assert_eq!(f1.as_raw(), f60.as_raw(), "1 step vs 60 steps differed");
    Ok(())
}

#[test]
fn pools_are_bounded_and_ids_go_stale() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = dark_stage(&r);

    // 257th beam returns None and counts as dropped.
    let mut first_beam = None;
    for i in 0..256 {
        let id = scene.effects.beam(Beam::default()).expect("slot available");
        if i == 0 {
            first_beam = Some(id);
        }
    }
    assert_eq!(scene.effects.alive(), 256);
    assert_eq!(scene.effects.dropped(), 0);
    assert!(scene.effects.beam(Beam::default()).is_none());
    assert_eq!(scene.effects.dropped(), 1);

    // Expire all beams, reuse slot 0, verify stale id fails every setter.
    scene.advance(Beam::default().life + 0.1);
    assert_eq!(scene.effects.alive(), 0);
    let stale_beam = first_beam.unwrap();
    let reused_beam = scene.effects.beam(Beam::default()).unwrap();
    assert_ne!(stale_beam, reused_beam);
    assert!(!scene.effects.set_beam(stale_beam, Vec3::ZERO, Vec3::X));
    assert!(!scene.effects.trail_to(stale_beam, Vec3::X));
    assert!(!scene.effects.end_trail(stale_beam));
    assert!(!scene.effects.set_sprite(stale_beam, Vec3::X));
    assert!(!scene.effects.set_arc_end(stale_beam, Vec3::X));
    assert!(scene.effects.arc_head(stale_beam).is_none());
    assert!(scene.effects.set_beam(reused_beam, Vec3::ZERO, Vec3::X));

    // Verify set_effect_sheets panics with a plain message past the device's layer limit.
    let limit = r.device().limits().max_texture_array_layers as usize;
    let too_many = vec![RgbaImage::new(1, 1); limit + 1];
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        scene.set_effect_sheets(&r, &too_many);
    }));
    assert!(panicked.is_err(), "expected panic past device layer limit ({limit})");
    Ok(())
}

#[test]
fn bloom_picks_up_bright_effects() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.enable_post(Settings {
        exposure: 1.0,
        tonemap: Tonemap::Aces,
        bloom: None,
        ..Settings::default()
    });
    let mut scene = dark_stage(&r);
    let (eye, at) = (Vec3::new(0., 1.5, 8.), Vec3::new(0., 1.5, 0.));
    let bg = look(&r, &scene, &[], eye, at)?;

    scene.effects.beam(Beam {
        from: Vec3::new(-3., 1.5, 0.),
        to: Vec3::new(3., 1.5, 0.),
        width: [0.3, 0.3],
        along: Ramp {
            from: Vec4::new(4.0, 2.8, 1.2, 1.),
            to: Vec4::new(4.0, 2.8, 1.2, 1.),
        },
        over_life: Ramp::default(),
        life: 2.0,
        fill: Fill::Soft,
        blend: Blend::Add,
    });
    let no_bloom = look(&r, &scene, &[], eye, at)?;

    r.post_settings().unwrap().bloom = Some(Bloom::default());
    let with_bloom = look(&r, &scene, &[], eye, at)?;

    // Beam geometric half-width at 8 m is ~11 px; sample 22 px above centreline (clearly outside).
    let (cx, cy) = project(eye, at, scene.draw_distance, Vec3::new(0., 1.5, 0.), (bg.width(), bg.height()));
    let halo_y = cy - 22;
    let bg_l = luma(mean_rgb(&bg, cx, halo_y, 2));
    let no_bloom_l = luma(mean_rgb(&no_bloom, cx, halo_y, 2));
    let bloom_l = luma(mean_rgb(&with_bloom, cx, halo_y, 2));

    assert!(
        (no_bloom_l - bg_l).abs() < 2.,
        "without bloom, pixels outside beam must match background: bg={bg_l:.1} no_bloom={no_bloom_l:.1}"
    );
    assert!(
        bloom_l > bg_l + 15.,
        "with bloom, HDR beam must glow beyond its geometric edge: bg={bg_l:.1} bloom={bloom_l:.1}"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Procedural effect art sheets & box-built figures for preview_of_ability_effects
// ---------------------------------------------------------------------------

fn f32_to_u8(v: f32) -> u8 {
    (v.clamp(0., 1.) * 255.).round() as u8
}

/// Linear [0..1] to sRGB [0..255].
fn lin_to_srgb(v: f32) -> u8 {
    let v = v.clamp(0., 1.);
    let s = if v <= 0.0031308 {
        v * 12.92
    } else {
        1.055 * v.powf(1. / 2.4) - 0.055
    };
    f32_to_u8(s)
}

/// Layer 0: scrolling energy beam streaks (seamless horizontally along U, soft fade top/bottom).
fn make_beam_sheet(w: u32, h: u32) -> RgbaImage {
    RgbaImage::from_fn(w, h, |px, py| {
        let u = px as f32 / w as f32;
        let v = py as f32 / (h - 1) as f32;
        let d = (v - 0.5) * 2.; // -1..1 across beam
        let env = (1. - d * d).max(0.).powf(1.6);

        // Hot central core filament with subtle harmonic ripple.
        let ripple = 0.06 * (u * TAU * 3.).sin() + 0.03 * (u * TAU * 7. + 1.1).cos();
        let core = (-((d - ripple) / 0.17).powi(2)).exp();

        // Two counter-twisting energy tendrils.
        let t1 = 0.34 * (u * TAU * 2.).sin();
        let t2 = -0.34 * (u * TAU * 2. + 0.8).sin();
        let strand1 = (-((d - t1) / 0.11).powi(2)).exp() * (0.65 + 0.35 * (u * TAU * 4.).cos());
        let strand2 = (-((d - t2) / 0.11).powi(2)).exp() * (0.65 + 0.35 * (u * TAU * 5. + 2.).sin());

        // Traveling bright energy knots along the beam.
        let pulse = 0.55 + 0.45 * (u * TAU * 2. + 0.4).sin().powi(2)
            + 0.35 * (u * TAU * 5. + 1.7).cos().powi(2);

        let intensity = (core * 1.15 * pulse + (strand1 + strand2) * 0.72) * env;
        let alpha = (env * (core * 0.95 + (strand1 + strand2) * 0.7 + 0.22)).clamp(0., 1.);
        let r = (intensity * 0.85 + core * 0.35).clamp(0., 1.);
        let g = (intensity * 0.96 + core * 0.25).clamp(0., 1.);
        let b = (intensity * 1.05 + 0.15 * env).clamp(0., 1.);
        Rgba([lin_to_srgb(r), lin_to_srgb(g), lin_to_srgb(b), f32_to_u8(alpha)])
    })
}

/// Layer 1: 4x2 radial impact burst flipbook (8 frames).
fn make_burst_sheet(w: u32, h: u32) -> RgbaImage {
    let (cw, ch) = (w / 4, h / 2);
    RgbaImage::from_fn(w, h, |px, py| {
        let col = (px / cw).min(3);
        let row = (py / ch).min(1);
        let frame = row * 4 + col;
        let prog = (frame as f32 + 0.5) / 8.;
        let lx = ((px % cw) as f32 + 0.5) / cw as f32 * 2. - 1.;
        let ly = ((py % ch) as f32 + 0.5) / ch as f32 * 2. - 1.;
        let r = (lx * lx + ly * ly).sqrt();
        let ang = ly.atan2(lx);

        // Expanding shockwave ring.
        let ring_r = 0.18 + prog * 0.68;
        let ring_w = 0.14 * (1. - prog * 0.45);
        let ring = (-((r - ring_r) / ring_w).powi(2)).exp() * (1. - prog * 0.65);

        // Sharp starburst rays.
        let spikes = (0.5 + 0.5 * (ang * 8. + prog * 1.2).cos()).powf(3.0)
            + 0.6 * (0.5 + 0.5 * (ang * 13. - prog * 2.1).sin()).powf(4.0);
        let ray_reach = 0.42 + prog * 0.52;
        let rays = spikes * (1. - (r / ray_reach).clamp(0., 1.)).powf(1.5) * (1. - prog * 0.5);

        // Hot core flash early in the burst.
        let core = (-(r / (0.28 * (1. - prog * 0.55))).powi(2)).exp() * (1. - prog * 0.7);

        let edge_fade = (1. - ((r - 0.85) / 0.15).clamp(0., 1.)).clamp(0., 1.);
        let v = (core * 1.3 + ring * 0.95 + rays * 0.85) * edge_fade;
        let alpha = (v * 1.15).clamp(0., 1.);
        Rgba([
            lin_to_srgb(v * 1.05),
            lin_to_srgb(v * 0.98),
            lin_to_srgb(v * 0.92),
            f32_to_u8(alpha),
        ])
    })
}

/// Layer 2: ornate arcane ground ring with inner ring, rune ticks and soft floor aura.
fn make_ring_sheet(w: u32, h: u32) -> RgbaImage {
    RgbaImage::from_fn(w, h, |px, py| {
        let lx = (px as f32 + 0.5) / w as f32 * 2. - 1.;
        let ly = (py as f32 + 0.5) / h as f32 * 2. - 1.;
        let r = (lx * lx + ly * ly).sqrt();
        let ang = ly.atan2(lx);

        let outer = (-((r - 0.84) / 0.045).powi(2)).exp();
        let inner = (-((r - 0.64) / 0.032).powi(2)).exp() * 0.75;
        // 12 radial rune marks between the two rings.
        let in_band = (-((r - 0.74) / 0.065).powi(2)).exp();
        let ticks = (0.5 + 0.5 * (ang * 12.).cos()).powf(6.) * in_band * 0.9;
        let sub_ticks = (0.5 + 0.5 * (ang * 24. + 0.5).sin()).powf(8.) * in_band * 0.45;
        // Soft inner glow disc.
        let aura = (1. - (r / 0.86).clamp(0., 1.)).powf(1.8) * 0.28;
        let edge_fade = (1. - ((r - 0.9) / 0.1).clamp(0., 1.)).clamp(0., 1.);

        let v = (outer * 1.15 + inner + ticks + sub_ticks + aura) * edge_fade;
        let alpha = v.clamp(0., 1.);
        let hot = (outer + ticks * 0.6).clamp(0., 1.);
        Rgba([
            lin_to_srgb((v * 0.85 + hot * 0.35).clamp(0., 1.)),
            lin_to_srgb((v * 0.95 + hot * 0.25).clamp(0., 1.)),
            lin_to_srgb((v * 1.0 + hot * 0.2).clamp(0., 1.)),
            f32_to_u8(alpha),
        ])
    })
}

/// Layer 3: weapon-swing ribbon trail texture (bright razor edge + feathered wake).
fn make_trail_sheet(w: u32, h: u32) -> RgbaImage {
    RgbaImage::from_fn(w, h, |px, py| {
        let u = px as f32 / w as f32;
        let v = py as f32 / (h - 1) as f32;
        // Sharp bright outer blade edge near v = 0.22, feathered striations toward v = 0.9.
        let edge = (-((v - 0.22) / 0.09).powi(2)).exp();
        let wake = (1. - ((v - 0.22).max(0.) / 0.72).clamp(0., 1.)).powf(1.5)
            * (1. - ((0.22 - v).max(0.) / 0.22).clamp(0., 1.));
        let streaks = 0.6 + 0.4 * (v * 26. + (u * TAU * 2.).sin() * 1.4).sin().powi(2);
        let taper = (1. - u * 0.35).clamp(0., 1.);
        let edge_mask = (v / 0.08).clamp(0., 1.) * ((1. - v) / 0.12).clamp(0., 1.);

        let intensity = (edge * 1.25 + wake * streaks * 0.65) * taper * edge_mask;
        let alpha = (intensity * 1.1).clamp(0., 1.);
        Rgba([
            lin_to_srgb((intensity * 1.05 + edge * 0.3).clamp(0., 1.)),
            lin_to_srgb((intensity * 0.92 + edge * 0.3).clamp(0., 1.)),
            lin_to_srgb((intensity * 0.75 + edge * 0.35).clamp(0., 1.)),
            f32_to_u8(alpha),
        ])
    })
}

/// Layer 4: 4x2 sweeping crescent slash flipbook (8 frames).
fn make_slash_sheet(w: u32, h: u32) -> RgbaImage {
    let (cw, ch) = (w / 4, h / 2);
    RgbaImage::from_fn(w, h, |px, py| {
        let col = (px / cw).min(3);
        let row = (py / ch).min(1);
        let frame = row * 4 + col;
        let prog = (frame as f32 + 0.5) / 8.;
        let lx = ((px % cw) as f32 + 0.5) / cw as f32 * 2. - 1.;
        let ly = ((py % ch) as f32 + 0.5) / ch as f32 * 2. - 1.;
        let r = (lx * lx + ly * ly).sqrt();
        let ang = ly.atan2(lx);

        // Crescent sweeping from -1.9 rad to +1.7 rad.
        let sweep_center = -1.2 + prog * 2.2;
        let mut da = ang - sweep_center;
        while da > PI {
            da -= TAU;
        }
        while da < -PI {
            da += TAU;
        }
        let arc_mask = (1. - (da.abs() / 1.45).clamp(0., 1.)).powf(1.3);
        let tip_thick = 0.06 + 0.16 * (1. - (da.abs() / 1.45).clamp(0., 1.));
        let ring_r = 0.55 + prog * 0.25;
        let crescent = (-((r - ring_r) / tip_thick).powi(2)).exp() * arc_mask;
        // Bright razor highlight on outer edge of crescent.
        let razor = (-((r - (ring_r + tip_thick * 0.45)) / 0.045).powi(2)).exp() * arc_mask;
        // Trailing feathered energy streaks inside the crescent.
        let inner_trail = if r < ring_r && r > ring_r - 0.36 {
            let f = 1. - (ring_r - r) / 0.36;
            f * f * arc_mask * (0.5 + 0.5 * (da * 14. + r * 18.).sin().powi(2)) * 0.55
        } else {
            0.
        };

        let fade = (1. - ((r - 0.88) / 0.12).clamp(0., 1.)).clamp(0., 1.)
            * (1. - (prog - 0.72).max(0.) / 0.28).clamp(0., 1.);
        let v = (crescent * 0.95 + razor * 1.15 + inner_trail) * fade;
        let alpha = (v * 1.2).clamp(0., 1.);
        Rgba([
            lin_to_srgb((v * 1.05 + razor * 0.35).clamp(0., 1.)),
            lin_to_srgb((v * 0.95 + razor * 0.35).clamp(0., 1.)),
            lin_to_srgb((v * 0.8 + razor * 0.35).clamp(0., 1.)),
            f32_to_u8(alpha),
        ])
    })
}

/// Layer 5: 2x2 luminous heal-orb starburst flipbook (4 frames).
fn make_orb_sheet(w: u32, h: u32) -> RgbaImage {
    let (cw, ch) = (w / 2, h / 2);
    RgbaImage::from_fn(w, h, |px, py| {
        let col = (px / cw).min(1);
        let row = (py / ch).min(1);
        let frame = row * 2 + col;
        let rot = frame as f32 * 0.45;
        let lx = ((px % cw) as f32 + 0.5) / cw as f32 * 2. - 1.;
        let ly = ((py % ch) as f32 + 0.5) / ch as f32 * 2. - 1.;
        let r = (lx * lx + ly * ly).sqrt();
        let ang = ly.atan2(lx) + rot;

        let core = (-(r / 0.24).powi(2)).exp();
        let halo = (-(r / 0.54).powi(2)).exp() * 0.55;
        let star = (0.5 + 0.5 * (ang * 4.).cos()).powf(6.) * (1. - (r / 0.88).clamp(0., 1.)).powf(1.4) * 0.9;
        let edge_fade = (1. - ((r - 0.85) / 0.15).clamp(0., 1.)).clamp(0., 1.);
        let v = (core * 1.3 + halo + star) * edge_fade;
        let alpha = v.clamp(0., 1.);
        Rgba([
            lin_to_srgb((v * 0.95 + core * 0.35).clamp(0., 1.)),
            lin_to_srgb((v * 1.05 + core * 0.25).clamp(0., 1.)),
            lin_to_srgb((v * 0.78 + core * 0.35).clamp(0., 1.)),
            f32_to_u8(alpha),
        ])
    })
}

/// Box-built caster figure (standing on y = 0, facing +X, holding an outstretched staff).
fn caster_mesh() -> Vec<[f32; 6]> {
    let robe = [0.16, 0.22, 0.36];
    let trim = [0.62, 0.52, 0.24];
    let skin = [0.68, 0.52, 0.40];
    let wood = [0.28, 0.18, 0.10];
    let crystal = [0.35, 0.85, 1.0];
    let mut m = vec![];
    // Boots & lower robe skirt.
    add_box(&mut m, Vec3::new(0., 0., -0.14), Vec3::new(0.24, 0.32, 0.18), [0.12, 0.10, 0.09]);
    add_box(&mut m, Vec3::new(0., 0., 0.14), Vec3::new(0.24, 0.32, 0.18), [0.12, 0.10, 0.09]);
    add_box(&mut m, Vec3::new(0., 0.22, 0.), Vec3::new(0.42, 0.68, 0.50), robe);
    // Torso, mantle & belt trim.
    add_box(&mut m, Vec3::new(0., 0.86, 0.), Vec3::new(0.38, 0.58, 0.48), robe);
    add_box(&mut m, Vec3::new(0., 0.86, 0.), Vec3::new(0.41, 0.10, 0.52), trim);
    add_box(&mut m, Vec3::new(-0.04, 1.32, 0.), Vec3::new(0.46, 0.18, 0.62), [0.20, 0.28, 0.44]);
    // Head & hood.
    add_box(&mut m, Vec3::new(0.03, 1.48, 0.), Vec3::new(0.26, 0.28, 0.26), skin);
    add_box(&mut m, Vec3::new(-0.03, 1.54, 0.), Vec3::new(0.32, 0.32, 0.34), robe);
    // Raised casting arm & staff.
    add_box(&mut m, Vec3::new(0.30, 1.24, 0.26), Vec3::new(0.48, 0.14, 0.14), robe);
    add_box(&mut m, Vec3::new(0.20, 1.14, -0.28), Vec3::new(0.30, 0.14, 0.14), robe);
    add_box(&mut m, Vec3::new(0.56, 0.05, 0.28), Vec3::new(0.07, 1.95, 0.07), wood);
    add_box(&mut m, Vec3::new(0.56, 1.98, 0.28), Vec3::new(0.16, 0.22, 0.16), crystal);
    m
}

/// Box-built ally figure (standing on y = 0, facing -X, tunic + pauldrons + shield).
fn ally_mesh() -> Vec<[f32; 6]> {
    let tunic = [0.46, 0.34, 0.18];
    let leather = [0.26, 0.18, 0.12];
    let steel = [0.56, 0.60, 0.64];
    let skin = [0.70, 0.54, 0.42];
    let mut m = vec![];
    // Legs.
    add_box(&mut m, Vec3::new(0., 0., -0.15), Vec3::new(0.22, 0.78, 0.20), leather);
    add_box(&mut m, Vec3::new(0., 0., 0.15), Vec3::new(0.22, 0.78, 0.20), leather);
    // Torso & pauldrons.
    add_box(&mut m, Vec3::new(0., 0.78, 0.), Vec3::new(0.40, 0.66, 0.52), tunic);
    add_box(&mut m, Vec3::new(0., 1.32, -0.32), Vec3::new(0.28, 0.20, 0.22), steel);
    add_box(&mut m, Vec3::new(0., 1.32, 0.32), Vec3::new(0.28, 0.20, 0.22), steel);
    // Head & helm.
    add_box(&mut m, Vec3::new(-0.02, 1.46, 0.), Vec3::new(0.26, 0.28, 0.26), skin);
    add_box(&mut m, Vec3::new(0., 1.62, 0.), Vec3::new(0.32, 0.18, 0.32), steel);
    // Arms & shield on left arm.
    add_box(&mut m, Vec3::new(-0.18, 1.05, 0.32), Vec3::new(0.34, 0.15, 0.15), tunic);
    add_box(&mut m, Vec3::new(-0.14, 0.96, -0.32), Vec3::new(0.30, 0.15, 0.15), tunic);
    add_box(&mut m, Vec3::new(-0.34, 0.78, 0.38), Vec3::new(0.10, 0.68, 0.48), steel);
    m
}

/// Box-built training target dummy (wooden post, crossbeam, straw torso, painted target).
fn dummy_mesh() -> Vec<[f32; 6]> {
    let wood = [0.34, 0.22, 0.12];
    let straw = [0.72, 0.58, 0.28];
    let iron = [0.24, 0.25, 0.28];
    let target_red = [0.75, 0.18, 0.14];
    let mut m = vec![];
    add_box(&mut m, Vec3::new(0., 0., 0.), Vec3::new(0.55, 0.12, 0.55), wood);
    add_box(&mut m, Vec3::new(0., 0.12, 0.), Vec3::new(0.16, 1.65, 0.16), wood);
    add_box(&mut m, Vec3::new(0., 1.26, 0.), Vec3::new(0.14, 0.14, 1.15), wood);
    add_box(&mut m, Vec3::new(0., 0.78, 0.), Vec3::new(0.42, 0.76, 0.46), straw);
    add_box(&mut m, Vec3::new(0., 0.96, 0.), Vec3::new(0.45, 0.08, 0.49), iron);
    add_box(&mut m, Vec3::new(0., 1.36, 0.), Vec3::new(0.45, 0.08, 0.49), iron);
    add_box(&mut m, Vec3::new(0., 1.56, 0.), Vec3::new(0.30, 0.32, 0.30), straw);
    // Bullseye patch facing -X toward the caster.
    add_box(&mut m, Vec3::new(-0.23, 1.06, 0.), Vec3::new(0.04, 0.28, 0.28), target_red);
    m
}

#[test]
fn preview_of_ability_effects() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(640, 600);
    r.enable_post(Settings {
        exposure: 1.05,
        tonemap: Tonemap::Aces,
        bloom: Some(Bloom {
            threshold: 0.95,
            knee: 0.5,
            strength: 0.65,
        }),
        saturation: 1.08,
        contrast: 1.04,
        vignette: 0.16,
    });

    let (vertices, indices) = ground(40, 2, 1.);
    let mut scene = Landscape::configured(&r, &vertices, &indices, &cobbles(), true, true);
    scene.twilight = 0.62;
    scene.key_direction = Vec3::new(-0.55, 0.28, -0.78).normalize();
    scene.palette = Palette {
        ground_sun: Vec3::new(1.05, 0.56, 0.30),
        model_sun: Vec3::new(1.00, 0.54, 0.30),
        ground_fill: SkyFill {
            above: Vec3::new(0.14, 0.18, 0.32),
            below: Vec3::new(0.06, 0.05, 0.08),
        },
        model_fill: SkyFill {
            above: Vec3::new(0.16, 0.20, 0.35),
            below: Vec3::new(0.07, 0.06, 0.09),
        },
        dusk: Vec3::new(0.46, 0.22, 0.15),
        dusk_zenith: Some(Vec3::new(0.03, 0.06, 0.16)),
        haze: Haze {
            near: 22.,
            far: 95.,
            strength: 0.55,
            origin: Origin::Camera,
            ..Haze::default()
        },
        ..Palette::default()
    };

    let sheets = [
        make_beam_sheet(256, 256),  // 0: scrolling beam streaks
        make_burst_sheet(256, 256), // 1: 4x2 impact burst flipbook
        make_ring_sheet(256, 256),  // 2: arcane ground ring
        make_trail_sheet(256, 256), // 3: weapon swing trail streak
        make_slash_sheet(256, 256), // 4: 4x2 crescent slash flipbook
        make_orb_sheet(256, 256),   // 5: 2x2 luminous heal orb
    ];
    scene.set_effect_sheets(&r, &sheets);

    // Actors: caster at (-4, 0, 0), ally at (4, 0, 0) (8 m apart), dummy at (2.8, 0, -2.4).
    let caster_pos = Vec3::new(-4., 0., 0.);
    let ally_pos = Vec3::new(4., 0., 0.);
    let dummy_pos = Vec3::new(3.2, 0., -0.4);

    let mut caster = Batch::new(&r, &caster_mesh());
    caster.place(&r, &[[caster_pos.x, caster_pos.y, caster_pos.z, 1., 0.]]);
    let mut ally = Batch::new(&r, &ally_mesh());
    ally.place(&r, &[[ally_pos.x, ally_pos.y, ally_pos.z, 1., 0.]]);
    let mut dummy = Batch::new(&r, &dummy_mesh());
    dummy.place(&r, &[[dummy_pos.x, dummy_pos.y, dummy_pos.z, 1., 0.]]);

    // Low courtyard stone pillars & back wall to frame the dusk arena.
    let pillars = place(
        &r,
        Vec3::new(0.75, 3.2, 0.75),
        [0.34, 0.33, 0.35],
        &[
            [-7.5, 0., -7.5, 1., 0.],
            [-2.5, 0., -8.5, 1., 0.],
            [2.5, 0., -8.5, 1., 0.],
            [7.5, 0., -7.5, 1., 0.],
        ],
    );
    let low_wall = place(
        &r,
        Vec3::new(16., 1.1, 0.55),
        [0.30, 0.29, 0.31],
        &[[0., 0., -8.6, 1., 0.]],
    );

    let draw_panel = |scene: &Landscape,
                      models: &[Batch],
                      eye: Vec3,
                      at: Vec3,
                      caption: &str|
     -> anyhow::Result<RgbaImage> {
        let sight = Sight {
            eye,
            forward: (at - eye).normalize(),
        };
        scene.draw(&r, None, Vec3::ZERO, Camera::Walk { sight, models }, |ui| {
            ui.rect(Vec2::new(14., 576.), Vec2::new(980., 40.), [0.015, 0.02, 0.035], 0.84);
            ui.text(Vec2::new(32., 603.), caption, [0.95, 0.94, 0.90]);
        });
        r.readback()
    };

    // Panel 1: Channelled beam from caster's staff to dummy, impact burst flipbook & ground ring.
    scene.effects.clear();
    let staff_tip = caster_pos + Vec3::new(0.56, 2.02, 0.28);
    let dummy_hit = dummy_pos + Vec3::new(-0.24, 1.18, 0.);
    scene.lights = vec![
        Light::point(staff_tip, 5.5, Vec3::new(0.4, 1.4, 2.4)),
        Light::point(dummy_hit + Vec3::new(-0.3, 0.2, 0.), 6.5, Vec3::new(0.6, 1.8, 2.8)),
    ];
    scene.effects.beam(Beam {
        from: staff_tip,
        to: dummy_hit,
        width: [0.68, 0.88],
        along: Ramp {
            from: Vec4::new(0.28, 1.35, 3.2, 1.),
            to: Vec4::new(0.18, 1.05, 2.9, 1.),
        },
        over_life: Ramp::default(),
        life: 2.0,
        fill: Fill::Sheet {
            layer: 0,
            cols: 1,
            rows: 1,
            frames: 1,
            scroll: 2.4,
        },
        blend: Blend::Add,
    });
    // Crisp white-cyan inner core beam.
    scene.effects.beam(Beam {
        from: staff_tip,
        to: dummy_hit,
        width: [0.10, 0.15],
        along: Ramp {
            from: Vec4::new(2.2, 3.2, 4.4, 1.),
            to: Vec4::new(1.5, 2.7, 4.2, 1.),
        },
        over_life: Ramp::default(),
        life: 2.0,
        fill: Fill::Soft,
        blend: Blend::Add,
    });
    // Cast glow at staff tip.
    scene.effects.sprite(Sprite {
        at: staff_tip,
        size: [0.85, 0.95],
        rotation: 0.3,
        spin: 1.5,
        over_life: Ramp {
            from: Vec4::new(0.9, 2.2, 3.8, 1.),
            to: Vec4::new(0.9, 2.2, 3.8, 1.),
        },
        life: 2.0,
        fill: Fill::Sheet {
            layer: 5,
            cols: 2,
            rows: 2,
            frames: 4,
            scroll: 0.,
        },
        blend: Blend::Add,
        facing: Facing::Camera,
    });
    // Impact burst flipbook caught mid-burst on the dummy.
    scene.effects.sprite(Sprite {
        at: dummy_hit + Vec3::new(-0.18, 0.04, 0.25),
        size: [1.6, 2.8],
        rotation: 0.25,
        spin: 0.8,
        over_life: Ramp {
            from: Vec4::new(1.4, 2.6, 4.2, 1.),
            to: Vec4::new(0.4, 1.6, 3.4, 0.9),
        },
        life: 0.8,
        fill: Fill::Sheet {
            layer: 1,
            cols: 4,
            rows: 2,
            frames: 8,
            scroll: 0.,
        },
        blend: Blend::Add,
        facing: Facing::Camera,
    });
    // Ground ring under the target dummy.
    scene.effects.sprite(Sprite {
        at: dummy_pos + Vec3::new(0., 0.04, 0.),
        size: [2.6, 2.6],
        rotation: 0.2,
        spin: 0.5,
        over_life: Ramp {
            from: Vec4::new(0.4, 1.7, 3.1, 0.95),
            to: Vec4::new(0.4, 1.7, 3.1, 0.95),
        },
        life: 2.0,
        fill: Fill::Sheet {
            layer: 2,
            cols: 1,
            rows: 1,
            frames: 1,
            scroll: 0.,
        },
        blend: Blend::Add,
        facing: Facing::Up,
    });
    scene.advance(0.26);
    let models_p1 = [caster, dummy, pillars, low_wall];
    let panel1 = draw_panel(
        &scene,
        &models_p1,
        Vec3::new(-0.5, 3.4, 7.6),
        Vec3::new(-0.3, 1.25, -0.3),
        "1. Channelled beam, impact burst & ground ring",
    )?;

    // Panel 2: Weapon-swing ribbon trail in an arc in front of the caster + slash flipbook.
    scene.effects.clear();
    let swing_center = caster_pos + Vec3::new(0.25, 1.18, 0.0);
    let swing_r = 2.35;
    let swing_pos = |t: f32| {
        let a = -1.65 + t * 2.85;
        swing_center + Vec3::new(a.cos() * swing_r, 0.55 * (t - 0.35), a.sin() * swing_r)
    };
    scene.lights = vec![Light::point(
        swing_pos(0.85),
        6.5,
        Vec3::new(2.6, 1.05, 0.25),
    )];
    let tid = scene
        .effects
        .trail(
            Trail {
                point_life: 0.48,
                width: [0.85, 0.02],
                along: Ramp {
                    from: Vec4::new(2.9, 1.25, 0.24, 1.),
                    to: Vec4::new(1.6, 0.16, 0.03, 0.),
                },
                fill: Fill::Sheet {
                    layer: 3,
                    cols: 1,
                    rows: 1,
                    frames: 1,
                    scroll: 0.,
                },
                blend: Blend::Add,
            },
            swing_pos(0.),
        )
        .unwrap();
    let tid_core = scene
        .effects
        .trail(
            Trail {
                point_life: 0.36,
                width: [0.22, 0.01],
                along: Ramp {
                    from: Vec4::new(3.8, 2.8, 1.2, 1.),
                    to: Vec4::new(2.2, 0.55, 0.08, 0.),
                },
                fill: Fill::Soft,
                blend: Blend::Add,
            },
            swing_pos(0.),
        )
        .unwrap();
    let total_steps = 30;
    for i in 1..=total_steps {
        let t = i as f32 / total_steps as f32;
        let p = swing_pos(t);
        scene.effects.trail_to(tid, p);
        scene.effects.trail_to(tid_core, p);
        if i == 22 {
            // Spawn crescent slash flipbook late in the cleave so it catches mid-slash on the final frame.
            scene.effects.sprite(Sprite {
                at: swing_pos(0.95) + Vec3::new(0.18, 0.05, 0.08),
                size: [2.2, 2.9],
                rotation: -0.25,
                spin: 0.4,
                over_life: Ramp {
                    from: Vec4::new(3.0, 1.45, 0.32, 1.),
                    to: Vec4::new(1.8, 0.35, 0.08, 0.9),
                },
                life: 0.6,
                fill: Fill::Sheet {
                    layer: 4,
                    cols: 4,
                    rows: 2,
                    frames: 8,
                    scroll: 0.,
                },
                blend: Blend::Add,
                facing: Facing::Camera,
            });
        }
        scene.advance(1. / 60.);
    }
    let panel2 = draw_panel(
        &scene,
        &models_p1,
        Vec3::new(-1.3, 4.4, 4.9),
        Vec3::new(-2.4, 1.15, 0.45),
        "2. Weapon-swing ribbon trail & slash flipbook",
    )?;

    // Panel 3: Heal arc from caster to ally caught mid-flight, golden-green, head sprite & ally ring.
    scene.effects.clear();
    let heal_from = caster_pos + Vec3::new(0.56, 2.02, 0.28);
    let heal_to = ally_pos + Vec3::new(-0.2, 1.2, 0.);
    let arc_id = scene
        .effects
        .arc(Arc {
            from: heal_from,
            to: heal_to,
            rise: 2.6,
            travel: 0.9,
            trail: Trail {
                point_life: 0.56,
                width: [0.68, 0.08],
                along: Ramp {
                    from: Vec4::new(1.6, 3.4, 0.75, 1.),
                    to: Vec4::new(0.14, 1.9, 0.42, 0.),
                },
                fill: Fill::Sheet {
                    layer: 0,
                    cols: 1,
                    rows: 1,
                    frames: 1,
                    scroll: 1.8,
                },
                blend: Blend::Add,
            },
            head: Some(Sprite {
                at: Vec3::ZERO,
                size: [1.15, 1.45],
                rotation: 0.,
                spin: 2.2,
                over_life: Ramp {
                    from: Vec4::new(2.4, 3.8, 1.1, 1.),
                    to: Vec4::new(1.8, 3.4, 0.9, 1.),
                },
                life: 0.9,
                fill: Fill::Sheet {
                    layer: 5,
                    cols: 2,
                    rows: 2,
                    frames: 4,
                    scroll: 0.,
                },
                blend: Blend::Add,
                facing: Facing::Camera,
            }),
        })
        .unwrap();
    // Soft healing ground ring at the ally's feet.
    scene.effects.sprite(Sprite {
        at: ally_pos + Vec3::new(0., 0.04, 0.),
        size: [2.7, 2.7],
        rotation: 0.,
        spin: -0.45,
        over_life: Ramp {
            from: Vec4::new(0.55, 2.3, 0.75, 0.95),
            to: Vec4::new(0.55, 2.3, 0.75, 0.95),
        },
        life: 2.0,
        fill: Fill::Sheet {
            layer: 2,
            cols: 1,
            rows: 1,
            frames: 1,
            scroll: 0.,
        },
        blend: Blend::Add,
        facing: Facing::Up,
    });
    scene.advance(0.54);
    let head_now = scene.effects.arc_head(arc_id).expect("arc mid-flight");
    scene.lights = vec![
        Light::point(head_now, 7.0, Vec3::new(1.2, 2.4, 0.6)),
        Light::point(ally_pos + Vec3::new(0., 0.8, 0.), 5.5, Vec3::new(0.4, 1.6, 0.5)),
    ];
    let [caster, _dummy, pillars, low_wall] = models_p1;
    let models_p3 = [caster, ally, pillars, low_wall];
    let panel3 = draw_panel(
        &scene,
        &models_p3,
        Vec3::new(0., 3.6, 8.6),
        Vec3::new(0., 1.55, 0.),
        "3. Heal arc mid-flight, head orb & ally ring",
    )?;

    let mut sheet_out = RgbaImage::new(1920, 600);
    image::imageops::replace(&mut sheet_out, &panel1, 0, 0);
    image::imageops::replace(&mut sheet_out, &panel2, 640, 0);
    image::imageops::replace(&mut sheet_out, &panel3, 1280, 0);
    keep("ability-effects.png", &sheet_out);

    // Sanity check: each panel has abundant bright effect pixels above the dusk background.
    for (idx, panel) in [&panel1, &panel2, &panel3].into_iter().enumerate() {
        let bright = panel
            .pixels()
            .filter(|p| p.0[0].max(p.0[1]).max(p.0[2]) > 210)
            .count();
        assert!(
            bright > 2500,
            "panel {} has too few bright effect pixels ({bright})",
            idx + 1
        );
    }
    Ok(())
}

/// Wall time per offscreen frame at 1920x1200 with 4x MSAA and the post chain on:
/// 16 beams, 16 trails of 64 points, 64 sprites and 8 arcs alive at once.
#[test]
#[ignore = "timing run. Use --release --test effects cost_of_effects -- --ignored --nocapture"]
fn cost_of_effects() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(1920, 1200);
    r.enable_post(Settings {
        exposure: 1.0,
        tonemap: Tonemap::Aces,
        bloom: Some(Bloom::default()),
        saturation: 1.05,
        contrast: 1.04,
        vignette: 0.12,
    });

    let (vertices, indices) = ground(80, 4, 1.);
    let mut scene = Landscape::configured(&r, &vertices, &indices, &cobbles(), true, true);
    let sheets = [
        make_beam_sheet(256, 256),
        make_burst_sheet(256, 256),
        make_ring_sheet(256, 256),
    ];
    scene.set_effect_sheets(&r, &sheets);

    let pillars = place(
        &r,
        Vec3::new(0.8, 3., 0.8),
        [0.45, 0.44, 0.42],
        &[[-6., 0., -8., 1., 0.], [6., 0., -8., 1., 0.]],
    );
    let models = [pillars];
    let eye = Vec3::new(0., 4.5, 12.);
    let at = Vec3::new(0., 1.8, -4.);
    let camera = Camera::Walk {
        sight: Sight {
            eye,
            forward: (at - eye).normalize(),
        },
        models: &models,
    };

    let populate = |scene: &mut Landscape| {
        scene.effects.clear();
        for i in 0..16 {
            let x = (i as f32 - 7.5) * 0.9;
            scene.effects.beam(Beam {
                from: Vec3::new(x, 0.8, -2.),
                to: Vec3::new(x * 0.8, 3.2, -9.),
                width: [0.3, 0.35],
                along: Ramp {
                    from: Vec4::new(0.5, 2.2, 3.6, 1.),
                    to: Vec4::new(0.2, 1.2, 3.0, 1.),
                },
                over_life: Ramp::default(),
                life: 10.0,
                fill: Fill::Sheet {
                    layer: 0,
                    cols: 1,
                    rows: 1,
                    frames: 1,
                    scroll: 1.5,
                },
                blend: if i % 4 == 0 { Blend::Alpha } else { Blend::Add },
            });
        }
        let mut tids = Vec::with_capacity(16);
        for i in 0..16 {
            let x = (i as f32 - 7.5) * 0.85;
            let id = scene
                .effects
                .trail(
                    Trail {
                        point_life: 2.0,
                        width: [0.28, 0.04],
                        along: Ramp {
                            from: Vec4::new(2.8, 1.6, 0.4, 1.),
                            to: Vec4::new(1.2, 0.2, 0.1, 0.),
                        },
                        fill: Fill::Soft,
                        blend: if i % 4 == 0 { Blend::Alpha } else { Blend::Add },
                    },
                    Vec3::new(x, 1.2, -3.),
                )
                .unwrap();
            tids.push((id, x));
        }
        // Populate 64 sample points per trail.
        for step in 1..=64 {
            let a = step as f32 * 0.12;
            for &(id, x) in &tids {
                scene.effects.trail_to(
                    id,
                    Vec3::new(x + a.cos() * 0.7, 1.2 + a.sin() * 0.5, -3. - step as f32 * 0.08),
                );
            }
            scene.advance(1. / 32.);
        }
        for i in 0..64 {
            let row = (i / 8) as f32 - 3.5;
            let col = (i % 8) as f32 - 3.5;
            scene.effects.sprite(Sprite {
                at: Vec3::new(col * 1.4, 0.8 + (i % 3) as f32 * 0.9, -2. - row * 0.9),
                size: [0.9, 1.1],
                spin: 1.0,
                over_life: Ramp {
                    from: Vec4::new(1.2, 2.0, 2.8, 0.85),
                    to: Vec4::new(0.8, 1.4, 2.4, 0.85),
                },
                life: 10.0,
                fill: Fill::Sheet {
                    layer: if i % 2 == 0 { 1 } else { 2 },
                    cols: if i % 2 == 0 { 4 } else { 1 },
                    rows: if i % 2 == 0 { 2 } else { 1 },
                    frames: if i % 2 == 0 { 8 } else { 1 },
                    scroll: 0.,
                },
                blend: if i % 3 == 0 { Blend::Alpha } else { Blend::Add },
                facing: if i % 4 == 0 { Facing::Up } else { Facing::Camera },
                ..Default::default()
            });
        }
        for i in 0..8 {
            let z = -2. - i as f32 * 0.9;
            scene.effects.arc(Arc {
                from: Vec3::new(-5., 1.2, z),
                to: Vec3::new(5., 1.2, z),
                rise: 2.2,
                travel: 2.0,
                trail: Trail {
                    point_life: 1.0,
                    width: [0.35, 0.05],
                    along: Ramp {
                        from: Vec4::new(1.6, 3.0, 0.8, 1.),
                        to: Vec4::new(0.2, 1.2, 0.4, 0.),
                    },
                    fill: Fill::Soft,
                    blend: Blend::Add,
                },
                head: Some(Sprite {
                    size: [0.8, 0.8],
                    over_life: Ramp {
                        from: Vec4::new(2.2, 3.2, 1.2, 1.),
                        to: Vec4::new(2.2, 3.2, 1.2, 1.),
                    },
                    life: 2.0,
                    fill: Fill::Soft,
                    blend: Blend::Add,
                    ..Default::default()
                }),
            });
        }
        scene.advance(1.1);
        assert_eq!(scene.effects.alive(), 16 + 16 + 64 + 8);
    };

    let median = |v: &mut [f64]| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let burst = |scene: &mut Landscape, animate: bool, n: usize| -> f64 {
        let mut s = Vec::with_capacity(n);
        for _ in 0..n {
            if animate {
                // Force per-frame rebuild and upload as in live gameplay.
                scene.advance(1. / 600.);
            }
            let start = std::time::Instant::now();
            scene.draw(&r, None, Vec3::ZERO, camera, |_| {});
            r.device().poll(wgpu::Maintain::Wait);
            s.push(start.elapsed().as_secs_f64() * 1000.);
        }
        median(&mut s)
    };

    // Warm up GPU clocks.
    scene.effects.clear();
    let _ = burst(&mut scene, false, 10);
    populate(&mut scene);
    let _ = burst(&mut scene, true, 10);

    let mut offs = vec![];
    let mut ons = vec![];
    let mut deltas = vec![];
    for round in 0..12 {
        let (off, on) = if round % 2 == 0 {
            scene.effects.clear();
            let a = burst(&mut scene, false, 5);
            populate(&mut scene);
            let b = burst(&mut scene, true, 5);
            (a, b)
        } else {
            populate(&mut scene);
            let b = burst(&mut scene, true, 5);
            scene.effects.clear();
            let a = burst(&mut scene, false, 5);
            (a, b)
        };
        offs.push(off);
        ons.push(on);
        deltas.push(on - off);
    }
    let off = median(&mut offs);
    let on = median(&mut ons);
    let delta = median(&mut deltas);
    eprintln!(
        "1920x1200 4x MSAA median ms: effects off {off:.2}, on {on:.2}, paired delta {delta:.2} ms on {}",
        r.info.name
    );
    Ok(())
}

#[test]
fn layered_spells_replay_and_restore_the_background() -> anyhow::Result<()> {
    use world_viewer::vfx::Effect;
    let mut r = Renderer::headless()?;
    r.resize_frame(480, 300);
    r.enable_post(Settings {
        bloom: Some(Bloom::default()),
        tonemap: Tonemap::Aces,
        ..Default::default()
    });
    let mut scene = dark_stage(&r);
    let render = |scene: &Landscape| {
        look(&r, scene, &[], Vec3::new(0., 3., 4.), Vec3::Y * 0.65)
    };
    let blank = render(&scene)?;
    for fx in [Effect::storm(), Effect::ward(), Effect::ember(), Effect::cinders()] {
        let mut first = None;
        for hz in [30, 60] {
            let handle = scene.vfx.play(&fx, Vec3::new(-1., 4., 0.), Vec3::ZERO, 19).unwrap();
            for _ in 0..hz * 2 / 3 {
                scene.vfx.advance(1. / hz as f32);
            }
            let image = render(&scene)?;
            let bright = image.pixels().zip(blank.pixels()).filter(|(a,b)| {
                (0..3).any(|i| a[i].saturating_sub(b[i]) > 40)
            }).count();
            assert!(bright > 400, "only {bright} pixels lit");
            if let Some(previous) = &first {
                assert!(previous == &image, "frame cadence changed pixels");
            }
            first = Some(image);
            scene.vfx.stop(handle, true);
            assert!(render(&scene)? == blank, "residual light or geometry");
        }
    }
    Ok(())
}

#[test]
fn projected_decals_and_advanced_layers_restore_pixels() -> anyhow::Result<()> {
    use world_viewer::vfx::Effect;
    let mut r = Renderer::headless()?;
    r.resize_frame(384, 240);
    r.enable_post(Settings {
        tonemap: Tonemap::Aces,
        ..Default::default()
    });
    let mut scene = dark_stage(&r);
    let render = |s: &Landscape| look(&r, s, &[], Vec3::new(0., 3., 4.), Vec3::Y * 0.5);
    let blank = render(&scene)?;
    let mark = Effect::preset("runes")?;
    let id = scene.vfx.play(&mark, Vec3::ZERO, Vec3::ZERO, 42).unwrap();
    assert!(render(&scene)? != blank);
    assert!(scene.vfx.orient(id, Vec3::Z));
    assert!(render(&scene)? == blank, "vertical stamp leaked onto floor");
    let wall = [place(&r, Vec3::new(4., 3., 0.4), [0.35; 3], &[[0., 0., -0.2, 1., 0.]])];
    let hit = Vec3::Y * 1.5;
    let wall_view = |scene: &Landscape| look(&r, scene, &wall, hit + Vec3::Z * 4., hit);
    assert!(scene.vfx.retarget(id, hit, hit));
    let painted = wall_view(&scene)?;
    scene.vfx.stop(id, true);
    assert!(wall_view(&scene)? != painted, "oriented mark missing from wall");
    for debris in [true, false] {
        let fx = Effect::eruption().tuned(|recipe, a| {
            recipe.layers.clear();
            a.decals.clear();
            if debris {
                a.volumes.clear();
                a.debris.as_mut().unwrap().vortex = 12.;
                a.debris.as_mut().unwrap().emission = 0.91;
            } else {
                a.debris = None;
            }
        })?;
        scene.prepare_effect(&r, &fx);
        scene.prepare_effect(&r, &fx);
        assert_eq!(scene.vfx.stats().systems, 0);
        assert!(render(&scene)? == blank);
        let mut previous = None;
        for split in [false, true] {
            let id = scene.vfx.play(&fx, Vec3::ZERO, Vec3::ZERO, 42).unwrap();
            scene.vfx.advance(0.35);
            if split {
                render(&scene)?;
            }
            scene.vfx.advance(0.35);
            let image = render(&scene)?;
            assert_eq!(
                image != blank,
                !debris || r.info.backend != wgpu::Backend::Gl,
                "unexpected layer visibility, debris={debris}"
            );
            if let Some(prev) = previous {
                assert!(image == prev, "draw frequency changed simulation");
            }
            previous = Some(image);
            scene.access.reduced_motion = true;
            assert!(render(&scene)? == blank);
            scene.access.reduced_motion = false;
            scene.vfx.stop(id, true);
            assert!(render(&scene)? == blank);
        }
    }
    Ok(())
}

#[test]
#[ignore = "GPU timing, run alone on target hardware"]
fn preset_cost() -> anyhow::Result<()> {
    use world_viewer::vfx::Effect;
    let mut r = Renderer::headless()?;
    r.resize_frame(1920, 1080);
    r.enable_post(Settings {
        bloom: Some(Bloom::default()),
        tonemap: Tonemap::Aces,
        ..Default::default()
    });
    let mut scene = dark_stage(&r);
    let eye = Vec3::new(0., 3.46, 3.35);
    let sight = Sight {
        eye,
        forward: (Vec3::Y * 0.74 - eye).normalize(),
    };
    let draw = |scene: &mut Landscape| {
        let start = std::time::Instant::now();
        scene.advance(1. / 120.);
        scene.draw(
            &r,
            None,
            Vec3::ZERO,
            Camera::Walk { sight, models: &[] },
            |_| {},
        );
        r.device().poll(wgpu::Maintain::Wait);
        start.elapsed().as_secs_f64() * 1000.
    };
    eprintln!("1080p single sample, {} {:?}", r.info.name, r.info.backend);
    for name in ["empty", "runes", "eruption", "campfire", "empty"] {
        let fx = if name == "empty" {
            None
        } else {
            Some(Effect::preset(name)?)
        };
        let mut values = Vec::new();
        for _ in 0..5 {
            scene.vfx = Default::default();
            if let Some(fx) = &fx {
                scene.vfx.play(fx, Vec3::ZERO, Vec3::ZERO, 726);
            }
            scene.advance(0.5);
            scene.advance(0.3);
            draw(&mut scene);
            for _ in 0..8 {
                values.push(draw(&mut scene));
            }
        }
        values.sort_by(f64::total_cmp);
        eprintln!(
            "{name} median {:.2} ms p95 {:.2} ms",
            values[20], values[37]
        );
    }
    Ok(())
}

#[test]
fn painted_decals_resolve_by_name_and_filter_before_blending() -> anyhow::Result<()> {
    use world_viewer::vfx::Effect;
    let mut r = Renderer::headless()?;
    r.resize_frame(384, 240);
    let mut scene = dark_stage(&r);
    let json = r#"{"advanced":{"decals":[{"pattern":{"image":"glyph"},"life":1,"fade":0.5}]}}"#;
    assert!(Effect::parse(json).is_err());
    assert!(scene.parse_effect(json).is_err());
    // Top-left checkerboard of opaque red and fully transparent green.
    let glyph = RgbaImage::from_fn(512, 512, |x, y| {
        if x < 256 && y < 256 && (x + y) % 2 == 0 {
            Rgba([255, 0, 0, 255])
        } else {
            Rgba([0, 255, 0, 0])
        }
    });
    let blue = RgbaImage::from_pixel(1024, 1024, Rgba([0, 0, 255, 255]));
    let a = ("glyph", glyph.as_raw().as_slice(), 512, 512);
    let b = ("second", blue.as_raw().as_slice(), 1024, 1024);
    scene.decal_images(&r, &[b, a])?;
    assert!(scene.decal_images(&r, &[a, a]).is_err());
    assert!(
        scene
            .decal_images(&r, &[("bad", &[0u8; 4], 512, 512)])
            .is_err()
    );
    assert!(
        scene
            .parse_effect(&json.replace("glyph", "missing"))
            .is_err()
    );
    let fx = scene.parse_effect(json)?;
    let fx = scene
        .parse_effect(&fx.to_json()?)?
        .tuned(|_, extra| extra.decals[0].radius = 1.)?;
    let eye = Vec3::new(0., 4., 2.);
    let render = |s: &Landscape| look(&r, s, &[], eye, Vec3::ZERO);
    let sample = |img: &RgbaImage, x, z| {
        let (u, v) = project(
            eye,
            Vec3::ZERO,
            Sight::REACH,
            Vec3::new(x, 0., z),
            (384, 240),
        );
        mean_rgb(img, u, v, 2)
    };
    let blank = render(&scene)?;
    let h = scene.vfx.play(&fx, Vec3::ZERO, Vec3::ZERO, 2).unwrap();
    let image = render(&scene)?;
    let color = sample(&image, -0.8, -0.8);
    assert!(
        color[0] > 100. && color[1] < 30. && color[2] < 30.,
        "{color:?}"
    );
    assert_eq!(sample(&image, 0.5, 0.5), sample(&blank, 0.5, 0.5));
    scene.decal_images(&r, &[a, b])?;
    assert!(
        render(&scene)? == image,
        "reordering rebound the wrong image"
    );
    scene.vfx.advance(0.5);
    scene.vfx.advance(0.25);
    let faded = sample(&render(&scene)?, -0.8, -0.8);
    assert!(faded[0] > 30. && faded[0] < color[0]);
    scene.vfx.stop(h, true);
    assert!(render(&scene)? == blank);
    let glowing = fx.tuned(|_, extra| extra.decals[0].material.emission = Vec3::Z * 2.)?;
    let h = scene.vfx.play(&glowing, Vec3::ZERO, Vec3::ZERO, 2).unwrap();
    let lit = render(&scene)?;
    assert!(sample(&lit, -0.8, -0.8)[2] > color[2] + 80.);
    assert_eq!(sample(&lit, 0.5, 0.5), sample(&blank, 0.5, 0.5));
    scene.vfx.stop(h, true);
    assert!(render(&scene)? == blank);
    let second = scene.parse_effect(&json.replace("glyph", "second"))?;
    scene.vfx.play(&second, Vec3::ZERO, Vec3::ZERO, 2).unwrap();
    assert!(sample(&render(&scene)?, 0., 0.)[2] > 150.);
    scene.decal_images(&r, &[])?;
    assert!(render(&scene)? == blank);
    assert!(scene.parse_effect(json).is_err());
    Ok(())
}

#[test]
fn branching_ribbons_and_a_crumbling_wall() -> anyhow::Result<()> {
    use world_viewer::vfx::{
        Effect,
        fracture::{Piece, Structure, scatter},
    };
    let mut r = Renderer::headless()?;
    r.resize_frame(640, 400);
    r.enable_post(Settings {
        tonemap: Tonemap::Aces,
        bloom: Some(Bloom::default()),
        ..Default::default()
    });
    let mut scene = dark_stage(&r);
    let sheet = RgbaImage::from_fn(64, 64, |x, y| {
        Rgba([255, 255, 255, if (x + y) % 14 < 7 { 224 } else { 91 }])
    });
    scene.set_effect_sheets(&r, &[sheet]);
    let mut wall = Structure::new((0..35usize).map(|i| Piece {
        pose: glam::Affine3A::from_translation(Vec3::new(
            (i % 7) as f32 * 0.61 - 1.83,
            0.22 + (i / 7) as f32 * 0.44,
            0.,
        )),
        strength: 1.,
        support: i.checked_sub(7),
        clearance: 0.21,
    }))?;
    let mut batch = Batch::new(&r, &cube(Vec3::new(0.59, 0.425, 0.49), [0.48, 0.37, 0.3]));
    let render = |s: &Landscape, b: &Batch| {
        look(
            &r,
            s,
            std::slice::from_ref(b),
            Vec3::new(2.7, 3.3, 5.),
            Vec3::Y,
        )
    };
    batch.place_affine(&r, &wall.poses().collect::<Vec<_>>());
    let intact = render(&scene, &batch)?;
    let id = scene
        .effects
        .arc(Arc {
            from: Vec3::new(-2., 0.3, 1.9),
            to: Vec3::new(0., 0.25, 0.),
            rise: 1.3,
            travel: 0.65,
            trail: Trail {
                point_life: 0.82,
                width: [0.18, 0.04],
                along: Ramp {
                    from: Vec4::new(2., 4., 9., 1.),
                    to: Vec4::new(0.5, 0.1, 4., 0.75),
                },
                fill: Fill::Sheet {
                    layer: 0,
                    cols: 1,
                    rows: 1,
                    frames: 1,
                    scroll: 0.5,
                },
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap();
    scene.advance(0.28);
    assert!(
        scene
            .effects
            .fork(id, &[Vec3::ONE, Vec3::NAN], 0.65)
            .is_none()
    );
    assert_eq!(scene.effects.alive(), 1);
    let children = scene
        .effects
        .fork(id, &[Vec3::new(2., 1., 0.), Vec3::new(-1., 0., 0.)], 0.63)
        .unwrap();
    assert_eq!(
        scene.effects.arc_head(id),
        scene.effects.arc_head(children[0])
    );
    scene.advance(0.36);
    let fork = render(&scene, &batch)?;
    assert!(fork != intact);
    keep("fork.png", &fork);
    let events = wall.damage(Vec3::Y * 0.22, 1.16, 2.6, 3.);
    assert_eq!(events.len(), 15);
    assert_eq!(
        scatter(&events, &mut scene.vfx, &Effect::preset("masonry")?, 2),
        2
    );
    for _ in 0..30 {
        scene.advance(1. / 60.);
        wall.advance(1. / 60., |_, _| 0.);
    }
    batch.place_affine(&r, &wall.poses().collect::<Vec<_>>());
    let broken = render(&scene, &batch)?;
    assert!(broken != fork);
    keep("collapse.png", &broken);
    Ok(())
}

#[test]
fn volume_depth_respects_painted_holes_with_and_without_msaa() -> anyhow::Result<()> {
    use world_viewer::{
        paint::{Look, Paint, Surface, Wrap},
        vfx::Effect,
    };
    let mut r = Renderer::headless()?;
    r.resize_frame(384, 240);
    r.enable_post(Settings::default());
    let mask = RgbaImage::from_fn(64, 64, |x, _| {
        Rgba([255, 255, 255, if x < 32 { 255 } else { 0 }])
    });
    let paint = Paint::new(&r, &mask, [Wrap::Clamp; 2]);
    let surface = Surface::new(
        &r,
        &Look {
            base: Some(&paint),
            cutoff: Some(0.5),
            ..Default::default()
        },
    );
    let wall = cube(Vec3::new(6., 4., 0.1), [0.2; 3]);
    let uv: Vec<_> = wall.iter().map(|p| [p[0] / 6. + 0.5, 0.5]).collect();
    let mut wall = Batch::new(&r, &wall)
        .paint(&r, &uv, &[(0..wall.len() as u32, Some(surface))])
        .map_err(anyhow::Error::msg)?;
    wall.place(&r, &[[0., -1., 2., 1., 0.]]);
    let smoke = Effect::eruption().tuned(|recipe, extra| {
        recipe.layers.clear();
        extra.decals.clear();
        extra.debris = None;
        extra.volumes.truncate(1);
        let v = &mut extra.volumes[0];
        v.delay = 0.;
        v.life = 2.;
        v.offset = Vec3::ZERO;
        v.drift = Vec3::ZERO;
        v.radius = Vec3::splat(1.5);
        v.end_radius = v.radius;
        v.color = Vec3::new(1., 0.1, 0.1);
        v.heat = 8.;
        v.density = 5.;
        v.refraction = 0.;
    })?;
    let (vertices, indices) = ground(20, 4, 1.);
    let maps = dark_ground();
    let draw = |s: &Landscape| {
        look(
            &r,
            s,
            std::slice::from_ref(&wall),
            Vec3::new(0., 1., 5.),
            Vec3::Y,
        )
    };
    for multi in [false, true] {
        let mut stage = Landscape::configured(&r, &vertices, &indices, &maps, multi, true);
        let before = draw(&stage)?;
        stage.prepare_effect(&r, &smoke);
        assert!(draw(&stage)? == before);
        stage.vfx.play(&smoke, Vec3::Y, Vec3::Y, 42).unwrap();
        stage.vfx.advance(0.35);
        let after = draw(&stage)?;
        let changed = |x| before.get_pixel(x, 120)[0].abs_diff(after.get_pixel(x, 120)[0]);
        assert!(
            changed(168) <= 1,
            "volume crossed the opaque half, MSAA={multi}"
        );
        assert!(
            changed(216) > 30,
            "volume missing behind the hole, MSAA={multi}"
        );
    }
    Ok(())
}

#[test]
fn material_decals_light_fade_and_restore_each_receiver() -> anyhow::Result<()> {
    use world_viewer::{
        paint::{Look, Paint, Surface, Wrap},
        vfx::{DecalMaterial, Effect},
    };
    let mut r = Renderer::headless()?;
    r.resize_frame(384, 240);
    r.enable_post(Settings::default());
    let (v, ix) = ground(12, 2, 1.);
    let mut scene = Landscape::configured(&r, &v, &ix, &plain_grey(), false, true);
    scene.physical_ground = true;
    scene.key_direction = Vec3::new(-0.17, 0.8, -0.6).normalize();
    scene.palette = scene
        .palette
        .with_sun(Vec3::splat(0.55))
        .with_fill(Vec3::splat(0.32), Vec3::splat(0.14));
    let slab = cube(Vec3::new(6., 0.2, 5.), [0.32; 3]);
    let orm = Paint::linear(
        &r,
        &RgbaImage::from_pixel(2, 2, Rgba([255, 210, 0, 255])),
        [Wrap::Clamp; 2],
    );
    let painted = Surface::new(
        &r,
        &Look {
            rough: Some(&orm),
            ..Default::default()
        },
    );
    let mut textured = Batch::new(&r, &slab)
        .paint(&r, &[[0.; 2]; 36], &[(0..36, Some(painted))])
        .map_err(anyhow::Error::msg)?;
    let mut plain = Batch::new(&r, &slab);
    for model in [&mut textured, &mut plain] {
        model.place(&r, &[[0., -0.17, 0., 1., 0.]]);
    }
    let fx = Effect::preset("runes")?.tuned(|_, extra| {
        let d = &mut extra.decals[0];
        d.color = Vec4::ONE;
        d.spin = 0.;
        d.life = 1.;
        d.fade = 0.5;
        d.radius = 1.35;
    })?;
    let eye = Vec3::new(0., 3., 2.5);
    let changed = |a: &RgbaImage, b: &RgbaImage| {
        a.pixels()
            .zip(b.pixels())
            .filter(|(x, y)| x[0].abs_diff(y[0]) > 3)
            .count()
    };
    for (name, models) in [
        ("terrain", &[][..]),
        ("prop", std::slice::from_ref(&plain)),
        ("paint", std::slice::from_ref(&textured)),
    ] {
        let draw = |s: &Landscape| look(&r, s, models, eye, Vec3::ZERO);
        let blank = draw(&scene)?;
        let mut shot = |material: DecalMaterial| -> anyhow::Result<RgbaImage> {
            let effect = fx.tuned(|_, a| a.decals[0].material = material)?;
            let id = scene.vfx.play(&effect, Vec3::ZERO, Vec3::ZERO, 9).unwrap();
            let img = draw(&scene)?;
            scene.vfx.stop(id, true);
            Ok(img)
        };
        assert!(shot(Default::default())? == blank);
        let raised = shot(DecalMaterial {
            relief: 0.045,
            ..Default::default()
        })?;
        let inset = shot(DecalMaterial {
            relief: -0.045,
            ..Default::default()
        })?;
        assert!(changed(&raised, &inset) > 50, "relief on {name}");
        let finish = |ao, rough, metal| DecalMaterial {
            orm: Some(Vec3::new(ao, rough, metal)),
            ..Default::default()
        };
        let matte = shot(finish(1., 0.9, 0.))?;
        let glossy = shot(finish(1., 0.32, 0.))?;
        let occluded = shot(finish(0., 0.9, 0.))?;
        let metal = shot(finish(1., 0.32, 1.))?;
        assert!(changed(&matte, &glossy) > 20, "roughness on {name}");
        assert!(changed(&matte, &occluded) > 50, "occlusion on {name}");
        assert!(changed(&glossy, &metal) > 50, "metalness on {name}");
        let light = fx.tuned(|_, a| a.decals[0].material.emission = Vec3::X * 0.6)?;
        let id = scene.vfx.play(&light, Vec3::ZERO, Vec3::ZERO, 9).unwrap();
        let bright = draw(&scene)?;
        assert!(changed(&bright, &blank) > 50, "emission on {name}");
        assert!(
            bright
                .pixels()
                .zip(blank.pixels())
                .all(|(a, b)| a[0] >= b[0] && a[1] == b[1] && a[2] == b[2])
        );
        scene.vfx.advance(0.5);
        scene.vfx.advance(0.25);
        let faded = draw(&scene)?;
        let sum = |img: &RgbaImage| img.pixels().map(|p| u64::from(p[0])).sum::<u64>();
        assert!(sum(&bright) > sum(&faded) && sum(&faded) > sum(&blank));
        scene.vfx.stop(id, true);
        assert!(draw(&scene)? == blank);
    }
    Ok(())
}

#[test]
fn material_decals_use_linear_maps_and_rebind_live_layers() -> anyhow::Result<()> {
    use world_viewer::vfx::Effect;
    let mut r = Renderer::headless()?;
    r.resize_frame(384, 240);
    let (v, ix) = ground(12, 2, 1.);
    let mut scene = Landscape::configured(&r, &v, &ix, &plain_grey(), false, true);
    scene.physical_ground = true;
    scene.key_direction = Vec3::new(0., 1., -1.).normalize();
    scene.palette = scene
        .palette
        .with_sun(Vec3::splat(0.6))
        .with_fill(Vec3::splat(0.12), Vec3::splat(0.12));
    let paint = RgbaImage::from_fn(512, 512, |x, _| {
        Rgba([115, 115, 115, if (64..448).contains(&x) { 255 } else { 0 }])
    });
    let emit = RgbaImage::from_fn(512, 512, |_, y| {
        Rgba([255, 0, 0, if y < 256 { 255 } else { 0 }])
    });
    // Alpha is intentionally zero on both linear maps.
    let normal = RgbaImage::from_pixel(512, 512, Rgba([128, 218, 218, 0]));
    let orm = RgbaImage::from_pixel(512, 512, Rgba([128, 172, 102, 0]));
    let a = ("paint", paint.as_raw().as_slice(), 512, 512);
    let b = ("heat", emit.as_raw().as_slice(), 512, 512);
    let c = ("tilt", normal.as_raw().as_slice(), 512, 512);
    let d = ("finish", orm.as_raw().as_slice(), 512, 512);
    let json = r#"{"advanced":{"decals":[{"pattern":{"image":"paint"},"material":{
        "normal_map":"tilt","orm_map":"finish","emission":[0.6,0.6,0.6],"emission_map":"heat"
    }}]}}"#;
    assert!(Effect::parse_with_images(json, &[a, b, c, d]).is_err());
    assert!(Effect::parse_with_textures(json, &[a, b], &[a, c, d]).is_err());
    let offline = Effect::parse_with_textures(json, &[a, b], &[c, d])?;
    scene.decal_textures(&r, &[a, b], &[c, d])?;
    let fx = scene.parse_effect(&offline.to_json()?)?;
    assert!(
        fx.tuned(|_, e| e.decals[0].material.normal_map = Some("paint".into()))
            .is_err()
    );
    let eye = Vec3::new(0., 3., 2.5);
    let draw = |s: &Landscape| look(&r, s, &[], eye, Vec3::ZERO);
    let sample = |img: &RgbaImage, x, z| {
        let (u, v) = project(
            eye,
            Vec3::ZERO,
            Sight::REACH,
            Vec3::new(x, 0., z),
            (384, 240),
        );
        mean_rgb(img, u, v, 2)
    };
    let blank = draw(&scene)?;
    let play =
        |scene: &mut Landscape, fx: &Effect| scene.vfx.play(fx, Vec3::ZERO, Vec3::ZERO, 4).unwrap();
    let h = play(&mut scene, &fx);
    let lit = draw(&scene)?;
    let top = sample(&lit, 0., -0.4);
    let bottom = sample(&lit, 0., 0.4);
    assert!(
        top[0] > top[1] + 60. && (bottom[0] - bottom[1]).abs() < 2.,
        "{top:?} {bottom:?}"
    );
    assert_eq!(sample(&lit, 0.9, -0.4), sample(&blank, 0.9, -0.4));
    scene.decal_textures(&r, &[b, a], &[d, c])?;
    assert!(draw(&scene)? == lit);
    scene.decal_textures(&r, &[b, a], &[d])?;
    assert!(draw(&scene)? == blank);
    scene.decal_textures(&r, &[a, b], &[c, d])?;
    assert!(draw(&scene)? == lit);
    scene.vfx.stop(h, true);
    // An opaque, colour-only stamp on terrain keeps its original post-lighting
    // blend. A later material stamp must still be able to paint over it.
    let legacy = fx.tuned(|_, e| e.decals[0].material = Default::default())?;
    let under = play(&mut scene, &legacy);
    let overlay = draw(&scene)?;
    let over = play(&mut scene, &fx);
    assert_eq!(sample(&draw(&scene)?, 0., 0.4), bottom);
    scene.vfx.stop(under, true);
    let over_legacy = play(&mut scene, &legacy);
    assert_eq!(sample(&draw(&scene)?, 0., 0.4), sample(&overlay, 0., 0.4));
    scene.vfx.stop(over_legacy, true);
    scene.vfx.stop(over, true);
    let rotated = fx.tuned(|_, e| e.decals[0].rotation = PI)?;
    let h = play(&mut scene, &rotated);
    let away = draw(&scene)?;
    let rotated_top = sample(&away, 0., -0.4);
    assert!(top[1] > rotated_top[1] + 15., "{top:?} {rotated_top:?}");
    assert!((rotated_top[0] - rotated_top[1]).abs() < 2.);
    scene.vfx.stop(h, true);
    let fixed = fx.tuned(|_, e| {
        let m = &mut e.decals[0].material;
        m.orm_map = None;
        m.orm = Some(Vec3::new(128., 172., 102.) / 255.);
    })?;
    let h = play(&mut scene, &fixed);
    let flat = draw(&scene)?;
    assert!(
        flat.as_raw()
            .iter()
            .zip(lit.as_raw())
            .all(|(a, b)| a.abs_diff(*b) <= 1)
    );
    scene.vfx.stop(h, true);
    assert!(draw(&scene)? == blank);
    Ok(())
}
