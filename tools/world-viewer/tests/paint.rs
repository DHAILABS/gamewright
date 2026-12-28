//! Textured materials on rigid and skinned models, checked on real pixels.
//! Set GW_PAINT_PREVIEWS to a directory to keep the frame.
use glam::{Mat4, Quat, Vec3};
use image::{Rgba, RgbaImage};
use serde_json::{Value, json};
use world_viewer::{
    landscape::{Animator, Batch, Camera, Landscape, Progressive, Sight, crowd::Rig},
    lights::Light,
    paint::{self, Look, Paint, Surface, Wrap},
    renderer::Renderer,
};

fn png(image: &RgbaImage) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}
fn flat(rgba: [u8; 4]) -> RgbaImage {
    RgbaImage::from_pixel(8, 8, Rgba(rgba))
}
/// Red on the left half, blue on the right.
fn halves() -> RgbaImage {
    RgbaImage::from_fn(64, 64, |x, _| {
        if x < 32 {
            Rgba([255, 0, 0, 255])
        } else {
            Rgba([0, 0, 255, 255])
        }
    })
}
/// A normal map that leans every normal by (x, y) of its length.
fn lean(x: f32, y: f32) -> RgbaImage {
    let z = (1. - x * x - y * y).sqrt();
    flat([x, y, z, 1.].map(|v| ((v * 0.5 + 0.5) * 255.).round() as u8))
}
const BASE: &str = r#"{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}"#;
/// A two-metre square facing +z, standing on the ground, with one material. Texture
/// i is image i. `skinned` binds the square to one joint, indexes its triangles and
/// adds a clip named sway.
fn glb(images: &[RgbaImage], material: Value, skinned: bool) -> Vec<u8> {
    glb_uvs(images, material, skinned, false)
}
fn glb_uvs(images: &[RgbaImage], material: Value, skinned: bool, tiled: bool) -> Vec<u8> {
    let mut bin = Vec::new();
    let mut views = Vec::new();
    let mut view = |bytes: Vec<u8>| {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        views.push(json!({"buffer": 0, "byteOffset": bin.len(), "byteLength": bytes.len()}));
        bin.extend(bytes);
        views.len() - 1
    };
    let floats = |values: &[f32]| values.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let corners = [[-1., 0.], [1., 0.], [1., 2.], [-1., 0.], [1., 2.], [-1., 2.]];
    view(floats(&corners.map(|[x, y]| [x, y, 0.]).concat()));
    view(floats(&[[0., 0., 1.]; 6].concat()));
    // Image rows run downwards, so the top of the square is v = 0.
    let uv = corners.map(|[x, y]| [(x + 1.) * 0.5, 1. - y * 0.5]);
    view(floats(
        &uv.map(|[u, v]| [if tiled { 2. * u - 1. } else { u }, v])
            .concat(),
    ));
    view(vec![0; 6 * 8]);
    view(floats(&[[1., 0., 0., 0.]; 6].concat()));
    view((0u32..6).flat_map(|i| i.to_le_bytes()).collect());
    view(floats(&Mat4::IDENTITY.to_cols_array()));
    view(floats(&[0., 1.]));
    view(floats(&[[0., 0., 0., 1.]; 2].concat()));
    let pictures: Vec<Value> = images
        .iter()
        .map(|image| json!({"bufferView": view(png(image)), "mimeType": "image/png"}))
        .collect();
    let float = |view: u32, count: u32, kind: &str| {
        json!({"bufferView": view, "componentType": 5126, "count": count, "type": kind})
    };
    let mut attributes = json!({"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2});
    let mut primitive = json!({"material": 0});
    let mut doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "materials": [material],
        "textures": (0..images.len()).map(|i| json!({"source": i})).collect::<Vec<_>>(),
        "images": pictures,
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 6, "type": "VEC3", "min": [-1., 0., 0.], "max": [1., 2., 0.]},
            float(1, 6, "VEC3"),
            float(2, 6, "VEC2"),
            {"bufferView": 3, "componentType": 5123, "count": 6, "type": "VEC4"},
            float(4, 6, "VEC4"),
            {"bufferView": 5, "componentType": 5125, "count": 6, "type": "SCALAR"},
            float(6, 1, "MAT4"),
            {"bufferView": 7, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0.], "max": [1.]},
            float(8, 2, "VEC4")
        ],
    });
    if skinned {
        attributes["JOINTS_0"] = json!(3);
        attributes["WEIGHTS_0"] = json!(4);
        primitive["indices"] = json!(5);
        doc["scenes"][0]["nodes"] = json!([0, 1]);
        doc["nodes"] = json!([{"mesh": 0, "skin": 0}, {"name": "root"}]);
        doc["skins"] = json!([{"joints": [1], "inverseBindMatrices": 6}]);
        doc["animations"] = json!([{
            "name": "sway",
            "channels": [{"sampler": 0, "target": {"node": 1, "path": "rotation"}}],
            "samplers": [{"input": 7, "output": 8, "interpolation": "LINEAR"}]
        }]);
    }
    if tiled {
        let uv1 = view(floats(&uv.concat()));
        let tint = view(floats(&[[0.5, 1., 1.]; 6].concat()));
        doc["accessors"]
            .as_array_mut()
            .unwrap()
            .extend([float(uv1 as u32, 6, "VEC2"), float(tint as u32, 6, "VEC3")]);
        attributes["TEXCOORD_1"] = json!(9);
        attributes["COLOR_0"] = json!(10);
        doc["samplers"] = json!([{"wrapS":10497,"wrapT":10497,"minFilter":9987},{"wrapS":33071,"wrapT":33071,"minFilter":9987}]);
        for (i, t) in doc["textures"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            t["sampler"] = json!(usize::from(i > 0));
        }
    }
    primitive["attributes"] = attributes;
    doc["meshes"] = json!([{"primitives": [primitive]}]);
    doc["bufferViews"] = json!(views);
    doc["buffers"] = json!([{"byteLength": bin.len()}]);
    let mut text = doc.to_string().into_bytes();
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let mut out = Vec::new();
    out.extend(b"glTF");
    out.extend(2u32.to_le_bytes());
    out.extend((28 + text.len() as u32 + bin.len() as u32).to_le_bytes());
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(text);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    out
}
fn scene(r: &Renderer, msaa: bool, prepass: bool) -> Landscape {
    let land = fresh(r, msaa, prepass);
    // The small shaders come while a game runs. A test wants them from its first frame.
    land.finish_programs();
    land
}
fn fresh(r: &Renderer, msaa: bool, prepass: bool) -> Landscape {
    let mut blank = std::io::Cursor::new(Vec::new());
    RgbaImage::new(512, 512)
        .write_to(&mut blank, image::ImageFormat::Png)
        .unwrap();
    let bytes: &'static [u8] = blank.into_inner().leak();
    Landscape::configured(r, &[[0.; 9]; 3], &[0, 1, 2], &[[bytes; 3]; 6], msaa, prepass)
}
fn view(r: &Renderer, scene: &Landscape, models: &[Batch], sight: Sight) -> anyhow::Result<RgbaImage> {
    scene.draw(r, None, Vec3::ZERO, Camera::Walk { sight, models }, |_| {});
    r.readback()
}
/// Look level at the point one metre above the origin, from `distance` metres south.
/// At four metres a pixel of the 320 x 200 frame is about 24 mm.
fn shot(r: &Renderer, scene: &Landscape, models: &[Batch], distance: f32) -> anyhow::Result<RgbaImage> {
    let sight = Sight {
        eye: Vec3::new(0., 1., distance),
        forward: -Vec3::Z,
    };
    view(r, scene, models, sight)
}
const SQUARE: [[f32; 2]; 6] = [[-1., 0.], [1., 0.], [1., 2.], [-1., 0.], [1., 2.], [-1., 2.]];
/// The square of `glb` as a batch with one surface and one vertex colour.
fn panel(r: &Renderer, grey: f32, surface: &Surface) -> Batch {
    let mesh = SQUARE.map(|[x, y]| [x, y, 0., grey, grey, grey]);
    let uv = SQUARE.map(|[x, y]| [(x + 1.) * 0.5, 1. - y * 0.5]);
    let mut batch = Batch::new(r, &mesh)
        .paint(r, &uv, &[(0..6, Some(surface.clone()))])
        .unwrap();
    batch.place(r, &[[0., 0., 0., 1., 0.]]);
    batch
}
/// A level square of `half` metres each way around the origin.
fn floor(r: &Renderer, half: f32, rgb: [f32; 3]) -> (Vec<[f32; 6]>, Vec<[f32; 2]>) {
    let _ = r;
    let corners = [[-1., 1.], [1., 1.], [1., -1.], [-1., 1.], [1., -1.], [-1., -1.]];
    (
        corners
            .map(|[x, z]| [x * half, 0., z * half, rgb[0], rgb[1], rgb[2]])
            .to_vec(),
        corners.map(|[x, z]| [x * 0.5 + 0.5, z * 0.5 + 0.5]).to_vec(),
    )
}
fn hue(frame: &RgbaImage, x: u32, y: u32) -> char {
    let [r, g, b, _] = frame.get_pixel(x, y).0.map(i32::from);
    match () {
        _ if r > 60 && r > 2 * g && r > 2 * b => 'r',
        _ if g > 60 && g > 2 * r && g > 2 * b => 'g',
        _ if b > 60 && b > 2 * r && b > 2 * g => 'b',
        _ if (r - g).abs() < 12 && (g - b).abs() < 12 && r > 60 => 'w',
        _ => '?',
    }
}
fn light(frame: &RgbaImage, x: u32, y: u32) -> i32 {
    let [r, g, b, _] = frame.get_pixel(x, y).0.map(i32::from);
    r + g + b
}
fn close(a: &Rgba<u8>, b: &Rgba<u8>, levels: u8) -> bool {
    a.0.iter().zip(b.0).all(|(x, y)| x.abs_diff(y) <= levels)
}
fn keep(name: &str, frame: &RgbaImage) {
    if let Some(dir) = std::env::var_os("GW_PAINT_PREVIEWS") {
        frame.save(std::path::Path::new(&dir).join(name)).unwrap();
    }
}
fn headless() -> anyhow::Result<Renderer> {
    let mut r = Renderer::headless()?;
    r.resize_frame(320, 200);
    Ok(r)
}
// x = -0.6 and 0.6 at y = 1, seen from four metres.
const LEFT: u32 = 135;
const RIGHT: u32 = 185;

#[test]
fn rigid_and_skinned_models_draw_their_embedded_texture() -> anyhow::Result<()> {
    let r = headless()?;
    let base: Value = serde_json::from_str(BASE)?;
    for (msaa, prepass) in [(false, false), (false, true), (true, true)] {
        let land = scene(&r, msaa, prepass);
        let model = gw_assets::rigid::import_painted(&glb(&[halves()], base.clone(), false))
            .map_err(anyhow::Error::msg)?;
        assert_eq!(model.sections, [(0..6, Some(0))]);
        let mut rigid = Batch::painted(&r, &model)?;
        assert!(rigid.is_painted());
        rigid.place(&r, &[[0., 0., 0., 1., 0.]]);
        let frame = shot(&r, &land, &[rigid], 4.)?;
        assert_eq!([hue(&frame, LEFT, 100), hue(&frame, RIGHT, 100)], ['r', 'b'], "rigid {msaa} {prepass}");

        // The same mesh without its texture is the white of its material.
        let mut plain = Batch::new(&r, &model.mesh);
        plain.place(&r, &[[0., 0., 0., 1., 0.]]);
        let frame = shot(&r, &land, &[plain], 4.)?;
        assert_eq!([hue(&frame, LEFT, 100), hue(&frame, RIGHT, 100)], ['w', 'w']);

        let mut skin = gw_assets::skin::Skin::default();
        skin.append(&glb(&[halves()], base.clone(), true), |_, c| c)
            .map_err(anyhow::Error::msg)?;
        let (animator, batch) = Animator::new(&r, &skin);
        animator.update(&r, &skin.matrices(|_| Quat::IDENTITY));
        let mut skinned = batch.paint_skin(&r, &skin)?;
        assert!(skinned.is_painted());
        // Turned half round: the picture turns with the model.
        skinned.place_scaled(&r, &[[0., 0., 0., 1., 1., 1., std::f32::consts::PI]]);
        let frame = shot(&r, &land, &[skinned], 4.)?;
        assert_eq!([hue(&frame, LEFT, 100), hue(&frame, RIGHT, 100)], ['b', 'r'], "skinned {msaa} {prepass}");
    }
    Ok(())
}

#[test]
fn sections_mix_textured_and_flat_parts_and_bad_input_is_refused() -> anyhow::Result<()> {
    let r = headless()?;
    let land = scene(&r, true, true);
    let paint = Paint::new(&r, &halves(), [Wrap::Clamp; 2]);
    assert_eq!(paint.size(), [64, 64]);
    // 64x64 down to 1x1: seven levels.
    assert_eq!(paint.bytes(), 4 * (4096 + 1024 + 256 + 64 + 16 + 4 + 1));
    let surface = paint.surface(&r);
    let square = |x: f32, rgb: [f32; 3]| {
        [[0., 0.], [1., 0.], [1., 2.], [0., 0.], [1., 2.], [0., 2.]]
            .map(|[u, y]| [x + u, y, 0., rgb[0], rgb[1], rgb[2]])
    };
    // Left square: textured over a white vertex colour. Right square: flat green.
    let mesh = [square(-1., [1.; 3]), square(0., [0., 1., 0.])].concat();
    let uv = [[0., 1.], [1., 1.], [1., 0.], [0., 1.], [1., 0.], [0., 0.]].repeat(2);
    let build = |sections: &[(std::ops::Range<u32>, Option<Surface>)]| Batch::new(&r, &mesh).paint(&r, &uv, sections);
    let mut both = build(&[(0..6, Some(surface.clone())), (6..12, None)]).map_err(anyhow::Error::msg)?;
    both.place(&r, &[[0., 0., 0., 1., 0.]]);
    let frame = shot(&r, &land, &[both], 4.)?;
    // x = -0.75, -0.25 and 0.5.
    assert_eq!([129, 150, 181].map(|x| hue(&frame, x, 100)), ['r', 'b', 'g']);

    // The vertex colour tints the texture: green times red-and-blue is black.
    let mut tinted = build(&[(6..12, Some(surface.clone()))]).map_err(anyhow::Error::msg)?;
    tinted.place(&r, &[[0., 0., 0., 1., 0.]]);
    let frame = shot(&r, &land, &[tinted], 4.)?;
    let [red, green, blue, _] = frame.get_pixel(170, 100).0;
    assert!(red < 12 && green < 12 && blue < 12, "{red} {green} {blue}");
    // What no section covers is not drawn: the left square is gone.
    assert_eq!(frame.get_pixel(129, 100), frame.get_pixel(5, 100));

    assert!(Batch::new(&r, &mesh).paint(&r, &uv[1..], &[]).is_err());
    assert!(build(&[(0..13, None)]).is_err());
    assert!(build(&[(1..6, None)]).is_err());
    let mut nan = uv.clone();
    nan[0][0] = f32::NAN;
    assert!(Batch::new(&r, &mesh).paint(&r, &nan, &[]).is_err());
    assert!(Paint::decode(b"not an image").is_err());
    // A material that names an image the model lacks is refused, not drawn wrong.
    let stray = gw_assets::Material {
        normal: Some(3),
        ..Default::default()
    };
    assert!(paint::surfaces(&r, &[stray], &[], &[]).is_err());
    Ok(())
}

