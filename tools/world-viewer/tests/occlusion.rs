//! Screen-space ambient occlusion in the post chain, checked on real pixels.
//! Set GW_OCCLUSION_PREVIEWS to a directory to keep ambient-occlusion.png.
use glam::{Mat4, Vec2, Vec3};
use image::RgbaImage;
use world_viewer::{
    landscape::{Batch, Camera, Fog, Interior, Landscape, Sight},
    paint::{Look, Surface},
    palette::{Fill, Haze, Origin, Palette},
    particles::Flame,
    post::{Bloom, Occlusion, Settings, Tonemap},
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
fn plain() -> Maps {
    let albedo = png(|_, _| [165, 165, 165, 255]);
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
        (mortar, (seed.wrapping_mul(2654435761) >> 24) as u8 % 44)
    };
    let albedo = png(|x, y| match stone(x, y) {
        (true, _) => [76, 72, 66, 255],
        (false, tone) => [138 + tone, 132 + tone, 122 + tone, 255],
    });
    let normal = png(|_, _| [128, 128, 255, 255]);
    let arm = png(|x, y| [if stone(x, y).0 { 130 } else { 255 }, 205, 0, 255]);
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
fn place(r: &Renderer, size: Vec3, color: [f32; 3], at: &[[f32; 5]]) -> Batch {
    let mut batch = Batch::new(r, &cube(size, color));
    batch.place(r, at);
    batch
}
/// Even overcast light with no sun, so brightness changes come only from occlusion.
fn overcast() -> Palette {
    Palette {
        ground_sun: Vec3::ZERO,
        model_sun: Vec3::ZERO,
        ground_fill: Fill::even(Vec3::splat(0.75)),
        model_fill: Fill::even(Vec3::splat(0.75)),
        haze: Haze {
            near: 200.,
            far: 400.,
            origin: Origin::Camera,
            ..Haze::default()
        },
        ..Palette::default()
    }
}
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
fn mean(image: &RgbaImage, x: u32, y: u32, half: u32) -> f32 {
    let mut sum = 0.;
    let mut n = 0.;
    for dy in y.saturating_sub(half)..=(y + half).min(image.height() - 1) {
        for dx in x.saturating_sub(half)..=(x + half).min(image.width() - 1) {
            let p = image.get_pixel(dx, dy).0;
            sum += (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.;
            n += 1.;
        }
    }
    sum / n
}
fn max_channel_diff(a: &RgbaImage, b: &RgbaImage) -> u8 {
    a.as_raw()
        .iter()
        .zip(b.as_raw())
        .map(|(x, y)| x.abs_diff(*y))
        .max()
        .unwrap_or(0)
}
fn look(r: &Renderer, scene: &Landscape, models: &[Batch], eye: Vec3, at: Vec3) -> anyhow::Result<RgbaImage> {
    let sight = Sight {
        eye,
        forward: (at - eye).normalize(),
    };
    scene.draw(r, None, Vec3::ZERO, Camera::Walk { sight, models }, |_| {});
    r.readback()
}
fn keep(name: &str, image: &RgbaImage) {
    if let Some(dir) = std::env::var_os("GW_OCCLUSION_PREVIEWS") {
        image.save(std::path::Path::new(&dir).join(name)).unwrap();
    }
}

/// A box on flat ground beside an inner corner of two walls, lit evenly.
fn corner_scene(r: &Renderer, msaa: bool) -> (Landscape, Vec<Batch>) {
    let (vertices, indices) = ground(40, 2, 1.);
    let mut scene = Landscape::configured(r, &vertices, &indices, &plain(), msaa, true);
    scene.palette = overcast();
    let models = vec![
        // Box sitting on the ground on the left.
        place(r, Vec3::new(1.4, 1.2, 1.4), [0.7, 0.7, 0.7], &[[-2.0, 0., 0., 1., 0.]]),
        // Back wall (front face at z = -2.5, x in [-1.5, 2.5]).
        place(r, Vec3::new(4.0, 3.0, 0.3), [0.7, 0.7, 0.7], &[[0.5, 0., -2.65, 1., 0.]]),
        // Right wall (left face at x = 2.5, z in [-2.5, 1.5]).
        place(r, Vec3::new(0.3, 3.0, 4.0), [0.7, 0.7, 0.7], &[[2.65, 0., -0.5, 1., 0.]]),
    ];
    (scene, models)
}

#[test]
fn corners_and_contacts_darken() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.enable_post(Settings::default());
    let (scene, models) = corner_scene(&r, false);
    let eye = Vec3::new(-0.2, 2.0, 4.5);
    let at = Vec3::new(0.4, 0.8, -1.2);
    let size = (r.extent().width, r.extent().height);
    let pt = |p: Vec3| project(eye, at, scene.draw_distance, p, size);

    let off = look(&r, &scene, &models, eye, at)?;
    r.set_occlusion(Some(Occlusion::default()));
    let on = look(&r, &scene, &models, eye, at)?;

    // Ground right beside the box's front foot vs open ground several radii away.
    let foot = pt(Vec3::new(-2.0, 0., 0.82));
    let open_ground = pt(Vec3::new(0.0, 0., 1.4));
    let (foot_off, foot_on) = (mean(&off, foot.0, foot.1, 3), mean(&on, foot.0, foot.1, 3));
    let open_on = mean(&on, open_ground.0, open_ground.1, 3);
    assert!(
        foot_on + 12. < foot_off,
        "box foot did not darken: off={foot_off:.1} on={foot_on:.1}"
    );
    assert!(
        foot_on + 12. < open_on,
        "box foot not darker than open ground: foot={foot_on:.1} open={open_on:.1}"
    );

    // Back wall and right wall near the inner corner vs a few radii away.
    let back_near = pt(Vec3::new(2.38, 1.4, -2.5));
    let back_far = pt(Vec3::new(0.2, 1.4, -2.5));
    let side_near = pt(Vec3::new(2.5, 1.4, -2.38));
    let side_far = pt(Vec3::new(2.5, 1.4, -0.3));
    for (label, near, far) in [
        ("back wall", back_near, back_far),
        ("side wall", side_near, side_far),
    ] {
        let near_off = mean(&off, near.0, near.1, 3);
        let near_on = mean(&on, near.0, near.1, 3);
        let far_on = mean(&on, far.0, far.1, 3);
        assert!(
            near_on + 12. < near_off,
            "{label} corner did not darken: off={near_off:.1} on={near_on:.1}"
        );
        assert!(
            near_on + 12. < far_on,
            "{label} corner not darker than flat wall: corner={near_on:.1} flat={far_on:.1}"
        );
    }
    Ok(())
}

#[test]
fn open_surfaces_and_the_sky_are_left_alone() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.enable_post(Settings::default());
    let (vertices, indices) = ground(120, 4, 1.);
    let mut scene = Landscape::configured(&r, &vertices, &indices, &plain(), false, true);
    scene.palette = overcast();

    // Grazing view angle: 1.6 m above flat open ground looking toward the horizon.
    let eye = Vec3::new(0., 1.6, 0.);
    for at in [Vec3::new(0., 1.6, -20.), Vec3::new(0., 1.2, -20.)] {
        r.set_occlusion(None);
        let off = look(&r, &scene, &[], eye, at)?;
        r.set_occlusion(Some(Occlusion::default()));
        let on = look(&r, &scene, &[], eye, at)?;
        let diff = max_channel_diff(&off, &on);
        assert_eq!(diff, 0, "open ground/sky at {at} differed by {diff} levels");
    }

    // Large flat wall seen head-on and at 30, 50 and 70 degrees off normal, plus sky above.
    let wall = [place(&r, Vec3::new(36., 12., 0.4), [0.55, 0.55, 0.55], &[[0., 0., -6., 1., 0.]])];
    for deg in [0.0f32, 30., 50., 70.] {
        let rad = deg.to_radians();
        let eye = Vec3::new(rad.sin() * 8.0, 6.0, -6.0 + rad.cos() * 8.0);
        let at = Vec3::new(0., 6.0, -6.0);
        r.set_occlusion(None);
        let off = look(&r, &scene, &wall, eye, at)?;
        r.set_occlusion(Some(Occlusion::default()));
        let on = look(&r, &scene, &wall, eye, at)?;
        let (w, h) = (off.width(), off.height());
        let mut worst = 0u8;
        for y in 0..h * 2 / 3 {
            for x in w / 6..w * 5 / 6 {
                let a = off.get_pixel(x, y).0;
                let b = on.get_pixel(x, y).0;
                for c in 0..3 {
                    worst = worst.max(a[c].abs_diff(b[c]));
                }
            }
        }
        assert_eq!(worst, 0, "flat wall at {deg} deg differed by {worst} levels");
    }

    // Large flat wall 40 m away (still well inside default reach = 80 m): zero banding.
    let far_wall = [place(&r, Vec3::new(60., 28., 0.4), [0.55, 0.55, 0.55], &[[0., 0., -40., 1., 0.]])];
    let eye = Vec3::new(0., 14., 0.);
    let at = Vec3::new(0., 14., -40.);
    r.set_occlusion(None);
    let off = look(&r, &scene, &far_wall, eye, at)?;
    r.set_occlusion(Some(Occlusion::default()));
    let on = look(&r, &scene, &far_wall, eye, at)?;
    let (w, h) = (off.width(), off.height());
    let mut worst = 0u8;
    for y in h / 6..h * 2 / 3 {
        for x in w / 6..w * 5 / 6 {
            let a = off.get_pixel(x, y).0;
            let b = on.get_pixel(x, y).0;
            for c in 0..3 {
                worst = worst.max(a[c].abs_diff(b[c]));
            }
        }
    }
    assert_eq!(worst, 0, "flat wall 40 m away differed by {worst} levels");
    Ok(())
}

