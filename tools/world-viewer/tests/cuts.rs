//! Seeing the hero inside buildings: screen-space window and upright roof cut on real pixels.
//! Set GW_CUT_PREVIEWS to a directory to keep building-cuts.png.
use glam::{Mat4, Vec2, Vec3};
use image::RgbaImage;
use std::collections::HashSet;
use world_viewer::{
    landscape::{Batch, Camera, Landscape, PixelHit, RoofCut, Sight, Window},
    paint::{Paint, Surface, Wrap},
    palette::{Haze, Origin, Palette},
    renderer::{COLOR, Renderer},
};

type Maps = [[&'static [u8]; 3]; 6];

const HERO: Vec3 = Vec3::ZERO;

fn png(pixel: impl Fn(u32, u32) -> [u8; 4]) -> &'static [u8] {
    let mut out = std::io::Cursor::new(Vec::new());
    RgbaImage::from_fn(512, 512, |x, y| image::Rgba(pixel(x, y)))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner().leak()
}

fn grass_maps() -> Maps {
    let albedo = png(|x, y| {
        let seed = (x / 16).wrapping_mul(73) ^ (y / 16).wrapping_mul(151);
        let tone = (seed.wrapping_mul(2654435761) >> 24) as u8 % 22;
        [68 + tone, 122 + tone, 50 + tone / 2, 255]
    });
    let normal = png(|_, _| [128, 128, 255, 255]);
    let arm = png(|_, _| [255, 228, 0, 255]);
    [[albedo, normal, arm]; 6]
}

fn plain_maps() -> Maps {
    let albedo = png(|_, _| [148, 148, 148, 255]);
    let normal = png(|_, _| [128, 128, 255, 255]);
    let arm = png(|_, _| [255, 225, 0, 255]);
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

fn textured_box_faces(
    min: Vec3,
    max: Vec3,
    color: [f32; 3],
    scale: f32,
    bottom: bool,
) -> (Vec<[f32; 6]>, Vec<[f32; 2]>) {
    let c = |ix: bool, iy: bool, iz: bool| {
        Vec3::new(
            if ix { max.x } else { min.x },
            if iy { max.y } else { min.y },
            if iz { max.z } else { min.z },
        )
    };
    type FaceUv = ([Vec3; 4], fn(Vec3) -> [f32; 2]);
    let faces: [FaceUv; 6] = [
        // +Z front
        ([c(false, false, true), c(true, false, true), c(true, true, true), c(false, true, true)], |p| [p.x, p.y]),
        // -Z back
        ([c(true, false, false), c(false, false, false), c(false, true, false), c(true, true, false)], |p| [p.x, p.y]),
        // -X left
        ([c(false, false, false), c(false, false, true), c(false, true, true), c(false, true, false)], |p| [p.z, p.y]),
        // +X right
        ([c(true, false, true), c(true, false, false), c(true, true, false), c(true, true, true)], |p| [p.z, p.y]),
        // +Y top
        ([c(false, true, true), c(true, true, true), c(true, true, false), c(false, true, false)], |p| [p.x, p.z]),
        // -Y bottom
        ([c(false, false, false), c(true, false, false), c(true, false, true), c(false, false, true)], |p| [p.x, p.z]),
    ];
    let count = if bottom { 6 } else { 5 };
    let mut mesh = Vec::with_capacity(count * 6);
    let mut uvs = Vec::with_capacity(count * 6);
    for (quad, uv_of) in faces.into_iter().take(count) {
        for i in [0, 1, 2, 0, 2, 3] {
            let p = quad[i];
            let [u, v] = uv_of(p);
            mesh.push([p.x, p.y, p.z, color[0], color[1], color[2]]);
            uvs.push([u * scale, v * scale]);
        }
    }
    (mesh, uvs)
}

fn plain_box(min: Vec3, max: Vec3, color: [f32; 3]) -> Vec<[f32; 6]> {
    textured_box_faces(min, max, color, 1., false).0
}

/// Box sitting on `y = 0`, centred in `x` and `z`.
fn cube(size: Vec3, color: [f32; 3]) -> Vec<[f32; 6]> {
    plain_box(
        Vec3::new(-0.5 * size.x, 0., -0.5 * size.z),
        Vec3::new(0.5 * size.x, size.y, 0.5 * size.z),
        color,
    )
}

/// Faceted sphere with vertex normals for exercising rounded (`Draw::Rounded`) model passes.
fn smooth_sphere(center: Vec3, radius: f32, color: [f32; 3]) -> (Vec<[f32; 6]>, Vec<[f32; 3]>) {
    use std::f32::consts::{PI, TAU};
    let (rings, sectors) = (8u32, 14u32);
    let dir = |r: u32, s: u32| {
        let phi = PI * r as f32 / rings as f32;
        let theta = TAU * s as f32 / sectors as f32;
        let (sp, cp) = phi.sin_cos();
        let (st, ct) = theta.sin_cos();
        Vec3::new(sp * ct, cp, sp * st)
    };
    let mut mesh = Vec::with_capacity((rings * sectors * 6) as usize);
    let mut normals = Vec::with_capacity((rings * sectors * 6) as usize);
    for r in 0..rings {
        for s in 0..sectors {
            let corners = [dir(r, s), dir(r + 1, s), dir(r + 1, s + 1), dir(r, s + 1)];
            for i in [0, 1, 2, 0, 2, 3] {
                let n = corners[i];
                let p = center + n * radius;
                mesh.push([p.x, p.y, p.z, color[0], color[1], color[2]]);
                normals.push(n.to_array());
            }
        }
    }
    (mesh, normals)
}

fn masonry_surface(r: &Renderer) -> Surface {
    let img = RgbaImage::from_fn(64, 64, |x, y| {
        let row = y / 16;
        let sx = x + (row % 2) * 32;
        let mortar = sx % 32 < 3 || y % 16 < 3;
        if mortar {
            image::Rgba([148, 136, 116, 255])
        } else {
            let h = ((sx / 32).wrapping_mul(73) ^ row.wrapping_mul(151)).wrapping_mul(2654435761) >> 24;
            let t = (h % 20) as u8;
            image::Rgba([202 + t, 184 + t, 150 + t, 255])
        }
    });
    Paint::new(r, &img, [Wrap::Repeat; 2]).surface(r)
}

fn plank_surface(r: &Renderer, base: [u8; 3]) -> Surface {
    let img = RgbaImage::from_fn(64, 64, |x, y| {
        let board = y / 12;
        let seam = y % 12 == 0 || (x + board * 23) % 64 == 0;
        if seam {
            image::Rgba([base[0] / 2, base[1] / 2, base[2] / 2, 255])
        } else {
            let grain = (((x / 4).wrapping_mul(31) ^ board.wrapping_mul(97)) % 18) as u8;
            image::Rgba([
                base[0].saturating_add(grain),
                base[1].saturating_add(grain * 3 / 4),
                base[2].saturating_add(grain / 2),
                255,
            ])
        }
    });
    Paint::new(r, &img, [Wrap::Repeat; 2]).surface(r)
}

fn roof_tile_surface(r: &Renderer, base: [u8; 3]) -> Surface {
    let img = RgbaImage::from_fn(64, 64, |x, y| {
        let row = y / 16;
        let col = (x + (row % 2) * 8) / 16;
        let ridge = y % 16 < 3 || (x + (row % 2) * 8) % 16 < 2;
        if ridge {
            image::Rgba([
                (u16::from(base[0]) * 2 / 3) as u8,
                (u16::from(base[1]) * 2 / 3) as u8,
                (u16::from(base[2]) * 2 / 3) as u8,
                255,
            ])
        } else {
            let t = (((col.wrapping_mul(53) ^ row.wrapping_mul(131)) % 22) as u8).min(30);
            image::Rgba([
                base[0].saturating_add(t),
                base[1].saturating_add(t / 2),
                base[2].saturating_add(t / 2),
                255,
            ])
        }
    });
    Paint::new(r, &img, [Wrap::Repeat; 2]).surface(r)
}

fn painted_boxes_with(
    r: &Renderer,
    name: &str,
    boxes: &[(Vec3, Vec3)],
    surface: &Surface,
    scale: f32,
    bottom: bool,
) -> Batch {
    let mut mesh = Vec::with_capacity(boxes.len() * 36);
    let mut uvs = Vec::with_capacity(boxes.len() * 36);
    for &(min, max) in boxes {
        let (m, u) = textured_box_faces(min, max, [1., 1., 1.], scale, bottom);
        mesh.extend(m);
        uvs.extend(u);
    }
    let len = mesh.len() as u32;
    let mut batch = Batch::new(r, &mesh)
        .paint(r, &uvs, &[(0..len, Some(surface.clone()))])
        .unwrap()
        .named(name);
    batch.place(r, &[[0., 0., 0., 1., 0.]]);
    batch
}

fn painted_boxes(r: &Renderer, name: &str, boxes: &[(Vec3, Vec3)], surface: &Surface, scale: f32) -> Batch {
    painted_boxes_with(r, name, boxes, surface, scale, false)
}

fn plain_boxes(r: &Renderer, name: &str, boxes: &[(Vec3, Vec3, [f32; 3])]) -> Batch {
    let mut mesh = Vec::with_capacity(boxes.len() * 36);
    for &(min, max, col) in boxes {
        mesh.extend(plain_box(min, max, col));
    }
    let mut batch = Batch::new(r, &mesh).named(name);
    batch.place(r, &[[0., 0., 0., 1., 0.]]);
    batch
}

struct HouseFixture {
    models: Vec<Batch>,
}

impl HouseFixture {
    /// One shared fixture around `HERO = (0, 0, 0)`:
    /// - box walls (`0..4.6 m`), flat roof (`4.6..4.9 m`), upper floor slab (`2.65..2.85 m`),
    ///   ground floor slab (`0..0.08 m`), table inside beside the hero, distinct cyan hero figure,
    ///   a second house beside it (`x = 11.5 m`), and a third hall behind (`z = -16.5 m`).
    fn build(r: &Renderer, with_near_post: bool) -> Self {
        let stone = masonry_surface(r);
        let oak = plank_surface(r, [158, 112, 66]);
        let joists = plank_surface(r, [126, 88, 52]);
        let tiles = roof_tile_surface(r, [168, 62, 44]);
        let slate = roof_tile_surface(r, [86, 102, 124]);

        let floor = painted_boxes(
            r,
            "floor",
            &[(Vec3::new(-3.295, 0.01, -3.245), Vec3::new(3.295, 0.08, 3.245))],
            &oak,
            0.55,
        );
        let front_wall = painted_boxes(
            r,
            "front-wall",
            &[(Vec3::new(-3.6, 0.01, 3.25), Vec3::new(3.6, 4.58, 3.55))],
            &stone,
            0.45,
        );
        let back_wall = painted_boxes(
            r,
            "back-wall",
            &[(Vec3::new(-3.6, 0.01, -3.55), Vec3::new(3.6, 4.58, -3.25))],
            &stone,
            0.45,
        );
        let side_walls = painted_boxes(
            r,
            "side-walls",
            &[
                (Vec3::new(-3.6, 0.01, -3.245), Vec3::new(-3.3, 4.58, 3.245)),
                (Vec3::new(3.3, 0.01, -3.245), Vec3::new(3.6, 4.58, 3.245)),
            ],
            &stone,
            0.45,
        );
        let upper_floor = painted_boxes_with(
            r,
            "upper-floor",
            &[(Vec3::new(-3.295, 2.65, -3.245), Vec3::new(3.295, 2.85, 3.245))],
            &joists,
            0.5,
            true,
        );
        let roof = painted_boxes(
            r,
            "roof",
            &[(Vec3::new(-3.85, 4.59, -3.75), Vec3::new(3.85, 4.92, 3.75))],
            &tiles,
            0.45,
        );
        // Table beside the hero at x = 1.65, z = -0.35 (height 0.88 m, well below 2.4 m).
        let cloth = [0.92, 0.04, 0.68];
        let leg = [0.32, 0.20, 0.11];
        let table = plain_boxes(
            r,
            "table",
            &[
                (Vec3::new(1.05, 0.76, -0.85), Vec3::new(2.35, 0.88, 0.15), cloth),
                (Vec3::new(1.12, 0.085, -0.78), Vec3::new(1.24, 0.755, -0.66), leg),
                (Vec3::new(2.16, 0.085, -0.78), Vec3::new(2.28, 0.755, -0.66), leg),
                (Vec3::new(1.12, 0.085, -0.04), Vec3::new(1.24, 0.755, 0.08), leg),
                (Vec3::new(2.16, 0.085, -0.04), Vec3::new(2.28, 0.755, 0.08), leg),
            ],
        );
        // Hero figure at (0, 0, 0): vivid cyan body + rounded head so smooth batches are tested too.
        let cyan = [0.05, 0.72, 0.96];
        let hero_body = plain_boxes(
            r,
            "hero",
            &[(Vec3::new(-0.24, 0.085, -0.16), Vec3::new(0.24, 1.43, 0.16), cyan)],
        );
        let (head_mesh, head_normals) = smooth_sphere(Vec3::new(0., 1.64, 0.), 0.19, cyan);
        let mut hero_head = Batch::new(r, &head_mesh)
            .smooth(r, &head_normals)
            .unwrap()
            .named("hero");
        hero_head.place(r, &[[0., 0., 0., 1., 0.]]);

        // Second house beside the main house (x = 11.5, nearest roof edge at x = 8.4 > 7 m radius).
        let neighbour_walls = painted_boxes(
            r,
            "neighbour-walls",
            &[(Vec3::new(8.7, 0.01, -3.0), Vec3::new(14.3, 4.19, 2.2))],
            &stone,
            0.45,
        );
        let neighbour_roof = painted_boxes(
            r,
            "neighbour-roof",
            &[(Vec3::new(8.4, 4.2, -3.25), Vec3::new(14.6, 4.55, 2.45))],
            &slate,
            0.45,
        );
        // Far shed behind the hero (z = -12.5..-16.0, roof y = 2.55..2.85 > 2.4 m, beyond past_m = 7 m).
        let far_walls = painted_boxes(
            r,
            "far-walls",
            &[(Vec3::new(-3.0, 0.01, -15.8), Vec3::new(3.0, 2.54, -12.6))],
            &stone,
            0.45,
        );
        let far_roof = painted_boxes(
            r,
            "far-roof",
            &[(Vec3::new(-3.3, 2.55, -16.1), Vec3::new(3.3, 2.85, -12.3))],
            &slate,
            0.45,
        );

        let mut models = vec![
            floor,
            front_wall,
            back_wall,
            side_walls,
            upper_floor,
            roof,
            table,
            hero_body,
            hero_head,
            neighbour_walls,
            neighbour_roof,
            far_walls,
            far_roof,
        ];
        if with_near_post {
            // Post standing 0.30 m in front of the hero (front face z = 0.34 < keep_m = 0.40 m),
            // slightly to the hero's left (-X) so both hero and post are seen side by side.
            let post = plain_boxes(
                r,
                "near-post",
                &[(Vec3::new(-0.62, 0.085, 0.26), Vec3::new(-0.44, 1.45, 0.34), [0.96, 0.86, 0.06])],
            );
            models.push(post);
        }
        Self { models }
    }
}

fn sunny_scene(r: &Renderer, maps: &Maps, msaa: bool, prepass: bool) -> Landscape {
    let (vertices, indices) = ground(120, 2, 1.);
    let mut scene = Landscape::configured(r, &vertices, &indices, maps, msaa, prepass);
    scene.near_distance = 0.4;
    scene.key_direction = Vec3::new(-0.76, 0.52, 0.38).normalize();
    scene.palette = Palette {
        haze: Haze {
            near: 140.,
            far: 450.,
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

fn project(eye: Vec3, at: Vec3, near: f32, far: f32, p: Vec3, size: (u32, u32)) -> (u32, u32) {
    let proj = Mat4::perspective_rh(1.08, 1008. / 630., near, far);
    let view = Mat4::look_to_rh(eye, (at - eye).normalize(), Vec3::Y);
    let clip = proj * view * p.extend(1.);
    assert!(clip.w > 0., "behind camera: {p}");
    let ndc = clip.truncate() / clip.w;
    assert!(ndc.x.abs() < 0.99 && ndc.y.abs() < 0.99, "outside frame: {p} -> {ndc}");
    let x = ((ndc.x * 0.5 + 0.5) * size.0 as f32).floor().clamp(0., (size.0 - 1) as f32) as u32;
    let y = ((0.5 - ndc.y * 0.5) * size.1 as f32).floor().clamp(0., (size.1 - 1) as f32) as u32;
    (x, y)
}

fn project_exact(eye: Vec3, at: Vec3, near: f32, far: f32, p: Vec3, size: (u32, u32)) -> Vec2 {
    let proj = Mat4::perspective_rh(1.08, 1008. / 630., near, far);
    let view = Mat4::look_to_rh(eye, (at - eye).normalize(), Vec3::Y);
    let clip = proj * view * p.extend(1.);
    let ndc = clip.truncate() / clip.w;
    Vec2::new((ndc.x * 0.5 + 0.5) * size.0 as f32, (0.5 - ndc.y * 0.5) * size.1 as f32)
}

fn is_hero_cyan([r, g, b, _]: [u8; 4]) -> bool {
    b > 155 && g > 115 && r < 75 && b > r + 100
}

fn is_table_magenta([r, g, b, _]: [u8; 4]) -> bool {
    r > 115 && b > 90 && g < 85 && r > g + 45 && b > g + 25
}

fn is_post_gold([r, g, b, _]: [u8; 4]) -> bool {
    r > 165 && g > 145 && b < 70
}

fn keep(name: &str, image: &RgbaImage) {
    if let Some(dir) = std::env::var_os("GW_CUT_PREVIEWS") {
        image.save(std::path::Path::new(&dir).join(name)).unwrap();
    }
}

#[test]
fn unset_changes_nothing() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(640, 400);
    let fixture = HouseFixture::build(&r, true);
    let (eye, at) = (Vec3::new(-2.4, 6.8, 9.2), Vec3::new(0.4, 1.0, 0.0));

    for msaa in [false, true] {
        for prepass in [false, true] {
            let mut scene = sunny_scene(&r, &grass_maps(), msaa, prepass);
            let before = look(&r, &scene, &fixture.models, HERO, eye, at)?;

            scene.window = Some(Window::default());
            scene.roof_cut = Some(RoofCut::default());
            let cut = look(&r, &scene, &fixture.models, HERO, eye, at)?;
            assert!(cut != before, "cuts had no effect at msaa={msaa}, prepass={prepass}");

            scene.window = None;
            scene.roof_cut = None;
            let after = look(&r, &scene, &fixture.models, HERO, eye, at)?;
            assert!(
                before == after,
                "restoring None changed pixels at msaa={msaa}, prepass={prepass}"
            );

            // NaN fields fall back to Default::default() byte for byte.
            scene.window = Some(Window {
                outer: f32::NAN,
                soft: f32::NAN,
                keep_m: f32::NAN,
                keep_below_m: f32::NAN,
                amount: f32::NAN,
            });
            scene.roof_cut = Some(RoofCut {
                radius: f32::NAN,
                soft: f32::NAN,
                from_m: f32::NAN,
                past_m: f32::NAN,
                amount: f32::NAN,
            });
            let nan_cut = look(&r, &scene, &fixture.models, HERO, eye, at)?;
            assert!(nan_cut == cut, "NaN fallback differed at msaa={msaa}, prepass={prepass}");
        }
    }
    Ok(())
}

#[test]
fn the_window_opens_the_wall_in_front_of_the_hero() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(960, 600);
    let size = (960, 600);
    let fixture = HouseFixture::build(&r, true);
    let mut scene = sunny_scene(&r, &grass_maps(), false, true);

    // Camera outside looking at the hero through the front wall (z = 3.25..3.55).
    let eye = Vec3::new(0.0, 1.35, 8.2);
    let at = Vec3::new(0.0, 1.05, 0.0);

    let closed = look(&r, &scene, &fixture.models, HERO, eye, at)?;
    let hero_before = closed.pixels().filter(|p| is_hero_cyan(p.0)).count();
    let table_before = closed.pixels().filter(|p| is_table_magenta(p.0)).count();
    let post_before = closed.pixels().filter(|p| is_post_gold(p.0)).count();
    assert_eq!(hero_before, 0, "hero visible through closed wall");
    assert_eq!(table_before, 0, "table visible through closed wall");
    assert_eq!(post_before, 0, "near post visible through closed wall");

    let win = Window::default(); // outer = 0.45, soft = 0.15, keep_m = 0.4, amount = 1.
    scene.window = Some(win);
    let opened = look(&r, &scene, &fixture.models, HERO, eye, at)?;

    // Hero, table beside hero, and 0.30 m post in front of hero are all now visible.
    let hero_after = opened.pixels().filter(|p| is_hero_cyan(p.0)).count();
    let table_after = opened.pixels().filter(|p| is_table_magenta(p.0)).count();
    let post_after = opened.pixels().filter(|p| is_post_gold(p.0)).count();
    assert!(hero_after > 1200, "hero not visible with window: {hero_after}");
    assert!(table_after > 400, "table beside hero missing: {table_after}");
    assert!(post_after > 350, "0.3 m post inside keep_m was removed: {post_after}");

    let hero_px = project(eye, at, scene.near_distance, scene.draw_distance, Vec3::new(0., 0.9, 0.), size);
    assert!(is_hero_cyan(opened.get_pixel(hero_px.0, hero_px.1).0));

    let post_px = project(eye, at, scene.near_distance, scene.draw_distance, Vec3::new(-0.53, 0.9, 0.34), size);
    assert!(is_post_gold(opened.get_pixel(post_px.0, post_px.1).0));

    let table_px = project(eye, at, scene.near_distance, scene.draw_distance, Vec3::new(1.65, 0.85, -0.35), size);
    assert!(is_table_magenta(opened.get_pixel(table_px.0, table_px.1).0));

    // Back wall behind the hero is still there (matches reference render without the front wall).
    let mut without_front: Vec<Batch> = HouseFixture::build(&r, true)
        .models
        .into_iter()
        .filter(|b| b.source.as_deref() != Some("front-wall"))
        .collect();
    scene.window = None;
    let reference = look(&r, &scene, &without_front, HERO, eye, at)?;
    let back_px = project(eye, at, scene.near_distance, scene.draw_distance, Vec3::new(-1.1, 1.5, -3.25), size);
    assert_eq!(
        opened.get_pixel(back_px.0, back_px.1),
        reference.get_pixel(back_px.0, back_px.1),
        "back wall behind hero was altered"
    );
    assert_eq!(
        opened.get_pixel(hero_px.0, hero_px.1),
        reference.get_pixel(hero_px.0, hero_px.1),
        "hero’s own model was altered by window"
    );
    assert_eq!(
        opened.get_pixel(post_px.0, post_px.1),
        reference.get_pixel(post_px.0, post_px.1),
        "0.3 m post inside keep_m was altered by window"
    );

    // Every pixel outside the outer circle (including front-wall pixels to the left and right)
    // is unchanged byte for byte.
    let hero_screen = project_exact(eye, at, scene.near_distance, scene.draw_distance, HERO + Vec3::Y, size);
    let mut outside_wall_checked = 0usize;
    let left_wall = project(eye, at, scene.near_distance, scene.draw_distance, Vec3::new(-3.2, 1.35, 3.55), size);
    let right_wall = project(eye, at, scene.near_distance, scene.draw_distance, Vec3::new(3.2, 1.35, 3.55), size);
    for &(wx, wy) in &[left_wall, right_wall] {
        let d = (Vec2::new(wx as f32 + 0.5, wy as f32 + 0.5) - hero_screen).length() / size.1 as f32;
        assert!(d > win.outer, "expected wall sample outside circle, got d={d}");
    }
    for y in 0..size.1 {
        for x in 0..size.0 {
            let d = (Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - hero_screen).length() / size.1 as f32;
            if d >= win.outer + 0.004 {
                assert_eq!(
                    opened.get_pixel(x, y),
                    closed.get_pixel(x, y),
                    "pixel ({x}, {y}) at d={d:.4} outside outer={} changed",
                    win.outer
                );
                if (left_wall.0.saturating_sub(20)..=left_wall.0 + 20).contains(&x)
                    && (left_wall.1.saturating_sub(40)..=left_wall.1 + 40).contains(&y)
                {
                    outside_wall_checked += 1;
                }
            }
        }
    }
    assert!(outside_wall_checked > 1000, "too few outside-circle wall pixels checked");

    // Shrinking keep_m below 0.25 m removes the 0.30 m post while still keeping the hero.
    scene.window = Some(Window {
        keep_m: 0.22,
        keep_below_m: 0.,
        ..win
    });
    let tight_keep = look(&r, &scene, &fixture.models, HERO, eye, at)?;
    assert_eq!(
        tight_keep.pixels().filter(|p| is_post_gold(p.0)).count(),
        0,
        "post should be cut once keep_m < 0.26 m"
    );
    assert!(tight_keep.pixels().filter(|p| is_hero_cyan(p.0)).count() > 1200);
    without_front.clear();
    Ok(())
}

/// The foot of a cut wall stays standing: it reads as a wall that was opened, and it
/// hides whatever lies outside the room behind the wall's lowest strip.
#[test]
fn the_window_keeps_the_foot_of_the_wall() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(960, 600);
    let size = (960, 600);
    let fixture = HouseFixture::build(&r, false);
    let mut scene = sunny_scene(&r, &grass_maps(), false, true);
    // A raised camera outside, looking down at the hero through the front wall
    // (its outer face is at z = 3.55).
    let eye = Vec3::new(0.0, 5.0, 9.0);
    let at = Vec3::new(0.0, 0.8, 0.0);
    let closed = look(&r, &scene, &fixture.models, HERO, eye, at)?;
    let on_wall = |y: f32| project(eye, at, scene.near_distance, scene.draw_distance, Vec3::new(0.4, y, 3.55), size);
    let same = |image: &RgbaImage, y: f32| {
        let (x, py) = on_wall(y);
        (-3i32..=3).all(|d| {
            let x = (x as i32 + d) as u32;
            image.get_pixel(x, py) == closed.get_pixel(x, py)
        })
    };

    scene.window = Some(Window::default());
    assert_eq!(Window::default().keep_below_m, 0.3);
    let kept = look(&r, &scene, &fixture.models, HERO, eye, at)?;
    assert!(kept.pixels().filter(|p| is_hero_cyan(p.0)).count() > 600, "the hero is not shown");
    assert!(same(&kept, 0.1) && same(&kept, 0.22), "the wall's foot was cut");
    assert!(!same(&kept, 0.5) && !same(&kept, 1.2), "the wall above its foot still stands");

    // The foot follows the hero's feet, not the world's zero.
    let raised = Vec3::new(0., 0.6, 0.);
    let up = look(&r, &scene, &fixture.models, raised, eye, at)?;
    assert!(same(&up, 0.5) && same(&up, 0.8), "the foot did not rise with the hero");
    assert!(!same(&up, 1.4), "the wall above the raised foot still stands");

    // 0 cuts to the floor, as the window did before it had a foot.
    scene.window = Some(Window {
        keep_below_m: 0.,
        ..Window::default()
    });
    let whole = look(&r, &scene, &fixture.models, HERO, eye, at)?;
    assert!(!same(&whole, 0.1) && !same(&whole, 0.22), "keep_below_m 0 left a foot");
    // Above the foot the two frames are the same cut.
    let heroes = |image: &RgbaImage| image.pixels().filter(|p| is_hero_cyan(p.0)).count();
    assert_eq!(heroes(&kept), heroes(&whole), "the foot hid part of the hero");
    // The room's own floor in front of the hero is under the foot's height, so it stays
    // too: without a foot the window cuts it and shows what is under the building.
    let floor_px = project(eye, at, scene.near_distance, scene.draw_distance, Vec3::new(0.4, 0.08, 1.6), size);
    let floor_of = |scene: &Landscape| scene.inspect_pixel(&r, &fixture.models, [floor_px.0, floor_px.1]);
    assert!(matches!(floor_of(&scene)?, PixelHit::Ground { .. }), "keep_below_m 0 kept the floor");
    // A pick reads the frame last drawn.
    scene.window = Some(Window::default());
    look(&r, &scene, &fixture.models, HERO, eye, at)?;
    assert!(
        matches!(floor_of(&scene)?, PixelHit::Model { source: Some(ref s), .. } if s == "floor"),
        "the floor in front of the hero was cut"
    );
    Ok(())
}

#[test]
fn the_window_is_a_circle_at_any_shape_of_frame() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    let mut scene = sunny_scene(&r, &plain_maps(), false, true);

    // Place hero and walls well above y = 0 so terrain never occludes the bottom of the circle.
    let hero = Vec3::new(0., 8., 0.);
    let models = vec![
        plain_boxes(&r, "front", &[(Vec3::new(-20., -2., 2.4), Vec3::new(20., 24., 2.6), [0.85, 0.25, 0.15])]),
        plain_boxes(&r, "back", &[(Vec3::new(-20., -2., -2.2), Vec3::new(20., 24., -2.0), [0.10, 0.45, 0.92])]),
    ];
    let eye = Vec3::new(0., 9., 6.);
    let at = Vec3::new(0., 9., 0.);
    let outer = 0.28f32;
    let sight = Sight {
        eye,
        forward: (at - eye).normalize(),
    };

    // Check both offscreen frame resize (target = None) and explicit target texture (target = Some).
    for use_target in [false, true] {
        for (w, h) in [(960u32, 600u32), (520, 840), (1440, 480)] {
            scene.resize(&mut r, w, h);
            let target = use_target.then(|| {
                r.device().create_texture(&wgpu::TextureDescriptor {
                    label: Some("shape target"),
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: COLOR,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
            });

            scene.window = None;
            scene.draw(&r, target.as_ref(), hero, Camera::Walk { sight, models: &models }, |_| {});
            let closed = r.readback()?;

            scene.window = Some(Window {
                outer,
                soft: 0.,
                keep_m: 0.4,
                keep_below_m: 0.,
                amount: 1.,
            });
            scene.draw(&r, target.as_ref(), hero, Camera::Walk { sight, models: &models }, |_| {});
            let opened = r.readback()?;
            assert_eq!(opened.dimensions(), (w, h));

            let (mut min_x, mut max_x, mut min_y, mut max_y) = (w, 0u32, h, 0u32);
            let mid_x = w / 2;
            let mid_y = h / 2;
            let mut row_span = 0u32;
            let mut col_span = 0u32;
            for y in 0..h {
                for x in 0..w {
                    if opened.get_pixel(x, y) != closed.get_pixel(x, y) {
                        min_x = min_x.min(x);
                        max_x = max_x.max(x);
                        min_y = min_y.min(y);
                        max_y = max_y.max(y);
                        if y == mid_y {
                            row_span += 1;
                        }
                        if x == mid_x {
                            col_span += 1;
                        }
                    }
                }
            }
            let box_w = max_x - min_x + 1;
            let box_h = max_y - min_y + 1;
            let expected = 2. * outer * h as f32;
            assert_eq!(
                box_w, box_h,
                "opening bounding box not circular at {w}x{h} (target={use_target}): {box_w} vs {box_h}"
            );
            assert_eq!(
                row_span, col_span,
                "midline spans differ at {w}x{h} (target={use_target}): {row_span} vs {col_span}"
            );
            assert!(
                (box_w as f32 - expected).abs() <= 2.,
                "opening diameter {box_w} did not scale with frame height {h} (expected {expected:.1})"
            );
            // Verify 45-degree diagonal also sits on the circle of radius outer * h (not a square).
            let diag = (outer * h as f32 * std::f32::consts::FRAC_1_SQRT_2).round() as i32;
            let inside_diag = (mid_x as i32 + diag - 3, mid_y as i32 + diag - 3);
            let outside_diag = (mid_x as i32 + diag + 3, mid_y as i32 + diag + 3);
            assert_ne!(
                opened.get_pixel(inside_diag.0 as u32, inside_diag.1 as u32),
                closed.get_pixel(inside_diag.0 as u32, inside_diag.1 as u32),
                "45-degree inside pixel was not opened at {w}x{h}"
            );
            assert_eq!(
                opened.get_pixel(outside_diag.0 as u32, outside_diag.1 as u32),
                closed.get_pixel(outside_diag.0 as u32, outside_diag.1 as u32),
                "45-degree outside corner opened (square instead of circle) at {w}x{h}"
            );
        }
    }
    Ok(())
}

#[test]
fn the_roof_cut_removes_what_is_above_and_keeps_what_is_below() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(960, 600);
    let size = (960, 600);
    let fixture = HouseFixture::build(&r, false);
    let mut scene = sunny_scene(&r, &grass_maps(), false, true);

    // Camera above and behind, looking down at ~50 degrees (atan2(13.9, 11.6) = 50.15 deg).
    let eye = Vec3::new(0.0, 14.9, 11.6);
    let at = Vec3::new(0.0, 1.0, 0.0);

    let closed = look(&r, &scene, &fixture.models, HERO, eye, at)?;
    assert_eq!(
        closed.pixels().filter(|p| is_hero_cyan(p.0)).count(),
        0,
        "roof failed to hide hero before roof cut"
    );
    assert_eq!(
        closed.pixels().filter(|p| is_table_magenta(p.0)).count(),
        0,
        "roof failed to hide table before roof cut"
    );

    scene.roof_cut = Some(RoofCut::default());
    let cut = look(&r, &scene, &fixture.models, HERO, eye, at)?;

    // Hero, interior floor slab, and table are all visible now.
    assert!(cut.pixels().filter(|p| is_hero_cyan(p.0)).count() > 250, "hero not revealed by roof cut");
    assert!(cut.pixels().filter(|p| is_table_magenta(p.0)).count() > 250, "table not revealed by roof cut");

    let floor_px = project(eye, at, scene.near_distance, scene.draw_distance, Vec3::new(-1.5, 0.08, -0.5), size);
    assert!(
        matches!(
            scene.inspect_pixel(&r, &fixture.models, [floor_px.0, floor_px.1])?,
            PixelHit::Model { source: Some(ref s), .. } if s == "floor"
        ),
        "interior floor not visible at {floor_px:?}"
    );

    // Lower walls below 2.4 m are still there (front wall exterior at y = 1.2 m, back wall interior at y = 1.4 m).
    let low_front = project(eye, at, scene.near_distance, scene.draw_distance, Vec3::new(0.0, 1.2, 3.55), size);
    assert_eq!(
        cut.get_pixel(low_front.0, low_front.1),
        closed.get_pixel(low_front.0, low_front.1),
        "lower front wall below 2.4 m was altered"
    );
    assert!(matches!(
        scene.inspect_pixel(&r, &fixture.models, [low_front.0, low_front.1])?,
        PixelHit::Model { source: Some(ref s), world, .. } if s == "front-wall" && world[1] < 2.4
    ));
    let low_back = project(eye, at, scene.near_distance, scene.draw_distance, Vec3::new(-1.2, 1.4, -3.25), size);
    assert!(matches!(
        scene.inspect_pixel(&r, &fixture.models, [low_back.0, low_back.1])?,
        PixelHit::Model { source: Some(ref s), world, .. } if s == "back-wall" && world[1] < 2.4
    ));

    // Second house's roof beside the hero (x = 11.5 m, beyond radius = 7 m) is untouched.
    let neighbour_px = project(eye, at, scene.near_distance, scene.draw_distance, Vec3::new(9.6, 4.55, -0.4), size);
    for dy in -12i32..=12 {
        for dx in -12i32..=12 {
            let (x, y) = ((neighbour_px.0 as i32 + dx) as u32, (neighbour_px.1 as i32 + dy) as u32);
            assert_eq!(
                cut.get_pixel(x, y),
                closed.get_pixel(x, y),
                "second house roof changed at ({x}, {y})"
            );
        }
    }

    // Far roof behind the hero (z = -14.2 m, y = 2.85 m, view depth ~+7.7 m > past_m = 7 m) is untouched,
    // both at default radius and when radius is widened to 25 m so only past_m protects it.
    let far_px = project(eye, at, scene.near_distance, scene.draw_distance, Vec3::new(0.0, 2.85, -14.2), size);
    for radius in [7.0, 25.0] {
        scene.roof_cut = Some(RoofCut {
            radius,
            ..RoofCut::default()
        });
        let frame = look(&r, &scene, &fixture.models, HERO, eye, at)?;
        for dy in -6i32..=6 {
            for dx in -12i32..=12 {
                let (x, y) = ((far_px.0 as i32 + dx) as u32, (far_px.1 as i32 + dy) as u32);
                assert_eq!(
                    frame.get_pixel(x, y),
                    closed.get_pixel(x, y),
                    "far roof beyond past_m changed at radius={radius} ({x}, {y})"
                );
            }
        }
    }
    // Raising past_m to 12 m with radius 25 m reaches and removes that far roof.
    scene.roof_cut = Some(RoofCut {
        radius: 25.0,
        past_m: 12.0,
        ..RoofCut::default()
    });
    let extended = look(&r, &scene, &fixture.models, HERO, eye, at)?;
    assert_ne!(
        extended.get_pixel(far_px.0, far_px.1),
        closed.get_pixel(far_px.0, far_px.1),
        "far roof was not cut when both radius and past_m covered it"
    );
    Ok(())
}

#[test]
fn soft_edges_are_dithered_and_steady() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(960, 600);
    let size = (960, 600);
    let mut scene = sunny_scene(&r, &plain_maps(), false, true);

    // Flat wall and contrasting backdrop elevated above terrain so every pixel in the soft band hits the wall.
    let hero = Vec3::new(0., 8., 0.);
    let models = vec![
        plain_boxes(&r, "front", &[(Vec3::new(-15., -2., 2.4), Vec3::new(15., 22., 2.6), [0.86, 0.72, 0.54])]),
        plain_boxes(&r, "back", &[(Vec3::new(-15., -2., -2.2), Vec3::new(15., 22., -2.0), [0.12, 0.28, 0.58])]),
    ];
    let eye = Vec3::new(0.0, 9.0, 6.0);
    let at = Vec3::new(0.0, 9.0, 0.0);

    let closed = look(&r, &scene, &models, hero, eye, at)?;
    let win = Window {
        outer: 0.42,
        soft: 0.18,
        keep_m: 0.4,
        keep_below_m: 0.,
        amount: 1.0,
    };
    scene.window = Some(win);
    let first = look(&r, &scene, &models, hero, eye, at)?;
    scene.advance(1. / 60.);
    let second = look(&r, &scene, &models, hero, eye, at)?;
    assert!(first == second, "consecutive dithered frames differed");

    let center = project_exact(eye, at, scene.near_distance, scene.draw_distance, hero + Vec3::Y, size);
    let mid = win.outer - 0.5 * win.soft; // 0.33
    let (mut mid_total, mut mid_cut) = (0usize, 0usize);
    let mut band_coords = Vec::new();
    for y in 0..size.1 {
        for x in 0..size.0 {
            let d = (Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - center).length() / size.1 as f32;
            let is_cut = first.get_pixel(x, y) != closed.get_pixel(x, y);
            if (d - mid).abs() <= 0.012 {
                mid_total += 1;
                if is_cut {
                    mid_cut += 1;
                }
            }
            if d > win.outer - win.soft + 0.005 && d < win.outer - 0.005 {
                band_coords.push((x, y, is_cut));
            }
        }
    }
    let mid_share = mid_cut as f32 / mid_total as f32;
    assert!(
        mid_total > 2000 && (0.45..=0.55).contains(&mid_share),
        "expected ~50% cut at middle of window soft band, got {mid_cut}/{mid_total} ({mid_share:.3})"
    );

    // Move camera by ~0.25 pixel at the front wall (at 3.4 m from eye, 1 px is ~6.8 mm; move 1.7 mm).
    let eye_shifted = eye + Vec3::new(0.0017, 0.0009, 0.0);
    scene.window = None;
    let closed_shifted = look(&r, &scene, &models, hero, eye_shifted, at)?;
    scene.window = Some(win);
    let shifted = look(&r, &scene, &models, hero, eye_shifted, at)?;
    let flipped = band_coords
        .iter()
        .filter(|&&(x, y, was_cut)| {
            let now_cut = shifted.get_pixel(x, y) != closed_shifted.get_pixel(x, y);
            now_cut != was_cut
        })
        .count();
    let flip_share = flipped as f32 / band_coords.len() as f32;
    assert!(
        flip_share < 0.015,
        "subpixel camera move flipped too many window soft-band pixels: {flipped}/{} ({:.2}%)",
        band_coords.len(),
        flip_share * 100.
    );

    // Check RoofCut soft band too: flat roof slab spanning r = 0..12 m at y = 3.5 m.
    let roof_models = vec![
        plain_boxes(&r, "slab", &[(Vec3::new(-12., 3.4, -12.), Vec3::new(12., 3.6, 12.), [0.78, 0.30, 0.20])]),
        plain_boxes(&r, "under", &[(Vec3::new(-12., 0.1, -12.), Vec3::new(12., 0.2, 12.), [0.22, 0.55, 0.32])]),
    ];
    let high_eye = Vec3::new(0., 13., 7.);
    let high_at = Vec3::new(0., 1., 0.);
    scene.window = None;
    scene.roof_cut = None;
    let roof_closed = look(&r, &scene, &roof_models, HERO, high_eye, high_at)?;
    let rc = RoofCut::default(); // radius = 7.0, soft = 2.5 -> mid = 5.75 m
    scene.roof_cut = Some(rc);
    let roof_open = look(&r, &scene, &roof_models, HERO, high_eye, high_at)?;
    let roof_open_again = look(&r, &scene, &roof_models, HERO, high_eye, high_at)?;
    assert!(roof_open == roof_open_again, "consecutive roof-cut frames differed");

    // Sample a ring of world points on y = 3.6 m at horizontal radius 5.75 m (middle of 4.5..7.0 m band).
    let (mut r_mid_total, mut r_mid_cut) = (0usize, 0usize);
    for ix in -80i32..=80 {
        for iz in -80i32..=80 {
            let p = Vec3::new(ix as f32 * 0.1, 3.6, iz as f32 * 0.1);
            let hr = Vec2::new(p.x, p.z).length();
            if (hr - 5.75).abs() <= 0.18 {
                let (px, py) = project(high_eye, high_at, scene.near_distance, scene.draw_distance, p, size);
                r_mid_total += 1;
                if roof_open.get_pixel(px, py) != roof_closed.get_pixel(px, py) {
                    r_mid_cut += 1;
                }
            }
        }
    }
    let r_mid_share = r_mid_cut as f32 / r_mid_total as f32;
    assert!(
        r_mid_total > 400 && (0.42..=0.58).contains(&r_mid_share),
        "expected ~50% cut at middle of roof soft band, got {r_mid_cut}/{r_mid_total} ({r_mid_share:.3})"
    );
    Ok(())
}

#[test]
fn depth_colour_and_pick_agree() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(640, 400);
    let size = (640, 400);
    let fixture = HouseFixture::build(&r, false);

    let cases = [
        (Some(Window::default()), None, false, Vec3::new(0.0, 1.35, 8.2), Vec3::new(0.0, 1.05, 0.0)),
        (None, Some(RoofCut::default()), false, Vec3::new(0.05, 11.73, 9.0), Vec3::new(0.0, 1.0, 0.0)),
        (
            Some(Window::default()),
            Some(RoofCut::default()),
            true,
            Vec3::new(-2.8, 7.2, 9.6),
            Vec3::new(0.5, 1.1, -0.2),
        ),
    ];

    for msaa in [false, true] {
        for &(win, roof, cutaway, eye, at) in &cases {
            let mut plain = sunny_scene(&r, &grass_maps(), msaa, false);
            plain.window = win;
            plain.roof_cut = roof;
            plain.cutaway = cutaway;
            let plain_img = look(&r, &plain, &fixture.models, HERO, eye, at)?;

            let mut prepass = sunny_scene(&r, &grass_maps(), msaa, true);
            prepass.window = win;
            prepass.roof_cut = roof;
            prepass.cutaway = cutaway;
            let prepass_img = look(&r, &prepass, &fixture.models, HERO, eye, at)?;

            if plain_img != prepass_img {
                let mut diffs = 0usize;
                let mut sample_diffs = Vec::new();
                for y in 0..size.1 {
                    for x in 0..size.0 {
                        let a = plain_img.get_pixel(x, y).0;
                        let b = prepass_img.get_pixel(x, y).0;
                        if a != b {
                            diffs += 1;
                            if sample_diffs.len() < 8 {
                                let hit = prepass.inspect_pixel(&r, &fixture.models, [x, y]).ok();
                                sample_diffs.push((x, y, a, b, format!("{hit:?}")));
                            }
                        }
                    }
                }
                panic!(
                    "prepass vs plain colour mismatch ({diffs} px) at msaa={msaa}, win={win:?}, roof={roof:?}, cutaway={cutaway}: {sample_diffs:?}"
                );
            }
        }

        // Verify inspect_pixel agreement for Window (outside camera) and RoofCut (elevated camera).
        let mut scene = sunny_scene(&r, &grass_maps(), msaa, true);
        let (eye_w, at_w) = (Vec3::new(0.0, 1.35, 8.2), Vec3::new(0.0, 1.05, 0.0));
        scene.window = None;
        let closed_w = look(&r, &scene, &fixture.models, HERO, eye_w, at_w)?;
        scene.window = Some(Window::default());
        let open_w = look(&r, &scene, &fixture.models, HERO, eye_w, at_w)?;

        let hero_px = project(eye_w, at_w, scene.near_distance, scene.draw_distance, Vec3::new(0., 0.9, 0.), size);
        assert!(matches!(
            scene.inspect_pixel(&r, &fixture.models, [hero_px.0, hero_px.1])?,
            PixelHit::Model { source: Some(ref s), .. } if s == "hero"
        ));
        let floor_px = project(eye_w, at_w, scene.near_distance, scene.draw_distance, Vec3::new(-1.1, 0.08, -0.4), size);
        assert!(matches!(
            scene.inspect_pixel(&r, &fixture.models, [floor_px.0, floor_px.1])?,
            PixelHit::Model { source: Some(ref s), .. } if s == "floor"
        ));
        let ground_px = project(eye_w, at_w, scene.near_distance, scene.draw_distance, Vec3::new(-1.1, 0.0, 1.8), size);
        // The floor in front of the hero is under the window's foot height and stays.
        assert!(matches!(
            scene.inspect_pixel(&r, &fixture.models, [ground_px.0, ground_px.1])?,
            PixelHit::Model { source: Some(ref s), .. } if s == "floor"
        ));
        // With no foot the window cuts that floor, and the terrain under it is still there.
        scene.window = Some(Window {
            keep_below_m: 0.,
            ..Window::default()
        });
        look(&r, &scene, &fixture.models, HERO, eye_w, at_w)?;
        let under = scene.inspect_pixel(&r, &fixture.models, [ground_px.0, ground_px.1])?;
        assert!(
            matches!(under, PixelHit::Ground { .. }),
            "terrain inside window cut must never be removed: {under:?}"
        );
        scene.window = Some(Window::default());
        look(&r, &scene, &fixture.models, HERO, eye_w, at_w)?;
        let uncut_wall = project(eye_w, at_w, scene.near_distance, scene.draw_distance, Vec3::new(-3.2, 1.4, 3.55), size);
        assert!(matches!(
            scene.inspect_pixel(&r, &fixture.models, [uncut_wall.0, uncut_wall.1])?,
            PixelHit::Model { source: Some(ref s), .. } if s == "front-wall"
        ));

        // At 1x MSAA, check a full 4x4 Bayer tile inside the window's dithered soft band:
        // every pixel where the rendered image changed must pick behind the front wall, and
        // every pixel where the rendered image kept the front wall must pick "front-wall".
        if !msaa {
            let hero_sc = project_exact(eye_w, at_w, scene.near_distance, scene.draw_distance, HERO + Vec3::Y, size);
            let band_x = (hero_sc.x - 0.375 * size.1 as f32).round() as u32 & !3;
            let band_y = (hero_sc.y).round() as u32 & !3;
            let mut saw_cut = false;
            let mut saw_uncut = false;
            for dy in 0..4 {
                for dx in 0..4 {
                    let (px, py) = (band_x + dx, band_y + dy);
                    let cut_here = open_w.get_pixel(px, py) != closed_w.get_pixel(px, py);
                    let hit = scene.inspect_pixel(&r, &fixture.models, [px, py])?;
                    let hit_front = matches!(hit, PixelHit::Model { source: Some(ref s), .. } if s == "front-wall");
                    assert_eq!(!cut_here, hit_front, "dither pick disagreed with frame at ({px}, {py})");
                    saw_cut |= cut_here;
                    saw_uncut |= !cut_here;
                }
            }
            assert!(saw_cut && saw_uncut, "4x4 soft-band tile was not mixed");
        }

        // RoofCut pick check.
        scene.window = None;
        scene.roof_cut = Some(RoofCut::default());
        let (eye_r, at_r) = (Vec3::new(0.0, 11.73, 9.0), Vec3::new(0.0, 1.0, 0.0));
        let _ = look(&r, &scene, &fixture.models, HERO, eye_r, at_r)?;
        let hero_r = project(eye_r, at_r, scene.near_distance, scene.draw_distance, Vec3::new(0., 1.0, 0.), size);
        assert!(matches!(
            scene.inspect_pixel(&r, &fixture.models, [hero_r.0, hero_r.1])?,
            PixelHit::Model { source: Some(ref s), .. } if s == "hero"
        ));
        let floor_r = project(eye_r, at_r, scene.near_distance, scene.draw_distance, Vec3::new(-1.4, 0.08, 0.4), size);
        assert!(matches!(
            scene.inspect_pixel(&r, &fixture.models, [floor_r.0, floor_r.1])?,
            PixelHit::Model { source: Some(ref s), .. } if s == "floor"
        ));
        let wall_r = project(eye_r, at_r, scene.near_distance, scene.draw_distance, Vec3::new(0., 1.1, 3.55), size);
        assert!(matches!(
            scene.inspect_pixel(&r, &fixture.models, [wall_r.0, wall_r.1])?,
            PixelHit::Model { source: Some(ref s), .. } if s == "front-wall"
        ));
    }
    Ok(())
}

