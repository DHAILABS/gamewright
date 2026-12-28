//! Cascaded sun shadows at distance, checked on real pixels.
//! Set GW_SHADOW_PREVIEWS to a directory to keep far-shadows.png.
use glam::{Mat4, Vec3};
use image::RgbaImage;
use world_viewer::{
    landscape::{Batch, Camera, Landscape, Sight},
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
fn look(
    r: &Renderer,
    scene: &Landscape,
    models: &[Batch],
    player: Vec3,
    eye: Vec3,
    at: Vec3,
) -> anyhow::Result<RgbaImage> {
    let sight = Sight {
        eye,
        forward: (at - eye).normalize(),
    };
    scene.draw(r, None, player, Camera::Walk { sight, models }, |_| {});
    r.readback()
}
fn keep(name: &str, image: &RgbaImage) {
    if let Some(dir) = std::env::var_os("GW_SHADOW_PREVIEWS") {
        image.save(std::path::Path::new(&dir).join(name)).unwrap();
    }
}
/// Project a world point onto a frame rendered with `look` at the given `draw_distance`.
fn project(eye: Vec3, at: Vec3, far: f32, p: Vec3, size: (u32, u32)) -> (u32, u32) {
    let proj = Mat4::perspective_rh(1.08, 1008. / 630., 0.06, far);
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
fn place_box(r: &Renderer, size: Vec3, color: [f32; 3], at: &[[f32; 5]]) -> Batch {
    let mut batch = Batch::new(r, &cube(size, color));
    batch.place(r, at);
    batch
}

#[test]
fn far_things_cast_shadows_when_the_game_asks() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = open_plain(&r, 500, 10);
    // Low sun from the west: shadows stretch ~2.6x height toward +X.
    scene.key_direction = Vec3::new(-0.9, 0.35, 0.0).normalize();
    let models = [
        place_box(&r, Vec3::new(2.5, 12., 2.5), [0.55; 3], &[[0., 0., -60., 1., 0.]]),
        place_box(&r, Vec3::new(4.0, 24., 4.0), [0.55; 3], &[[0., 0., -300., 1., 0.]]),
    ];

    // Cascade counts and clamping.
    for (reach, expected) in [
        (24., 1),
        (10., 1),
        (f32::NAN, 1),
        (f32::INFINITY, 1),
        (25., 2),
        (100., 2),
        (120., 2),
        (121., 3),
        (400., 3),
        (1024., 3),
        (5000., 3),
    ] {
        scene.shadow_reach = reach;
        assert_eq!(scene.shadow_cascades(), expected, "reach {reach}");
    }

    let sample_pair = |scene: &Landscape, eye: Vec3, at: Vec3, inside: Vec3, beside: Vec3| -> anyhow::Result<(f32, f32)> {
        let frame = look(&r, scene, &models, Vec3::ZERO, eye, at)?;
        let size = frame.dimensions();
        let (ix, iy) = project(eye, at, scene.draw_distance, inside, size);
        let (bx, by) = project(eye, at, scene.draw_distance, beside, size);
        Ok((luma(mean(&frame, ix, iy)), luma(mean(&frame, bx, by))))
    };
    let check_60 = |scene: &Landscape| {
        sample_pair(
            scene,
            Vec3::new(12., 25., -35.),
            Vec3::new(12., 0., -60.),
            Vec3::new(12., 0., -60.),
            Vec3::new(12., 0., -51.),
        )
    };
    let check_300 = |scene: &Landscape| {
        sample_pair(
            scene,
            Vec3::new(24., 45., -260.),
            Vec3::new(24., 0., -300.),
            Vec3::new(24., 0., -300.),
            Vec3::new(24., 0., -284.),
        )
    };

    // Default reach (24 m): neither 60 m nor 300 m casts.
    scene.shadow_reach = 24.;
    let (in60, out60) = check_60(&scene)?;
    let (in300, out300) = check_300(&scene)?;
    assert!((out60 - in60).abs() < 2., "default 60 m: {in60} vs {out60}");
    assert!((out300 - in300).abs() < 2., "default 300 m: {in300} vs {out300}");

    // Reach 100 m: 60 m casts, 300 m does not.
    scene.shadow_reach = 100.;
    let (in60, out60) = check_60(&scene)?;
    let (in300, out300) = check_300(&scene)?;
    assert!(out60 - in60 > 24., "reach 100 at 60 m: {in60} vs {out60}");
    assert!((out300 - in300).abs() < 2., "reach 100 at 300 m: {in300} vs {out300}");

    // Reach 400 m: both 60 m and 300 m cast.
    scene.shadow_reach = 400.;
    let (in60, out60) = check_60(&scene)?;
    let (in300, out300) = check_300(&scene)?;
    assert!(out60 - in60 > 24., "reach 400 at 60 m: {in60} vs {out60}");
    assert!(out300 - in300 > 24., "reach 400 at 300 m: {in300} vs {out300}");

    // A cutout panel at 60 m casts a shadow where solid and lets sun through its hole.
    let cutout_img = image::RgbaImage::from_fn(64, 64, |x, y| {
        if (16..48).contains(&x) && (16..48).contains(&y) {
            image::Rgba([255, 255, 255, 0])
        } else {
            image::Rgba([200, 200, 200, 255])
        }
    });
    let paint = world_viewer::paint::Paint::new(&r, &cutout_img, [world_viewer::paint::Wrap::Clamp; 2]);
    let surface = world_viewer::paint::Surface::new(
        &r,
        &world_viewer::paint::Look {
            base: Some(&paint),
            cutoff: Some(0.5),
            ..Default::default()
        },
    );
    let quad = [
        [0., 0., -6., 1., 1., 1.],
        [0., 12., -6., 1., 1., 1.],
        [0., 12., 6., 1., 1., 1.],
        [0., 0., -6., 1., 1., 1.],
        [0., 12., 6., 1., 1., 1.],
        [0., 0., 6., 1., 1., 1.],
    ];
    let uv = [[0., 1.], [0., 0.], [1., 0.], [0., 1.], [1., 0.], [1., 1.]];
    let mut screen = Batch::new(&r, &quad)
        .paint(&r, &uv, &[(0..6, Some(surface))])
        .map_err(anyhow::Error::msg)?;
    screen.place(&r, &[[0., 0., -60., 1., 0.]]);
    let eye = Vec3::new(16., 28., -35.);
    let at = Vec3::new(16., 0., -60.);
    let cut_frame = look(&r, &scene, &[screen], Vec3::ZERO, eye, at)?;
    let size = cut_frame.dimensions();
    // Centre of the 12 m panel at y=6 projects to x = 6 * 0.9 / 0.35 = 15.4 m (the hole).
    let (hx, hy) = project(eye, at, scene.draw_distance, Vec3::new(15.4, 0., -60.), size);
    // Solid side band at z = -55.5 projects to (15.4, 0, -55.5) (in shadow).
    let (sx, sy) = project(eye, at, scene.draw_distance, Vec3::new(15.4, 0., -55.5), size);
    let hole_lit = luma(mean(&cut_frame, hx, hy));
    let frame_dark = luma(mean(&cut_frame, sx, sy));
    assert!(
        hole_lit - frame_dark > 20.,
        "cutout at 60 m did not open its shadow: hole {hole_lit} vs frame {frame_dark}"
    );

    // An interior without sun gets no far shadows; one that lets sun in does.
    let dark_room = world_viewer::landscape::Interior::new(Vec3::ZERO, Vec3::splat(0.3));
    scene.interior = Some(dark_room);
    let (in60, out60) = check_60(&scene)?;
    assert!((out60 - in60).abs() < 2., "dark room had sun shadow: {in60} vs {out60}");
    let mut sunlit_room = dark_room;
    sunlit_room.sun = 1.;
    scene.interior = Some(sunlit_room);
    let (in60, out60) = check_60(&scene)?;
    assert!(out60 - in60 > 24., "sunlit room missed far shadow: {in60} vs {out60}");
    Ok(())
}

#[test]
fn the_default_is_untouched() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = open_plain(&r, 120, 4);
    scene.key_direction = Vec3::new(-0.8, 0.45, 0.1).normalize();
    let models = [
        place_box(&r, Vec3::new(1.2, 5., 1.2), [0.55; 3], &[[0., 0., -8., 1., 0.]]),
        place_box(&r, Vec3::new(2.5, 12., 2.5), [0.55; 3], &[[0., 0., -60., 1., 0.]]),
    ];
    let (eye, at) = (Vec3::new(3., 7., 4.), Vec3::new(2., 0., -8.));

    let untouched = look(&r, &scene, &models, Vec3::ZERO, eye, at)?;
    scene.shadow_reach = 24.;
    let explicit = look(&r, &scene, &models, Vec3::ZERO, eye, at)?;
    assert!(untouched == explicit, "explicit 24 m must be byte-identical to default");
    scene.shadow_reach = f32::NAN;
    assert!(untouched == look(&r, &scene, &models, Vec3::ZERO, eye, at)?, "NaN falls back to 24");
    scene.shadow_reach = 5.;
    assert!(untouched == look(&r, &scene, &models, Vec3::ZERO, eye, at)?, "below 24 clamps to 24");

    // With reach 400, every pixel well inside the 24 m near square (shadow and lit ground)
    // is byte-identical to the default frame.
    scene.shadow_reach = 400.;
    let far = look(&r, &scene, &models, Vec3::ZERO, eye, at)?;
    let size = untouched.dimensions();
    let (sx, sy) = project(eye, at, scene.draw_distance, Vec3::new(4., 0., -8.), size);
    let (lx, ly) = project(eye, at, scene.draw_distance, Vec3::new(-3., 0., -8.), size);
    // Confirm we really sampled both the near shadow and nearby lit ground.
    let (lit_val, dark_val) = (luma(mean(&untouched, lx, ly)), luma(mean(&untouched, sx, sy)));
    assert!(
        lit_val - dark_val > 24.,
        "expected a clear near shadow: lit {lit_val} vs dark {dark_val}"
    );
    for (cx, cy, label) in [(sx, sy, "near shadow"), (lx, ly, "near lit ground")] {
        for dy in -20i32..=20 {
            for dx in -20i32..=20 {
                let (x, y) = ((cx as i32 + dx) as u32, (cy as i32 + dy) as u32);
                assert_eq!(
                    far.get_pixel(x, y),
                    untouched.get_pixel(x, y),
                    "{label} pixel ({x}, {y}) changed under reach 400"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn a_far_shadow_stays_put_when_the_player_walks() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = open_plain(&r, 400, 10);
    scene.key_direction = Vec3::new(-0.85, 0.35, 0.2).normalize();
    scene.shadow_reach = 400.;
    let models = [
        place_box(&r, Vec3::new(2., 12., 2.), [0.55; 3], &[[0., 0., -65., 1., 0.]]),
        place_box(&r, Vec3::new(4., 24., 4.), [0.55; 3], &[[0., 0., -250., 1., 0.]]),
    ];

    // Check both cascade 1 (65 m) and cascade 2 (250 m) across 0.37 m player steps.
    let checks = [
        ("cascade 1", Vec3::new(10., 22., -42.), Vec3::new(10., 0., -65.), Vec3::new(10., 0., -67.5)),
        ("cascade 2", Vec3::new(20., 40., -215.), Vec3::new(20., 0., -250.), Vec3::new(20., 0., -255.)),
    ];
    for (label, eye, at, edge_world) in checks {
        let mut frames = vec![];
        for step in 0..6 {
            let player = Vec3::new(step as f32 * 0.37, 0., step as f32 * -0.23);
            frames.push(look(&r, &scene, &models, player, eye, at)?);
        }
        let size = frames[0].dimensions();
        let (cx, cy) = project(eye, at, scene.draw_distance, edge_world, size);
        let (x0, x1) = (cx - 40, cx + 40);
        let (y0, y1) = (cy - 40, cy + 40);
        // Verify the block actually straddles the shadow edge (both dark and bright pixels).
        let (mut lo, mut hi) = (255u8, 0u8);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let g = frames[0].get_pixel(x, y).0[1];
                lo = lo.min(g);
                hi = hi.max(g);
            }
        }
        assert!(hi - lo > 24, "{label}: block did not cross shadow edge ({lo}..{hi})");

        // Compare every step against step 0: allow at most a 1-pixel edge difference per column.
        for (step, frame) in frames.iter().enumerate().skip(1) {
            let mut max_col_diff = 0usize;
            for x in x0..=x1 {
                let mut diff_in_col = 0usize;
                for y in y0..=y1 {
                    let a = frames[0].get_pixel(x, y).0;
                    let b = frame.get_pixel(x, y).0;
                    if a.iter().zip(b).any(|(u, v)| u.abs_diff(v) > 2) {
                        diff_in_col += 1;
                    }
                }
                max_col_diff = max_col_diff.max(diff_in_col);
            }
            assert!(
                max_col_diff <= 1,
                "{label} step {step}: shadow edge moved by {max_col_diff} pixels"
            );
        }
    }
    Ok(())
}

#[test]
fn no_stripes_on_far_lit_ground_and_walls() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = open_plain(&r, 500, 10);
    scene.key_direction = Vec3::new(-0.85, 0.35, 0.2).normalize();
    let models = [
        // Posts at 60 m and 300 m to check contact at the foot.
        place_box(&r, Vec3::new(1.6, 12., 1.6), [0.55; 3], &[[0., 0., -60., 1., 0.]]),
        place_box(&r, Vec3::new(3.0, 24., 3.0), [0.55; 3], &[[0., 0., -300., 1., 0.]]),
        // Wide sun-facing walls (one square-ish, one leaning 45 deg) at 60 m and 300 m.
        // Mid-grey albedo keeps the lit face well below 255 so any acne stripe shows up.
        place_box(&r, Vec3::new(0.8, 12., 16.), [0.35; 3], &[[-20., 0., -60., 1., 0.]]),
        place_box(&r, Vec3::new(0.8, 12., 16.), [0.35; 3], &[[-20., 0., -85., 1., 0.7]]),
        place_box(&r, Vec3::new(1.6, 24., 36.), [0.35; 3], &[[-40., 0., -300., 1., 0.]]),
        place_box(&r, Vec3::new(1.6, 24., 36.), [0.35; 3], &[[-40., 0., -350., 1., 0.7]]),
    ];

    let shot_pair = |scene: &mut Landscape, eye: Vec3, at: Vec3| -> anyhow::Result<(RgbaImage, RgbaImage)> {
        scene.shadow_reach = 24.;
        let lit_ref = look(&r, scene, &models, Vec3::ZERO, eye, at)?;
        scene.shadow_reach = 400.;
        let far = look(&r, scene, &models, Vec3::ZERO, eye, at)?;
        Ok((lit_ref, far))
    };

    // 1. Open lit ground at 60 m and 300 m (clear of the walls' shadows): zero stripes.
    for (label, eye, at, origin, span) in [
        ("ground 60 m", Vec3::new(0., 28., -20.), Vec3::new(0., 0., -42.), Vec3::new(-10., 0., -42.), 8.),
        ("ground 300 m", Vec3::new(0., 50., -200.), Vec3::new(0., 0., -245.), Vec3::new(-20., 0., -245.), 20.),
    ] {
        let (lit_ref, far) = shot_pair(&mut scene, eye, at)?;
        let size = far.dimensions();
        for iz in -3..=3 {
            for ix in -3..=3 {
                let p = origin + Vec3::new(ix as f32 * span * 0.25, 0., iz as f32 * span * 0.25);
                let (x, y) = project(eye, at, scene.draw_distance, p, size);
                let a = lit_ref.get_pixel(x, y).0;
                let b = far.get_pixel(x, y).0;
                let diff = a.iter().zip(b).map(|(u, v)| u.abs_diff(v)).max().unwrap();
                assert!(diff <= 1, "{label} acne at {p}: ref {a:?} vs far {b:?}");
            }
        }
    }

    // 2. Sun-facing walls at 60 m and 300 m (square and angled): no self-shadowing stripes.
    let wall_checks = [
        ("wall 60 m", Vec3::new(-38., 6., -60.), Vec3::new(-20.4, 6., -60.), Vec3::new(-20.4, 6., -60.), Vec3::Z, 4., 3.),
        ("angled wall 60 m", Vec3::new(-38., 6., -75.), Vec3::new(-20.3, 6., -85.), Vec3::new(-20.3, 6., -85.), Vec3::new(-0.7f32.sin(), 0., 0.7f32.cos()), 4., 3.),
        ("wall 300 m", Vec3::new(-80., 12., -300.), Vec3::new(-40.8, 12., -300.), Vec3::new(-40.8, 12., -300.), Vec3::Z, 10., 6.),
        ("angled wall 300 m", Vec3::new(-80., 12., -328.), Vec3::new(-40.6, 12., -350.), Vec3::new(-40.6, 12., -350.), Vec3::new(-0.7f32.sin(), 0., 0.7f32.cos()), 10., 6.),
    ];
    for (label, eye, at, center, tangent, half_u, half_v) in wall_checks {
        let (lit_ref, far) = shot_pair(&mut scene, eye, at)?;
        let size = far.dimensions();
        for iv in -2..=2 {
            for iu in -3..=3 {
                let p = center
                    + tangent * (iu as f32 / 3. * half_u)
                    + Vec3::Y * (iv as f32 / 2. * half_v);
                let (x, y) = project(eye, at, scene.draw_distance, p, size);
                let a = lit_ref.get_pixel(x, y).0;
                let b = far.get_pixel(x, y).0;
                // No pixel on the sunward wall face may darken relative to the unshadowed reference.
                assert!(
                    b[0].saturating_add(2) >= a[0]
                        && b[1].saturating_add(2) >= a[1]
                        && b[2].saturating_add(2) >= a[2],
                    "{label} stripe at {p}: ref {a:?} vs far {b:?}"
                );
            }
        }
    }

    // 3. Contact at the foot of each post: shadow starts within 0.5 m at 60 m and 2 m at 300 m.
    // Shadow runs along (-key.x, 0, -key.z).normalize().
    let shadow_dir = Vec3::new(-scene.key_direction.x, 0., -scene.key_direction.z).normalize();
    let contact_checks = [
        ("post 60 m", Vec3::new(0., 0., -60.), 0.8 + 0.5, Vec3::new(3., 16., -44.), Vec3::new(3., 0., -54.)),
        ("post 300 m", Vec3::new(0., 0., -300.), 1.5 + 2.0, Vec3::new(8., 32., -265.), Vec3::new(8., 0., -286.)),
    ];
    for (label, base, dist, eye, beside) in contact_checks {
        let foot = base + shadow_dir * dist;
        let (lit_ref, far) = shot_pair(&mut scene, eye, foot)?;
        let size = far.dimensions();
        let (fx, fy) = project(eye, foot, scene.draw_distance, foot, size);
        let (bx, by) = project(eye, foot, scene.draw_distance, beside, size);
        let dark = luma(mean(&far, fx, fy));
        let open = luma(mean(&lit_ref, fx, fy));
        let side = luma(mean(&far, bx, by));
        assert!(
            open - dark > 24. && side - dark > 24.,
            "{label} peter-panning gap at {dist} m: dark {dark}, open {open}, side {side}"
        );
    }
    Ok(())
}

/// A box cannot shade its own sunward faces. Each face the sun reaches is looked at
/// from in front, and every point on it must be as bright with far shadows as without,
/// whether the sun is low, high or only grazes it.
#[test]
fn a_box_does_not_shade_its_own_lit_faces_at_any_sun() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = open_plain(&r, 500, 10);
    let suns = [
        Vec3::new(-0.98, 0.12, 0.15),
        Vec3::new(-0.85, 0.35, 0.2),
        Vec3::new(-0.5, 0.85, 0.1),
        Vec3::new(-0.1, 0.99, 0.05),
        Vec3::new(-0.12, 0.3, 0.94),
        Vec3::new(-0.6, 0.06, -0.8),
    ];
    let faces = [(Vec3::Y, Vec3::X, Vec3::Z), (Vec3::X, Vec3::Y, Vec3::Z), (Vec3::NEG_X, Vec3::Y, Vec3::Z), (Vec3::Z, Vec3::X, Vec3::Y), (Vec3::NEG_Z, Vec3::X, Vec3::Y)];
    for (centre, size) in [(Vec3::new(0., 0., -60.), Vec3::new(14., 8., 14.)), (Vec3::new(0., 0., -300.), Vec3::new(40., 20., 40.))] {
        let models = [place_box(&r, size, [0.35; 3], &[[centre.x, 0., centre.z, 1., 0.]])];
        let middle = centre + Vec3::Y * size.y * 0.5;
        let mut checked = 0;
        for sun in suns {
            let light = sun.normalize();
            scene.key_direction = light;
            for (normal, u, v) in faces {
                // From a sun that grazes it at three degrees up to one that faces it.
                if normal.dot(light) < 0.05 {
                    continue;
                }
                let face = middle + normal * (size * 0.5).dot(normal.abs());
                let eye = face + (normal + (Vec3::Y + Vec3::X * 0.3) * 0.35).normalize() * size.length() * 1.1;
                scene.shadow_reach = 24.;
                let plain = look(&r, &scene, &models, Vec3::ZERO, eye, face)?;
                scene.shadow_reach = 400.;
                let far = look(&r, &scene, &models, Vec3::ZERO, eye, face)?;
                let dims = far.dimensions();
                for i in -4..=4 {
                    for j in -4..=4 {
                        let p = face + u * (size.dot(u.abs()) * 0.105 * i as f32) + v * (size.dot(v.abs()) * 0.105 * j as f32);
                        let (x, y) = project(eye, face, scene.draw_distance, p, dims);
                        let (a, b) = (plain.get_pixel(x, y).0, far.get_pixel(x, y).0);
                        assert!(
                            (0..3).all(|c| b[c].saturating_add(2) >= a[c]),
                            "box at {} m, sun {sun}, face {normal}: {a:?} became {b:?} at {p}",
                            -centre.z
                        );
                        checked += 1;
                    }
                }
            }
        }
        assert!(checked >= 81 * 14, "{checked}");
    }
    Ok(())
}