#[test]
fn no_halo_around_a_near_object() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.enable_post(Settings::default());
    let (vertices, indices) = ground(120, 4, 1.);
    let mut scene = Landscape::configured(&r, &vertices, &indices, &plain(), false, true);
    scene.palette = overcast();

    // A dark post 3 m in front of the camera, backed by far open ground and sky.
    let post = [place(&r, Vec3::new(0.35, 4.5, 0.35), [0.25, 0.25, 0.25], &[[0., 0., 0., 1., 0.]])];
    let eye = Vec3::new(0., 1.8, 3.0);
    let at = Vec3::new(0., 1.7, -20.0);

    let bare = look(&r, &scene, &[], eye, at)?;
    r.set_occlusion(None);
    let off = look(&r, &scene, &post, eye, at)?;
    r.set_occlusion(Some(Occlusion::default()));
    let on = look(&r, &scene, &post, eye, at)?;

    // Check sky rows and far-ground rows just beside the post's silhouette.
    let (w, h) = (off.width(), off.height());
    let mut checked = 0usize;
    for y in [h / 5, h / 3, h * 3 / 5, h * 2 / 3] {
        // Find leftmost and rightmost pixel covered by the post on this row.
        let mut left = None;
        let mut right = None;
        for x in 0..w {
            if off.get_pixel(x, y) != bare.get_pixel(x, y) {
                left.get_or_insert(x);
                right = Some(x);
            }
        }
        let (l, rr) = (left.expect("post visible on row"), right.unwrap());
        assert!(rr > l + 10, "post span too narrow at y={y}: {l}..{rr}");
        for offset in 2..=24 {
            for x in [l - offset, rr + offset] {
                let a = off.get_pixel(x, y).0;
                let b = on.get_pixel(x, y).0;
                let d = (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap();
                assert!(
                    d <= 2,
                    "halo at ({x},{y}) offset={offset} from post [{l}..{rr}]: off={a:?} on={b:?}"
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 100);
    Ok(())
}

#[test]
fn it_fades_with_distance() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.enable_post(Settings::default());
    let (vertices, indices) = ground(120, 4, 1.);
    let mut scene = Landscape::configured(&r, &vertices, &indices, &plain(), false, true);
    scene.palette = overcast();
    scene.draw_distance = 240.;

    let corner_at = |r: &Renderer, z_corner: f32| {
        vec![
            place(r, Vec3::new(6.0, 5.0, 0.4), [0.7, 0.7, 0.7], &[[-3.0, 0., z_corner - 0.2, 1., 0.]]),
            place(r, Vec3::new(0.4, 5.0, 6.0), [0.7, 0.7, 0.7], &[[0.2, 0., z_corner + 3.0, 1., 0.]]),
        ]
    };
    let occ = Occlusion {
        radius: 0.9,
        strength: 0.8,
        reach: 30.,
    };
    let size = (r.extent().width, r.extent().height);

    // Same corner at 10 m from the eye.
    let near_models = corner_at(&r, -10.0);
    let eye = Vec3::new(-3.0, 2.5, 0.0);
    let at = Vec3::new(-0.5, 2.2, -10.0);
    r.set_occlusion(None);
    let near_off = look(&r, &scene, &near_models, eye, at)?;
    r.set_occlusion(Some(occ));
    let near_on = look(&r, &scene, &near_models, eye, at)?;
    let np = project(eye, at, scene.draw_distance, Vec3::new(-0.18, 2.2, -10.0), size);
    let (n_off, n_on) = (mean(&near_off, np.0, np.1, 2), mean(&near_on, np.0, np.1, 2));
    assert!(n_on + 10. < n_off, "corner at 10 m did not darken: off={n_off:.1} on={n_on:.1}");

    // Same corner at 45 m from the eye (beyond reach = 30 m).
    let far_models = corner_at(&r, -45.0);
    let eye_far = Vec3::new(-3.0, 2.5, 0.0);
    let at_far = Vec3::new(-0.5, 2.2, -45.0);
    r.set_occlusion(None);
    let far_off = look(&r, &scene, &far_models, eye_far, at_far)?;
    r.set_occlusion(Some(occ));
    let far_on = look(&r, &scene, &far_models, eye_far, at_far)?;
    let fp = project(eye_far, at_far, scene.draw_distance, Vec3::new(-0.18, 2.2, -45.0), size);
    let mut worst = 0u8;
    for dy in fp.1.saturating_sub(12)..=(fp.1 + 12).min(far_off.height() - 1) {
        for dx in fp.0.saturating_sub(12)..=(fp.0 + 12).min(far_off.width() - 1) {
            let a = far_off.get_pixel(dx, dy).0;
            let b = far_on.get_pixel(dx, dy).0;
            for c in 0..3 {
                worst = worst.max(a[c].abs_diff(b[c]));
            }
        }
    }
    assert!(worst <= 1, "corner beyond reach was altered by {worst} levels");
    Ok(())
}

#[test]
fn off_is_byte_identical_and_still_frames_repeat() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    assert_eq!(r.occlusion(), None);
    r.enable_post(Settings::default());
    let (scene, models) = corner_scene(&r, true);
    let eye = Vec3::new(-0.2, 2.0, 4.5);
    let at = Vec3::new(0.4, 0.8, -1.2);

    let initial = look(&r, &scene, &models, eye, at)?;
    r.set_occlusion(None);
    let explicit_none = look(&r, &scene, &models, eye, at)?;
    assert!(initial == explicit_none, "explicit None differed from untouched default");

    let cfg = Occlusion::default();
    r.set_occlusion(Some(cfg));
    assert_eq!(r.occlusion(), Some(cfg));
    let on1 = look(&r, &scene, &models, eye, at)?;
    let on2 = look(&r, &scene, &models, eye, at)?;
    assert!(on1 != initial, "occlusion had no effect");
    assert!(on1 == on2, "consecutive still frames differed");

    r.set_occlusion(None);
    assert_eq!(r.occlusion(), None);
    let restored = look(&r, &scene, &models, eye, at)?;
    assert!(restored == initial, "turning occlusion off did not restore byte-identical frame");
    Ok(())
}

#[test]
fn it_works_with_and_without_msaa() -> anyhow::Result<()> {
    let eye = Vec3::new(-0.2, 2.0, 4.5);
    let at = Vec3::new(0.4, 0.8, -1.2);
    for msaa in [false, true] {
        let mut r = Renderer::headless()?;
        r.enable_post(Settings::default());
        let (scene, models) = corner_scene(&r, msaa);
        let size = (r.extent().width, r.extent().height);
        let corner = project(eye, at, scene.draw_distance, Vec3::new(2.38, 1.4, -2.5), size);

        let off = look(&r, &scene, &models, eye, at)?;
        r.set_occlusion(Some(Occlusion::default()));
        let on = look(&r, &scene, &models, eye, at)?;
        let (b_off, b_on) = (mean(&off, corner.0, corner.1, 3), mean(&on, corner.0, corner.1, 3));
        assert!(
            b_on + 12. < b_off,
            "msaa={msaa} corner did not darken: off={b_off:.1} on={b_on:.1}"
        );
    }
    Ok(())
}

#[test]
fn the_hud_is_untouched() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.enable_post(Settings::default());
    let (scene, models) = corner_scene(&r, true);
    let eye = Vec3::new(-0.2, 2.0, 4.5);
    let at = Vec3::new(0.4, 0.8, -1.2);
    let size = (r.extent().width, r.extent().height);
    let corner = project(eye, at, scene.draw_distance, Vec3::new(2.38, 1.4, -2.5), size);

    // Put a HUD panel directly over the occluded corner, leaving part of the corner below visible.
    let rect_pos = Vec2::new(corner.0 as f32 - 60., corner.1 as f32 - 30.);
    let rect_size = Vec2::new(140., 60.);
    let draw_with_hud = |r: &Renderer| -> anyhow::Result<RgbaImage> {
        let sight = Sight {
            eye,
            forward: (at - eye).normalize(),
        };
        scene.draw(r, None, Vec3::ZERO, Camera::Walk { sight, models: &models }, |ui| {
            // The projection and the comparison loop use physical pixels.
            let rect_pos = ui.pixel(rect_pos);
            let rect_size = ui.layout().pixel(rect_size);
            ui.rect(rect_pos, rect_size, [0.92, 0.88, 0.82], 1.);
            ui.text(rect_pos + Vec2::new(12., 20.), "Corner", [0.1, 0.1, 0.1]);
        });
        r.readback()
    };

    let off = draw_with_hud(&r)?;
    r.set_occlusion(Some(Occlusion::default()));
    let on = draw_with_hud(&r)?;

    // Every pixel strictly inside the HUD panel must be byte-identical.
    for y in (rect_pos.y as u32 + 2)..((rect_pos.y + rect_size.y) as u32 - 2) {
        for x in (rect_pos.x as u32 + 2)..((rect_pos.x + rect_size.x) as u32 - 2) {
            assert_eq!(on.get_pixel(x, y), off.get_pixel(x, y), "HUD pixel ({x},{y}) changed");
        }
    }
    // The occluded corner below the panel still darkens.
    let below = project(eye, at, scene.draw_distance, Vec3::new(2.38, 0.4, -2.5), size);
    assert!(
        mean(&on, below.0, below.1, 3) + 10. < mean(&off, below.0, below.1, 3),
        "corner below HUD did not darken"
    );
    Ok(())
}