/// Surfaces without rare features are drawn by a smaller shader. A layout
/// that changes nothing visible sends one through the full shader, so the two
/// can be compared. A coat added after loading has to switch it as well.
#[test]
fn the_small_model_shader_draws_the_same_picture() -> anyhow::Result<()> {
    let r = headless()?;
    let land = scene(&r, false, true);
    let base = Paint::new(&r, &halves(), [Wrap::Clamp; 2]);
    let normal = Paint::linear(&r, &lean(0.4, 0.2), [Wrap::Clamp; 2]);
    let rough = Paint::linear(&r, &flat([255, 90, 200, 255]), [Wrap::Clamp; 2]);
    let full = |s: &Surface| {
        let mut lay = paint::Lay::default();
        lay.wash[1] = 1.; // repeats per metre of a coat that is not there
        s.lay(&r, &lay)
    };
    for maps in [false, true] {
        let surface = Surface::new(&r, &Look {
            base: Some(&base),
            normal: maps.then_some(&normal),
            rough: maps.then_some(&rough),
            ..Default::default()
        });
        let batch = panel(&r, 0.8, &surface);
        let batch = [batch];
        let small = shot(&r, &land, &batch, 4.)?;
        full(&surface)?;
        let whole = shot(&r, &land, &batch, 4.)?;
        assert!(small.pixels().zip(whole.pixels()).all(|(a, b)| close(a, b, 1)), "maps {maps}");
        // A green coat from the foot of the wall up to four metres.
        let mut lay = paint::Lay::default();
        lay.wash[4] = 4.;
        lay.wash[8..11].copy_from_slice(&[0., 1., 0.]);
        surface.lay(&r, &lay)?;
        let coated = shot(&r, &land, &batch, 4.)?;
        assert!(!close(coated.get_pixel(LEFT, 100), small.get_pixel(LEFT, 100), 8), "maps {maps}");
    }
    Ok(())
}

/// They come while the game already runs. Until then the full one draws the same.
#[test]
fn a_model_looks_the_same_before_its_small_shader_is_there() -> anyhow::Result<()> {
    let r = headless()?;
    let land = fresh(&r, false, true);
    let base = Paint::new(&r, &halves(), [Wrap::Clamp; 2]);
    let normal = Paint::linear(&r, &lean(0.4, 0.2), [Wrap::Clamp; 2]);
    let surface = Surface::new(&r, &Look { base: Some(&base), normal: Some(&normal), ..Default::default() });
    let batch = [panel(&r, 0.8, &surface)];
    let waited = land.programs_pending();
    let before = shot(&r, &land, &batch, 4.)?;
    assert_eq!(land.programs_pending(), waited, "the first frame began or awaited a program");
    // Drawing alone brings them, and no frame on the way looks different.
    let start = std::time::Instant::now();
    while land.programs_pending() {
        assert!(start.elapsed().as_secs() < 600, "the small shaders never came");
        let now = shot(&r, &land, &batch, 4.)?;
        assert!(before.pixels().zip(now.pixels()).all(|(a, b)| close(a, b, 1)));
    }
    let after = shot(&r, &land, &batch, 4.)?;
    assert!(before.pixels().zip(after.pixels()).all(|(a, b)| close(a, b, 1)));
    Ok(())
}

/// A new graphics preset drops the landscape, perhaps while its small shaders are being made,
/// and the next one wants other samples or the very same shaders again.
#[test]
fn a_landscape_dropped_while_its_small_shaders_are_made_leaves_no_trace() -> anyhow::Result<()> {
    let base = |r: &Renderer| -> anyhow::Result<[Batch; 1]> {
        let base = Paint::new(r, &halves(), [Wrap::Clamp; 2]);
        let normal = Paint::linear(r, &lean(0.4, 0.2), [Wrap::Clamp; 2]);
        let surface = Surface::new(r, &Look { base: Some(&base), normal: Some(&normal), ..Default::default() });
        Ok([panel(r, 0.8, &surface)])
    };
    // What each number of samples looks like, from a renderer of its own, so that nothing
    // made here is there already below.
    let mut want = vec![];
    for msaa in [false, true] {
        let r = headless()?;
        want.push(shot(&r, &scene(&r, msaa, true), &base(&r)?, 4.)?);
    }
    let r = headless()?;
    let batch = base(&r)?;
    let same = |land: &Landscape, msaa: bool, what: &str| -> anyhow::Result<()> {
        let now = shot(&r, land, &batch, 4.)?;
        assert!(want[usize::from(msaa)].pixels().zip(now.pixels()).all(|(a, b)| close(a, b, 1)), "{what}, msaa {msaa}");
        Ok(())
    };
    // The first is begun after 30 frames. Dropped before that, just then and a little later.
    for (frames, msaa) in [(3, false), (31, true), (31, false), (34, true)] {
        let land = fresh(&r, msaa, true);
        for _ in 0..frames { same(&land, msaa, "before the change")?; }
    }
    for msaa in [false, true] {
        let land = fresh(&r, msaa, true);
        let start = std::time::Instant::now();
        while land.programs_pending() {
            assert!(start.elapsed().as_secs() < 600, "the small shaders never came");
            same(&land, msaa, "while they are made")?;
        }
        same(&land, msaa, "with them")?;
    }
    Ok(())
}

/// Which of the two shaders a model gets is chosen anew every frame, by the marks
/// that reach it. A mark that comes, goes and comes back shows at once and leaves
/// nothing behind, and weather looks the same through both.
#[test]
fn the_small_model_shader_gives_way_to_a_mark_in_the_same_frame() -> anyhow::Result<()> {
    use world_viewer::{landscape::surface, post::Settings, vfx::Effect};
    let mut r = Renderer::headless()?;
    r.resize_frame(320, 200);
    r.enable_post(Settings::default());
    let mut land = scene(&r, false, true);
    land.physical_ground = true;
    let base = Paint::new(&r, &flat([150, 140, 120, 255]), [Wrap::Clamp; 2]);
    // Leans up, so that snow holds on it.
    let normal = Paint::linear(&r, &lean(0.2, 0.8), [Wrap::Clamp; 2]);
    let wall = || Surface::new(&r, &Look { base: Some(&base), normal: Some(&normal), ..Default::default() });
    let (small, whole) = (wall(), wall());
    let mut lay = paint::Lay::default();
    lay.wash[1] = 1.; // a coat that is not there keeps the full shader
    whole.lay(&r, &lay)?;
    let (small, whole) = ([panel(&r, 0.8, &small)], [panel(&r, 0.8, &whole)]);
    let both = |land: &Landscape, what: &str| -> anyhow::Result<RgbaImage> {
        let (a, b) = (shot(&r, land, &small, 4.)?, shot(&r, land, &whole, 4.)?);
        assert!(a.pixels().zip(b.pixels()).all(|(a, b)| close(a, b, 1)), "{what}");
        Ok(a)
    };
    let changed = |a: &RgbaImage, b: &RgbaImage| a.pixels().zip(b.pixels()).filter(|(a, b)| !close(a, b, 3)).count();
    let runes = Effect::preset("runes")?;
    let blank = both(&land, "no mark")?;
    for round in 0..2 {
        let hit = Vec3::Y;
        let mark = land.vfx.play(&runes, hit, hit, 42).unwrap();
        assert!(land.vfx.orient(mark, Vec3::Z));
        let marked = both(&land, "a mark on the wall")?;
        assert!(changed(&marked, &blank) > 50, "the mark shows, round {round}");
        // Moved well away, it no longer reaches the wall.
        let off = Vec3::new(30., 1., 0.);
        assert!(land.vfx.retarget(mark, off, off));
        assert!(both(&land, "a mark elsewhere")? == blank, "round {round}");
        assert!(land.vfx.retarget(mark, hit, hit));
        assert!(both(&land, "the mark is back")? == marked, "round {round}");
        land.vfx.stop(mark, true);
        assert!(both(&land, "the mark is gone")? == blank, "round {round}");
    }
    for (what, weather) in [
        ("rain", surface::Surface { wetness: 1., ..Default::default() }),
        ("snow", surface::Surface { snow: 1., frost_line: -2., ..Default::default() }),
        ("wear", surface::Surface { damage: 1., ..Default::default() }),
    ] {
        land.surface = weather;
        assert!(changed(&both(&land, what)?, &blank) > 50, "{what} shows");
    }
    Ok(())
}

#[test]
fn a_distant_texture_averages_its_texels_in_linear_light() -> anyhow::Result<()> {
    let r = headless()?;
    let land = scene(&r, false, true);
    // One-pixel black and white stripes average to half the light of white, which
    // is 188 in sRGB. Averaging the stored numbers instead would give a darker 128.
    let stripes = RgbaImage::from_fn(256, 256, |x, _| {
        let v = if x % 2 == 0 { 0 } else { 255 };
        Rgba([v, v, v, 255])
    });
    let grey = RgbaImage::from_pixel(256, 256, Rgba([188, 188, 188, 255]));
    let mean = |image: &RgbaImage| -> anyhow::Result<f32> {
        let batch = panel(&r, 1., &Paint::new(&r, image, [Wrap::Repeat; 2]).surface(&r));
        // At forty metres the square is about eight pixels wide.
        let frame = shot(&r, &land, &[batch], 40.)?;
        let mut sum = 0.;
        for y in 98..102 {
            for x in 158..162 {
                sum += f32::from(frame.get_pixel(x, y)[1]);
            }
        }
        Ok(sum / 16.)
    };
    let (striped, even) = (mean(&stripes)?, mean(&grey)?);
    assert!(even > 40., "{even}");
    assert!((striped - even).abs() < 0.04 * even, "{striped} against {even}");
    Ok(())
}

#[test]
fn a_cutout_opens_the_surface_and_its_shadow() -> anyhow::Result<()> {
    let r = headless()?;
    // Opaque red on the left half, clear on the right.
    let image = RgbaImage::from_fn(64, 64, |x, _| Rgba([255, 0, 0, if x < 32 { 255 } else { 0 }]));
    let paint = Paint::new(&r, &image, [Wrap::Clamp; 2]);
    let (ground, _) = floor(&r, 40., [0.5; 3]);
    let shadowed = |frame: &RgbaImage| {
        // The floor right of the panel, against lit floor near the camera.
        let lit = light(frame, 160, 190);
        (105..199)
            .flat_map(|y| (206..320).map(move |x| (x, y)))
            .filter(|&(x, y)| light(frame, x, y) * 10 < lit * 8)
            .count()
    };
    for (msaa, prepass) in [(false, false), (true, true)] {
        let land = scene(&r, msaa, prepass);
        let frame = |cutoff: Option<Option<f32>>| -> anyhow::Result<RgbaImage> {
            let mut models = vec![Batch::new(&r, &ground)];
            models[0].place(&r, &[[0., 0., 0., 1., 0.]]);
            if let Some(cutoff) = cutoff {
                let look = Look {
                    base: Some(&paint),
                    cutoff,
                    ..Default::default()
                };
                models.push(panel(&r, 1., &Surface::new(&r, &look)));
            }
            shot(&r, &land, &models, 4.)
        };
        let (empty, whole, cut) = (frame(None)?, frame(Some(None))?, frame(Some(Some(0.5)))?);
        // Without a cutoff the clear half still draws, in the image's own colour.
        assert_eq!([hue(&whole, LEFT, 110), hue(&whole, RIGHT, 110)], ['r', 'r']);
        assert_eq!(hue(&cut, LEFT, 110), 'r');
        assert!(close(cut.get_pixel(RIGHT, 110), empty.get_pixel(RIGHT, 110), 2), "{msaa}");
        let (none, full, half) = (shadowed(&empty), shadowed(&whole), shadowed(&cut));
        assert_eq!(none, 0);
        assert!(full > 150, "{full}");
        assert!(half * 10 > full && half * 10 < full * 8, "{half} of {full} {msaa}");

        // A lamp that casts shadows sees the same holes. The floor alone shades nothing.
        let mut land = land;
        let lamp = Light::point(Vec3::new(-3., 1.5, 1.5), 12., Vec3::splat(40.));
        let mut dimmed = |cutoff: Option<Option<f32>>| -> anyhow::Result<usize> {
            let mut models = vec![Batch::new(&r, &ground)];
            models[0].place(&r, &[[0., 0., 0., 1., 0.]]);
            if let Some(cutoff) = cutoff {
                let look = Look {
                    base: Some(&paint),
                    cutoff,
                    ..Default::default()
                };
                models.push(panel(&r, 1., &Surface::new(&r, &look)));
            }
            land.lights = vec![lamp];
            let open = shot(&r, &land, &models, 4.)?;
            land.lights = vec![lamp.shadowed()];
            let cast = shot(&r, &land, &models, 4.)?;
            Ok(open
                .pixels()
                .zip(cast.pixels())
                .filter(|(a, b)| a.0[0] > b.0[0].saturating_add(5))
                .count())
        };
        let (none, full, half) = (dimmed(None)?, dimmed(Some(None))?, dimmed(Some(Some(0.5)))?);
        assert_eq!(none, 0, "the floor shades itself {msaa}");
        assert!(full > 400, "{full}");
        // Less than the whole panel shades, though part of what is lost was hidden behind it.
        assert!(half * 10 > full * 2 && half * 10 < full * 9, "{half} of {full} by lamp {msaa}");
    }
    Ok(())
}