#[test]
fn cascades_join_without_a_seam() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let mut scene = open_plain(&r, 300, 5);
    scene.key_direction = Vec3::new(-0.85, 0.4, 0.0).normalize();
    scene.shadow_reach = 400.;
    // A continuous wall running from z = -4 to z = -150 along x = 0.
    // Cascades for reach 400: 0 = 24 m (fade 19.2..24), 1 = 98 m (fade 78.4..98), 2 = 400 m.
    // Shadow reaches x = 1..22.25 along the full length of the wall.
    let models = [place_box(
        &r,
        Vec3::new(2., 10., 146.),
        [0.55; 3],
        &[[0., 0., -77., 1., 0.]],
    )];

    // Walk across cascade 0 -> 1 (z = -14..-32) and cascade 1 -> 2 (z = -68..-112).
    let joins = [
        ("0->1", Vec3::new(6., 30., -10.), Vec3::new(6., 0., -24.), -15., -31., 33, -21.5),
        ("1->2", Vec3::new(6., 55., -62.), Vec3::new(6., 0., -90.), -70., -110., 41, -88.0),
    ];
    for (label, eye, at, z_start, z_end, steps, cross_z) in joins {
        let frame = look(&r, &scene, &models, Vec3::ZERO, eye, at)?;
        let size = frame.dimensions();
        let mut dark_samples = vec![];
        let mut lit_samples = vec![];
        for i in 0..steps {
            let t = i as f32 / (steps - 1) as f32;
            let z = z_start + (z_end - z_start) * t;
            let (sx, sy) = project(eye, at, scene.draw_distance, Vec3::new(8., 0., z), size);
            let (lx, ly) = project(eye, at, scene.draw_distance, Vec3::new(-8., 0., z), size);
            dark_samples.push(luma(mean(&frame, sx, sy)));
            lit_samples.push(luma(mean(&frame, lx, ly)));
        }
        let dark_max = dark_samples.iter().copied().fold(0f32, f32::max);
        let dark_min = dark_samples.iter().copied().fold(255f32, f32::min);
        let lit_min = lit_samples.iter().copied().fold(255f32, f32::min);
        let lit_max = lit_samples.iter().copied().fold(0f32, f32::max);
        assert!(
            lit_min - dark_max > 35.,
            "{label}: lit gap in shadow strip (dark {dark_min}..{dark_max}, lit {lit_min}..{lit_max})"
        );
        assert!(
            dark_max - dark_min < 6. && lit_max - lit_min < 6.,
            "{label}: seam brightness jump (dark {dark_min}..{dark_max}, lit {lit_min}..{lit_max})"
        );

        // Cross the shadow's far edge at the blend midpoint: brightness rises once (no doubled band).
        let mut profile = vec![];
        for i in 0..25 {
            let x = 14. + i as f32 * 0.7;
            let (px, py) = project(eye, at, scene.draw_distance, Vec3::new(x, 0., cross_z), size);
            profile.push(luma(mean(&frame, px, py)));
        }
        assert!(
            profile.last().unwrap() - profile.first().unwrap() > 35.,
            "{label}: cross-edge profile did not exit shadow {profile:?}"
        );
        for w in profile.windows(2) {
            assert!(
                w[1] + 2.5 >= w[0],
                "{label}: doubled shadow band at z={cross_z}: {profile:?}"
            );
        }
    }
    Ok(())
}