#[test]
fn fire_and_see_through_in_an_occluded_corner() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(640, 480);
    r.enable_post(Settings {
        exposure: 1.12,
        tonemap: Tonemap::Aces,
        bloom: Some(Bloom { threshold: 0.75, knee: 0.4, strength: 0.6 }),
        saturation: 1.25,
        contrast: 1.05,
        vignette: 0.2,
    });
    let (vertices, indices) = ground(20, 2, 0.15);
    let mut scene = Landscape::configured(&r, &vertices, &indices, &cobbles(), false, true);
    let dark = Vec3::from(world_viewer::overlay::srgb(0x17141a));
    let room = Interior::new(dark, Vec3::from(world_viewer::overlay::srgb(0x9b96a3)) * 0.22);
    scene.interior = Some(room.with_fog(Fog::Density { color: dark, per_metre: 0.03 }));

    let stones: Vec<[f32; 5]> = (0..9)
        .map(|i| i as f32 / 9. * std::f32::consts::TAU)
        .map(|turn| [turn.cos() * 0.85, 0., turn.sin() * 0.85, 1., -turn])
        .collect();
    // Add a see-through glass pane beside the hearth as well.
    let glass_mesh = cube(Vec3::new(1.0, 1.6, 0.04), [0.4, 0.75, 0.9]);
    let glass_uv = vec![[0.5, 0.5]; glass_mesh.len()];
    let glass_surface = Surface::new(&r, &Look {
        alpha: 0.4,
        blend: true,
        ..Look::default()
    });
    let mut glass = Batch::new(&r, &glass_mesh)
        .paint(&r, &glass_uv, &[(0..glass_mesh.len() as u32, Some(glass_surface))])
        .map_err(anyhow::Error::msg)?;
    glass.place(&r, &[[1.6, 0., -0.5, 1., 0.]]);

    let models = [
        place(&r, Vec3::new(0.42, 0.3, 0.5), [0.45, 0.42, 0.40], &stones),
        place(&r, Vec3::new(1.1, 0.16, 0.18), [0.3, 0.18, 0.1], &[[0., 0., 0., 1., 0.5], [0., 0.12, 0., 1., -0.7]]),
        place(&r, Vec3::new(9., 3.4, 0.4), [0.5, 0.42, 0.32], &[[0., 0., -2.2, 1., 0.]]),
        glass,
    ];
    let mut hearth = Flame::new(Vec3::new(0., 0.15, 0.), 0.9).embers();
    for _ in 0..90 {
        scene.particles.advance(1. / 60.);
        hearth.tick(&mut scene.particles, 1. / 60.);
    }
    scene.lights = vec![hearth.light(12., Vec3::new(3.2, 1.6, 0.55)).shadowed()];
    let eye = Vec3::new(0.4, 1.1, 2.6);
    let at = Vec3::new(0.2, 0.55, 0.);

    let off = look(&r, &scene, &models, eye, at)?;
    r.set_occlusion(Some(Occlusion::default()));
    let on = look(&r, &scene, &models, eye, at)?;

    // Measure the bright fire pixels (red > 180, red > blue + 80) in the flame core.
    let mut fire_count = 0usize;
    let mut fire_drop_sum = 0i64;
    let mut fire_max_drop = 0u8;
    for y in 120..360 {
        for x in 160..380 {
            let a = off.get_pixel(x, y).0;
            let b = on.get_pixel(x, y).0;
            if a[0] > 180 && a[0] > a[2].saturating_add(80) {
                fire_count += 1;
                let drop = a[0].saturating_sub(b[0]);
                fire_drop_sum += drop as i64;
                fire_max_drop = fire_max_drop.max(drop);
            }
        }
    }
    assert!(fire_count > 500, "expected fire pixels, got {fire_count}");
    let mean_fire_drop = fire_drop_sum as f64 / fire_count as f64;
    assert!(
        mean_fire_drop < 4.0,
        "bright fire visibly dimmed: mean red drop {mean_fire_drop:.2} (max {fire_max_drop})"
    );

    // Meanwhile the floor/wall contact behind the hearth stones darkens noticeably.
    let wall_base = project(eye, at, scene.draw_distance, Vec3::new(-1.2, 0.08, -2.0), (640, 480));
    let (wb_off, wb_on) = (mean(&off, wall_base.0, wall_base.1, 4), mean(&on, wall_base.0, wall_base.1, 4));
    assert!(wb_on + 4. < wb_off, "wall base did not darken: off={wb_off:.1} on={wb_on:.1}");
    Ok(())
}