#[test]
fn a_normal_map_tilts_the_light() -> anyhow::Result<()> {
    let r = headless()?;
    let land = scene(&r, true, true);
    // The sun stands to the left of, above and in front of the square.
    assert!(land.key_direction.x < 0. && land.key_direction.y > 0. && land.key_direction.z > 0.);
    let lit = |map: Option<&RgbaImage>, scale: f32, yaw: f32| -> anyhow::Result<i32> {
        let normal = map.map(|image| Paint::linear(&r, image, [Wrap::Repeat; 2]));
        let look = Look {
            normal: normal.as_ref(),
            normal_scale: scale,
            ..Default::default()
        };
        let mut batch = panel(&r, 0.4, &Surface::new(&r, &look));
        batch.place(&r, &[[0., 0., 0., 1., yaw]]);
        Ok(light(&shot(&r, &land, &[batch], 4.)?, 160, 100))
    };
    let plain = lit(None, 1., 0.)?;
    assert!(plain > 150 && plain < 600, "{plain}");
    assert!((lit(Some(&lean(0., 0.)), 1., 0.)? - plain).abs() <= 6);
    // Red leans along u, to the right here. Green leans up the image.
    let [left, right, up, down] = [[-0.6, 0.], [0.6, 0.], [0., 0.6], [0., -0.6]]
        .map(|[x, y]| lit(Some(&lean(x, y)), 1., 0.));
    let (left, right, up, down) = (left?, right?, up?, down?);
    assert!(left > plain + 60 && up > plain + 60, "{left} {up} over {plain}");
    assert!(right < plain - 60 && down < plain - 60, "{right} {down} under {plain}");
    // Scale: none of the lean, and twice of a small one.
    assert!((lit(Some(&lean(-0.6, 0.)), 0., 0.)? - plain).abs() <= 6);
    let slight = lit(Some(&lean(-0.2, 0.)), 1., 0.)?;
    assert!(lit(Some(&lean(-0.2, 0.)), 2., 0.)? > slight + 20 && slight > plain + 20);
    // Seen from behind, u runs to the left, and the lean follows it.
    assert!(lit(Some(&lean(0.6, 0.)), 1., std::f32::consts::PI)? > plain + 60);
    assert!(lit(Some(&lean(-0.6, 0.)), 1., std::f32::consts::PI)? < plain - 60);
    Ok(())
}

#[test]
fn roughness_and_metal_shape_the_sun_highlight() -> anyhow::Result<()> {
    let r = headless()?;
    let mut land = scene(&r, true, true);
    // Stand where a level mirror at the origin would show the sun.
    let key = land.key_direction.normalize();
    let mirrored = Vec3::new(-key.x, key.y, -key.z);
    let sight = Sight {
        eye: mirrored * 3.,
        forward: -mirrored,
    };
    let render =
        |land: &Landscape, rgb: [f32; 3], rough: Option<[u8; 2]>| -> anyhow::Result<RgbaImage> {
            let (mesh, uv) = floor(&r, 1., rgb);
            let map =
                rough.map(|[g, b]| Paint::linear(&r, &flat([255, g, b, 255]), [Wrap::Repeat; 2]));
            let look = Look {
                rough: map.as_ref(),
                ..Default::default()
            };
            let mut batch = Batch::new(&r, &mesh)
                .paint(&r, &uv, &[(0..6, Some(Surface::new(&r, &look)))])
                .map_err(anyhow::Error::msg)?;
            batch.place(&r, &[[0., 0., 0., 1., 0.]]);
            view(&r, land, &[batch], sight)
        };
    let frame = |rgb, m| render(&land, rgb, m);
    let grey = [0.3; 3];
    let (plain, smooth, coarse) = (
        frame(grey, None)?,
        frame(grey, Some([38, 0]))?,
        frame(grey, Some([255, 0]))?,
    );
    let (centre, aside) = ((160, 100), (120, 100));
    let at = |frame: &RgbaImage, (x, y): (u32, u32)| light(frame, x, y);
    assert!(at(&plain, centre) > 150 && at(&plain, centre) < 600);
    // A smooth surface gathers the sun into a small bright spot. A coarse one
    // spreads it so thin that it barely differs from no map at all.
    assert!(
        at(&smooth, centre) > at(&plain, centre) + 90,
        "{} {}",
        at(&smooth, centre),
        at(&plain, centre)
    );
    assert!((at(&smooth, aside) - at(&plain, aside)).abs() < 30);
    assert!((at(&coarse, centre) - at(&plain, centre)).abs() < 30);
    // A paint's highlight is the sun's own white. A metal has no colour under its
    // shine: it tints the highlight and mirrors an even sky.
    let copper = [0.4, 0.12, 0.];
    let (paint, metal) = (
        frame(copper, Some([38, 0]))?,
        frame(copper, Some([38, 255]))?,
    );
    let [_, _, paint_blue, _] = paint.get_pixel(centre.0, centre.1).0;
    let [metal_red, _, metal_blue, _] = metal.get_pixel(centre.0, centre.1).0;
    assert!(
        paint_blue > metal_blue.saturating_add(60) && metal_red > 200,
        "{paint_blue} {metal_blue} {metal_red}"
    );
    let [red, green, blue, _] = metal.get_pixel(aside.0, aside.1).0;
    assert!(
        red > green + 30 && green > blue + 30 && red > 90,
        "{red} {green} {blue}"
    );
    assert!(at(&metal, aside) + 60 < at(&paint, aside));
    land.palette.model_sun = Vec3::ZERO;
    land.lights.push(world_viewer::lights::Light::point(
        key * 3.,
        8.,
        Vec3::splat(12.),
    ));
    let polished = render(&land, copper, Some([38, 255]))?;
    let matte = render(&land, copper, Some([255, 255]))?;
    assert!(at(&polished, centre) > at(&matte, centre) + 60);
    assert!(at(&polished, aside) < at(&polished, centre));
    Ok(())
}

#[test]
fn occlusion_darkens_ambient_light_and_unlit_ignores_all_light() -> anyhow::Result<()> {
    let r = headless()?;
    let mut land = scene(&r, true, true);
    let shade = Paint::linear(&r, &flat([0, 255, 255, 255]), [Wrap::Repeat; 2]);
    let lit = |land: &Landscape, look: &Look| -> anyhow::Result<Rgba<u8>> {
        let batch = panel(&r, 0.4, &Surface::new(&r, look));
        Ok(*shot(&r, land, &[batch], 4.)?.get_pixel(160, 100))
    };
    let sum = |p: Rgba<u8>| p.0[..3].iter().map(|&v| i32::from(v)).sum::<i32>();
    let occluded = |strength: f32| Look {
        occlusion: Some(&shade),
        occlusion_strength: strength,
        ..Default::default()
    };
    let open = sum(lit(&land, &Look::default())?);
    let (none, half, full) = (
        sum(lit(&land, &occluded(0.))?),
        sum(lit(&land, &occluded(0.5))?),
        sum(lit(&land, &occluded(1.))?),
    );
    assert!((none - open).abs() <= 3, "{none} {open}");
    // With Chan 2018 micro-shadowing, full occlusion (ao = 0) also shadows direct light.
    assert!(half < open - 40 && full < half - 40 && half > 60, "{full} {half} {open}");

    // Night tints everything the sky lights. An unlit surface keeps its own colour.
    land.night = true;
    let grey = Paint::new(&r, &flat([124, 124, 124, 255]), [Wrap::Repeat; 2]);
    let look = |unlit| Look {
        base: Some(&grey),
        unlit,
        ..Default::default()
    };
    let batch = |unlit| panel(&r, 1., &Surface::new(&r, &look(unlit)));
    let [red, _, blue, _] = shot(&r, &land, &[batch(false)], 4.)?.get_pixel(160, 100).0;
    assert!(u32::from(blue) * 4 > u32::from(red) * 5, "{red} {blue}");
    let own = *shot(&r, &land, &[batch(true)], 4.)?.get_pixel(160, 100);
    assert!(close(&own, &Rgba([124, 124, 124, 255]), 3), "{own:?}");
    Ok(())
}

#[test]
fn an_imported_material_brings_its_maps_cutout_and_factors() -> anyhow::Result<()> {
    let r = headless()?;
    let land = scene(&r, true, true);
    // Mid grey on the left, clear on the right, under a map that leans left.
    let base = RgbaImage::from_fn(64, 64, |x, _| Rgba([170, 170, 170, if x < 32 { 255 } else { 0 }]));
    let material = |normal: bool| {
        let mut m: Value = serde_json::from_str(BASE).unwrap();
        m["alphaMode"] = json!("MASK");
        if normal {
            m["normalTexture"] = json!({"index": 1});
        }
        m
    };
    let images = [base, lean(-0.6, 0.)];
    let rigid = |normal: bool| -> anyhow::Result<RgbaImage> {
        let model = gw_assets::rigid::import_painted(&glb(&images, material(normal), false))
            .map_err(anyhow::Error::msg)?;
        assert_eq!(model.materials[0].cutoff, Some(0.5));
        assert_eq!(model.materials[0].normal, normal.then_some(1));
        let mut batch = Batch::painted(&r, &model)?;
        batch.place(&r, &[[0., 0., 0., 1., 0.]]);
        shot(&r, &land, &[batch], 4.)
    };
    let skinned = |normal: bool| -> anyhow::Result<RgbaImage> {
        let mut skin = gw_assets::skin::Skin::default();
        skin.append(&glb(&images, material(normal), true), |_, c| c)
            .map_err(anyhow::Error::msg)?;
        let (animator, batch) = Animator::new(&r, &skin);
        animator.update(&r, &skin.matrices(|_| Quat::IDENTITY));
        let mut batch = batch.paint_skin(&r, &skin)?;
        batch.place(&r, &[[0., 0., 0., 1., 0.]]);
        shot(&r, &land, &[batch], 4.)
    };
    let empty = shot(&r, &land, &[], 4.)?;
    for (flat, bumped) in [(rigid(false)?, rigid(true)?), (skinned(false)?, skinned(true)?)] {
        assert!(light(&bumped, LEFT, 100) > light(&flat, LEFT, 100) + 60);
        for frame in [&flat, &bumped] {
            assert_eq!(frame.get_pixel(RIGHT, 100), empty.get_pixel(RIGHT, 100));
        }
    }
    Ok(())
}

#[test]
fn crowds_and_height_steps_keep_their_textures() -> anyhow::Result<()> {
    let r = headless()?;
    let land = scene(&r, true, true);
    let bytes = glb(&[halves()], serde_json::from_str(BASE)?, true);
    let crowd = |textured: bool| -> anyhow::Result<RgbaImage> {
        let mut rig = Rig::load(&bytes, [((), "sway")]).map_err(anyhow::Error::msg)?;
        if textured {
            rig = rig.textured().map_err(anyhow::Error::msg)?;
        }
        let mut models = Vec::new();
        let mut people = rig.upload_phased(&r, &mut models, "square", |_| 2);
        assert!(people.place_variant(&(), 0, [-1.1, 0., 0., 1., 0.]));
        assert!(people.place_variant(&(), 1, [1.1, 0., 0., 1., 0.]));
        assert_eq!(people.submit(&r, &mut models, 0.), 2);
        assert_eq!(models.iter().filter(|m| m.is_painted()).count(), if textured { 2 } else { 0 });
        shot(&r, &land, &models, 8.)
    };
    // Two pose variants side by side, each a square about 42 pixels wide.
    let (plain, painted) = (crowd(false)?, crowd(true)?);
    let spots = [127, 147, 173, 193];
    assert_eq!(spots.map(|x| hue(&plain, x, 100)), ['w'; 4]);
    assert_eq!(spots.map(|x| hue(&painted, x, 100)), ['r', 'b', 'r', 'b']);

    // A lower textured square and an upper green one, their triangles interleaved.
    let piece = |corners: [[f32; 2]; 3], rgb: [f32; 3]| corners.map(|[x, y]| [x, y, 0., rgb[0], rgb[1], rgb[2]]);
    let mesh = [
        piece([[-1., 0.], [1., 0.], [1., 1.]], [1.; 3]),
        piece([[-1., 1.], [1., 1.], [1., 2.]], [0., 1., 0.]),
        piece([[-1., 0.], [1., 1.], [-1., 1.]], [1.; 3]),
        piece([[-1., 1.], [1., 2.], [-1., 2.]], [0., 1., 0.]),
    ]
    .concat();
    let uv: Vec<[f32; 2]> = mesh.iter().map(|v| [(v[0] + 1.) * 0.5, 1. - v[1]]).collect();
    let sections = [(0..3, Some(0)), (3..6, None), (6..9, Some(0)), (9..12, None)];
    let surfaces = [Paint::new(&r, &halves(), [Wrap::Clamp; 2]).surface(&r)];
    let steps = Progressive::prepare(mesh.clone(), [1., 2.]).map_err(anyhow::Error::msg)?;
    assert!(steps.painted(uv[1..].to_vec(), &sections).is_err());
    let steps = Progressive::prepare(mesh.clone(), [1., 2.]).map_err(anyhow::Error::msg)?;
    assert!(steps.painted(uv.clone(), &sections[..3]).is_err());
    let (whole, [low, both]) = Progressive::prepare(mesh, [1., 2.])
        .map_err(anyhow::Error::msg)?
        .painted(uv, &sections)
        .map_err(anyhow::Error::msg)?
        .upload_painted(&r, &surfaces)?;
    let empty = shot(&r, &land, &[], 4.)?;
    // y = 0.5 is row 121 and y = 1.5 is row 79.
    for (mut batch, top) in [(whole, Some('g')), (low, None), (both, Some('g'))] {
        batch.place(&r, &[[0., 0., 0., 1., 0.]]);
        let frame = shot(&r, &land, &[batch], 4.)?;
        assert_eq!([hue(&frame, LEFT, 121), hue(&frame, RIGHT, 121)], ['r', 'b']);
        match top {
            Some(colour) => assert_eq!([hue(&frame, LEFT, 79), hue(&frame, RIGHT, 79)], [colour; 2]),
            None => assert_eq!(frame.get_pixel(LEFT, 79), empty.get_pixel(LEFT, 79)),
        }
    }
    Ok(())
}

