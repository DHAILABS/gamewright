//! Shape keys on skinned models, checked on real pixels.
//! Set GW_SHAPE_PREVIEWS to a directory to keep the frame.
use glam::{Mat4, Quat, Vec3};
use gw_assets::skin::{Clip, Skin};
use image::RgbaImage;
use serde_json::{Value, json};
use world_viewer::{
    landscape::{Animator, Batch, Camera, Landscape, Sight, crowd::Rig},
    renderer::Renderer,
};

const WAIST: f32 = 0.9;
const NECK: f32 = 1.45;
const HEAD: f32 = 1.62;
const TOP: f32 = 1.76;

/// A standing figure turned on a lathe: a body that swells at the middle, a
/// neck and a round head. `stout` thickens the middle of the body.
struct Figure {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    indices: Vec<u32>,
    around: u32,
}
fn radius(y: f32, stout: f32) -> f32 {
    use std::f32::consts::PI;
    let body = 0.15 + 0.07 * (PI * (y / 1.4).min(1.)).sin();
    let belly = if (0.5..1.4).contains(&y) { 0.12 * stout * (PI * (y - 0.5) / 0.9).sin().powi(2) } else { 0. };
    let head = (0.14f32.powi(2) - (y - HEAD).powi(2)).max(0.).sqrt();
    let neck = 0.07 * ((TOP - y) / 0.02).clamp(0., 1.);
    if y < 1.4 { body + belly } else { head.max(neck) + 0.15 * ((1.42 - y) / 0.02).clamp(0., 1.) * 0.5 }
}
fn figure(rings: u32, around: u32, stout: f32) -> Figure {
    let (mut positions, mut normals, mut indices) = (vec![], vec![], vec![]);
    for ring in 0..=rings {
        let y = TOP * ring as f32 / rings as f32;
        let r = radius(y, stout).max(1e-3);
        let slope = (radius(y + 1e-3, stout) - radius(y - 1e-3, stout)) / 2e-3;
        for step in 0..around {
            let turn = std::f32::consts::TAU * step as f32 / around as f32;
            let (sin, cos) = turn.sin_cos();
            positions.push([r * cos, y, r * sin]);
            normals.push(Vec3::new(cos, -slope, sin).normalize().to_array());
        }
    }
    for ring in 0..rings {
        for step in 0..around {
            let at = |ring: u32, step: u32| ring * around + step % around;
            let (a, b, c, d) = (at(ring, step), at(ring, step + 1), at(ring + 1, step + 1), at(ring + 1, step));
            indices.extend([a, c, b, a, d, c]);
        }
    }
    Figure {
        positions,
        normals,
        indices,
        around,
    }
}
struct Key {
    name: String,
    moves: Vec<(u32, [f32; 3])>,
    joints: Vec<(&'static str, [f32; 3])>,
}
/// Thicker at the middle, a longer nose, and longer legs that lift the waist
/// and neck joints with everything above them.
fn keys(thin: &Figure, rings: u32) -> Vec<Key> {
    let stout = figure(rings, thin.around, 1.);
    let all = || thin.positions.iter().enumerate().map(|(v, p)| (v as u32, Vec3::from(*p)));
    let key = |name: &str, moves: Vec<(u32, Vec3)>, joints: Vec<(&'static str, [f32; 3])>| Key {
        name: name.into(),
        moves: moves
            .into_iter()
            .filter(|(_, d)| *d != Vec3::ZERO)
            .map(|(v, d)| (v, d.to_array()))
            .collect(),
        joints,
    };
    vec![
        key("stout", all().map(|(v, p)| (v, Vec3::from(stout.positions[v as usize]) - p)).collect(), vec![]),
        key(
            "nose",
            all()
                .map(|(v, p)| {
                    let from_tip = p.distance(Vec3::new(0., HEAD, 0.14));
                    (v, Vec3::Z * 0.09 * (1. - from_tip / 0.06).max(0.))
                })
                .collect(),
            vec![],
        ),
        key(
            "tall",
            all().map(|(v, p)| (v, Vec3::Y * 0.3 * (p.y / WAIST).min(1.))).collect(),
            vec![("waist", [0., 0.3, 0.]), ("neck", [0., 0.3, 0.])],
        ),
    ]
}
/// A skinned GLB with a root at the feet, a waist and a neck, a clip "sway"
/// that leans the waist half a radian over one second, and sparse shape keys.
fn glb(figure: &Figure, keys: &[Key]) -> Vec<u8> {
    part(figure, keys, "figure", [0.78, 0.5, 0.36], Value::Null)
}
/// The same under a mesh name and colour, with the body triangles it covers.
fn part(figure: &Figure, keys: &[Key], name: &str, colour: [f32; 3], hides: Value) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut view = |bytes: Vec<u8>| {
        views.push(json!({"buffer": 0, "byteOffset": bin.len(), "byteLength": bytes.len()}));
        bin.extend(bytes);
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        views.len() - 1
    };
    let floats = |values: &[f32]| values.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let ints = |values: &[u32]| values.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let count = figure.positions.len();
    let mut held = Vec::new();
    let mut weights = Vec::new();
    for [_, y, _] in &figure.positions {
        // Each vertex follows the joint below it, with a soft hand-over at each joint.
        let over = |joint: f32| ((y - joint) / 0.2 + 0.5).clamp(0., 1.);
        let (waist, neck) = (over(WAIST), over(NECK));
        held.extend([0u16, 1, 2, 0].iter().flat_map(|j| j.to_le_bytes()));
        weights.extend([1. - waist, waist - neck, neck, 0.]);
    }
    view(floats(figure.positions.as_flattened()));
    view(floats(figure.normals.as_flattened()));
    view(held);
    view(floats(&weights));
    view(ints(&figure.indices));
    let inverse = [0., WAIST, NECK].map(|y| Mat4::from_translation(-Vec3::Y * y).to_cols_array());
    view(floats(inverse.as_flattened()));
    view(floats(&[0., 1.]));
    view(floats(&[Quat::IDENTITY.to_array(), Quat::from_rotation_z(0.5).to_array()].concat()));
    let float = |view: usize, count: usize, kind: &str| {
        json!({"bufferView": view, "componentType": 5126, "count": count, "type": kind})
    };
    let mut accessors = vec![
        json!({"bufferView": 0, "componentType": 5126, "count": count, "type": "VEC3", "min": [-1., 0., -1.], "max": [1., 2., 1.]}),
        float(1, count, "VEC3"),
        json!({"bufferView": 2, "componentType": 5123, "count": count, "type": "VEC4"}),
        float(3, count, "VEC4"),
        json!({"bufferView": 4, "componentType": 5125, "count": figure.indices.len(), "type": "SCALAR"}),
        float(5, 3, "MAT4"),
        json!({"bufferView": 6, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0.], "max": [1.]}),
        float(7, 2, "VEC4"),
    ];
    let mut targets = vec![];
    let mut offsets = serde_json::Map::new();
    for key in keys {
        let vertices: Vec<u32> = key.moves.iter().map(|(v, _)| *v).collect();
        let values: Vec<f32> = key.moves.iter().flat_map(|(_, d)| *d).collect();
        let (indices, values) = (view(ints(&vertices)), view(floats(&values)));
        targets.push(json!({"POSITION": accessors.len()}));
        accessors.push(json!({
            "componentType": 5126, "count": count, "type": "VEC3", "min": [-1., -1., -1.], "max": [1., 1., 1.],
            "sparse": {"count": vertices.len(), "indices": {"bufferView": indices, "componentType": 5125}, "values": {"bufferView": values}}
        }));
        if !key.joints.is_empty() {
            let joints: serde_json::Map<String, Value> = key.joints.iter().map(|(j, d)| (j.to_string(), json!(d))).collect();
            offsets.insert(key.name.clone(), Value::Object(joints));
        }
    }
    let mut primitive = json!({
        "attributes": {"POSITION": 0, "NORMAL": 1, "JOINTS_0": 2, "WEIGHTS_0": 3},
        "indices": 4,
        "material": 0
    });
    let mut extras = json!({"targetNames": keys.iter().map(|k| k.name.as_str()).collect::<Vec<_>>()});
    if !keys.is_empty() {
        primitive["targets"] = json!(targets);
        extras["joint_offsets"] = Value::Object(offsets);
    }
    if !hides.is_null() {
        extras["hides"] = hides;
    }
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0, 1]}],
        "nodes": [
            {"mesh": 0, "skin": 0},
            {"name": "root", "children": [2]},
            {"name": "waist", "translation": [0., WAIST, 0.], "children": [3]},
            {"name": "neck", "translation": [0., NECK - WAIST, 0.]}
        ],
        "skins": [{"joints": [1, 2, 3], "inverseBindMatrices": 5}],
        "materials": [{"pbrMetallicRoughness": {"baseColorFactor": [colour[0], colour[1], colour[2], 1.], "metallicFactor": 0.}}],
        "animations": [{
            "name": "sway",
            "channels": [{"sampler": 0, "target": {"node": 2, "path": "rotation"}}],
            "samplers": [{"input": 6, "output": 7, "interpolation": "LINEAR"}]
        }],
        "meshes": [{"name": name, "extras": extras, "primitives": [primitive]}],
        "accessors": accessors,
        "bufferViews": views,
        "buffers": [{"byteLength": bin.len()}]
    });
    let mut text = doc.to_string().into_bytes();
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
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
fn person() -> Vec<u8> {
    let thin = figure(88, 48, 0.);
    glb(&thin, &keys(&thin, 88))
}
fn skin(bytes: &[u8]) -> Skin {
    let mut skin = Skin::default();
    skin.append(bytes, |_, c| c).unwrap();
    skin
}
fn weights(skin: &Skin, on: &[(&str, f32)]) -> Vec<f32> {
    let mut weights = vec![0.; skin.morphs.len()];
    for (name, weight) in on {
        weights[skin.morph(name).unwrap()] = *weight;
    }
    weights
}

