use super::*;
use crate::renderer::Renderer;
use glam::{Mat4, Vec3, vec3};
use serde_json::{Value, json};
use std::fs;

fn parse(doc: &Value) -> Result<Recipe> {
    Recipe::parse(&doc.to_string(), Path::new("."))
}
fn package() -> Value {
    json!({
        "graphs":{
            "back":{"nodes":{"s":{"op":"gltf_pbr","type":"surfaceshader","emissive":[0.8,0.8,0.8]}}},
            "red":{"nodes":{"gw_r":{"op":"constant","type":"float","value":0.2},
                "s":{"op":"gltf_pbr","type":"surfaceshader","roughness":"@gw_r","emissive":[1.0,0.0,0.0],"base_color":[0.1,0.0,0.0]}}},
            "mask":{"nodes":{"a":{"op":"constant","type":"float","value":1.0}}}
        },
        "materials":{
            "back":{"base":{"graph":"back"}},
            "wine":{"medium":"wine"},
            "red":{"base":{"graph":"red","constants":{"gw_r":0.7}}},
            "live":{"extends":"red","base":{"constants":{"gw_r":null},"signals":{"gw_r":0}},
                "layers":[{"surface":{"graph":"back"},"mask":{"graph":"mask"},"signal":1}]}
        },
        "slots":["back","wine","live"]
    })
}
#[test]
fn materials_inherit_and_validate() -> Result<()> {
    let mut doc = package();
    for mode in ["height", "coat", "detail"] {
        doc["materials"]["live"]["layers"]
            .as_array_mut()
            .unwrap()
            .push(json!({"blend":mode,"surface":{"graph":"back"}}));
    }
    let (p, r) = parse(&doc)?.compile(Quality::Full)?;
    assert!(r.refractive);
    assert_eq!(p.draws.len(), 10);
    assert!(p.code.contains("input.params[0]"));
    assert!(p.code.contains("input.params[1]"));
    for bad in [
        json!({"extends":"live"}),
        json!({"extends":"missing"}),
        json!({"medium":"acid"}),
        json!({"base":{"graph":"missing"}}),
        json!({"base":{"graph":"red","signals":{"gw_r":4}}}),
        json!({"base":{"graph":"back","constants":{"gw_r":0.7}}}),
        json!({"layers":[{"surface":{"graph":"back"},"amount":3.0}]}),
        json!({"optics":{"ior":0.0}}),
        json!({"optics":{"flow":[0.,0.]}}),
        json!({"wibble":1}),
    ] {
        let mut broken = doc.clone();
        broken["materials"]["live"] = bad;
        assert!(
            parse(&broken)
                .and_then(|p| p.compile(Quality::Full))
                .is_err(),
            "{broken}"
        );
    }
    Ok(())
}
#[test]
fn maps_cross_the_reserved_attachment_range() -> Result<()> {
    let mut d = json!({"graphs":{},"materials":{},"slots":[]});
    for i in 0..13 {
        let name = format!("m{i}");
        d["graphs"][&name] =
            json!({"nodes":{"a":{"op":"image","type":"color3","file":format!("{i}.png")}}});
        d["materials"][&name] = json!({"base":{"graph":name},"medium":"glass"});
        d["slots"].as_array_mut().unwrap().push(json!(name));
        if i == 11 {
            let (p, r) = parse(&d)?.compile(Quality::Full)?;
            assert_eq!(r.maps.len(), 12);
            assert!(
                p.draws.iter().any(|d| d.fs == "refract_fs"
                    && d.slots.contains(&20)
                    && d.slots.contains(&22))
            );
        }
    }
    let err = parse(&d)?.compile(Quality::Full).err().unwrap();
    assert!(err.to_string().contains("supports 12"), "{err:#}");
    Ok(())
}
#[test]
fn materialx_import_is_package_relative() -> Result<()> {
    let dir = tempfile::tempdir()?;
    fs::create_dir(dir.path().join("models"))?;
    fs::write(
        dir.path().join("models/m.mtlx"),
        r#"<materialx version="1.39"><image type="color3" name="a"><input name="file" type="filename" value="d.png"/></image></materialx>"#,
    )?;
    let mut doc = package();
    doc["graphs"]["back"] = json!("models/m.mtlx");
    let (_, r) = Recipe::parse(&doc.to_string(), dir.path())?.compile(Quality::Economy)?;
    assert_eq!(r.maps, [("models/d.png".into(), true)]);
    assert!(r.textures(dir.path()).is_err());
    image::RgbaImage::new(3, 2).save(dir.path().join("models/d.png"))?;
    assert_eq!(r.textures(dir.path())?, 24);
    doc["graphs"]["back"] = json!("../m.mtlx");
    assert!(Recipe::parse(&doc.to_string(), dir.path()).is_err());
    Ok(())
}
#[test]
fn moving_lamp_relights_budgeted_probes() -> Result<()> {
    use crate::landscape::bake::{BakeScene, Triangle};
    let floor = Triangle {
        vertices: [vec3(-20., 0., -20.), vec3(20., 0., -20.), vec3(0., 0., 20.)],
        albedo: Vec3::ONE,
        emission: Vec3::ZERO,
    };
    let level = BakeScene::new(vec![floor]).unwrap();
    let mut volume = ProbeVolume::new(&[(Vec3::Y, 3.), (Vec3::X + Vec3::Y, 3.)])?;
    let mut f = Frame::default();
    f.environment.sky = Vec3::ZERO;
    f.environment.sunlight = Vec3::ZERO;
    f.lamps[0] = [0., 2., 0., 1., 1., 0., 0., 14.];
    volume.update(&level, &f, 1, 1, 1.)?;
    volume.apply(&mut f.environment);
    let red = f.environment.probes[0].faces[3];
    assert!(red.x > 0.1 && red.y == 0.);
    assert_eq!(f.environment.probes[1].radius, 0.);
    f.lamps[0][7] = 0.;
    volume.update(&level, &f, 2, 1, 0.5)?;
    volume.apply(&mut f.environment);
    assert_eq!(f.environment.probes[0].faces[3], red * 0.5);
    assert!(f.environment.probes[1].radius > 0.);
    Ok(())
}
#[test]
fn sliding_door_controls_local_indirect_light() -> Result<()> {
    use crate::landscape::bake::{BakeScene, Triangle};
    let floor = Triangle {
        vertices: [vec3(-20., 0., -20.), vec3(20., 0., -20.), vec3(0., 0., 20.)],
        albedo: Vec3::ONE,
        emission: Vec3::ZERO,
    };
    let door = Triangle {
        vertices: floor.vertices.map(|v| v + 1.5 * Vec3::Y),
        albedo: Vec3::ZERO,
        emission: Vec3::ZERO,
    };
    let open = Triangle {
        vertices: door.vertices.map(|v| v + 45. * Vec3::X),
        ..door
    };
    let mut level = BakeScene::new(vec![floor, door]).unwrap();
    let mut volume = ProbeVolume::new(&[(Vec3::Y, 3.)])?;
    let mut f = Frame::default();
    f.environment.sky = Vec3::ZERO;
    f.environment.sunlight = Vec3::ZERO;
    f.lamps[0] = [0., 2., 0., 1., 1., 0., 0., 14.];
    for (pose, lit) in [(door, false), (open, true), (door, false)] {
        level.refit(&[(1, pose)]).unwrap();
        volume.update(&level, &f, 1, 1, 1.)?;
        volume.apply(&mut f.environment);
        let radiance = f.environment.probes[0].faces[3];
        assert_eq!(radiance.x > 0.1, lit, "{radiance:?}");
        assert!(lit || radiance == Vec3::ZERO);
    }
    Ok(())
}