#[test]
fn preview_of_painted_models() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(960, 600);
    let land = scene(&r, true, true);
    // Painted planks with nails: colour, the dip of each seam and where it shines.
    let board = |x: u32, y: u32| (x / 64, x % 64 < 3 || (y + (x / 64) * 90) % 256 < 3);
    let nail = |x: u32, y: u32| (x % 64).abs_diff(32) < 3 && (y % 128).abs_diff(20) < 3;
    let colour = RgbaImage::from_fn(256, 256, |x, y| {
        let (plank, seam) = board(x, y);
        let grain = ((y * 7 + plank * 53) % 23) as u8;
        match (seam, nail(x, y)) {
            (_, true) => Rgba([150, 152, 160, 255]),
            (true, _) => Rgba([62, 40, 22, 255]),
            _ => Rgba([150 + grain, 104 + grain, 58 + grain / 2, 255]),
        }
    });
    let height = |x: i64, y: i64| {
        let (x, y) = (x.rem_euclid(256) as u32, y.rem_euclid(256) as u32);
        let edge = (x % 64).min(63 - x % 64).min(6) as f32 / 6.;
        let end = ((y + (x / 64) * 90) % 256).min(6) as f32 / 6.;
        edge.min(end) + if nail(x, y) { 0.6 } else { 0. }
    };
    let normal = RgbaImage::from_fn(256, 256, |x, y| {
        let (x, y) = (i64::from(x), i64::from(y));
        let slope = Vec3::new(
            height(x - 1, y) - height(x + 1, y),
            height(x, y + 1) - height(x, y - 1),
            0.35,
        )
        .normalize();
        Rgba([slope.x, slope.y, slope.z, 1.].map(|v| ((v * 0.5 + 0.5) * 255.) as u8))
    });
    let rough = RgbaImage::from_fn(256, 256, |x, y| {
        if nail(x, y) {
            Rgba([255, 60, 255, 255])
        } else {
            Rgba([255, 200, 0, 255])
        }
    });
    let material = json!({
        "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicRoughnessTexture": {"index": 2}},
        "normalTexture": {"index": 1}
    });
    let planks = gw_assets::rigid::import_painted(&glb(&[colour.clone(), normal, rough], material, false))
        .map_err(anyhow::Error::msg)?;
    let mut carved = Batch::painted(&r, &planks)?;
    carved.place_scaled(&r, &[[-2.9, 0., 0., 1., 1., 1., 0.35], [0., 0., -0.8, 0.35, 1.6, 1., 0.]]);
    // The same colour without its maps.
    let flat = gw_assets::rigid::import_painted(&glb(&[colour], serde_json::from_str(BASE)?, false))
        .map_err(anyhow::Error::msg)?;
    let mut smooth = Batch::painted(&r, &flat)?;
    smooth.place_scaled(&r, &[[-0.3, 0., 1.2, 0.6, 0.6, 1., 0.]]);
    // A lattice: the gaps are cut out of the square and out of its shadow.
    let lattice = RgbaImage::from_fn(128, 128, |x, y| {
        let slat = (x + y) % 32 < 9 || (x + 128 - y) % 32 < 9 || x < 6 || y < 6 || x > 121 || y > 121;
        Rgba([92, 132, 74, if slat { 255 } else { 0 }])
    });
    let mut cut: Value = serde_json::from_str(BASE)?;
    cut["alphaMode"] = json!("MASK");
    let fence = gw_assets::rigid::import_painted(&glb(&[lattice], cut, false)).map_err(anyhow::Error::msg)?;
    assert_eq!(fence.materials[0].cutoff, Some(0.5));
    let mut fence = Batch::painted(&r, &fence)?;
    fence.place_scaled(&r, &[[2.1, 0., 0.6, 1.3, 0.8, 1., 0.9]]);
    let (ground, _) = floor(&r, 30., [0.46, 0.5, 0.42]);
    let mut ground = Batch::new(&r, &ground);
    ground.place(&r, &[[0., 0., 0., 1., 0.]]);
    let sight = Sight {
        eye: Vec3::new(0.4, 2.2, 5.6),
        forward: Vec3::new(0., -0.22, -1.).normalize(),
    };
    let frame = view(&r, &land, &[ground, carved, smooth, fence], sight)?;
    keep("painted-models.png", &frame);
    // Plank colours show somewhere, and so does the lattice green.
    let seen = |test: &dyn Fn(i32, i32, i32) -> bool| {
        frame
            .pixels()
            .filter(|p| test(p[0].into(), p[1].into(), p[2].into()))
            .count()
    };
    assert!(seen(&|r, g, b| r > g + 25 && g > b + 25 && r > 120) > 5000);
    assert!(seen(&|r, g, b| g > r + 15 && g > b + 25 && g > 90) > 1500);
    Ok(())
}

/// Load every GLB in the directory GW_PAINT_MODELS, draw four of each and report
/// load times, GPU memory and the wall time per offscreen frame with and without
/// their textures, on whatever adapter is present.
#[test]
#[ignore = "timing run. Set GW_PAINT_MODELS and use --ignored --nocapture on an idle machine"]
fn cost_of_textured_models() -> anyhow::Result<()> {
    use std::time::Instant;
    let dir = std::env::var_os("GW_PAINT_MODELS").expect("GW_PAINT_MODELS names a directory of GLBs");
    let mut paths: Vec<_> = std::fs::read_dir(&dir)?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|e| e == "glb"))
        .collect();
    paths.sort();
    let sources: Vec<Vec<u8>> = paths.iter().map(std::fs::read).collect::<Result<_, _>>()?;
    let ms = |start: Instant| start.elapsed().as_secs_f64() * 1000.;

    let start = Instant::now();
    let models: Vec<_> = sources
        .iter()
        .zip(&paths)
        .map(|(bytes, path)| {
            gw_assets::rigid::import_painted(bytes).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))
        })
        .collect::<Result<_, _>>()?;
    let import = ms(start);
    let cache = std::env::temp_dir().join(format!("gw-paint-cost-{}", std::process::id()));
    for bytes in &sources {
        gw_assets::rigid::load_painted(&cache, bytes).map_err(anyhow::Error::msg)?;
    }
    let start = Instant::now();
    for bytes in &sources {
        let (_, status) = gw_assets::rigid::load_painted(&cache, bytes).map_err(anyhow::Error::msg)?;
        assert_eq!(status, gw_assets::rigid::Status::Hit);
    }
    let cached = ms(start);
    std::fs::remove_dir_all(&cache)?;
    let start = Instant::now();
    let images: Vec<_> = models
        .iter()
        .map(|m| paint::decode_all(&m.textures))
        .collect::<Result<_, _>>()?;
    let decode = ms(start);
    let texels: u64 = images
        .iter()
        .flatten()
        .map(|i| u64::from(i.width()) * u64::from(i.height()))
        .sum();
    let triangles: usize = models.iter().map(|m| m.mesh.len() / 3).sum();
    let authored_rounded = models.iter().filter(|m| !m.normals.is_empty()).count();
    let textured = models.iter().filter(|m| m.textured()).count();
    let holes = models
        .iter()
        .flat_map(|m| &m.materials)
        .filter(|m| m.cutoff.is_some())
        .count();
    let maps = models
        .iter()
        .flat_map(|m| &m.materials)
        .filter(|m| m.normal.or(m.rough).or(m.occlusion).is_some())
        .count();

    let mut report = serde_json::Map::new();
    for (width, height) in [(1920, 1200), (3440, 1440)] {
        let mut r = Renderer::headless()?;
        r.resize_frame(width, height);
        let land = scene(&r, true, true);
        let (ground, _) = floor(&r, 80., [0.36, 0.4, 0.3]);
        // Four of each model on a grid that fills the view ahead of the camera.
        let side = (models.len() as f32).sqrt().ceil() as usize * 2;
        let place = |batch: &mut Batch, index: usize, radius: f32| {
            let spots: Vec<[f32; 5]> = (0..4)
                .map(|copy| {
                    let cell = index * 4 + copy * (models.len() + 1);
                    let (column, row) = (cell % side, (cell / side) % side);
                    let scale = (1.6 / radius.max(0.1)).min(1.);
                    [
                        (column as f32 - side as f32 * 0.5 + 0.5) * 4.,
                        0.,
                        -(row as f32) * 4.,
                        scale,
                        cell as f32 * 0.7,
                    ]
                })
                .collect();
            batch.place(&r, &spots);
        };
        let radius = |m: &gw_assets::rigid::Painted| m.mesh.iter().map(|v| Vec3::from_slice(v).length()).fold(0., f32::max);
        let build = |textures: bool, rounded: bool| -> anyhow::Result<(Vec<Batch>, f64)> {
            let mut batches = vec![Batch::new(&r, &ground)];
            batches[0].place(&r, &[[0., 0., 0., 1., 0.]]);
            let start = Instant::now();
            for ((index, model), images) in models.iter().enumerate().zip(&images) {
                let mut batch = Batch::new(&r, &model.mesh);
                if textures && model.textured() {
                    let surfaces = paint::surfaces(&r, &model.materials, &model.textures, images)?;
                    let sections = world_viewer::landscape::sections(&model.sections, &surfaces)?;
                    batch = batch.paint(&r, &model.uv, &sections).map_err(anyhow::Error::msg)?;
                }
                if rounded {
                    batch = batch.smooth(&r, &model.normals).map_err(anyhow::Error::msg)?;
                }
                place(&mut batch, index, radius(model));
                batches.push(batch);
            }
            r.queue().submit([]);
            r.device().poll(wgpu::Maintain::Wait);
            Ok((batches, ms(start)))
        };
        let sight = Sight {
            eye: Vec3::new(0., 5., 12.),
            forward: Vec3::new(0., -0.28, -1.).normalize(),
        };
        let measure = |batches: &[Batch]| {
            let mut samples = vec![];
            for i in 0..70 {
                let start = Instant::now();
                land.draw(&r, None, Vec3::ZERO, Camera::Walk { sight, models: batches }, |_| {});
                r.device().poll(wgpu::Maintain::Wait);
                if i >= 10 {
                    samples.push(ms(start));
                }
            }
            samples.sort_by(f64::total_cmp);
            samples[samples.len() / 2]
        };
        let (plain, _) = build(false, false)?;
        let flat = measure(&plain);
        drop(plain);
        let (smooth, _) = build(true, true)?;
        let (painted, upload) = build(true, false)?;
        // Faceted and rounded in turn, so other work on the machine weighs on both alike.
        let (mut faceted, mut rounded) = (vec![], vec![]);
        for _ in 0..5 {
            faceted.push(measure(&painted));
            rounded.push(measure(&smooth));
        }
        let middle = |mut v: Vec<f64>| {
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        };
        let (drawn, rounded) = (middle(faceted), middle(rounded));
        drop(smooth);
        if width == 1920 {
            land.draw(&r, None, Vec3::ZERO, Camera::Walk { sight, models: &painted }, |_| {});
            keep("textured-models.png", &r.readback()?);
        }
        eprintln!(
            "{width}x{height} 4x MSAA median ms: flat colour {flat:.2}, textured {drawn:.2}, textured and rounded {rounded:.2}, upload {upload:.0} on {}",
            r.info.name
        );
        report.insert(
            format!("{width}x{height}"),
            json!({"flat_ms": flat, "textured_ms": drawn, "rounded_ms": rounded, "upload_ms": upload, "adapter": r.info.name}),
        );
    }
    eprintln!(
        "{} models ({textured} textured, {authored_rounded} authored rounded, {holes} cutout materials, {maps} with other maps), {triangles} triangles x 4, \
         {} images, {:.0} MB on the GPU with mipmaps; import {import:.0} ms, from cache {cached:.0} ms, decode {decode:.0} ms",
        models.len(),
        images.iter().map(Vec::len).sum::<usize>(),
        texels as f64 * 4. * 4. / 3. / 1e6,
    );
    report.insert("models".into(), json!({"count": models.len(), "textured": textured, "triangles": triangles,
        "import_ms": import, "cached_ms": cached, "decode_ms": decode, "gpu_megabytes": texels as f64 * 16. / 3. / 1e6}));
    println!("{}", Value::Object(report));
    Ok(())
}