/// Side-by-side yard: off on the left, ambient occlusion on the right (1920x600).
fn yard(r: &Renderer, msaa: bool) -> (Landscape, Vec<Batch>) {
    let (vertices, indices) = ground(60, 2, 1.);
    let mut scene = Landscape::configured(r, &vertices, &indices, &cobbles(), msaa, true);
    // High sun so cast shadows are short and tight, letting contact occlusion stand out.
    scene.key_direction = Vec3::new(-0.32, 0.90, 0.28);
    scene.palette = Palette {
        zenith: Vec3::new(0.14, 0.36, 0.64),
        horizon: Vec3::new(0.64, 0.73, 0.82),
        haze: Haze {
            near: 80.,
            far: 240.,
            strength: 0.75,
            origin: Origin::Camera,
            ..Haze::default()
        },
        ..Palette::default()
    }
    .with_sun(Vec3::new(0.72, 0.66, 0.56))
    .with_fill(Vec3::new(0.58, 0.64, 0.72), Vec3::new(0.42, 0.38, 0.34));

    // Mid-tone walls (~0.55 linear) and darker timber so contact shading reads clearly.
    let plaster = [0.55, 0.50, 0.43];
    let warm_wall = [0.52, 0.46, 0.39];
    let recess_wall = [0.38, 0.34, 0.30];
    let stone = [0.46, 0.44, 0.42];
    let timber = [0.24, 0.16, 0.10];
    let roof = [0.34, 0.18, 0.13];
    let crate_a = [0.46, 0.33, 0.20];
    let crate_b = [0.39, 0.27, 0.16];
    let barrel = [0.32, 0.22, 0.14];
    let cart_wood = [0.36, 0.24, 0.14];
    let wheel = [0.20, 0.15, 0.11];

    let models = vec![
        // Left house with a deep covered porch (1.8 m overhang), step and heavy timber posts.
        place(r, Vec3::new(5.0, 3.6, 5.6), plaster, &[[-4.9, 0., -3.4, 1., 0.]]),
        place(r, Vec3::new(7.2, 0.50, 6.8), roof, &[[-4.1, 3.6, -3.4, 1., 0.]]),
        // Deep porch ceiling/eave and timber posts framing the shaded alcove.
        place(r, Vec3::new(1.9, 0.22, 5.6), timber, &[[-1.45, 2.55, -3.4, 1., 0.]]),
        place(
            r,
            Vec3::new(0.24, 2.55, 0.24),
            timber,
            &[[-0.65, 0., -0.8, 1., 0.], [-0.65, 0., -3.4, 1., 0.], [-0.65, 0., -5.9, 1., 0.]],
        ),
        place(r, Vec3::new(1.85, 0.20, 5.6), stone, &[[-1.48, 0., -3.4, 1., 0.]]),
        // Main front-facing house (z front = -4.2) with a deep doorway recess facing the camera.
        // Left pier, right pier, lintel above doorway, and recessed doorway back wall (1.1 m deep).
        place(r, Vec3::new(2.2, 3.6, 4.4), warm_wall, &[[0.5, 0., -6.4, 1., 0.]]),
        place(r, Vec3::new(2.4, 3.6, 4.4), warm_wall, &[[4.2, 0., -6.4, 1., 0.]]),
        place(r, Vec3::new(1.6, 1.35, 4.4), warm_wall, &[[2.3, 2.25, -6.4, 1., 0.]]),
        place(r, Vec3::new(1.8, 2.35, 3.3), recess_wall, &[[2.3, 0., -6.95, 1., 0.]]),
        // Doorway threshold step and timber frame + overhanging porch hood over the recess.
        place(r, Vec3::new(1.7, 0.16, 1.15), stone, &[[2.3, 0., -4.75, 1., 0.]]),
        place(r, Vec3::new(2.6, 0.24, 1.35), timber, &[[2.3, 2.38, -3.65, 1., 0.]]),
        place(
            r,
            Vec3::new(0.20, 2.38, 0.20),
            timber,
            &[[1.15, 0., -3.1, 1., 0.], [3.45, 0., -3.1, 1., 0.]],
        ),
        // Overhanging roof on the front-facing house.
        place(r, Vec3::new(7.4, 0.55, 5.8), roof, &[[2.4, 3.6, -6.2, 1., 0.]]),
        // Shaded right stone wall with vertical buttresses creating strong inner corners.
        place(r, Vec3::new(0.50, 2.2, 7.6), stone, &[[4.65, 0., -0.8, 1., 0.]]),
        place(
            r,
            Vec3::new(0.55, 2.1, 0.45),
            stone,
            &[[4.15, 0., -3.2, 1., 0.], [4.15, 0., -0.8, 1., 0.], [4.15, 0., 1.6, 1., 0.]],
        ),
        // Row of barrels/crates lined up along the shaded right wall and under the left porch.
        place(
            r,
            Vec3::new(0.68, 0.88, 0.68),
            barrel,
            &[
                [3.95, 0., -2.4, 1., 0.12],
                [3.95, 0., -1.55, 1., -0.1],
                [3.95, 0., 0.05, 1., 0.2],
                [3.95, 0., 0.85, 1., -0.05],
                [-1.95, 0.20, -2.5, 1., 0.15],
                [-1.95, 0.20, -1.65, 1., -0.12],
            ],
        ),
        // Stacked crates right in the foreground-left against the porch & cobbles (~5.5 m from eye).
        place(
            r,
            Vec3::new(0.92, 0.92, 0.92),
            crate_a,
            &[
                [-1.55, 0., -0.05, 1., 0.08],
                [-1.55, 0., 0.92, 1., -0.06],
                [-0.55, 0., 0.28, 1., 0.16],
                [3.20, 0., -0.25, 1., 0.10],
            ],
        ),
        place(
            r,
            Vec3::new(0.70, 0.70, 0.70),
            crate_b,
            &[
                [-1.48, 0.92, 0.35, 1., -0.18],
                [3.88, 0.88, -2.0, 1., 0.22],
                [0.25, 0., -3.65, 1., 0.06],
            ],
        ),
        // Handcart in the centre-right foreground (~5.5 m from eye): low bed, rails, wheels, cargo, shafts.
        place(r, Vec3::new(1.45, 0.14, 2.0), cart_wood, &[[1.45, 0.36, 0.2, 1., 0.24]]),
        place(
            r,
            Vec3::new(0.12, 0.52, 2.0),
            cart_wood,
            &[[0.78, 0.50, 0.05, 1., 0.24], [2.12, 0.50, 0.35, 1., 0.24]],
        ),
        place(r, Vec3::new(1.45, 0.52, 0.12), cart_wood, &[[1.68, 0.50, -0.75, 1., 0.24]]),
        place(r, Vec3::new(1.82, 0.12, 0.12), wheel, &[[1.45, 0.26, 0.2, 1., 0.24]]),
        place(
            r,
            Vec3::new(0.14, 0.74, 0.74),
            wheel,
            &[[0.58, 0., 0.0, 1., 0.24], [2.32, 0., 0.40, 1., 0.24]],
        ),
        place(
            r,
            Vec3::new(0.58, 0.50, 0.58),
            crate_a,
            &[[1.28, 0.50, -0.05, 1., 0.32], [1.65, 0.50, 0.52, 1., 0.12]],
        ),
        // Foreground fence posts and rail near the bottom corners.
        place(
            r,
            Vec3::new(0.22, 1.25, 0.22),
            timber,
            &[[-2.55, 0., 2.15, 1., 0.], [-1.35, 0., 2.45, 1., 0.], [3.35, 0., 2.1, 1., 0.]],
        ),
        place(r, Vec3::new(1.35, 0.12, 0.12), timber, &[[-1.95, 0.85, 2.30, 1., 0.24]]),
    ];
    (scene, models)
}