#[test]
fn frame_budget_requires_headroom() -> Result<()> {
    let mut samples = vec![Timing { ms: [1.; 7] }; 100];
    samples[0].ms[1] = 20.;
    let cheap = Budget::measure(&samples, 60.)?;
    assert_eq!(cheap.over, 1);
    assert_eq!(cheap.p95, 7.);
    samples[..7].fill(Timing { ms: [3.; 7] });
    let full = Budget::measure(&samples, 60.)?;
    assert_eq!(Budget::select(&full, &cheap), Some(Quality::Economy));
    assert!(Budget::select(&full, &full).is_none());
    Ok(())
}

fn buffers(dir: &Path) -> Result<()> {
    let mut bytes = Vec::new();
    let mut index = Vec::new();
    for (id, left, right, z) in [(0, -4., 4., 1.), (1, -0.4, 1.8, 0.), (2, -1.9, -0.22, -0.5)] {
        let base = (bytes.len() / 68) as u32;
        for (x, y) in [(left, -3.), (right, -3.), (right, 3.), (left, 3.)] {
            for v in [
                x, y, z, 0., 0., -1., x, y, 1., 1., 1., id as f32, 0., 0., 0.,
            ] {
                bytes.extend(v.to_le_bytes());
            }
            bytes.extend([0, 0, 0, 0, 255, 0, 0, 0]);
        }
        index.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    fs::write(dir.join("vertices.bin"), bytes)?;
    fs::write(dir.join("indices.bin"), bytemuck::cast_slice(&index))?;
    Ok(())
}
fn finish(mut pending: Pending, scene: &mut Scene, h: &mut History) -> Result<SetReport> {
    let start = std::time::Instant::now();
    loop {
        if let Some(report) = pending.poll(scene, h)? {
            return Ok(report);
        }
        ensure!(start.elapsed().as_secs() < 60, "reload timed out");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}
#[test]
fn web_bundle_shares_images_across_tiers_and_validates_geometry() -> Result<()> {
    let dir = tempfile::tempdir()?;
    buffers(dir.path())?;
    let mut doc = package();
    doc["graphs"]["back"] = json!({"nodes":{"a":{"op":"image","type":"color3","file":"wall.png"}}});
    let recipe = parse(&doc)?;
    assert!(recipe.web_bundle(dir.path()).is_err());
    image::RgbaImage::from_pixel(2, 1, image::Rgba([1, 2, 3, 255]))
        .save(dir.path().join("wall.png"))?;
    let bundle = recipe.web_bundle(dir.path())?;
    let read = |offset| u32::from_le_bytes(bundle[offset..offset + 4].try_into().unwrap()) as usize;
    assert_eq!(&bundle[..4], b"GWC1");
    assert_eq!(read(4), gw_spatial::cinema::FLOATS * 4);
    let mut cursor = 12 + read(8);
    let header: Vec<(String, usize)> = serde_json::from_slice(&bundle[12..cursor])?;
    let mut files = BTreeMap::new();
    for (key, n) in header {
        assert!(files.insert(key, &bundle[cursor..cursor + n]).is_none());
        cursor += n;
    }
    assert_eq!(cursor, bundle.len());
    assert_eq!(files.len(), 5);
    assert_eq!(&files["image/wall.png"][8..], &[1, 2, 3, 255, 1, 2, 3, 255]);
    for name in ["full", "economy"] {
        let plan: Value = serde_json::from_slice(files[name])?;
        assert_eq!(plan["maps"], json!([["image/wall.png", true]]));
        assert_eq!(plan["economy"], name == "economy");
    }
    fs::write(dir.path().join("indices.bin"), [255; 12])?;
    assert!(recipe.web_bundle(dir.path()).is_err());
    Ok(())
}

#[test]
fn transmission_occlusion_signals_and_live_reload() -> Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(160, 96);
    let dir = tempfile::tempdir()?;
    buffers(dir.path())?;
    let mut doc = package();
    let mut cache = PipelineCache::persistent(r.device());
    let (p, _) = parse(&doc)?.compile(Quality::Full)?;
    let mut scene = Scene::new(&r, &mut cache, &p, dir.path())?;
    let mut h = History::default();
    let mut f = Frame {
        view: Mat4::look_at_lh(Vec3::NEG_Z * 2., Vec3::ZERO, Vec3::Y),
        projection: Mat4::perspective_lh(1., 160. / 96., 0.01, 100.),
        ..Frame::default()
    };
    f.environment.bloom = 0.;
    let draw = |s: &mut Scene, h: &mut History, f: &Frame| -> Result<image::RgbaImage> {
        let u = h.encode(f, 1, [160, 96]);
        let mut enc = r.device().create_command_encoder(&Default::default());
        let mut timer = Profiler::new(r.device(), r.queue());
        s.encode(
            r.queue(),
            &mut enc,
            r.color_target(),
            &u,
            timer.as_ref().map(Profiler::query),
        );
        if let Some(profiler) = &timer {
            profiler.resolve(&mut enc);
        }
        r.queue().submit([enc.finish()]);
        if let Some(profiler) = &mut timer {
            let timing = profiler.finish(r.device())?;
            assert!(timing.total() > 0. && timing.ms[2] > 0.);
        }
        r.readback()
    };
    let red = draw(&mut scene, &mut h, &f)?;
    let glass = red[(103, 48)].0;
    assert!(glass[0] > glass[1] + 70, "absorption {glass:?}");
    let front = red[(60, 48)].0;
    assert!(front[0] > front[1] + 90, "opaque foreground {front:?}");
    f.parameters[1] = 1.;
    let white = draw(&mut scene, &mut h, &f)?;
    assert!(white[(60, 48)].0[1] > front[1] + 85);
    let path = dir.path().join("materials.json");
    // Reload must reuse the existing geometry, even if no source mesh remains on disk.
    fs::remove_file(dir.path().join("vertices.bin"))?;
    fs::write(&path, "{bad input")?;
    assert!(
        finish(
            scene.reload(&cache, path.clone(), Quality::Full)?,
            &mut scene,
            &mut h
        )
        .is_err()
    );
    assert_eq!(white, draw(&mut scene, &mut h, &f)?);
    doc["materials"]["wine"]["medium"] = json!("milk");
    fs::write(&path, doc.to_string())?;
    let old = scene.reload(&cache, path.clone(), Quality::Economy)?;
    let current = scene.reload(&cache, path.clone(), Quality::Full)?;
    assert!(finish(old, &mut scene, &mut h).is_err());
    finish(current, &mut scene, &mut h)?;
    let milk = draw(&mut scene, &mut h, &f)?;
    assert!(milk[(103, 48)].0[1] > glass[1] + 75);
    assert_eq!(milk[(60, 48)], white[(60, 48)]);
    // The active grade survives a broken edit to the trusted module.
    let custom =
        STANDARD_EFFECTS.replace("return tonemap(", "return vec3f(0.,1.,0.) + 0. * tonemap(");
    let green = scene.reload_with_effects(&cache, path.clone(), Quality::Full, &custom)?;
    finish(green, &mut scene, &mut h)?;
    let custom_frame = draw(&mut scene, &mut h, &f)?;
    assert_eq!(custom_frame[(60, 48)].0, [0, 255, 0, 255]);
    let broken = scene.reload_with_effects(&cache, path, Quality::Full, "fn invalid(")?;
    assert!(finish(broken, &mut scene, &mut h).is_err());
    assert_eq!(custom_frame, draw(&mut scene, &mut h, &f)?);
    if let Some(file) = cache.save(dir.path(), &r.info)? {
        let data = fs::read(file)?;
        assert!(!data.is_empty());
        // SAFETY: only bytes just saved from this device in our private test directory.
        let restored = unsafe { PipelineCache::restore(r.device(), Some(&data)) };
        restored.prewarm(r.device(), &p)?;
        restored.prewarm(r.device(), &p)?;
        assert_eq!(restored.hits_and_misses(), (1, 1));
    }
    Ok(())
}

#[test]
fn package_slots_and_debug_views_reach_gpu() -> Result<()> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/materialx/surfaces.json");
    let library = Recipe::load(&path)?;
    let mut r = Renderer::headless()?;
    r.resize_frame(160, 96);
    let dir = tempfile::tempdir()?;
    buffers(dir.path())?;
    let mut cache = PipelineCache::default();
    for quality in [Quality::Full, Quality::Economy] {
        let (plan, report) = library.compile(quality)?;
        assert_eq!(report.slots.len(), 19);
        cache.prewarm(r.device(), &plan)?;
    }
    let mut doc = package();
    doc["materials"]["live"] = json!({"model":"skin"});
    let plan = parse(&doc)?.compile(Quality::Full)?.0;
    let mut scene = Scene::new(&r, &mut cache, &plan, dir.path())?;
    let mut history = History::default();
    let mut frame = Frame {
        view: Mat4::look_at_lh(Vec3::NEG_Z * 2., Vec3::ZERO, Vec3::Y),
        ..Frame::default()
    };
    assert!(frame.set_lens(21., 24., 2.8, 2., 160. / 96., [0.01, 100.]));
    let mut sample = |f: &Frame| -> Result<_> {
        let u = history.encode(f, 4, [160, 96]);
        let mut e = r.device().create_command_encoder(&Default::default());
        scene.encode(r.queue(), &mut e, r.color_target(), &u, None);
        r.queue().submit([e.finish()]);
        r.readback()
    };
    frame.environment.view = View::Diffusion;
    let skin = sample(&frame)?;
    assert!(skin[(54, 48)].0[0] > 130 && skin[(107, 48)].0[0] < 4);
    frame.environment.view = View::Reaction;
    let liquid = sample(&frame)?;
    assert!(liquid[(54, 48)].0[0] < 4 && liquid[(107, 48)].0[0] > 140);
    frame.environment.view = View::Shaded;
    frame.environment.sunlight = Vec3::ZERO;
    frame.environment.sky = Vec3::ZERO;
    frame.environment.contact_length = 0.25;
    let off = sample(&frame)?;
    frame.environment.probes[0] = Irradiance {
        center: Vec3::ZERO,
        radius: 10.,
        faces: [Vec3::X; 6],
    };
    let on = sample(&frame)?;
    assert!(on[(54, 48)].0[0] > off[(54, 48)].0[0] + 40);
    doc["slots"] = json!(["back", "wine"]);
    let plan = parse(&doc)?.compile(Quality::Full)?.0;
    assert!(Scene::new(&r, &mut cache, &plan, dir.path()).is_err());
    Ok(())
}