#[test]
fn shadows_keep_the_whole_building() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(800, 500);
    let size = (800, 500);
    let fixture = HouseFixture::build(&r, false);
    let mut scene = sunny_scene(&r, &plain_maps(), false, true);
    // Low sun from the west-southwest so the 4.9 m house casts a long shadow onto x in 4.2..8.0.
    scene.key_direction = Vec3::new(-0.84, 0.44, 0.31).normalize();

    let eye = Vec3::new(1.5, 9.5, 11.0);
    let at = Vec3::new(2.2, 0.8, 0.0);

    let off = look(&r, &scene, &fixture.models, HERO, eye, at)?;

    // Confirm our outdoor shadow sample box on the ground is genuinely in the house's shadow.
    let shaded_pt = project(eye, at, scene.near_distance, scene.draw_distance, Vec3::new(5.6, 0.0, -1.2), size);
    let sunlit_pt = project(eye, at, scene.near_distance, scene.draw_distance, Vec3::new(-6.0, 0.0, 2.5), size);
    let shaded_luma = off.get_pixel(shaded_pt.0, shaded_pt.1).0[0];
    let sunlit_luma = off.get_pixel(sunlit_pt.0, sunlit_pt.1).0[0];
    assert!(
        shaded_luma + 35 < sunlit_luma,
        "expected house shadow on ground: shaded={shaded_luma}, sunlit={sunlit_luma}"
    );

    for (win, roof, cutaway) in [
        (Some(Window::default()), None, false),
        (None, Some(RoofCut::default()), false),
        (Some(Window::default()), Some(RoofCut::default()), true),
    ] {
        scene.window = win;
        scene.roof_cut = roof;
        scene.cutaway = cutaway;
        let on = look(&r, &scene, &fixture.models, HERO, eye, at)?;

        // Compare a 25x25 pixel ground region inside the roof/upper-wall shadow byte for byte.
        for dy in -12i32..=12 {
            for dx in -12i32..=12 {
                let (x, y) = ((shaded_pt.0 as i32 + dx) as u32, (shaded_pt.1 as i32 + dy) as u32);
                assert_eq!(
                    on.get_pixel(x, y),
                    off.get_pixel(x, y),
                    "outdoor sun shadow changed at ({x}, {y}) with win={win:?}, roof={roof:?}"
                );
            }
        }
    }

    // Also verify the inside floor stays lit as if the roof were still there (in shadow, not sunlit).
    scene.window = None;
    scene.cutaway = false;
    scene.roof_cut = Some(RoofCut::default());
    let cut_roof_frame = look(&r, &scene, &fixture.models, HERO, eye, at)?;
    let unroofed_models: Vec<Batch> = HouseFixture::build(&r, false)
        .models
        .into_iter()
        .filter(|b| !matches!(b.source.as_deref(), Some("roof" | "upper-floor" | "side-walls" | "front-wall")))
        .collect();
    scene.roof_cut = None;
    let missing_roof_frame = look(&r, &scene, &unroofed_models, HERO, eye, at)?;
    let inside_floor = project(eye, at, scene.near_distance, scene.draw_distance, Vec3::new(1.5, 0.08, -1.2), size);
    assert!(
        cut_roof_frame.get_pixel(inside_floor.0, inside_floor.1).0[0] + 30
            < missing_roof_frame.get_pixel(inside_floor.0, inside_floor.1).0[0],
        "interior floor became sunlit when roof was cut: cut={:?} unroofed={:?}",
        cut_roof_frame.get_pixel(inside_floor.0, inside_floor.1).0,
        missing_roof_frame.get_pixel(inside_floor.0, inside_floor.1).0,
    );
    Ok(())
}