fn scene(r: &Renderer) -> Landscape {
    let mut blank = std::io::Cursor::new(Vec::new());
    RgbaImage::new(512, 512)
        .write_to(&mut blank, image::ImageFormat::Png)
        .unwrap();
    let bytes: &'static [u8] = blank.into_inner().leak();
    Landscape::configured(r, &[[0.; 9]; 3], &[0, 1, 2], &[[bytes; 3]; 6], true, true)
}
/// Level at waist height from 2.6 metres: a pixel of the 320 x 200 frame is about 16 mm.
fn shot(r: &Renderer, scene: &Landscape, models: &[Batch]) -> anyhow::Result<RgbaImage> {
    let sight = Sight {
        eye: Vec3::new(0., WAIST, 2.6),
        forward: -Vec3::Z,
    };
    scene.draw(r, None, Vec3::ZERO, Camera::Walk { sight, models }, |_| {});
    r.readback()
}
fn headless() -> anyhow::Result<Renderer> {
    let mut r = Renderer::headless()?;
    r.resize_frame(320, 200);
    Ok(r)
}
fn keep(name: &str, frame: &RgbaImage) {
    if let Some(dir) = std::env::var_os("GW_SHAPE_PREVIEWS") {
        frame.save(std::path::Path::new(&dir).join(name)).unwrap();
    }
}
/// The pixels of a row that are not the empty scene's.
fn covered(frame: &RgbaImage, empty: &RgbaImage, y: u32) -> Vec<u32> {
    (0..frame.width())
        .filter(|&x| frame.get_pixel(x, y) != empty.get_pixel(x, y))
        .collect()
}
/// How many pixels differ by more than `levels` in any channel, and the largest difference.
fn apart(a: &RgbaImage, b: &RgbaImage, levels: u8) -> (usize, u8) {
    let gaps = a.pixels().zip(b.pixels()).map(|(a, b)| a.0.iter().zip(b.0).map(|(x, y)| x.abs_diff(y)).max().unwrap());
    (gaps.clone().filter(|gap| *gap > levels).count(), gaps.max().unwrap())
}
// The rows of the frame that show the waist and the middle of the head.
const BELLY: u32 = 97;
const FACE: u32 = 54;