/// Draw the skinned GLB named by GW_PAINT_SKIN in its bind pose, plain and textured.
#[test]
#[ignore = "needs a model. Set GW_PAINT_SKIN and GW_PAINT_PREVIEWS"]
fn preview_of_a_real_skin() -> anyhow::Result<()> {
    let path = std::env::var_os("GW_PAINT_SKIN").expect("GW_PAINT_SKIN names a skinned GLB");
    let mut r = Renderer::headless()?;
    r.resize_frame(960, 600);
    let land = scene(&r, true, true);
    let mut skin = gw_assets::skin::Skin::default();
    skin.append(&std::fs::read(path)?, |_, c| c).map_err(anyhow::Error::msg)?;
    eprintln!(
        "{} vertices, {} sections, materials {:?}",
        skin.vertices.len(),
        skin.sections.len(),
        skin.materials
    );
    let pose = skin.matrices(|_| Quat::IDENTITY);
    eprintln!("authored rounded: {}", skin.rounded());
    let figure = |textured: bool, x: f32| -> anyhow::Result<Batch> {
        // The figure on the right is shaded by the skin's own normals.
        let (animator, mut batch) = if x > 1. { Animator::smooth(&r, &skin) } else { Animator::new(&r, &skin) };
        animator.update(&r, &pose);
        if textured {
            batch = batch.paint_skin(&r, &skin)?;
        }
        batch.place(&r, &[[x, 0., 0., 1., 0.3]]);
        Ok(batch)
    };
    let (ground, _) = floor(&r, 30., [0.46, 0.5, 0.42]);
    let mut ground = Batch::new(&r, &ground);
    ground.place(&r, &[[0., 0., 0., 1., 0.]]);
    let sight = Sight {
        eye: Vec3::new(0., 1.3, 3.4),
        forward: Vec3::new(0., -0.1, -1.).normalize(),
    };
    let figures = [ground, figure(false, -1.3)?, figure(true, 0.)?, figure(true, 1.3)?];
    let frame = view(&r, &land, &figures, sight)?;
    keep("textured-skin.png", &frame);
    Ok(())
}
/// A real rigid model as it is drawn by default and with its own normals, by day
/// and by night, where what it gives off shows.
#[test]
#[ignore = "needs a model. Set GW_PAINT_MODEL and GW_PAINT_PREVIEWS"]
fn preview_of_a_real_model() -> anyhow::Result<()> {
    use world_viewer::post::{Bloom, Settings};
    let path = std::env::var_os("GW_PAINT_MODEL").expect("GW_PAINT_MODEL names a rigid GLB");
    let mut r = Renderer::headless()?;
    r.resize_frame(960, 600);
    r.enable_post(Settings {
        bloom: Some(Bloom::default()),
        ..Default::default()
    });
    let mut land = scene(&r, true, true);
    let model = gw_assets::rigid::import_painted(&std::fs::read(path)?).map_err(anyhow::Error::msg)?;
    let (low, high) = model.mesh.iter().fold((Vec3::MAX, Vec3::MIN), |(low, high), v| {
        let p = Vec3::from_slice(v);
        (low.min(p), high.max(p))
    });
    eprintln!(
        "{} vertices from {low} to {high}, {} with normals, materials {:?}",
        model.mesh.len(),
        model.normals.len(),
        model.materials
    );
    let size = (high - low).max_element();
    let (ground, _) = floor(&r, 30., [0.46, 0.5, 0.42]);
    let mut ground = Batch::new(&r, &ground);
    ground.place(&r, &[[0., 0., 0., 1., 0.]]);
    let mut faceted = Batch::painted(&r, &model)?;
    faceted.place(&r, &[[-size * 0.6, -low.y, 0., 1., 0.5]]);
    let mut rounded = Batch::painted(&r, &model)?.smooth(&r, &model.normals).map_err(anyhow::Error::msg)?;
    rounded.place(&r, &[[size * 0.6, -low.y, 0., 1., 0.5]]);
    let sight = Sight {
        eye: Vec3::new(0., size * 0.75, size * 2.1),
        forward: Vec3::new(0., -0.12, -1.).normalize(),
    };
    let models = [ground, faceted, rounded];
    keep("real-model.png", &view(&r, &land, &models, sight)?);
    land.night = true;
    keep("real-model-night.png", &view(&r, &land, &models, sight)?);
    Ok(())
}

/// A pixel's three colour channels.
fn rgb(frame: &RgbaImage, x: u32, y: u32) -> [i32; 3] {
    let [r, g, b, _] = frame.get_pixel(x, y).0.map(i32::from);
    [r, g, b]
}
/// The square of `glb` at a depth, with one surface.
fn pane(r: &Renderer, z: f32, look: &Look) -> Batch {
    let mut batch = panel(r, 1., &Surface::new(r, look));
    batch.place(r, &[[0., 0., z, 1., 0.]]);
    batch
}
/// A larger square of one colour behind the others.
fn wall(r: &Renderer, z: f32, rgb: [f32; 3]) -> Batch {
    let mesh = SQUARE.map(|[x, y]| [x * 2., y * 2. - 1., 0., rgb[0], rgb[1], rgb[2]]);
    let mut batch = Batch::new(r, &mesh);
    batch.place(r, &[[0., 0., z, 1., 0.]]);
    batch
}

#[test]
fn a_surface_gives_off_its_own_light() -> anyhow::Result<()> {
    let r = headless()?;
    let grey = Paint::new(&r, &flat([124, 124, 124, 255]), [Wrap::Repeat; 2]);
    let map = Paint::new(&r, &halves(), [Wrap::Clamp; 2]);
    let base = Look {
        base: Some(&grey),
        ..Default::default()
    };
    for (msaa, prepass) in [(false, false), (true, true)] {
        let mut land = scene(&r, msaa, prepass);
        land.night = true;
        let seen = |land: &Landscape, look: &Look| shot(&r, land, &[pane(&r, 0., look)], 4.);
        let dark = seen(&land, &base)?;
        // A map with no colour to multiply gives off nothing, to the last bit.
        let idle = Look {
            glow: Some(&map),
            ..base
        };
        assert_eq!(dark.as_raw(), seen(&land, &idle)?.as_raw());
        let amber = Look {
            glow_color: [0.8, 0.2, 0.],
            ..base
        };
        let (before, after) = (rgb(&dark, 160, 100), rgb(&seen(&land, &amber)?, 160, 100));
        assert!(after[0] > before[0] + 100 && after[1] > before[1] + 20, "{before:?} {after:?}");
        assert!((after[2] - before[2]).abs() <= 2, "{before:?} {after:?}");
        // The map says where and in what colour.
        let mapped = Look {
            glow: Some(&map),
            glow_color: [1.; 3],
            ..base
        };
        let frame = seen(&land, &mapped)?;
        let (left, right) = (rgb(&frame, LEFT, 100), rgb(&frame, RIGHT, 100));
        assert!(left[0] > 240 && left[2] < before[2] + 3, "{left:?}");
        assert!(right[2] > 240 && right[0] < before[0] + 3, "{right:?}");
        let mut flare = pane(&r, 0., &mapped);
        flare.place_affine_tinted(&r, &[(glam::Affine3A::IDENTITY, [0.25; 3])])?;
        let dim = shot(&r, &land, &[flare], 4.)?;
        assert!((115..165).contains(&rgb(&dim, LEFT, 100)[0]));
        assert!((115..165).contains(&rgb(&dim, RIGHT, 100)[2]));
        // By day it adds to the light that falls on the surface.
        land.night = false;
        let (day, lit) = (seen(&land, &base)?, seen(&land, &amber)?);
        assert!(rgb(&lit, 160, 100)[0] > rgb(&day, 160, 100)[0] + 20);

        // A model's emissive factor and strength arrive without any image.
        land.night = true;
        let material = json!({
            "pbrMetallicRoughness": {"baseColorFactor": [0.2, 0.2, 0.2, 1.]},
            "emissiveFactor": [0., 0.5, 0.],
            "extensions": {"KHR_materials_emissive_strength": {"emissiveStrength": 2.}}
        });
        let model = gw_assets::rigid::import_painted(&glb(&[], material.clone(), false))
            .map_err(anyhow::Error::msg)?;
        assert_eq!(model.materials[0].glow_color, [0., 1., 0.]);
        let mut lamp = Batch::painted(&r, &model)?;
        lamp.place(&r, &[[0., 0., 0., 1., 0.]]);
        let green = rgb(&shot(&r, &land, &[lamp], 4.)?, 160, 100);
        assert!(green[1] > 240 && green[0] < 90, "{green:?}");
        let mut skin = gw_assets::skin::Skin::default();
        skin.append(&glb(&[], material, true), |_, c| c)
            .map_err(anyhow::Error::msg)?;
        let (animator, batch) = Animator::new(&r, &skin);
        animator.update(&r, &skin.matrices(|_| Quat::IDENTITY));
        let mut walker = batch.paint_skin(&r, &skin)?;
        walker.place(&r, &[[0., 0., 0., 1., 0.]]);
        let green = rgb(&shot(&r, &land, &[walker], 4.)?, 160, 100);
        assert!(green[1] > 240 && green[0] < 90, "skinned {green:?}");
    }
    Ok(())
}

#[test]
fn a_see_through_surface_mixes_over_what_is_behind_it() -> anyhow::Result<()> {
    let r = headless()?;
    let paint = |rgba: [u8; 4]| Paint::new(&r, &flat(rgba), [Wrap::Clamp; 2]);
    let (blue, red) = (paint([0, 0, 255, 255]), paint([255, 0, 0, 255]));
    // Solid on the left half, clear on the right.
    let fading = RgbaImage::from_fn(64, 64, |x, _| Rgba([0, 0, 255, if x < 32 { 255 } else { 0 }]));
    let fading = Paint::new(&r, &fading, [Wrap::Clamp; 2]);
    fn glass(paint: &Paint, alpha: f32) -> Look<'_> {
        Look {
            base: Some(paint),
            blend: true,
            alpha,
            unlit: true,
            ..Default::default()
        }
    }
    for (msaa, prepass) in [(false, false), (true, true)] {
        let land = scene(&r, msaa, prepass);
        let behind = || wall(&r, -1., [0.8, 0.1, 0.1]);
        let bare = rgb(&shot(&r, &land, &[behind()], 4.)?, 160, 100);
        let through = |look: &Look| -> anyhow::Result<[i32; 3]> {
            Ok(rgb(&shot(&r, &land, &[pane(&r, 0., look), behind()], 4.)?, 160, 100))
        };
        // Half of each, whichever is listed first.
        let half = through(&glass(&blue, 0.5))?;
        assert!(half[0] > 90 && half[0] < bare[0] - 30 && half[2] > 150 && half[2] < 230, "{half:?} over {bare:?}");
        assert_eq!(hue(&shot(&r, &land, &[pane(&r, 0., &glass(&blue, 1.)), behind()], 4.)?, 160, 100), 'b');
        let clear = through(&glass(&blue, 0.))?;
        assert!(clear.iter().zip(bare).all(|(a, b)| (a - b).abs() <= 1), "{clear:?} {bare:?}");
        // The image's own alpha counts too.
        let frame = shot(&r, &land, &[pane(&r, 0., &glass(&fading, 1.)), behind()], 4.)?;
        assert_eq!(hue(&frame, LEFT, 100), 'b');
        let (open, wall_there) = (rgb(&frame, RIGHT, 100), rgb(&shot(&r, &land, &[behind()], 4.)?, RIGHT, 100));
        assert!(open.iter().zip(wall_there).all(|(a, b)| (a - b).abs() <= 1), "{open:?} {wall_there:?} {msaa}");

        // Two panes are mixed from the far one to the near one, however they are listed.
        let pair = |near: &Paint, far: &Paint, swap: bool| -> anyhow::Result<RgbaImage> {
            let mut models = vec![
                pane(&r, 0., &glass(near, 0.5)),
                pane(&r, -0.5, &glass(far, 0.5)),
                wall(&r, -1., [0.9; 3]),
            ];
            if swap {
                models.swap(0, 1);
            }
            shot(&r, &land, &models, 4.)
        };
        let (red_near, listed_last) = (pair(&red, &blue, false)?, pair(&red, &blue, true)?);
        assert_eq!(red_near.as_raw(), listed_last.as_raw(), "{msaa}");
        let (a, b) = (rgb(&red_near, 160, 100), rgb(&pair(&blue, &red, false)?, 160, 100));
        assert!(a[0] > a[2] + 25 && b[2] > b[0] + 25, "{a:?} {b:?}");
        // One batch placed twice is sorted the same way.
        let mut twice = panel(&r, 1., &Surface::new(&r, &glass(&blue, 0.5)));
        twice.place(&r, &[[0., 0., -0.5, 1., 0.], [0., 0., 0., 1., 0.]]);
        let two = rgb(&shot(&r, &land, &[twice, behind()], 4.)?, 160, 100);
        assert!(two[0] < half[0] - 20 && two[2] > half[2], "{two:?} {half:?}");

        // Thin glass casts no shadow and thick glass does.
        let (ground, _) = floor(&r, 40., [0.5; 3]);
        let shadowed = |alpha: f32| -> anyhow::Result<usize> {
            let mut models = vec![Batch::new(&r, &ground)];
            models[0].place(&r, &[[0., 0., 0., 1., 0.]]);
            models.push(pane(&r, 0., &glass(&blue, alpha)));
            let frame = shot(&r, &land, &models, 4.)?;
            let lit = light(&frame, 160, 190);
            Ok((105..199)
                .flat_map(|y| (206..320).map(move |x| (x, y)))
                .filter(|&(x, y)| light(&frame, x, y) * 10 < lit * 8)
                .count())
        };
        assert_eq!(shadowed(0.3)?, 0);
        assert!(shadowed(0.8)? > 150);

        // A model that asks to blend brings its alpha with it, rigid or skinned.
        let material = json!({
            "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "baseColorFactor": [1., 1., 1., 0.5]},
            "alphaMode": "BLEND",
            "extensions": {"KHR_materials_unlit": {}}
        });
        let bytes = glb(&[flat([0, 0, 255, 255])], material.clone(), false);
        let model = gw_assets::rigid::import_painted(&bytes).map_err(anyhow::Error::msg)?;
        assert!(model.materials[0].blend && model.materials[0].alpha == 0.5);
        assert_eq!(model.materials[0].cutoff, None);
        let mut rigid = Batch::painted(&r, &model)?;
        rigid.place(&r, &[[0., 0., 0., 1., 0.]]);
        let seen = rgb(&shot(&r, &land, &[rigid, behind()], 4.)?, 160, 100);
        assert!(seen.iter().zip(half).all(|(a, b)| (a - b).abs() <= 2), "{seen:?} {half:?}");
        let mut skin = gw_assets::skin::Skin::default();
        skin.append(&glb(&[flat([0, 0, 255, 255])], material, true), |_, c| c)
            .map_err(anyhow::Error::msg)?;
        let (animator, batch) = Animator::new(&r, &skin);
        animator.update(&r, &skin.matrices(|_| Quat::IDENTITY));
        let mut skinned = batch.paint_skin(&r, &skin)?;
        skinned.place(&r, &[[0., 0., 0., 1., 0.]]);
        let seen = rgb(&shot(&r, &land, &[skinned, behind()], 4.)?, 160, 100);
        assert!(seen[0] > 90 && seen[0] < bare[0] - 30 && seen[2] > 150, "skinned {seen:?}");
    }
    Ok(())
}