/// A village of houses, towers and trees receding across grass under a low sun:
/// default 24 m shadows on the left, 400 m cascaded shadows on the right.
#[test]
fn preview_of_far_shadows() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(960, 600);
    let grass = png(|x, y| {
        let seed = (x / 16).wrapping_mul(73) ^ (y / 16).wrapping_mul(151);
        let tone = (seed.wrapping_mul(2654435761) >> 24) as u8 % 24;
        [62 + tone, 118 + tone, 44 + tone / 2, 255]
    });
    let maps: Maps = [[grass, png(|_, _| [128, 128, 255, 255]), png(|_, _| [255, 230, 0, 255])]; 6];
    let (vertices, indices) = ground(1200, 40, 1.);
    let mut scene = Landscape::configured(&r, &vertices, &indices, &maps, true, true);
    // Low afternoon sun from the left-front so shadows rake clearly across the village.
    scene.key_direction = Vec3::new(-0.84, 0.34, 0.22).normalize();
    scene.draw_distance = 1400.;
    scene.palette = Palette {
        zenith: Vec3::new(0.08, 0.30, 0.72),
        horizon: Vec3::new(0.62, 0.76, 0.90),
        haze: Haze {
            near: 200.,
            far: 1500.,
            strength: 0.75,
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
    let mut tops = vec![];
    // Deterministic village grid receding from 10 m to 360 m.
    for row in 0..14 {
        let z = -10. - row as f32 * 26.;
        for col in -4i32..=4 {
            let hash = ((row as u32).wrapping_mul(73) ^ (col as u32).wrapping_mul(151))
                .wrapping_mul(2654435761)
                >> 24;
            // Leave a central lane open so the cast shadows read cleanly on the grass.
            if col == 0 && row % 3 != 1 {
                continue;
            }
            let x = col as f32 * 22. + ((hash % 7) as f32 - 3.) * 1.6;
            let yaw = ((hash % 5) as f32 - 2.) * 0.12;
            if (row == 2 && col == -1) || (row == 5 && col == 1) || (row == 9 && col == -1) || (row == 12 && col == 1) {
                towers.push([x, 0., z, 1., yaw]);
            } else if hash.is_multiple_of(3) {
                let s = 0.85 + (hash % 5) as f32 * 0.1;
                trunks.push([x, 0., z, s, yaw]);
                crowns.push([x, 4.2 * s, z, s, yaw]);
                tops.push([x, 7.2 * s, z, s, yaw]);
            } else {
                houses.push([x, 0., z, 1., yaw]);
                roofs.push([x, 4.2, z, 1., yaw]);
                ridges.push([x, 5.4, z, 1., yaw]);
            }
        }
    }
    let models = [
        place_box(&r, Vec3::new(6.2, 4.2, 7.4), [0.82, 0.75, 0.62], &houses),
        place_box(&r, Vec3::new(7.0, 1.2, 8.2), [0.36, 0.17, 0.11], &roofs),
        place_box(&r, Vec3::new(4.2, 1.1, 7.8), [0.28, 0.13, 0.08], &ridges),
        place_box(&r, Vec3::new(3.4, 15.0, 3.4), [0.64, 0.62, 0.58], &towers),
        place_box(&r, Vec3::new(0.7, 4.5, 0.7), [0.30, 0.19, 0.11], &trunks),
        place_box(&r, Vec3::new(4.4, 3.4, 4.4), [0.16, 0.38, 0.14], &crowns),
        place_box(&r, Vec3::new(2.8, 2.6, 2.8), [0.20, 0.44, 0.16], &tops),
    ];

    let (eye, at) = (Vec3::new(10., 22., 26.), Vec3::new(4., 0., -115.));
    let before = look(&r, &scene, &models, Vec3::ZERO, eye, at)?;
    scene.shadow_reach = 400.;
    let after = look(&r, &scene, &models, Vec3::ZERO, eye, at)?;

    let mut sheet = RgbaImage::new(1920, 600);
    image::imageops::replace(&mut sheet, &before, 0, 0);
    image::imageops::replace(&mut sheet, &after, 960, 0);
    keep("far-shadows.png", &sheet);

    // Far scene (upper half below the horizon) gains substantial shadows; nothing brightens.
    let mut darker = 0usize;
    let mut brighter = 0usize;
    for y in 160..420 {
        for x in 0..960 {
            let a = before.get_pixel(x, y).0[1];
            let b = after.get_pixel(x, y).0[1];
            if b.saturating_add(10) < a {
                darker += 1;
            } else if b > a.saturating_add(2) {
                brighter += 1;
            }
        }
    }
    assert!(darker > 15_000 && brighter == 0, "darker={darker} brighter={brighter}");
    Ok(())
}

/// Wall time per offscreen frame at 1920x1200 with 4x MSAA and a few hundred casters.
#[test]
#[ignore = "timing run. Use --release -- --ignored --nocapture on an idle machine"]
fn cost_of_far_shadows() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(1920, 1200);
    let (vertices, indices) = ground(1000, 40, 1.);
    let mut scene = Landscape::configured(&r, &vertices, &indices, &plain(), true, true);
    scene.key_direction = Vec3::new(-0.84, 0.34, 0.22).normalize();
    scene.draw_distance = 1200.;
    scene.palette.haze = Haze {
        near: 200.,
        far: 1400.,
        origin: Origin::Camera,
        ..Haze::default()
    };
    let mut posts = vec![];
    let mut houses = vec![];
    for iz in -12..=12 {
        for ix in -12..=12 {
            let (x, z) = (ix as f32 * 30., iz as f32 * 30. - 10.);
            if (ix + iz) % 2 == 0 {
                houses.push([x, 0., z, 1., 0.2]);
            } else {
                posts.push([x, 0., z, 1., 0.]);
            }
        }
    }
    let total_casters = houses.len() + posts.len();
    let models = [
        place_box(&r, Vec3::new(6., 4.5, 7.), [0.75, 0.7, 0.6], &houses),
        place_box(&r, Vec3::new(1.2, 10., 1.2), [0.45, 0.4, 0.35], &posts),
    ];
    let sight = Sight {
        eye: Vec3::new(10., 22., 26.),
        forward: (Vec3::new(0., 0., -120.) - Vec3::new(10., 22., 26.)).normalize(),
    };
    let camera = Camera::Walk { sight, models: &models };
    // Warm up the GPU clocks before timing the three reach settings.
    for _ in 0..10 {
        scene.draw(&r, None, Vec3::ZERO, camera, |_| {});
        r.device().poll(wgpu::Maintain::Wait);
    }
    for reach in [24., 100., 400.] {
        scene.shadow_reach = reach;
        let mut samples = vec![];
        for i in 0..70 {
            let start = std::time::Instant::now();
            scene.draw(&r, None, Vec3::ZERO, camera, |_| {});
            r.device().poll(wgpu::Maintain::Wait);
            if i >= 10 {
                samples.push(start.elapsed().as_secs_f64() * 1000.);
            }
        }
        samples.sort_by(f64::total_cmp);
        let median = samples[samples.len() / 2];
        let n = scene.shadow_cascades();
        let word = if n == 1 { "cascade" } else { "cascades" };
        eprintln!(
            "1920x1200 4x MSAA {total_casters} casters reach {reach:3.0} m ({n} {word}): {median:.2} ms on {}",
            r.info.name
        );
    }
    Ok(())
}