const YARD_EYE: Vec3 = Vec3::new(0.4, 1.75, 5.4);
const YARD_AT: Vec3 = Vec3::new(0.5, 0.95, -2.6);

#[test]
fn preview_of_occlusion() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(960, 600);
    r.enable_post(Settings {
        exposure: 1.0,
        tonemap: Tonemap::Aces,
        bloom: Some(Bloom {
            threshold: 1.2,
            knee: 0.5,
            strength: 0.2,
        }),
        saturation: 1.05,
        contrast: 1.04,
        vignette: 0.12,
    });
    let (scene, models) = yard(&r, true);
    let (eye, at) = (YARD_EYE, YARD_AT);

    r.set_occlusion(None);
    let off = look(&r, &scene, &models, eye, at)?;
    r.set_occlusion(Some(Occlusion::default()));
    let on = look(&r, &scene, &models, eye, at)?;

    let mut sheet = RgbaImage::new(1920, 600);
    image::imageops::replace(&mut sheet, &off, 0, 0);
    image::imageops::replace(&mut sheet, &on, 960, 0);
    keep("ambient-occlusion.png", &sheet);

    // Measure 12x12 px boxes: ground right beside a crate's foot must drop >= 15%,
    // while open ground changes by < 1%.
    let box12 = |img: &RgbaImage, cx: u32, cy: u32| -> f32 {
        let mut sum = 0.;
        let mut n = 0.;
        for y in cy.saturating_sub(6)..(cy + 6).min(img.height()) {
            for x in cx.saturating_sub(6)..(cx + 6).min(img.width()) {
                let p = img.get_pixel(x, y).0;
                sum += (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.;
                n += 1.;
            }
        }
        sum / n
    };
    let foot_px = project(eye, at, scene.draw_distance, Vec3::new(-1.45, 0., 1.48), (960, 600));
    let open_px = project(eye, at, scene.draw_distance, Vec3::new(0.2, 0., 2.8), (960, 600));
    let (foot_off, foot_on) = (box12(&off, foot_px.0, foot_px.1), box12(&on, foot_px.0, foot_px.1));
    let (open_off, open_on) = (box12(&off, open_px.0, open_px.1), box12(&on, open_px.0, open_px.1));
    let foot_drop = (foot_off - foot_on) / foot_off;
    let open_delta = (open_on - open_off).abs() / open_off;
    eprintln!(
        "preview crate foot: off={foot_off:.1} on={foot_on:.1} (drop {:.1}%); open ground: off={open_off:.1} on={open_on:.1} (delta {:.2}%)",
        foot_drop * 100.,
        open_delta * 100.
    );
    assert!(
        foot_drop >= 0.15,
        "crate foot 12px box dropped only {:.1}% (off={foot_off:.1}, on={foot_on:.1})",
        foot_drop * 100.
    );
    assert!(
        open_delta < 0.01,
        "open ground 12px box changed by {:.2}% (off={open_off:.1}, on={open_on:.1})",
        open_delta * 100.
    );

    // Sanity check: occlusion visibly darkens contacts in the preview while leaving sky untouched.
    let darkened = off
        .pixels()
        .zip(on.pixels())
        .filter(|(a, b)| a.0[0] > b.0[0].saturating_add(8))
        .count();
    let brightened = off
        .pixels()
        .zip(on.pixels())
        .filter(|(a, b)| b.0[0] > a.0[0].saturating_add(1))
        .count();
    assert!(darkened > 15_000, "too few darkened pixels in preview: {darkened}");
    assert_eq!(brightened, 0, "occlusion must never brighten pixels: {brightened}");
    Ok(())
}