#[test]
fn a_shape_key_shows_at_the_next_update() -> anyhow::Result<()> {
    let r = headless()?;
    let land = scene(&r);
    let empty = shot(&r, &land, &[])?;
    let mut person = skin(&person());
    assert_eq!(person.morphs.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["stout", "nose", "tall"]);
    // The nose is a few vertices of some four thousand.
    assert!(person.morphs[1].moves.len() < 60, "{}", person.morphs[1].moves.len());
    let rest = person.matrices(|_| Quat::IDENTITY);

    let (animator, mut batch) = Animator::smooth(&r, &person);
    batch.place(&r, &[[0., 0., 0., 1., 0.]]);
    animator.update(&r, &rest);
    let models = [batch];
    let thin = shot(&r, &land, &models)?;
    let (belly, face) = (covered(&thin, &empty, BELLY).len(), covered(&thin, &empty, FACE).len());
    assert!((26..=30).contains(&belly) && (16..=19).contains(&face), "{belly} {face}");

    // One weight moves, the same animator and batch draw the new shape.
    person.reshape(&weights(&person, &[("stout", 1.)]));
    animator.reshape(&r, &person.vertices);
    animator.update(&r, &rest);
    let stout = shot(&r, &land, &models)?;
    let wider = covered(&stout, &empty, BELLY).len();
    // 0.12 m more on each side is seven or eight pixels a side.
    assert!((belly + 13..=belly + 17).contains(&wider), "{belly} {wider}");
    assert_eq!(covered(&stout, &empty, FACE).len(), face);
    // It is the frame a skin loaded in that shape gives.
    let (fresh, mut batch) = Animator::smooth(&r, &person);
    batch.place(&r, &[[0., 0., 0., 1., 0.]]);
    fresh.update(&r, &rest);
    assert_eq!(shot(&r, &land, &[batch])?, stout);

    // The key brought no normals. The light still falls as on a figure that was
    // modelled stout, whose normals come from the curve it was turned on.
    let modelled = skin(&glb(&figure(88, 48, 1.), &[]));
    let (made, mut batch) = Animator::smooth(&r, &modelled);
    batch.place(&r, &[[0., 0., 0., 1., 0.]]);
    made.update(&r, &rest);
    let modelled = shot(&r, &land, &[batch])?;
    let (off, worst) = apart(&stout, &modelled, 8);
    assert!(off < 12 && worst < 40, "{off} pixels differ, by up to {worst}");
    // With the rest shape's normals on the new shape it would not.
    let mut stale = person.vertices.clone();
    person.reshape(&[]);
    for (v, rest) in stale.iter_mut().zip(&person.vertices) {
        v[4] = rest[4];
    }
    animator.reshape(&r, &stale);
    animator.update(&r, &rest);
    let (off, _) = apart(&shot(&r, &land, &models)?, &modelled, 8);
    assert!(off > 150, "{off}");

    // Back at rest, and the nose alone: the face changes and the belly does not.
    animator.reshape(&r, &person.vertices);
    animator.update(&r, &rest);
    assert_eq!(shot(&r, &land, &models)?, thin);
    person.reshape(&weights(&person, &[("nose", 1.)]));
    animator.reshape(&r, &person.vertices);
    animator.update(&r, &rest);
    let nose = shot(&r, &land, &models)?;
    let changed = |y: u32| (0..320).filter(|&x| nose.get_pixel(x, y) != thin.get_pixel(x, y)).count();
    assert!(changed(FACE) > 2 && changed(BELLY) == 0, "{} {}", changed(FACE), changed(BELLY));
    Ok(())
}