#[test]
fn the_amount_grows_the_cut_in() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(640, 400);
    let size = (640, 400);
    let fixture = HouseFixture::build(&r, false);
    let mut scene = sunny_scene(&r, &grass_maps(), false, true);

    // 1. Test Window amount ramp.
    let (eye_w, at_w) = (Vec3::new(0.0, 1.35, 8.2), Vec3::new(0.0, 1.05, 0.0));
    let unset_w = look(&r, &scene, &fixture.models, HERO, eye_w, at_w)?;

    scene.window = Some(Window {
        amount: 0.0,
        ..Window::default()
    });
    let zero_w = look(&r, &scene, &fixture.models, HERO, eye_w, at_w)?;
    assert!(zero_w == unset_w, "Window amount=0 was not byte-identical to unset");

    scene.window = Some(Window::default());
    let full_w = look(&r, &scene, &fixture.models, HERO, eye_w, at_w)?;
    scene.window = Some(Window {
        amount: 1.0,
        ..Window::default()
    });
    assert!(look(&r, &scene, &fixture.models, HERO, eye_w, at_w)? == full_w);

    scene.window = Some(Window {
        amount: 0.5,
        ..Window::default()
    });
    let half_w = look(&r, &scene, &fixture.models, HERO, eye_w, at_w)?;
    let half_w_again = look(&r, &scene, &fixture.models, HERO, eye_w, at_w)?;
    assert!(half_w == half_w_again, "Window amount=0.5 was not steady across frames");

    // In the inner fully-cut core (d <= outer - soft = 0.30), ~half the pixels are removed at 0.5.
    let hero_sc = project_exact(eye_w, at_w, scene.near_distance, scene.draw_distance, HERO + Vec3::Y, size);
    let (mut core_full, mut core_half) = (0usize, 0usize);
    for y in 0..size.1 {
        for x in 0..size.0 {
            let d = (Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - hero_sc).length() / size.1 as f32;
            if d <= 0.28 && full_w.get_pixel(x, y) != unset_w.get_pixel(x, y) {
                core_full += 1;
                if half_w.get_pixel(x, y) != unset_w.get_pixel(x, y) {
                    core_half += 1;
                }
            }
        }
    }
    let half_ratio = core_half as f32 / core_full as f32;
    assert!(
        core_full > 4000 && (0.46..=0.54).contains(&half_ratio),
        "expected ~50% of fully cut window pixels at amount=0.5, got {core_half}/{core_full} ({half_ratio:.3})"
    );

    // Ramp 0 to 1 in ten steps: strictly more pixels removed at every step, never puts one back.
    let mut prev_set: HashSet<(u32, u32)> = HashSet::new();
    for step in 0..=10 {
        let amount = step as f32 / 10.0;
        scene.window = Some(Window {
            amount,
            ..Window::default()
        });
        let frame = look(&r, &scene, &fixture.models, HERO, eye_w, at_w)?;
        let mut cur_set = HashSet::new();
        for y in 0..size.1 {
            for x in 0..size.0 {
                if frame.get_pixel(x, y) != unset_w.get_pixel(x, y) {
                    cur_set.insert((x, y));
                }
            }
        }
        if step == 0 {
            assert!(cur_set.is_empty());
        } else {
            assert!(
                cur_set.len() > prev_set.len(),
                "window step {step} did not remove more pixels: {} vs {}",
                cur_set.len(),
                prev_set.len()
            );
            assert!(
                prev_set.is_subset(&cur_set),
                "window step {step} put back {} previously removed pixels",
                prev_set.difference(&cur_set).count()
            );
        }
        if step == 10 {
            assert!(frame == full_w);
        }
        prev_set = cur_set;
    }

    // 2. Test RoofCut amount ramp too.
    scene.window = None;
    let (eye_r, at_r) = (Vec3::new(0.0, 11.73, 9.0), Vec3::new(0.0, 1.0, 0.0));
    let unset_r = look(&r, &scene, &fixture.models, HERO, eye_r, at_r)?;
    scene.roof_cut = Some(RoofCut {
        amount: 0.0,
        ..RoofCut::default()
    });
    assert!(
        look(&r, &scene, &fixture.models, HERO, eye_r, at_r)? == unset_r,
        "RoofCut amount=0 was not byte-identical to unset"
    );
    scene.roof_cut = Some(RoofCut::default());
    let full_r = look(&r, &scene, &fixture.models, HERO, eye_r, at_r)?;

    scene.roof_cut = Some(RoofCut {
        amount: 0.5,
        ..RoofCut::default()
    });
    let half_r = look(&r, &scene, &fixture.models, HERO, eye_r, at_r)?;
    assert!(half_r == look(&r, &scene, &fixture.models, HERO, eye_r, at_r)?);
    // Use soft = 0 briefly to measure the exact fully-cut area at amount = 0.5 vs 1.0.
    scene.roof_cut = Some(RoofCut {
        soft: 0.0,
        amount: 1.0,
        ..RoofCut::default()
    });
    let crisp_full = look(&r, &scene, &fixture.models, HERO, eye_r, at_r)?;
    scene.roof_cut = Some(RoofCut {
        soft: 0.0,
        amount: 0.5,
        ..RoofCut::default()
    });
    let crisp_half = look(&r, &scene, &fixture.models, HERO, eye_r, at_r)?;
    let r_full_n = crisp_full
        .pixels()
        .zip(unset_r.pixels())
        .filter(|(a, b)| a != b)
        .count();
    let r_half_n = crisp_half
        .pixels()
        .zip(unset_r.pixels())
        .filter(|(a, b)| a != b)
        .count();
    let r_ratio = r_half_n as f32 / r_full_n as f32;
    assert!(
        r_full_n > 5000 && (0.46..=0.54).contains(&r_ratio),
        "expected ~50% of roof cut at amount=0.5, got {r_half_n}/{r_full_n} ({r_ratio:.3})"
    );

    let mut prev_roof: HashSet<(u32, u32)> = HashSet::new();
    for step in 0..=10 {
        scene.roof_cut = Some(RoofCut {
            amount: step as f32 / 10.0,
            ..RoofCut::default()
        });
        let frame = look(&r, &scene, &fixture.models, HERO, eye_r, at_r)?;
        let mut cur_set = HashSet::new();
        for y in 0..size.1 {
            for x in 0..size.0 {
                if frame.get_pixel(x, y) != unset_r.get_pixel(x, y) {
                    cur_set.insert((x, y));
                }
            }
        }
        if step == 0 {
            assert!(cur_set.is_empty());
        } else {
            assert!(cur_set.len() > prev_roof.len(), "roof step {step} did not grow");
            assert!(prev_roof.is_subset(&cur_set), "roof step {step} put pixels back");
        }
        if step == 10 {
            assert!(frame == full_r);
        }
        prev_roof = cur_set;
    }
    Ok(())
}