/// Wall time per offscreen frame at 1920x1200 with 4x and 1x MSAA, occlusion off vs on.
/// Alternates off and on in paired rounds so background GPU activity cancels out.
#[test]
#[ignore = "timing run. Use --release --test occlusion cost_of_occlusion -- --ignored --nocapture"]
fn cost_of_occlusion() -> anyhow::Result<()> {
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
    let (eye, at) = (YARD_EYE, YARD_AT);
    let median = |v: &mut [f64]| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    for msaa in [true, false] {
        let (scene, models) = yard(&r, msaa);
        let camera = Camera::Walk {
            sight: Sight {
                eye,
                forward: (at - eye).normalize(),
            },
            models: &models,
        };
        let burst = |r: &Renderer, n: usize| -> f64 {
            let mut s = Vec::with_capacity(n);
            for _ in 0..n {
                let start = std::time::Instant::now();
                scene.draw(r, None, Vec3::ZERO, camera, |_| {});
                r.device().poll(wgpu::Maintain::Wait);
                s.push(start.elapsed().as_secs_f64() * 1000.);
            }
            median(&mut s)
        };
        // Warm up GPU clocks.
        r.set_occlusion(None);
        let _ = burst(&r, 10);
        r.set_occlusion(Some(Occlusion::default()));
        let _ = burst(&r, 10);

        let mut offs = vec![];
        let mut ons = vec![];
        let mut deltas = vec![];
        for round in 0..12 {
            let (off, on) = if round % 2 == 0 {
                r.set_occlusion(None);
                let a = burst(&r, 5);
                r.set_occlusion(Some(Occlusion::default()));
                let b = burst(&r, 5);
                (a, b)
            } else {
                r.set_occlusion(Some(Occlusion::default()));
                let b = burst(&r, 5);
                r.set_occlusion(None);
                let a = burst(&r, 5);
                (a, b)
            };
            offs.push(off);
            ons.push(on);
            deltas.push(on - off);
        }
        let off = median(&mut offs);
        let on = median(&mut ons);
        let delta = median(&mut deltas);
        let tag = if msaa { "4x" } else { "1x" };
        eprintln!(
            "1920x1200 {tag} MSAA median ms: occlusion off {off:.2}, on {on:.2}, paired delta {delta:.2} ms on {}",
            r.info.name
        );
    }
    Ok(())
}