#[test]
fn terrain_ridge_casts_near_and_across_cascades() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(448, 280);
    let (mut vertices, indices) = ground(80, 2, 1.);
    for v in &mut vertices {
        if v[0].abs() < 1. { v[1] = 4.; }
    }
    let mut s = Landscape::configured(&r, &vertices, &indices, &plain(), false, true);
    s.key_direction = Vec3::new(-0.9, 0.35, 0.).normalize();
    s.shadow_reach = 96.;
    s.palette.haze = Haze { near: 100., far: 200., ..Haze::default() };
    s.palette=s.palette.with_sun(Vec3::splat(1.6)).with_fill(Vec3::splat(0.15),Vec3::splat(0.1));
    for z in [0.,-53.] {
        let at = Vec3::new(5.,0.,z);
        let eye = at + Vec3::new(0.,8.,7.);
        let shot = |s: &Landscape| look(&r, s, &[], Vec3::ZERO, eye, at);
        let before = shot(&s)?;
        s.terrain_shadows = true;
        let shadow = shot(&s)?;
        let read = |img| luma(mean(img,224,140));
        assert!(read(&shadow) < read(&before) * 0.88,"z={z} {} {}", read(&shadow), read(&before));
        s.terrain_shadows = false;
        assert!(before == shot(&s)?);
    }
    Ok(())
}