#[test]
fn a_key_that_moves_joints_keeps_skin_and_skeleton_together() -> anyhow::Result<()> {
    let r = headless()?;
    let land = scene(&r);
    let bytes = person();
    let twin = skin(&bytes);
    let mut person = skin(&bytes);
    let clip = Clip::load(&bytes, "sway", &person).map_err(anyhow::Error::msg)?;
    person.reshape(&weights(&person, &[("tall", 1.)]));
    assert_eq!(person.bind_position("waist").unwrap(), Vec3::Y * (WAIST + 0.3));

    let draw = |palette: &[Mat4]| -> anyhow::Result<RgbaImage> {
        let (animator, mut batch) = Animator::smooth(&r, &person);
        batch.place(&r, &[[0., 0., 0., 1., 0.]]);
        animator.update(&r, palette);
        shot(&r, &land, &[batch])
    };
    // The end of the clip leans the waist half a radian.
    let lean = |joint: &str| if joint == "waist" { Quat::from_rotation_z(0.5) } else { Quat::IDENTITY };
    let sampled = clip.sample(0.999_999);
    for (sampled, rest) in sampled.iter().zip(twin.matrices(lean)) {
        assert!(sampled.abs_diff_eq(rest, 1e-4));
    }
    // Fitted, the clip turns the build about its own waist, as its own joints do.
    let own = person.matrices(lean);
    let mut fitted = sampled.clone();
    person.fit(&mut fitted);
    for (fitted, own) in fitted.iter().zip(&own) {
        assert!(fitted.abs_diff_eq(*own, 1e-4), "{fitted} {own}");
    }
    let (right, fit, loose) = (draw(&own)?, draw(&fitted)?, draw(&sampled)?);
    assert!(apart(&right, &fit, 2).0 == 0, "{:?}", apart(&right, &fit, 2));
    // Left as sampled, the upper body turns about where the waist used to be
    // and slides off the legs.
    assert!(apart(&right, &loose, 30).0 > 300, "{:?}", apart(&right, &loose, 30));

    // A crowd of that build is fitted by the crowd.
    let rig = Rig::load(&bytes, [((), "sway")]).map_err(anyhow::Error::msg)?;
    let tall = weights(rig.skin(), &[("tall", 1.)]);
    let mut models = Vec::new();
    let mut people = rig.shaped(&tall).smooth().upload(&r, &mut models, "person");
    assert!(people.place(&(), [0., 0., 0., 1., 0.]));
    people.submit(&r, &mut models, 0.6);
    let mut fitted = clip.sample(0.6);
    person.fit(&mut fitted);
    assert_eq!(shot(&r, &land, &models)?, draw(&fitted)?);
    Ok(())
}