#[test]
fn world_placements_move_retire_and_resize() -> Result<()> {
    use crate::world::{Components, Graph, Transform};
    use district::*;
    let mut r = Renderer::headless()?;
    r.resize_frame(160, 96);
    let dir = tempfile::tempdir()?;
    buffers(dir.path())?;
    let file = dir.path().join("vertices.bin");
    let mut bytes = fs::read(&file)?;
    for v in bytes.chunks_exact_mut(68).skip(8) {
        v[56..60].copy_from_slice(&5f32.to_le_bytes());
    }
    fs::write(file, bytes)?;
    let mut recipe = package();
    recipe["particles"] = json!(128);
    let (mut plan, _) = parse(&recipe)?.compile_with_effects(Quality::Full, WORLD_EFFECTS)?;
    let mut cache = PipelineCache::default();
    let mut scene = Scene::new(&r, &mut cache, &plan, dir.path())?;
    let mut graph=Graph::<Components>::new(serde_json::from_value(json!({"version":1,"prefabs":{"panel":[{"id":"face","component":{"mesh":"pane"}}]},"instances":[{"id":"a","prefab":"panel"},{"id":"b","prefab":"panel","local":{"position":[100,0,0]}}]}))?).map_err(anyhow::Error::msg)?;
    let mut binding = Binding::default();
    let atlas: Atlas = serde_json::from_value(
        json!({"meshes":{"pane":{"levels":[{"start":12,"end":18}],"center":[0,0,0],"radius":4}}}),
    )?;
    let mut history = History::default();
    let mut f = Frame {
        view: Mat4::look_at_lh(Vec3::NEG_Z * 2., Vec3::ZERO, Vec3::Y),
        projection: Mat4::perspective_lh(1., 160. / 96., 0.01, 100.),
        ..Default::default()
    };
    let a = graph.handle("a").unwrap();
    for tick in 0..5 {
        if tick == 1 {
            graph
                .set_local(
                    a,
                    "face",
                    Transform {
                        position: Vec3::X * 2.,
                        ..Default::default()
                    },
                )
                .unwrap();
            scene.rescale(&mut plan, &cache, dir.path(), &mut history, 0.8)?;
        }
        if tick == 4 {
            graph.despawn(a);
        }
        f.time = tick as f32;
        let mut p = binding.sync(&graph, &atlas, &mut f, 96, None)?;
        assert_eq!(p.counts(), [if tick == 4 { 1 } else { 2 }, 1, 0]);
        if tick == 2 || tick == 3 {
            let neutral = [Mat4::IDENTITY];
            p.pose("b/face", &neutral, None)?;
            assert!(p.pose("b/face", &neutral, None).is_err());
            assert!(p.pose("a/face", &[], None).is_err());
            assert!(p.pose("a/face", &neutral, Some(&[])).is_err());
            assert!(
                p.morphed_pose("a/face", &neutral, None, &[Vec3::NAN], None)
                    .is_err()
            );
            let left = [Mat4::from_translation(Vec3::NEG_X * 2.)];
            let mut morph = [Vec3::ZERO; 5];
            if tick == 3 {
                morph[4] = Vec3::X * 2.;
            }
            p.morphed_pose(
                "a/face",
                &left,
                Some(&neutral),
                &morph,
                Some(&[Vec3::ZERO; 5]),
            )?;
        }
        if tick == 4 {
            assert!(p.pose("a/face", &[Mat4::IDENTITY], None).is_err());
        }
        scene.place_world(&p)?;
        let mut enc = r.device().create_command_encoder(&Default::default());
        scene.encode(
            r.queue(),
            &mut enc,
            r.color_target(),
            &history.encode(&f, 0, [160, 96]),
            None,
        );
        r.queue().submit([enc.finish()]);
        let img = r.readback()?;
        let red = |x| {
            let v = img[(x, 48)].0;
            v[0].saturating_sub(v[1]) > 70
        };
        assert_eq!(
            (red(60), red(105)),
            (tick == 0 || tick == 2, tick == 1 || tick == 3)
        );
    }
    Ok(())
}
#[test]
fn world_production_motion_spectrum_and_paging() -> Result<()> {
    use district::*;
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    buffers(root)?;
    fs::write(root.join("materials.json"), serde_json::to_vec(&package())?)?;
    let doc = json!({
        "materials":"materials.json",
        "scene":{"version":1,"prefabs":{"room":[
            {"id":"wall","local":{"position":[0,0,1]},"component":{"solid":[4,4,0.1],"mesh":"panel","data":{"emission":[2,0.2,0.1]}}},
            {"id":"fire","component":{"effect":{"name":"fire","repeat":true}}}
        ]},"instances":[{"id":"r","prefab":"room"}]},
        "atlas":{"meshes":{"panel":{"levels":[{"start":0,"end":6},{"start":12,"end":18}],"center":[0,0,0],"radius":0.1}},
                 "effects":{"fire":{"color":[1,0.2,0.1],"spread":1,"duration":1}}},
        "water":{"kind":"ocean","level":1,"drift":[0,0],"waves":[{"direction":[1,0],"wavelength":1,"amplitude":0.1,"phase":0}]},
        "rooms":[{"center":[0,0,0],"half_size":[2,2,2]}],
        "script":{"start":"open","hz":30,"takes":{"open":{"ticks":60,"camera":[[0,{"eye":[0,0,-2],"target":[0,0,1],"fov":60}]],"cues":[[30,{"type":"effect","node":"r/fire","enabled":false}]]}}}
    });
    let mut a: Production = serde_json::from_value(doc.clone())?;
    a.atlas.meshes.get_mut("panel").unwrap().levels[0].end = 999;
    assert!(a.build(root).is_err());
    let mut run = serde_json::from_value::<Production>(doc)?.build(root)?;
    run.advance(0, None, [96, 64])?;
    let first = run.packet(64, None, 1)?;
    let saved = serde_json::to_vec(&run.checkpoint())?;
    assert_eq!(first.batches[0][0], 12);
    assert_eq!(first.stage[0], [1., 1., 0., 1.]);
    assert_eq!(first.stage[665][2], 1.);
    assert!(run.frame.environment.underwater);
    let handle = run.graph.handle("r").unwrap();
    run.graph
        .set_local(
            handle,
            "wall",
            crate::world::Transform {
                position: Vec3::X * 4.,
                ..Default::default()
            },
        )
        .unwrap();
    run.advance(30, None, [96, 64])?;
    let second = run.packet(64, None, 1)?;
    assert_eq!(second.stage[0][1], 0.);
    assert_ne!(first.stage[146..210], second.stage[146..210]);
    let mut r = Renderer::headless()?;
    r.resize_frame(96, 64);
    let plan = run
        .recipe
        .compile_with_effects(Quality::Full, WORLD_EFFECTS)?
        .0;
    let mut scene = Scene::new(&r, &mut PipelineCache::default(), &plan, root)?;
    let mut pages = Pages::new(10000);
    let mut history = History::default();
    let mut waits = 0;
    while !pages.poll(&mut scene, &plan, root, &run.atlas, 128, &mut history)? {
        waits += 1;
        ensure!(waits < 500, "geometry page timed out");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(waits >= 6 && pages.resident_bytes() == 888);
    scene.place_world(&second)?;
    run.restore(serde_json::from_slice(&saved)?, &mut history)?;
    assert!(run.advance(0, None, [96, 64])?.is_empty());
    assert_eq!(run.ticks(), 0);
    assert_eq!(first.stage, run.packet(64, None, 1)?.stage);
    Ok(())
}