#[test]
fn rounded_shading_follows_the_models_own_normals() -> anyhow::Result<()> {
    let r = headless()?;
    let mesh = SQUARE.map(|[x, y]| [x, y, 0., 0.6, 0.6, 0.6]);
    let same = |a: &RgbaImage, b: &RgbaImage, what: &str| {
        let worst = a.pixels().zip(b.pixels()).filter(|(a, b)| !close(a, b, 2)).count();
        assert!(worst == 0, "{what}: {worst} pixels differ");
    };
    for (msaa, prepass) in [(false, false), (true, true)] {
        let land = scene(&r, msaa, prepass);
        let placed = |batch: Batch| {
            let mut batch = batch;
            batch.place(&r, &[[0., 0., 0., 1., 0.]]);
            batch
        };
        let smooth = |normals: &[[f32; 3]]| Batch::new(&r, &mesh).smooth(&r, normals).unwrap();
        let faceted = shot(&r, &land, &[placed(Batch::new(&r, &mesh))], 4.)?;
        // No normals leaves the batch as it was. The face's own normal changes nothing.
        assert!(!smooth(&[]).is_smooth());
        let own = smooth(&[[0., 0., 1.]; 6]);
        assert!(own.is_smooth() && own.is_painted());
        same(&faceted, &shot(&r, &land, &[placed(own)], 4.)?, "own normals");
        assert!(Batch::new(&r, &mesh).smooth(&r, &[[0., 0., 1.]; 5]).is_err());
        assert!(Batch::new(&r, &mesh).smooth(&r, &[[f32::NAN, 0., 1.]; 6]).is_err());

        // Normals that lean toward the sky catch more sun than ones that lean to the ground.
        let up = shot(&r, &land, &[placed(smooth(&[[0., 0.8, 0.6]; 6]))], 4.)?;
        let down = shot(&r, &land, &[placed(smooth(&[[0., -0.8, 0.6]; 6]))], 4.)?;
        assert!(light(&up, 160, 100) > light(&down, 160, 100) + 60, "{msaa}");
        // Normals that turn from one edge to the other shade the square like a roll.
        let turning = SQUARE.map(|[x, _]| [x * 0.8, 0., 0.6]);
        let roll = shot(&r, &land, &[placed(smooth(&turning))], 4.)?;
        assert_eq!(light(&faceted, LEFT, 100), light(&faceted, RIGHT, 100));
        assert!((light(&roll, LEFT, 100) - light(&roll, RIGHT, 100)).abs() > 40, "{msaa}");

        // Seen from behind, the normal is taken on the side that is seen.
        let turned = |batch: Batch| {
            let mut batch = batch;
            batch.place_scaled(&r, &[[0., 0., 0., 1., 1., 1., std::f32::consts::PI]]);
            batch
        };
        same(
            &shot(&r, &land, &[turned(Batch::new(&r, &mesh))], 4.)?,
            &shot(&r, &land, &[turned(smooth(&[[0., 0., 1.]; 6]))], 4.)?,
            "from behind",
        );
        // Stretched, turned and sheared placements carry the normal with the surface.
        let stretched = |batch: Batch| {
            let mut batch = batch;
            batch.place_scaled(&r, &[[0.2, 0., -1., 0.4, 0.7, 2.5, 0.9]]);
            batch
        };
        same(
            &shot(&r, &land, &[stretched(Batch::new(&r, &mesh))], 4.)?,
            &shot(&r, &land, &[stretched(smooth(&[[0., 0., 1.]; 6]))], 4.)?,
            "stretched",
        );
        let shear = glam::Affine3A::from_cols(
            glam::Vec3A::new(0.8, 0.1, -0.5),
            glam::Vec3A::new(0.3, 0.9, 0.2),
            glam::Vec3A::new(0.4, -0.2, 0.7),
            glam::Vec3A::new(0.1, 0.1, -0.5),
        );
        let sheared = |batch: Batch| {
            let mut batch = batch;
            batch.place_affine(&r, &[shear]);
            batch
        };
        same(
            &shot(&r, &land, &[sheared(Batch::new(&r, &mesh))], 4.)?,
            &shot(&r, &land, &[sheared(smooth(&[[0., 0., 1.]; 6]))], 4.)?,
            "sheared",
        );

        // A texture and a normal map sit on rounded shading as they do on faces.
        let paint = Paint::new(&r, &halves(), [Wrap::Clamp; 2]);
        let uv = SQUARE.map(|[x, y]| [(x + 1.) * 0.5, 1. - y * 0.5]);
        let surface = paint.surface(&r);
        let textured = |normals: &[[f32; 3]]| {
            placed(
                Batch::new(&r, &mesh)
                    .smooth(&r, normals)
                    .unwrap()
                    .paint(&r, &uv, &[(0..6, Some(surface.clone()))])
                    .unwrap(),
            )
        };
        let (flat_tex, round_tex) = (textured(&[]), textured(&[[0., 0., 1.]; 6]));
        assert!(round_tex.is_smooth());
        let frame = shot(&r, &land, &[round_tex], 4.)?;
        assert_eq!([hue(&frame, LEFT, 100), hue(&frame, RIGHT, 100)], ['r', 'b']);
        same(&shot(&r, &land, &[flat_tex], 4.)?, &frame, "textured");

        // A skinned batch carries its normals through the pose.
        let base: Value = serde_json::from_str(BASE)?;
        let bytes = glb(&[halves()], base, true);
        let posed = |smooth: bool, lean: Option<[f32; 3]>| -> anyhow::Result<RgbaImage> {
            let mut skin = gw_assets::skin::Skin::default();
            skin.append(&bytes, |_, c| c).map_err(anyhow::Error::msg)?;
            assert!(!skin.rounded());
            if let Some([x, y, z]) = lean {
                for v in &mut skin.vertices {
                    v[4] = [x, y, z, 0.];
                }
            }
            let (animator, batch) = if smooth { Animator::smooth(&r, &skin) } else { Animator::new(&r, &skin) };
            animator.update(&r, &skin.matrices(|_| Quat::from_rotation_y(0.6)));
            let mut batch = batch.paint_skin(&r, &skin)?;
            assert_eq!(batch.is_smooth(), smooth);
            batch.place(&r, &[[0., 0., 0., 1., 0.]]);
            shot(&r, &land, &[batch], 4.)
        };
        same(&posed(false, None)?, &posed(true, None)?, "posed");
        // The fill baked into the colour follows the normal either way. Only the sun follows it here.
        let (lit_up, lit_down) = (posed(true, Some([0., 0.8, 0.6]))?, posed(true, Some([0., -0.8, 0.6]))?);
        let (flat_up, flat_down) = (posed(false, Some([0., 0.8, 0.6]))?, posed(false, Some([0., -0.8, 0.6]))?);
        let gap = |a: &RgbaImage, b: &RgbaImage| light(a, 150, 100) - light(b, 150, 100);
        assert!(gap(&lit_up, &lit_down) > gap(&flat_up, &flat_down) + 15, "{} {}", gap(&lit_up, &lit_down), gap(&flat_up, &flat_down));
        // An untextured skin is drawn rounded too.
        let mut bare = gw_assets::skin::Skin::default();
        let plain = json!({"pbrMetallicRoughness": {"baseColorFactor": [0.6, 0.6, 0.6, 1.]}});
        bare.append(&glb(&[], plain, true), |_, c| c).map_err(anyhow::Error::msg)?;
        let (animator, mut batch) = Animator::smooth(&r, &bare);
        animator.update(&r, &bare.matrices(|_| Quat::IDENTITY));
        batch.place(&r, &[[0., 0., 0., 1., 0.]]);
        assert_eq!(hue(&shot(&r, &land, &[batch], 4.)?, 160, 100), 'w');

        // Height steps share the normals of the whole model.
        let (whole, parts) = Progressive::prepare(mesh.to_vec(), [3.])
            .unwrap()
            .smooth(vec![[0., 0.8, 0.6]; 6])
            .unwrap()
            .upload(&r);
        assert!(whole.is_smooth() && parts[0].is_smooth());
        let [part] = parts;
        same(&up, &shot(&r, &land, &[placed(part)], 4.)?, "height step");
        assert!(Progressive::prepare(mesh.to_vec(), [3.]).unwrap().smooth(vec![[0., 1., 0.]; 5]).is_err());
    }
    Ok(())
}

/// A ball of few enough faces that faceted shading shows them, with its true normals.
fn ball(radius: f32, rgb: [f32; 3]) -> (Vec<[f32; 6]>, Vec<[f32; 3]>) {
    let (rings, segments) = (9, 14);
    let at = |ring: u32, segment: u32| {
        let (tilt, turn) = (
            std::f32::consts::PI * ring as f32 / rings as f32,
            std::f32::consts::TAU * segment as f32 / segments as f32,
        );
        Vec3::new(tilt.sin() * turn.cos(), tilt.cos(), tilt.sin() * turn.sin())
    };
    let (mut mesh, mut normals) = (vec![], vec![]);
    for ring in 0..rings {
        for segment in 0..segments {
            let [a, b, c, d] = [
                at(ring, segment),
                at(ring, segment + 1),
                at(ring + 1, segment + 1),
                at(ring + 1, segment),
            ];
            for n in [a, b, c, a, c, d] {
                let p = n * radius + Vec3::Y * radius;
                mesh.push([p.x, p.y, p.z, rgb[0], rgb[1], rgb[2]]);
                normals.push(n.to_array());
            }
        }
    }
    (mesh, normals)
}
fn cuboid(low: Vec3, high: Vec3, rgb: [f32; 3]) -> Vec<[f32; 6]> {
    let corner = |i: usize| {
        Vec3::new(
            if i & 1 == 0 { low.x } else { high.x },
            if i & 2 == 0 { low.y } else { high.y },
            if i & 4 == 0 { low.z } else { high.z },
        )
    };
    [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]]
        .iter()
        .flat_map(|&[a, b, c, d]| [a, b, c, a, c, d])
        .map(|i| {
            let p = corner(i);
            [p.x, p.y, p.z, rgb[0], rgb[1], rgb[2]]
        })
        .collect()
}

/// One ball faceted and one rounded, a lantern that glows and panes of glass, by
/// day and by night.
#[test]
fn preview_of_glow_glass_and_rounded_shading() -> anyhow::Result<()> {
    use world_viewer::post::{Bloom, Settings};
    let mut r = Renderer::headless()?;
    r.resize_frame(960, 600);
    r.enable_post(Settings {
        bloom: Some(Bloom::default()),
        ..Default::default()
    });
    let mut land = scene(&r, true, true);
    let put = |mut batch: Batch, x: f32, z: f32| {
        batch.place(&r, &[[x, 0., z, 1., 0.]]);
        batch
    };
    let (ground, _) = floor(&r, 40., [0.33, 0.36, 0.3]);
    let (mesh, normals) = ball(0.85, [0.74, 0.5, 0.36]);
    let lamp_at = Vec3::new(0.9, 1.75, 0.2);
    let glow = Surface::new(
        &r,
        &Look {
            glow_color: [6., 2.9, 0.7],
            ..Default::default()
        },
    );
    let lantern = cuboid(lamp_at - Vec3::splat(0.17), lamp_at + Vec3::splat(0.17), [0.9, 0.7, 0.4]);
    let glass = |rgba: [u8; 4], alpha: f32| {
        let tint = Paint::new(&r, &flat(rgba), [Wrap::Clamp; 2]);
        Surface::new(
            &r,
            &Look {
                base: Some(&tint),
                blend: true,
                alpha,
                ..Default::default()
            },
        )
    };
    let pane = |surface: &Surface, x: f32, z: f32, turn: f32| {
        let mesh = SQUARE.map(|[x, y]| [x * 0.9, y * 0.95, 0., 1., 1., 1.]);
        let mut batch = Batch::new(&r, &mesh)
            .paint(&r, &[[0.; 2]; 6], &[(0..6, Some(surface.clone()))])
            .unwrap();
        batch.place_scaled(&r, &[[x, 0., z, 1., 1., 1., turn]]);
        batch
    };
    let models = vec![
        put(Batch::new(&r, &ground), 0., 0.),
        put(Batch::new(&r, &mesh), -3.3, 0.),
        put(Batch::new(&r, &mesh).smooth(&r, &normals).unwrap(), -1.3, 0.),
        put(Batch::new(&r, &cuboid(Vec3::new(0.83, 0., 0.13), Vec3::new(0.97, 1.58, 0.27), [0.2, 0.19, 0.18])), 0., 0.),
        put(Batch::new(&r, &lantern).paint(&r, &[[0.; 2]; 36], &[(0..36, Some(glow))]).unwrap(), 0., 0.),
        put(Batch::new(&r, &cuboid(Vec3::new(2.75, 0., -1.3), Vec3::new(3.25, 2.2, -0.8), [0.75, 0.16, 0.13])), 0., 0.),
        put(Batch::new(&r, &mesh).smooth(&r, &normals).unwrap(), 4.3, -1.6),
        pane(&glass([120, 190, 215, 255], 0.38), 3.3, 0.9, 0.25),
        pane(&glass([235, 170, 60, 255], 0.5), 2.5, 0.1, -0.35),
    ];
    let sight = Sight {
        eye: Vec3::new(0.4, 2.1, 7.6),
        forward: Vec3::new(0., -0.17, -1.).normalize(),
    };
    let day = view(&r, &land, &models, sight)?;
    land.night = true;
    land.lights = vec![Light::point(lamp_at, 11., Vec3::new(26., 15., 6.)).shadowed()];
    let night = view(&r, &land, &models, sight)?;
    keep("surface-kinds.png", &day);
    keep("surface-kinds-night.png", &night);
    // The lantern is the brightest thing in both, and the night frame is not black around it.
    let peak = |frame: &RgbaImage| frame.pixels().map(|p| i32::from(p.0[0])).max().unwrap();
    assert!(peak(&day) > 250 && peak(&night) > 250);
    let lit = night.pixels().filter(|p| p.0[0] > 60).count();
    assert!(lit > 20_000, "{lit}");
    Ok(())
}