#[test]
fn preview_of_shape_keys() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(960, 600);
    let land = scene(&r);
    let bytes = person();
    let clip = Clip::load(&bytes, "sway", &skin(&bytes)).map_err(anyhow::Error::msg)?;
    // At rest, stout with a long nose, tall, and tall and stout leaning at the waist.
    let builds: [(&[(&str, f32)], f32); 4] = [
        (&[], 0.),
        (&[("stout", 1.), ("nose", 1.)], 0.),
        (&[("tall", 1.)], 0.),
        (&[("tall", 1.), ("stout", 0.6), ("nose", 0.5)], 0.7),
    ];
    let mut models = vec![];
    let grey = [0.46, 0.5, 0.42];
    let ground: Vec<[f32; 6]> = [[-1., 1.], [1., 1.], [1., -1.], [-1., 1.], [1., -1.], [-1., -1.]]
        .map(|[x, z]: [f32; 2]| [x * 30., 0., z * 30., grey[0], grey[1], grey[2]])
        .to_vec();
    let mut floor = Batch::new(&r, &ground);
    floor.place(&r, &[[0., 0., 0., 1., 0.]]);
    models.push(floor);
    for (i, (build, seconds)) in builds.into_iter().enumerate() {
        let mut person = skin(&bytes);
        person.reshape(&weights(&person, build));
        let (animator, mut batch) = Animator::smooth(&r, &person);
        let mut palette = clip.sample(seconds);
        person.fit(&mut palette);
        animator.update(&r, &palette);
        // Side on to the camera, so the nose shows.
        batch.place(&r, &[[i as f32 * 1.1 - 1.65, 0., 0., 1., -0.7]]);
        models.push(batch);
    }
    let sight = Sight {
        eye: Vec3::new(0., 1.25, 4.2),
        forward: Vec3::new(0., -0.06, -1.).normalize(),
    };
    land.draw(&r, None, Vec3::ZERO, Camera::Walk { sight, models: &models }, |_| {});
    let frame = r.readback()?;
    keep("shape-keys.png", &frame);
    // Four figures stand on the ground, the tall ones higher than the others.
    let empty = {
        land.draw(&r, None, Vec3::ZERO, Camera::Walk { sight, models: &models[..1] }, |_| {});
        r.readback()?
    };
    let top = |from: u32, to: u32| {
        (0..600)
            .find(|&y| (from..to).any(|x| frame.get_pixel(x, y) != empty.get_pixel(x, y)))
            .unwrap()
    };
    let tops = [top(120, 300), top(300, 480), top(480, 660), top(660, 900)];
    assert!(tops[2] + 20 < tops[0] && tops[0].abs_diff(tops[1]) < 3, "{tops:?}");
    Ok(())
}