/// The shading must not crawl or flicker while the camera drifts: between two
/// frames a fraction of a pixel apart, the amount of darkening at any pixel
/// changes only a little, and the total stays steady.
#[test]
fn it_holds_still_as_the_camera_drifts() -> anyhow::Result<()> {
    for msaa in [false, true] {
        let mut r = Renderer::headless()?;
        r.enable_post(Settings::default());
        let (scene, models) = corner_scene(&r, msaa);
        let at = Vec3::new(0.4, 0.8, -1.2);
        let amount = |r: &mut Renderer, eye: Vec3| -> anyhow::Result<Vec<i16>> {
            r.set_occlusion(None);
            let off = look(r, &scene, &models, eye, at)?;
            r.set_occlusion(Some(Occlusion::default()));
            let on = look(r, &scene, &models, eye, at)?;
            Ok(off
                .pixels()
                .zip(on.pixels())
                .map(|(a, b)| i16::from(a[1]) - i16::from(b[1]))
                .collect())
        };
        let mut last: Option<Vec<i16>> = None;
        let (mut worst_share, mut worst_total, mut worst_jump) = (0f32, 0f32, 0i16);
        for step in 0..16 {
            // 2 mm sideways and 1 mm forward a frame: about a fifth of a pixel at 5 m.
            let eye = Vec3::new(-0.2 + step as f32 * 0.002, 2.0, 4.5 - step as f32 * 0.001);
            let now = amount(&mut r, eye)?;
            if let Some(before) = &last {
                let shaded = before.iter().filter(|&&v| v > 4).count().max(1) as f32;
                let moved = before
                    .iter()
                    .zip(&now)
                    .filter(|(a, b)| (**a - **b).abs() > 10)
                    .count() as f32;
                let (ta, tb): (f32, f32) = (
                    before.iter().map(|&v| f32::from(v.max(0))).sum(),
                    now.iter().map(|&v| f32::from(v.max(0))).sum(),
                );
                let jump = before.iter().zip(&now).map(|(a, b)| (a - b).abs()).max().unwrap();
                worst_share = worst_share.max(moved / shaded);
                worst_total = worst_total.max((ta - tb).abs() / ta.max(1.));
                worst_jump = worst_jump.max(jump);
            }
            last = Some(now);
        }
        println!(
            "drift msaa={msaa}: worst share of shaded pixels changing by more than 10 levels {:.2}%, worst change of the total {:.2}%, worst single pixel {worst_jump} levels",
            worst_share * 100.,
            worst_total * 100.
        );
        assert!(worst_share < 0.005, "shading crawls: {:.2}% of shaded pixels jump (msaa {msaa})", worst_share * 100.);
        assert!(worst_total < 0.01, "shading pumps: total changes by {:.2}% (msaa {msaa})", worst_total * 100.);
    }
    Ok(())
}