#[test]
fn meshwright_tile_and_atlas_use_independent_coordinates() -> anyhow::Result<()> {
    use gw_assets::rigid::{Status, import_painted, load_painted};
    let r = headless()?;
    let land = scene(&r, false, true);
    let render = |model: &gw_assets::rigid::Painted| -> anyhow::Result<_> {
        let mut batch = Batch::painted(&r, model)?;
        batch.place(&r, &[[0., 0., 0., 1., 0.]]);
        shot(&r, &land, &[batch], 4.)
    };
    let atlas = import_painted(&glb(
        &[halves()],
        json!({
            "extensions":{"KHR_materials_unlit":{}},
            "pbrMetallicRoughness":{"baseColorTexture":{"index":0}}
        }),
        false,
    ))
    .map_err(anyhow::Error::msg)?;
    assert!(atlas.uv1.is_empty());
    let original = render(&atlas)?;
    let xs = [127, 149, 170, 192];
    assert_eq!(xs.map(|x| hue(&original, x, 100)), ['r', 'r', 'b', 'b']);
    // Moving UV0 by half a tile must wrap blue back to red on the right.
    let tile = Paint::new(&r, &halves(), [Wrap::Repeat; 2]);
    let flowing = Surface::new(&r, &Look {
        base: Some(&tile),
        unlit: true,
        ..Default::default()
    });
    let ribbon = [panel(&r, 1., &flowing)];
    flowing.scroll(&r, [-0.25, 0.], 2.)?;
    let moved = shot(&r, &land, &ribbon, 4.)?;
    assert_eq!(xs.map(|x| hue(&moved, x, 100)), ['b', 'b', 'r', 'r']);
    flowing.scroll(&r, [-0.25, 0.], 4.)?;
    let looped = shot(&r, &land, &ribbon, 4.)?;
    assert_eq!(xs.map(|x| hue(&looped, x, 100)), ['r', 'r', 'b', 'b']);

    let overlay = RgbaImage::from_fn(64, 64, |x, _| {
        if x < 32 {
            Rgba([188, 188, 188, 255])
        } else {
            Rgba([137, 137, 137, 255])
        }
    });
    let maps = [halves(), overlay, halves()];
    let mut mat = json!({
        "pbrMetallicRoughness":{"baseColorTexture":{"index":0}},
        "occlusionTexture":{"index":2,"texCoord":1,"strength":0.75},
        "extras":{"meshwright":{"overlay":{"version":1,"texture":1,"texCoord":1,"blend":"multiply_2x","lit":false,"includes_occlusion":true,"size":64,"px_per_m":32}}}
    });
    let bytes = glb_uvs(&maps, mat.clone(), false, true);
    let temp = tempfile::tempdir()?;
    let (a, _) = load_painted(temp.path(), &bytes).map_err(anyhow::Error::msg)?;
    let (b, status) = load_painted(temp.path(), &bytes).map_err(anyhow::Error::msg)?;
    assert_eq!(status, Status::Hit);
    assert_eq!(a, b);
    assert_eq!(a.uv[0][0], -1.);
    assert_eq!(a.uv1[0][0], 0.);
    let m = &a.materials[0];
    assert!(m.unlit && m.includes_occlusion && m.occlusion_uv1);
    assert_eq!(m.occlusion_strength, 0.75);
    assert_eq!(a.textures[m.base.unwrap() as usize].wrap, [Wrap::Repeat; 2]);
    assert_eq!(
        a.textures[m.overlay.unwrap() as usize].wrap,
        [Wrap::Clamp; 2]
    );
    let frame = render(&a)?;
    // Neutral overlay is 188 sRGB. Linear red tint halves red, then UV1 halves the right side.
    for (x, expected) in xs
        .into_iter()
        .zip([[188, 0, 0], [0, 0, 255], [137, 0, 0], [0, 0, 188]])
    {
        let actual = rgb(&frame, x, 100);
        assert!(
            actual
                .iter()
                .zip(expected)
                .all(|(&a, e)| (a - e).abs() <= 4),
            "{x}: {actual:?}"
        );
    }
    let mut skin = gw_assets::skin::Skin::default();
    skin.append(&glb_uvs(&maps, mat.clone(), true, true), |_, c| c)
        .map_err(anyhow::Error::msg)?;
    let (animator, batch) = Animator::new(&r, &skin);
    animator.update(&r, &skin.matrices(|_| Quat::IDENTITY));
    let mut batch = batch.paint_skin(&r, &skin)?;
    batch.place(&r, &[[0., 0., 0., 1., 0.]]);
    let posed = shot(&r, &land, &[batch], 4.)?;
    // skin.wgsl applies the existing 1.2488 soft fill for a +Z normal.
    for (x, expected) in xs
        .into_iter()
        .zip([[208, 0, 0], [0, 0, 255], [152, 0, 0], [0, 0, 208]])
    {
        let actual = rgb(&posed, x, 100);
        assert!(
            actual
                .iter()
                .zip(expected)
                .all(|(&a, e)| (a - e).abs() <= 4),
            "{x}: {actual:?}"
        );
    }
    mat["extras"]["meshwright"]["overlay"]["lit"] = json!(true);
    let flat_maps = [
        flat([180, 180, 180, 255]),
        flat([188, 188, 188, 255]),
        halves(),
    ];
    let ambient = |baked: bool, strength: f32| -> anyhow::Result<_> {
        let mut material = mat.clone();
        material["extras"]["meshwright"]["overlay"]["includes_occlusion"] = json!(baked);
        material["occlusionTexture"]["strength"] = json!(strength);
        let model = import_painted(&glb_uvs(&flat_maps, material, false, true))
            .map_err(anyhow::Error::msg)?;
        let frame = render(&model)?;
        Ok(xs.map(|x| rgb(&frame, x, 100)[1]))
    };
    let open = ambient(false, 0.)?;
    let half = ambient(false, 0.5)?;
    let full = ambient(false, 1.)?;
    assert_eq!(ambient(true, 1.)?, open);
    assert_eq!(open[..2], full[..2]);
    for i in 2..4 {
        assert!(
            open[i] > half[i] && half[i] > full[i],
            "{open:?} {half:?} {full:?}"
        );
    }
    mat["extras"]["meshwright"]["overlay"]["texture"] = json!(777);
    assert!(import_painted(&glb_uvs(&maps, mat, false, true)).is_err());
    Ok(())
}

#[test]
fn external_tiles_share_uploads_match_embedded_and_retire() -> anyhow::Result<()> {
    use gw_assets::rigid::{import_painted, import_painted_path};
    use std::fs;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::create_dir(root.join("models"))?;
    fs::create_dir(root.join("shared maps"))?;
    let material = json!({"pbrMetallicRoughness":{"baseColorTexture":{"index":0},"metallicRoughnessTexture":{"index":2}},
        "normalTexture":{"index":1},"occlusionTexture":{"index":2}});
    let maps = [halves(), lean(-0.3, 0.), flat([225, 150, 0, 255])];
    let embedded = glb(&maps, material, false);
    let len = u32::from_le_bytes(embedded[12..16].try_into()?) as usize;
    let mut doc: Value = serde_json::from_slice(&embedded[20..20 + len])?;
    let first = doc["images"][0]["bufferView"].as_u64().unwrap() as usize;
    let keep = doc["bufferViews"][first]["byteOffset"].as_u64().unwrap() as usize;
    doc["bufferViews"].as_array_mut().unwrap().truncate(first);
    doc["buffers"][0]["byteLength"] = json!(keep);
    for (i, map) in maps.iter().enumerate() {
        fs::write(root.join(format!("shared maps/{i}.png")), png(map))?;
        doc["images"][i] = json!({"uri":format!("../shared%20maps/{i}.png")});
    }
    for name in ["hall", "tower"] {
        doc["nodes"][0]["name"] = json!(name);
        let mut text = serde_json::to_vec(&doc)?;
        text.resize(text.len().next_multiple_of(4), b' ');
        let mut out = embedded[..8].to_vec();
        out.extend(((28 + text.len() + keep) as u32).to_le_bytes());
        out.extend((text.len() as u32).to_le_bytes());
        out.extend(b"JSON");
        out.extend(text);
        out.extend((keep as u32).to_le_bytes());
        out.extend(b"BIN\0");
        out.extend(&embedded[28 + len..28 + len + keep]);
        fs::write(root.join(format!("models/{name}.glb")), out)?;
    }
    let r = headless()?;
    let land = scene(&r, false, true);
    let load = |model: gw_assets::rigid::Painted| -> anyhow::Result<Batch> {
        let mut batch = Batch::painted(&r, &model)?;
        batch.place(&r, &[[0., 0., 0., 1., 0.]]);
        Ok(batch)
    };
    let expected = paint::TileStats {
        uploads: 3,
        decodes: 3,
        resident: 3,
    };
    {
        let hall = load(import_painted_path(root, "models/hall.glb").map_err(anyhow::Error::msg)?)?;
        assert_eq!(paint::tile_stats(&r), expected);
        let tower =
            load(import_painted_path(root, "models/tower.glb").map_err(anyhow::Error::msg)?)?;
        assert_eq!(paint::tile_stats(&r), expected);
        let reference = load(import_painted(&embedded).map_err(anyhow::Error::msg)?)?;
        let render = |b| shot(&r, &land, std::slice::from_ref(b), 4.);
        let pixels = render(&reference)?;
        assert_eq!(hue(&pixels, LEFT, 100), 'r');
        assert!(pixels == render(&hall)? && pixels == render(&tower)?);
        assert_eq!(paint::tile_stats(&r), expected);
        fs::write(root.join("shared maps/0.png"), png(&flat([0, 255, 0, 255])))?;
        let changed =
            load(import_painted_path(root, "models/hall.glb").map_err(anyhow::Error::msg)?)?;
        assert!(render(&changed)? != pixels && render(&tower)? == pixels);
        assert_eq!(paint::tile_stats(&r).uploads, 4);
    }
    assert_eq!(paint::tile_stats(&r).resident, 0);
    fs::remove_file(root.join("shared maps/1.png"))?;
    assert!(
        import_painted_path(root, "models/hall.glb")
            .unwrap_err()
            .contains("1.png")
    );
    Ok(())
}

#[test]
fn layered_instances_animate_independently_under_custom_albedo() -> anyhow::Result<()> {
    use paint::Parameters;
    let r = headless()?;
    let blank = png(&RgbaImage::new(512, 512));
    let create = |expr| {
        Landscape::with_albedo(
            &r,
            &[[0.; 9]; 3],
            &[0, 1, 2],
            &[[blank.as_slice(); 3]; 6],
            false,
            true,
            Some(expr),
        )
    };
    assert!(create("unknown_name").is_err());
    let scene =
        create("mix(rgb, rgb.bgr, params.x * step(0.5, uv.x))").map_err(anyhow::Error::msg)?;
    let look = Look {
        unlit: true,
        ..Default::default()
    };
    let paint = Surface::new(&r, &look);
    let independent = Surface::new(&r, &look);
    let mut models = [panel(&r, 0.4, &paint)];
    let draw = || shot(&r, &scene, &models, 4.);
    let plain = draw()?;
    let red = Parameters {
        layer: [1., 0., 0.],
        opacity: 1.,
        custom: [1., 0., 0., 0.],
        ..Default::default()
    };
    independent.set(&r, red)?;
    assert!(plain == draw()?);
    paint.set(&r, red)?;
    let changed = draw()?;
    assert_eq!(
        [hue(&changed, LEFT, 100), hue(&changed, RIGHT, 100)],
        ['r', 'b']
    );
    paint.scroll(&r, [0.5, 0.], 1.)?;
    let flowed = draw()?;
    assert_eq!([hue(&flowed, LEFT, 100), hue(&flowed, RIGHT, 100)], ['b', 'b']);
    assert!(paint.scroll(&r, [f32::NAN, 0.], 1.).is_err());
    assert!(draw()? == flowed);
    paint.scroll(&r, [0.5, 0.], 0.)?;
    assert!(draw()? == changed);
    paint.set(&r, Parameters::default().blend(red, 0.5))?;
    let midway = draw()?;
    assert!(midway != changed && midway != plain);
    assert!(
        paint
            .set(
                &r,
                Parameters {
                    opacity: f32::NAN,
                    ..red
                }
            )
            .is_err()
    );
    assert!(draw()? == midway);
    paint.set(&r, Parameters::default())?;
    assert!(draw()? == plain);
    keep("layered-panel.png", &changed);

    let half = |x| glam::Affine3A::from_translation(Vec3::X * x)
        * glam::Affine3A::from_scale(Vec3::new(0.5, 1., 1.));
    models[0].place_affine_tinted(&r, &[
        (half(-0.5), [2., 0., 0.]),
        (half(0.5), [0., 0., 1.]),
    ])?;
    assert!(models[0].place_affine_tinted(&r, &[(half(0.), [-1.; 3])]).is_err());
    let tinted = shot(&r, &scene, &models, 4.)?;
    assert_eq!([hue(&tinted, LEFT, 100), hue(&tinted, RIGHT, 100)], ['r', 'b']);
    assert!(tinted.get_pixel(LEFT, 100)[0] > plain.get_pixel(LEFT, 100)[0]);
    models[0].place_affine(&r, &[glam::Affine3A::IDENTITY]);
    assert!(shot(&r, &scene, &models, 4.)? == plain);
    Ok(())
}