/// A great helm: the figure's head and neck, a quarter wider, as a part of its own.
/// Returns it with the numbers of the body's triangles it covers.
fn helm(body: &Figure, rings: u32) -> (Figure, Vec<u32>) {
    let around = body.around;
    let from = (1.47 / TOP * rings as f32).ceil() as u32;
    let own = |v: &[[f32; 3]]| v[(from * around) as usize..].to_vec();
    let mut positions = own(&body.positions);
    for p in &mut positions {
        (p[0], p[2]) = (p[0] * 1.25, p[2] * 1.25);
    }
    let mut indices = vec![];
    for ring in 0..rings - from {
        for step in 0..around {
            let at = |ring: u32, step: u32| ring * around + step % around;
            let (a, b, c, d) = (at(ring, step), at(ring, step + 1), at(ring + 1, step + 1), at(ring + 1, step));
            indices.extend([a, c, b, a, d, c]);
        }
    }
    let part = Figure {
        positions,
        normals: own(&body.normals),
        indices,
        around,
    };
    // Two triangles for each step of each ring, in the order `figure` wrote them.
    (part, (from * around * 2..rings * around * 2).collect())
}
#[test]
fn a_worn_part_hides_the_body_under_it() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(960, 600);
    let land = scene(&r);
    let body = figure(88, 48, 0.);
    // A key that widens the head by half, so it pokes out of the sides of a helm made for the head at rest.
    let mut all = keys(&body, 88);
    all.push(Key {
        name: "big_head".into(),
        moves: (body.positions.iter().enumerate())
            .filter(|(_, p)| p[1] > 1.5)
            .map(|(v, p)| (v as u32, [p[0] * 0.5, 0., 0.]))
            .collect(),
        joints: vec![],
    });
    let (iron, covered) = helm(&body, 88);
    let steel = [0.3, 0.33, 0.4];
    let body = glb(&body, &all);
    let masked = part(&iron, &[], "helm", steel, json!({"mesh": "figure", "triangles": covered}));
    assert_eq!(gw_assets::skin::hides(&masked).map_err(anyhow::Error::msg)?.len(), 1);

    // Left: the helm over the whole body, as a part without a mask would be. Right: with its mask.
    let mut models = vec![];
    let mut hidden = 0;
    for (x, mask) in [(-0.7, false), (0.7, true)] {
        let mut person = skin(&body);
        person.reshape(&weights(&person, &[("big_head", 1.)]));
        person.append(&masked, |_, c| c).map_err(anyhow::Error::msg)?;
        if !mask {
            person.show_all();
        }
        hidden = person.hidden();
        let (animator, mut batch) = Animator::smooth(&r, &person);
        animator.update(&r, &person.matrices(|_| Quat::IDENTITY));
        batch.place(&r, &[[x, 0., 0., 1., 0.]]);
        models.push(batch);
    }
    assert_eq!(hidden, covered.len());
    let sight = Sight {
        eye: Vec3::new(0., 1.45, 2.2),
        forward: Vec3::new(0., -0.05, -1.).normalize(),
    };
    land.draw(&r, None, Vec3::ZERO, Camera::Walk { sight, models: &models }, |_| {});
    let frame = r.readback()?;
    keep("hide-mask.png", &frame);
    // Skin is the redder of the two colours. Count it around each head.
    let skin_pixels = |columns: std::ops::Range<u32>| {
        let mut count = 0;
        for y in 170..256 {
            for x in columns.clone() {
                let [red, _, blue, _] = frame.get_pixel(x, y).0;
                count += (red as i32 > blue as i32 + 40) as u32;
            }
        }
        count
    };
    let (through, clean) = (skin_pixels(120..440), skin_pixels(520..840));
    assert!(through > 300 && clean == 0, "{through} {clean}");
    // Below the helm both bodies cover the same ground.
    land.draw(&r, None, Vec3::ZERO, Camera::Walk { sight, models: &[] }, |_| {});
    let empty = r.readback()?;
    let body_pixels = |columns: std::ops::Range<u32>| {
        (380..600)
            .flat_map(|y| columns.clone().map(move |x| (x, y)))
            .filter(|&(x, y)| frame.get_pixel(x, y) != empty.get_pixel(x, y))
            .count()
    };
    let (left, right) = (body_pixels(120..440), body_pixels(520..840));
    assert!(left > 5000 && left.abs_diff(right) < left / 50, "{left} {right}");
    Ok(())
}