#[test]
fn preview_of_building_cuts() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(640, 600);
    let panel_target = r.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("building cuts panel"),
        size: wgpu::Extent3d {
            width: 640,
            height: 600,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: COLOR,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });

    let fixture = HouseFixture::build(&r, false);
    let mut scene = sunny_scene(&r, &grass_maps(), true, true);
    scene.key_direction = Vec3::new(-0.78, 0.48, 0.36).normalize();
    scene.palette = Palette {
        zenith: Vec3::new(0.08, 0.30, 0.72),
        horizon: Vec3::new(0.62, 0.76, 0.90),
        haze: Haze {
            near: 140.,
            far: 500.,
            strength: 0.65,
            origin: Origin::Camera,
            ..Haze::default()
        },
        ..Palette::default()
    }
    .with_sun(Vec3::new(1.62, 1.40, 1.06))
    .with_fill(Vec3::new(0.50, 0.64, 0.86), Vec3::new(0.46, 0.42, 0.34));

    // Pulled-back elevated view seeing the main house, its roof, the neighbour house and sun shadows.
    let eye = Vec3::new(-2.3, 5.3, 7.2);
    let at = Vec3::new(1.3, 1.25, -0.3);
    let sight = Sight {
        eye,
        forward: (at - eye).normalize(),
    };

    let render_sheet = |scene: &mut Landscape| -> anyhow::Result<([RgbaImage; 3], RgbaImage)> {
        let stages = [
            (None, None, "No cuts: hero hidden"),
            (Some(Window::default()), None, "Window only"),
            (Some(Window::default()), Some(RoofCut::default()), "Window + roof cut"),
        ];
        let mut panels: Vec<RgbaImage> = Vec::with_capacity(3);
        for (win, roof, caption) in stages {
            scene.window = win;
            scene.roof_cut = roof;
            scene.draw(
                &r,
                Some(&panel_target),
                HERO,
                Camera::Walk {
                    sight,
                    models: &fixture.models,
                },
                |ui| {
                    let s = ui.pixel_size();
                    ui.rect(
                        ui.pixel(Vec2::new(14., 552.)),
                        Vec2::new(612. * s, 34. * s),
                        [0.015, 0.02, 0.03],
                        0.84,
                    );
                    ui.text(ui.pixel(Vec2::new(28., 575.)), caption, [0.95, 0.95, 0.92]);
                },
            );
            panels.push(r.readback()?);
        }
        let mut sheet = RgbaImage::new(1920, 600);
        for (i, panel) in panels.iter().enumerate() {
            image::imageops::replace(&mut sheet, panel, i as i64 * 640, 0);
        }
        Ok((panels.try_into().unwrap(), sheet))
    };

    let (panels, sheet) = render_sheet(&mut scene)?;
    let (_, sheet_again) = render_sheet(&mut scene)?;
    assert!(sheet == sheet_again, "building-cuts.png was not deterministic across runs");
    assert_eq!(sheet.dimensions(), (1920, 600));
    keep("building-cuts.png", &sheet);

    // Panel 0 hides the hero; Panel 1 reveals the hero through the window; Panel 2 opens the roof too.
    let hero_0 = panels[0].pixels().filter(|p| is_hero_cyan(p.0)).count();
    let hero_1 = panels[1].pixels().filter(|p| is_hero_cyan(p.0)).count();
    let hero_2 = panels[2].pixels().filter(|p| is_hero_cyan(p.0)).count();
    assert_eq!(hero_0, 0, "hero should be hidden in panel 0");
    assert!(hero_1 > 200, "hero should be visible in panel 1: {hero_1}");
    assert!(hero_2 > 200, "hero should be visible in panel 2: {hero_2}");

    let diff_01 = panels[0]
        .pixels()
        .zip(panels[1].pixels())
        .filter(|(a, b)| a != b)
        .count();
    let diff_12 = panels[1]
        .pixels()
        .zip(panels[2].pixels())
        .filter(|(a, b)| a != b)
        .count();
    assert!(diff_01 > 15_000, "window cut changed too few pixels in preview: {diff_01}");
    assert!(diff_12 > 15_000, "roof cut changed too few pixels over window-only: {diff_12}");
    Ok(())
}