#[test]
fn rectangular_light_matches_diffuse_integration_and_reflects_its_shape() -> anyhow::Result<()> {
    use glam::Vec2;
    use world_viewer::lights::RectLight;
    let mut r = headless()?;
    r.resize_frame(321, 201);
    let mut land = scene(&r, false, true);
    land.palette = land
        .palette
        .with_sun(Vec3::ZERO)
        .with_fill(Vec3::ZERO, Vec3::ZERO);
    let light = RectLight::new(
        Vec3::new(0., 1., 1.),
        Vec3::NEG_Z,
        Vec3::Y,
        Vec2::new(1.4, 0.3),
        8.,
        Vec3::ONE,
    );
    let draw = |land: &mut Landscape, emitter: RectLight, roughness: Option<u8>| {
        land.rect_lights = vec![emitter];
        let orm =
            roughness.map(|g| Paint::linear(&r, &flat([255, g, 255, 255]), [Wrap::Repeat; 2]));
        let surface = Surface::new(
            &r,
            &Look {
                rough: orm.as_ref(),
                ..Default::default()
            },
        );
        shot(&r, land, &[panel(&r, 1., &surface)], 4.)
    };
    let center = |image: &RgbaImage| image.get_pixel(160, 100)[0];
    let diffuse = draw(&mut land, light, None)?;
    let back = RectLight {
        normal: Vec3::Z,
        ..light
    };
    assert_eq!(center(&draw(&mut land, back, None)?), 0);
    assert_eq!(
        center(&draw(&mut land, RectLight { range: 1., ..light }, None)?),
        0
    );
    assert!(diffuse == draw(&mut land, back.two_sided(), None)?);

    // Numerically integrate projected area from a white Lambertian surface
    // at (0,1,0), including a panel crossing the receiver's horizon.
    for source in [
        light,
        RectLight {
            position: Vec3::new(0.4, 1., 0.),
            normal: Vec3::NEG_X,
            ..light
        },
    ] {
        let right = source.up.cross(source.normal);
        let delta = source.position - Vec3::Y;
        let mut total = 0.;
        for u in 0..128 {
            for v in 0..128 {
                let unit = |k: i32| (k as f32 + 0.5) / 128. - 0.5;
                let d = delta
                    + right * (unit(u) * source.size.x)
                    + source.up * (unit(v) * source.size.y);
                total += d.z.max(0.) * (-source.normal.dot(d)).max(0.) / d.length_squared().powi(2);
            }
        }
        let window = (1. - (delta.length() / source.range).powi(4)).powi(2);
        let expected =
            total * source.size.x * source.size.y * window / (128. * 128. * std::f32::consts::PI);
        let red = center(&draw(&mut land, source, None)?) as f32 / 255.;
        let measured = ((red + 0.055) / 1.055).powf(2.4);
        assert!(
            (measured - expected).abs() < 0.008,
            "{source:?} measured {measured} expected {expected}"
        );
    }
    let polished = draw(&mut land, light, Some(24))?;
    let matte = draw(&mut land, light, Some(245))?;
    let turned = draw(
        &mut land,
        RectLight {
            up: Vec3::X,
            ..light
        },
        Some(24),
    )?;
    assert!(center(&polished) > center(&matte).saturating_add(80));
    assert!(polished.get_pixel(175, 100)[0] > 180 && polished.get_pixel(160, 115)[0] < 50);
    assert!(turned.get_pixel(175, 100)[0] < 50 && turned.get_pixel(160, 115)[0] > 180);
    keep("rect-polished.png", &polished);
    keep("rect-matte.png", &matte);
    Ok(())
}

#[test]
fn block_textures_keep_colour_and_report_resident_bytes() -> anyhow::Result<()> {
    use paint::Compression::*;
    let r = headless()?;
    let land = scene(&r, false, true);
    let red = [0u8,248,0,0,0,0,0,0];
    let wrap = [Wrap::Clamp; 2];
    for kind in [Bc1, Bc3] {
        let mut bytes = Vec::new();
        for _ in 0..7 {
            if kind == Bc3 {bytes.extend([255,0,0,0,0,0,0,0]);}
            bytes.extend(red);
        }
        let upload = |data:&[u8]| Paint::compressed(&r,kind,[8,8],data,true,wrap);
        let tile = upload(&bytes)?;
        assert!(upload(&bytes[1..]).is_err());
        assert!(Paint::compressed(&r,kind,[9,8],&bytes,true,wrap).is_err());
        bytes.push(0);
        assert!(upload(&bytes).is_err());
        assert_eq!(tile.bytes(), if tile.is_compressed() {bytes.len() as u64-1} else {340});
        let material = Surface::new(&r, &Look {base:Some(&tile),unlit:true,..Default::default()});
        let frame = shot(&r,&land,&[panel(&r,1.,&material)],4.)?;
        let p=frame.get_pixel(160,100);
        assert!(p[0]>200 && p[2]<40,"{kind:?} {p:?}");
    }
    Ok(())
}

#[test]
fn thin_scattering_brushed_grain_and_refracted_environment_change_pixels() -> anyhow::Result<()> {
    use paint::Optics;
    let r = headless()?;
    let mut land = scene(&r, false, true);
    let surface = Surface::new(&r,&Look {roughness:0.42,..Default::default()});
    let model = [panel(&r,0.35,&surface)];
    let capture = |land:&Landscape,optics:Optics| {
        surface.optics(&r,optics)?;
        shot(&r,land,&model,4.)
    };
    assert!(surface.optics(&r, Optics {ior: f32::NAN,..Default::default()}).is_err());
    land.key_direction=Vec3::new(1.,0.,0.04).normalize();
    let normal=capture(&land,Optics::default())?;
    let wax=capture(&land,Optics{subsurface:1.,..Default::default()})?;
    assert!(light(&wax,160,100)>light(&normal,160,100)+10);
    land.key_direction=Vec3::new(0.25,0.,1.).normalize();
    let horizontal=capture(&land,Optics{anisotropy:0.93,..Default::default()})?;
    let vertical=capture(&land,Optics{anisotropy:-0.93,..Default::default()})?;
    assert!(light(&horizontal,160,100)>light(&vertical,160,100)+10);
    let glass=Surface::new(&r,&Look{blend:true,alpha:0.8,..Default::default()});
    let pane=[panel(&r,0.7,&glass)];
    let refract=|ior| {
        glass.optics(&r,Optics{transmission:1.,ior,..Default::default()})?;
        shot(&r,&land,&pane,4.)
    };
    let (air, crystal) = (refract(1.)?,refract(2.2)?);
    assert!(air.pixels().zip(crystal.pixels()).filter(|(a,b)|!close(a,b,2)).count()>400);
    Ok(())
}

#[test]
fn cooked_dds_preserves_colour_normal_alpha_and_odd_edges() -> anyhow::Result<()> {
    use paint::dds::{Dds, Usage, cook};
    let r = headless()?;
    let land = scene(&r, true, true);
    let wrap = [Wrap::Clamp; 2];
    let bc = r
        .device()
        .features()
        .contains(wgpu::Features::TEXTURE_COMPRESSION_BC);
    let upload = |image: &RgbaImage, usage| -> anyhow::Result<Paint> {
        let bytes = cook(image, usage)?;
        let chain = Dds::parse(&bytes)?;
        let tile = chain.upload(&r, wrap)?;
        let aligned = chain.size().iter().all(|v| v % 4 == 0);
        assert_eq!(tile.is_compressed(), aligned && bc);
        if tile.is_compressed() {
            assert_eq!(tile.bytes() as usize, chain.blocks().len());
        } else {
            let raw = Paint::new(&r, image, wrap);
            assert_eq!(tile.bytes(), raw.bytes());
        }
        Ok(tile)
    };
    let colour = |map: &Paint| -> anyhow::Result<RgbaImage> {
        let surface = Surface::new(
            &r,
            &Look {
                base: Some(map),
                cutoff: Some(0.5),
                unlit: true,
                ..Default::default()
            },
        );
        shot(&r, &land, &[panel(&r, 1., &surface)], 4.)
    };
    let base = upload(&halves(), Usage::Colour)?;
    let opaque = colour(&base)?;
    assert_eq!(hue(&opaque, LEFT, 100), 'r');
    assert_eq!(hue(&opaque, RIGHT, 100), 'b');
    for (w, h) in [(64, 64), (63, 35)] {
        let cutout = RgbaImage::from_fn(w, h, |x, _| {
            Rgba([255, 0, 0, if x < w / 2 { 255 } else { 0 }])
        });
        let alpha = upload(&cutout, Usage::Colour)?;
        let cut = colour(&alpha)?;
        let blank = shot(&r, &land, &[], 4.)?;
        assert_eq!(hue(&cut, LEFT, 100), 'r');
        assert_eq!(cut[(RIGHT, 100)], blank[(RIGHT, 100)]);
    }
    for (w, h) in [(12, 8), (11, 9)] {
        let normal = RgbaImage::from_pixel(w, h, lean(-0.6, 0.)[(0, 0)]);
        let map = upload(&normal, Usage::Normal)?;
        let reference = Paint::linear(&r, &normal, wrap);
        let light_from = |p: &Paint| -> anyhow::Result<i32> {
            let surface = Surface::new(
                &r,
                &Look {
                    normal: Some(p),
                    ..Default::default()
                },
            );
            Ok(light(
                &shot(&r, &land, &[panel(&r, 0.4, &surface)], 4.)?,
                160,
                100,
            ))
        };
        let lhs = light_from(&map)?;
        let rhs = light_from(&reference)?;
        assert!((lhs - rhs).abs() <= 6 && lhs > 180, "BC5 {lhs}, RGBA {rhs}");
    }
    Ok(())
}

#[test]
fn cooked_dds_materials_share_uploads_and_validate_slots() -> anyhow::Result<()> {
    use gw_assets::{Material, Texture};
    use paint::dds::{Usage, cook};
    let r = headless()?;
    let land = scene(&r, false, true);
    let image = Texture {
        bytes: cook(&halves(), Usage::Colour)?,
        wrap: [Wrap::Repeat; 2],
    };
    let material = Material {
        base: Some(0),
        unlit: true,
        ..Default::default()
    };
    let load = || {
        paint::load(
            &r,
            std::slice::from_ref(&material),
            std::slice::from_ref(&image),
        )
    };
    let first = load()?;
    let second = load()?;
    assert_eq!(
        paint::tile_stats(&r),
        paint::TileStats {
            decodes: 0,
            uploads: 1,
            resident: 1
        }
    );
    drop(first);
    let frame = shot(&r, &land, &[panel(&r, 1., &second[0])], 4.)?;
    assert_eq!(hue(&frame, LEFT, 100), 'r');
    assert_eq!(hue(&frame, RIGHT, 100), 'b');
    assert!(
        paint::load(
            &r,
            &[Material {
                rough: Some(0),
                ..Default::default()
            }],
            &[image]
        )
        .is_err()
    );
    drop(second);
    assert_eq!(paint::tile_stats(&r).resident, 0);
    Ok(())
}

#[test]
fn cooked_dds_rigid_and_skinned_gltf_share_a_cached_material() -> anyhow::Result<()> {
    use paint::dds::cook_materials;
    let r = headless()?;
    let land = scene(&r, false, true);
    let cache = tempfile::tempdir()?;
    let make = |skin| {
        glb(
            &[halves(), lean(-0.45, 0.)],
            json!({
                "pbrMetallicRoughness":{"baseColorTexture":{"index":0},"metallicFactor":0},
                "normalTexture":{"index":1}
            }),
            skin,
        )
    };
    let mut model = gw_assets::rigid::import_painted(&make(false)).map_err(anyhow::Error::msg)?;
    let cold = cook_materials(
        &mut model.materials,
        &mut model.textures,
        Some(cache.path()),
    )?;
    assert_eq!(cold.built, 2);
    let mut rigid = Batch::painted(&r, &model)?;
    rigid.place(&r, &[[-1.05, 0., 0., 1., 0.]]);
    let mut skin = gw_assets::skin::Skin::default();
    skin.append(&make(true), |_, c| c)
        .map_err(anyhow::Error::msg)?;
    let warm = cook_materials(&mut skin.materials, &mut skin.textures, Some(cache.path()))?;
    assert_eq!(warm.cache_hits, 2);
    let (animator, batch) = Animator::new(&r, &skin);
    animator.update(&r, &skin.matrices(|_| Quat::IDENTITY));
    let mut actor = batch.paint_skin(&r, &skin)?;
    actor.place_scaled(&r, &[[1.05, 0., 0., 1., 1., 1., std::f32::consts::PI]]);
    assert_eq!(
        paint::tile_stats(&r),
        paint::TileStats {
            decodes: 0,
            uploads: 2,
            resident: 2
        }
    );
    let output = shot(&r, &land, &[rigid, actor], 4.)?;
    keep("cooked-models.png", &output);
    assert_eq!(
        [95, 139, 181, 225].map(|x| hue(&output, x, 100)),
        ['r', 'b', 'b', 'r']
    );
    Ok(())
}

#[test]
fn materialx_graphs_render_live_and_restore_paint() -> anyhow::Result<()> {
    use world_viewer::materialx::Graph;
    let r = headless()?;
    let blank = png(&RgbaImage::new(512, 512));
    let jade = Graph::parse(include_str!("../../../examples/materialx/jade.mtlx"))?.compile(None)?;
    let fire = Graph::parse(include_str!("../../../examples/materialx/caldera.mtlx"))?.compile(None)?;
    let mask = Graph::parse(r#"{"nodes":{
        "uv":{"op":"texcoord","type":"vector2"},
        "u":{"op":"extract","type":"float","in":"@uv","index":0},
        "pbr":{"op":"gltf_pbr","type":"surfaceshader","base_color":[1,0,0],
               "metallic":0,"alpha":"@u","alpha_mode":1,"alpha_cutoff":0.5}
    }}"#)?.compile(None)?;
    let scene = Landscape::with_materials(&r, &[[0.; 9]; 3], &[0,1,2], &[[&blank;3];6],
                                          false,false,&[&jade,&fire,&mask]).map_err(anyhow::Error::msg)?;
    let masked = mask.surface(&r, std::path::Path::new("."), 2)?;
    let empty = shot(&r, &scene, &[], 4.)?;
    let cut = shot(&r, &scene, &[panel(&r, 1., &masked)], 4.)?;
    assert!(close(cut.get_pixel(LEFT, 110), empty.get_pixel(LEFT, 110), 2));
    assert_eq!(hue(&cut, RIGHT, 110), 'r');
    let surface = Surface::new(&r, &Look::default());
    let panels = [panel(&r, 1., &surface)];
    let draw = || shot(&r, &scene, &panels, 4.);
    let plain = draw()?;
    surface.material_slot(&r, Some(0))?;
    let green = draw()?;
    assert!(plain != green);
    surface.material_slot(&r, Some(1))?;
    let dim = draw()?;
    let mut params = fire.defaults();
    fire.set(&mut params, "gw_spell", 7.)?;
    surface.set(&r,paint::Parameters{custom:params,..Default::default()})?;
    let bright = draw()?;
    assert!(dim != green && bright != dim);
    assert!(surface.material_slot(&r, Some(16)).is_err());
    assert!(draw()? == bright);
    surface.material_slot(&r, None)?;
    assert!(draw()? == plain);
    Ok(())
}