/// GW_SHAPE_COST=1 cargo test --release --test shape cost_of -- --ignored --nocapture
#[test]
#[ignore = "a measurement: run it alone on an idle machine"]
fn cost_of_shape_keys() -> anyhow::Result<()> {
    use std::time::Instant;
    let ms = |start: Instant| start.elapsed().as_secs_f64() * 1000.;
    let middle = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    // A person of about twenty thousand vertices with 120 keys: the three
    // above, which move much of the body, and 117 that each move a patch of
    // some three hundred vertices.
    let (rings, around) = (200, 100);
    let thin = figure(rings, around, 0.);
    let mut all = keys(&thin, rings);
    for gene in 0..117u32 {
        let (ring, step) = ((gene * 37) % (rings - 20), (gene * 53) % around);
        let mut moves = vec![];
        for up in 0..15 {
            for along in 0..20 {
                let v = (ring + up) * around + (step + along) % around;
                let out = Vec3::from(thin.normals[v as usize]) * 0.02;
                moves.push((v, out.to_array()));
            }
        }
        all.push(Key {
            name: format!("gene{gene}"),
            moves,
            joints: vec![],
        });
    }
    let bytes = glb(&thin, &all);
    let start = Instant::now();
    let mut person = skin(&bytes);
    let load = ms(start);
    let moved: usize = person.morphs.iter().map(|m| m.moves.len()).sum();
    let every: Vec<f32> = (0..person.morphs.len()).map(|i| 0.2 + 0.6 * ((i * 7 % 10) as f32 / 10.)).collect();
    let clip = Clip::load(&bytes, "sway", &person).map_err(anyhow::Error::msg)?;

    let mut blend = vec![];
    for round in 0..200 {
        let mut weights = every.clone();
        weights[round % 120] = round as f32 / 200.;
        let start = Instant::now();
        person.reshape(&weights);
        blend.push(ms(start));
    }
    let blend = middle(blend);

    let mut r = Renderer::headless()?;
    r.resize_frame(1920, 1200);
    let land = scene(&r);
    let sight = Sight {
        eye: Vec3::new(0., 1.2, 3.),
        forward: Vec3::new(0., -0.1, -1.).normalize(),
    };
    let frame = |models: &[Batch]| {
        land.draw(&r, None, Vec3::ZERO, Camera::Walk { sight, models }, |_| {});
        r.device().poll(wgpu::Maintain::Wait);
    };
    // One person in the creator: a weight changes every frame, or none does.
    let (animator, mut batch) = Animator::smooth(&r, &person);
    batch.place(&r, &[[0., 0., 0., 1., 0.]]);
    let hero = [batch];
    let (mut still, mut dragging) = (vec![], vec![]);
    let (mut mixing, mut sending) = (vec![], vec![]);
    for round in 0..8 {
        for drag in [false, true] {
            let mut samples = vec![];
            for i in 0..50 {
                let start = Instant::now();
                if drag {
                    let mut weights = every.clone();
                    weights[(round * 50 + i) % 120] = i as f32 / 50.;
                    person.reshape(&weights);
                    mixing.push(ms(start));
                    let sent = Instant::now();
                    animator.reshape(&r, &person.vertices);
                    sending.push(ms(sent));
                }
                let mut palette = clip.sample(i as f32 / 50.);
                person.fit(&mut palette);
                animator.update(&r, &palette);
                frame(&hero);
                if i >= 5 {
                    samples.push(ms(start));
                }
            }
            if drag { &mut dragging } else { &mut still }.push(middle(samples));
        }
    }
    let (still, dragging) = (middle(still), middle(dragging));
    let (mixing, sending) = (middle(mixing), middle(sending));
    drop(hero);

    // A town of sixty, each with a build of their own that never changes. The
    // file is read once and each resident starts from a copy of it.
    let read = skin(&bytes);
    let start = Instant::now();
    let mut town = (vec![], vec![]);
    let mut settled = 0;
    for resident in 0..60usize {
        let mut person = read.clone();
        let weights: Vec<f32> = (0..120).map(|i| ((i * 13 + resident * 29) % 100) as f32 / 100.).collect();
        person.reshape(&weights);
        person.settle();
        settled += person.vertices.len() * 80;
        let (animator, mut batch) = Animator::smooth(&r, &person);
        batch.place(&r, &[[(resident % 10) as f32 * 1.2 - 5.4, 0., -((resident / 10) as f32) * 1.5, 1., 0.]]);
        town.0.push((person, animator));
        town.1.push(batch);
    }
    r.device().poll(wgpu::Maintain::Wait);
    let spawn = ms(start);
    // The same sixty with every weight at rest, for the cost of a build in a frame.
    let mut plain = (vec![], vec![]);
    for resident in 0..60usize {
        let person = read.clone();
        let (animator, mut batch) = Animator::smooth(&r, &person);
        batch.place(&r, &[[(resident % 10) as f32 * 1.2 - 5.4, 0., -((resident / 10) as f32) * 1.5, 1., 0.]]);
        plain.0.push((person, animator));
        plain.1.push(batch);
    }
    // And the same sixty shaded face by face, for the cost of rounded shading on people.
    let mut faceted = (vec![], vec![]);
    for resident in 0..60usize {
        let person = read.clone();
        let (animator, mut batch) = Animator::new(&r, &person);
        batch.place(&r, &[[(resident % 10) as f32 * 1.2 - 5.4, 0., -((resident / 10) as f32) * 1.5, 1., 0.]]);
        faceted.0.push((person, animator));
        faceted.1.push(batch);
    }
    let (mut built, mut at_rest, mut flat) = (vec![], vec![], vec![]);
    for _ in 0..6 {
        for ((crowd, models), times) in [(&town, &mut built), (&plain, &mut at_rest), (&faceted, &mut flat)] {
            let mut samples = vec![];
            for i in 0..40 {
                let start = Instant::now();
                for (person, animator) in crowd {
                    let mut palette = clip.sample(i as f32 / 40.);
                    person.fit(&mut palette);
                    animator.update(&r, &palette);
                }
                frame(models);
                if i >= 5 {
                    samples.push(ms(start));
                }
            }
            times.push(middle(samples));
        }
    }
    let (built, at_rest, flat) = (middle(built), middle(at_rest), middle(flat));
    eprintln!(
        "{} vertices, {} keys moving {moved} vertices in all; load {load:.1} ms; reshape {blend:.3} ms",
        person.vertices.len(),
        every.len(),
    );
    eprintln!(
        "one person at 1920x1200, median frame ms: weights still {still:.2}, one weight changing every frame {dragging:.2} \
         (mixing {mixing:.2}, handing the vertices to the GPU {sending:.2})"
    );
    eprintln!(
        "sixty people: spawn {spawn:.0} ms ({:.1} each), frame {built:.2} ms with builds against {at_rest:.2} ms at rest and {flat:.2} ms shaded face by face, {:.1} MB of bind vertices",
        spawn / 60.,
        settled as f64 / 1e6
    );
    println!(
        "{}",
        json!({"vertices": person.vertices.len(), "keys": every.len(), "moved": moved, "load_ms": load, "reshape_ms": blend,
            "still_ms": still, "dragging_ms": dragging, "mixing_ms": mixing, "sending_ms": sending, "spawn_ms": spawn, "town_ms": built, "town_rest_ms": at_rest, "town_faceted_ms": flat, "adapter": r.info.name})
    );
    Ok(())
}