/// Wall time per offscreen frame at 1920x1200 with 4x MSAA on a village of 200 houses,
/// measuring interleaved rounds with both cuts off vs both cuts on.
#[test]
#[ignore = "timing run. Use --release --test cuts cost_of_building_cuts -- --ignored --nocapture"]
fn cost_of_building_cuts() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(1920, 1200);
    let (vertices, indices) = ground(400, 10, 1.);
    let mut scene = Landscape::configured(&r, &vertices, &indices, &grass_maps(), true, true);
    scene.key_direction = Vec3::new(-0.80, 0.45, 0.38).normalize();
    scene.near_distance = 0.2;
    scene.draw_distance = 500.;
    scene.shadow_reach = 180.;
    scene.palette.haze = Haze {
        near: 120.,
        far: 550.,
        origin: Origin::Camera,
        ..Haze::default()
    };

    let hero = Vec3::new(0.0, 0.0, -8.0);
    // 200 multi-part houses (floor, walls, upper floor, roof, furniture), with house 0 around `hero`.
    let mut floors = Vec::with_capacity(200);
    let mut wall_front = Vec::with_capacity(200);
    let mut wall_back = Vec::with_capacity(200);
    let mut wall_sides = Vec::with_capacity(400);
    let mut slabs = Vec::with_capacity(200);
    let mut roofs = Vec::with_capacity(200);
    let mut tables = Vec::with_capacity(200);
    for i in 0..200u32 {
        let (hx, hz, yaw) = if i == 0 {
            (hero.x, hero.z, 0.0)
        } else {
            let row = (i - 1) / 14;
            let col = ((i - 1) % 14) as i32 - 7;
            let h = i.wrapping_mul(2654435761);
            let z = -8.0 - (row + 1) as f32 * 16.5;
            let x = (col as f32 + 0.5) * 14.5 + (((h >> 24) % 7) as f32 - 3.0) * 0.9;
            let yaw = (((h >> 16) % 9) as f32 - 4.0) * 0.08;
            (x, z, yaw)
        };
        let (sy, cy) = yaw.sin_cos();
        let rot = |lx: f32, lz: f32| (hx + lx * cy + lz * sy, hz - lx * sy + lz * cy);
        let (fx, fz) = rot(0.0, 3.3);
        let (bx, bz) = rot(0.0, -3.3);
        let (lx, lz) = rot(-3.3, 0.0);
        let (rx, rz) = rot(3.3, 0.0);
        let (tx, tz) = rot(1.4, -0.4);
        floors.push([hx, 0.02, hz, 1.0, yaw]);
        wall_front.push([fx, 0.02, fz, 1.0, yaw]);
        wall_back.push([bx, 0.02, bz, 1.0, yaw]);
        wall_sides.push([lx, 0.02, lz, 1.0, yaw]);
        wall_sides.push([rx, 0.02, rz, 1.0, yaw]);
        slabs.push([hx, 2.65, hz, 1.0, yaw]);
        roofs.push([hx, 4.6, hz, 1.0, yaw]);
        tables.push([tx, 0.1, tz, 1.0, yaw]);
    }
    let place = |size: Vec3, color: [f32; 3], at: &[[f32; 5]]| {
        let mut b = Batch::new(&r, &cube(size, color));
        b.place(&r, at);
        b
    };
    let models = [
        place(Vec3::new(6.5, 0.08, 6.5), [0.46, 0.32, 0.18], &floors),
        place(Vec3::new(6.9, 4.55, 0.3), [0.80, 0.73, 0.60], &wall_front),
        place(Vec3::new(6.9, 4.55, 0.3), [0.78, 0.71, 0.58], &wall_back),
        place(Vec3::new(0.3, 4.55, 6.3), [0.76, 0.69, 0.56], &wall_sides),
        place(Vec3::new(6.4, 0.2, 6.4), [0.52, 0.36, 0.22], &slabs),
        place(Vec3::new(7.4, 0.35, 7.4), [0.58, 0.22, 0.16], &roofs),
        place(Vec3::new(1.3, 0.8, 0.9), [0.42, 0.28, 0.16], &tables),
        place(Vec3::new(0.48, 1.75, 0.34), [0.06, 0.72, 0.96], &[[hero.x, 0.1, hero.z, 1., 0.]]),
    ];

    let eye = Vec3::new(-3.5, 16.0, 18.0);
    let sight = Sight {
        eye,
        forward: (Vec3::new(0.0, 1.2, -32.0) - eye).normalize(),
    };
    let camera = Camera::Walk {
        sight,
        models: &models,
    };

    let median = |v: &mut [f64]| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let burst = |scene: &mut Landscape, on: bool, n: usize| -> f64 {
        if on {
            scene.window = Some(Window::default());
            scene.roof_cut = Some(RoofCut::default());
        } else {
            scene.window = None;
            scene.roof_cut = None;
        }
        let mut samples = Vec::with_capacity(n);
        for _ in 0..n {
            let start = std::time::Instant::now();
            scene.draw(&r, None, hero, camera, |_| {});
            r.device().poll(wgpu::Maintain::Wait);
            samples.push(start.elapsed().as_secs_f64() * 1000.);
        }
        median(&mut samples)
    };

    let _ = burst(&mut scene, false, 15);
    let _ = burst(&mut scene, true, 15);

    let mut offs = Vec::with_capacity(16);
    let mut ons = Vec::with_capacity(16);
    let mut deltas = Vec::with_capacity(16);
    for round in 0..16 {
        let (off, on) = if round % 2 == 0 {
            let a = burst(&mut scene, false, 5);
            let b = burst(&mut scene, true, 5);
            (a, b)
        } else {
            let b = burst(&mut scene, true, 5);
            let a = burst(&mut scene, false, 5);
            (a, b)
        };
        offs.push(off);
        ons.push(on);
        deltas.push(on - off);
    }
    let off_ms = median(&mut offs);
    let on_ms = median(&mut ons);
    let delta_ms = median(&mut deltas);
    eprintln!(
        "1920x1200 4x MSAA 200 houses median ms: cuts off {off_ms:.3}, cuts on {on_ms:.3}, paired delta {delta_ms:+.3} ms on {}",
        r.info.name
    );
    Ok(())
}