#[test]
fn doorway_keeps_daylight_and_skinned_actor() -> anyhow::Result<()> {
    use glam::Vec2;
    use world_viewer::landscape::{Interior, InteriorCover, RoofCut, Window};
    let r = headless()?;
    let mut hall = scene(&r);
    let mut walls = Vec::new();
    let mut pane = |x: f32, right: f32, low: f32, high: f32, z: f32| {
        for (u,y) in [(x,low),(right,low),(x,high),(x,high),(right,low),(right,high)] {
            walls.push([u,y,z,0.65,0.55,0.38]);
        }
    };
    pane(-5., -1., -2., 4., -1.);
    pane(1., 5., -2., 4., -1.);
    pane(-5., 5., -2., 1.5, -5.);
    let mut building = Batch::new(&r, &walls);
    building.place(&r, &[[0.,0.,0.,1.,0.]]);
    let models = [building];
    let day = shot(&r, &hall, &models)?;
    hall.interior = Some(Interior::new(Vec3::ZERO, Vec3::splat(0.035)));
    let dim = shot(&r, &hall, &models)?;
    hall.interior_cover = Some(InteriorCover {
        centre: Vec2::ZERO, axis: Vec2::Y, half: Vec2::new(3.,6.), bottom: -3., top: 5., roof: None,
    });
    let scoped = shot(&r, &hall, &models)?;
    for y in 0..200 {
        for x in 125..195 {
            assert_eq!(scoped.get_pixel(x,y),day.get_pixel(x,y),"door {x} {y}");
        }
        for x in 5..92 {
            assert_eq!(scoped.get_pixel(x,y),dim.get_pixel(x,y),"wall {x} {y}");
        }
    }
    assert!(apart(&scoped,&day,20).0>15000 && apart(&scoped,&dim,20).0>4000);
    keep("door-day.png",&scoped);
    keep("door-global.png",&dim);
    let actor=skin(&person());
    let (animator,mut body)=Animator::smooth(&r,&actor);
    animator.update(&r,&actor.matrices(|_|Quat::IDENTITY));
    body.place(&r,&[[0.,0.,0.7,1.,0.]]);
    let full=shot(&r,&hall,std::slice::from_ref(&body))?;
    let blank=shot(&r,&hall,&[])?;
    assert!(apart(&full,&blank,10).0>1800);
    hall.roof_cut=Some(RoofCut{from_m:0.,..Default::default()});
    hall.window=Some(Window{keep_m:0.,keep_below_m:0.,..Default::default()});
    hall.cutaway=true;
    let cut=shot(&r,&hall,&[body])?;
    assert!(cut==full,"building cut clipped skinned body");
    keep("door-actor.png",&cut);
    Ok(())
}
