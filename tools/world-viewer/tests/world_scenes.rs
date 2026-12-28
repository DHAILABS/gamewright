use anyhow::Result;
use glam::Vec3;
use gw_audio::{Clip, Listener, Mixer};
use image::{Rgba, RgbaImage};
use std::{f32::consts::TAU, time::Duration};
use world_viewer::{
    landscape::{Batch, Camera, Landscape, Sight},
    lights::Light,
    post::{Bloom, Settings, Tonemap},
    renderer::Renderer,
    vfx::Effect,
    world::*,
};
const PORTALS: &str = include_str!("../../../examples/world/portal.world.json");
const RIFT: &str = include_str!("../../../examples/world/rift.vfx.json");

#[test]
fn trigger_identity_and_live_destination() -> Result<()> {
    let mut w = World::parse(
        r#"{"version":1,"prefabs":{"door":[
        {"id":"exit","local":{"position":[0,0,4]}},
        {"id":"zone","component":{"trigger":{"event":"enter","size":[2,2,0.5],"destination":"a/exit"}}}
    ]},"instances":[]}"#,
        Assets::default(),
    )?;
    let t = Transform {
        position: Vec3::X,
        yaw_deg: 90.,
        scale: 2.,
    };
    let h = w.spawn_at("a", "door", t)?;
    let mut observer = Observer::default();
    let mut changes = vec![];
    for p in [Vec3::ZERO, Vec3::X, Vec3::X + Vec3::Z * 1.8] {
        w.observe(&mut observer, p, 0.2, |e| changes.push(e));
    }
    let [Change::Enter(c)] = changes.as_slice() else {
        panic!("{changes:?}")
    };
    let old = c.clone();
    assert!(w.destination(c).unwrap().position.distance(Vec3::X * -7.) < 1e-5);
    w.set_enabled(h, "exit", false)?;
    assert!(w.destination(c).is_none());
    w.despawn(h);
    w.spawn_at("a", "door", t)?;
    w.observe(&mut observer, Vec3::X, 0., |e| changes.push(e));
    assert!(matches!(
        changes.as_slice(),
        [Change::Enter(_), Change::Exit(_), Change::Enter(_)]
    ));
    assert!(w.destination(&old).is_none());
    Ok(())
}
#[test]
fn bad_assets_and_overrides_are_rejected() -> Result<()> {
    assert!(World::parse(PORTALS, Assets::default()).is_err());
    assert!(
        World::parse(
            r#"{"version":1,"prefabs":{"unused":[{"id":"dup"},{"id":"dup"}]},"instances":[]}"#,
            Assets::default()
        )
        .is_err()
    );
    let mut w = World::parse(
        r#"{"version":1,"prefabs":{"box":[{"id":"body"}]},"instances":[]}"#,
        Assets::default(),
    )?;
    for bad in [
        r#"{"effect":{"name":"bad"}}"#,
        r#"{"audio":{"clip":"bad","near":2,"far":1,"gain":0.5}}"#,
        r#"{"solid":[0,2,1]}"#,
        r#"{"animation":{"fps":0,"frames":[]}}"#,
    ] {
        let component = serde_json::from_str(bad)?;
        let spec = Instance {
            id: "item".into(),
            prefab: "box".into(),
            local: Transform::default(),
            overrides: [(
                "body".into(),
                Override {
                    local: None,
                    component: Some(component),
                },
            )]
            .into(),
        };
        assert!(w.spawn(spec).is_err());
        assert!(w.graph().handle("item").is_none());
    }
    Effect::parse(RIFT)?;
    Ok(())
}

type Mesh = Vec<[f32; 6]>;
fn block(out: &mut Mesh, points: [Vec3; 8], color: Vec3) {
    for face in [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ] {
        for i in [0, 1, 2, 0, 2, 3] {
            let p = points[face[i]];
            out.push([p.x, p.y, p.z, color.x, color.y, color.z]);
        }
    }
}
fn ring(
    mesh: &mut Mesh,
    y: f32,
    r: f32,
    w: f32,
    z: f32,
    depth: f32,
    n: usize,
    color: Vec3,
    gap: f32,
) {
    for i in 0..n {
        let pts = std::array::from_fn(|k| {
            let a = TAU * (i as f32 + if k & 2 == 0 { gap } else { 1. - gap }) / n as f32;
            let l = r + if k & 1 == 0 { 0. } else { w };
            Vec3::new(
                l * a.cos(),
                y + l * a.sin(),
                z + if k & 4 == 0 { -depth } else { depth },
            )
        });
        block(mesh, pts, color * (0.75 + 0.25 * (i as f32 * 2.4).sin()));
    }
}
fn arch() -> Mesh {
    let mut mesh = vec![];
    let stone = Vec3::new(0.105, 0.135, 0.18);
    let gold = Vec3::new(0.98, 0.53, 0.14);
    ring(&mut mesh, 1.85, 1.45, 0.52, 0., 0.32, 28, stone, 0.017);
    for radius in [1.48, 1.88] {
        ring(&mut mesh, 1.85, radius, 0.048, 0., 0.37, 56, gold, 0.004);
    }
    ring(&mut mesh, 1.85, 1.63, 0.13, 0., 0.356, 28, gold, 0.37);
    ring(&mut mesh, 1.85, 1.92, 0.18, 0., 0.38, 14, stone * 1.5, 0.36);
    for x in [-1.72, 1.72] {
        for (y, w, h, c) in [
            (0., 0.98, 0.23, stone),
            (0.23, 0.82, 0.12, gold),
            (0.35, 0.66, 0.85, stone),
            (1.2, 0.76, 0.09, gold),
        ] {
            block(
                &mut mesh,
                std::array::from_fn(|i| {
                    Vec3::new(
                        x + w * ((i & 1) as f32 - 0.5),
                        y + h * ((i >> 1) & 1) as f32,
                        w * (((i >> 2) & 1) as f32 - 0.5),
                    )
                }),
                c,
            );
        }
    }
    mesh
}
fn assets(r: &Renderer) -> Result<Assets> {
    let mut a = Assets::default();
    a.meshes.insert("arch".into(), Batch::new(r, &arch()));
    for (name, c) in [
        ("iris_low", Vec3::new(0.05, 0.7, 1.)),
        ("iris_mid", Vec3::new(0.2, 1., 2.)),
        ("iris_high", Vec3::new(0.5, 2., 3.)),
        ("sun", Vec3::new(2., 0.6, 0.06)),
    ] {
        let mut mesh = vec![];
        ring(&mut mesh, 0., 1.34, 0.12, 0., 0.3, 48, c, 0.01);
        ring(&mut mesh, 0., 1.19, 0.03, 0., 0.02, 48, c, 0.14);
        a.meshes.insert(name.into(), Batch::new(r, &mesh));
    }
    let pcm = (0..48000)
        .flat_map(|i| {
            let x = TAU * i as f32 / 48000.;
            let s = ((110. * x).sin() * 5000. + (165. * x).sin() * 2300.) as i16;
            s.to_le_bytes().repeat(2)
        })
        .collect();
    a.sounds.insert("hum".into(), Clip::pcm(pcm)?);
    a.effects.insert("rift".into(), Effect::parse(RIFT)?);
    Ok(a)
}
fn map(f: impl Fn(u32, u32) -> [u8; 4]) -> &'static [u8] {
    let mut png = std::io::Cursor::new(vec![]);
    RgbaImage::from_fn(512, 512, |x, y| Rgba(f(x, y)))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    png.into_inner().leak()
}
fn stage(r: &Renderer) -> Landscape {
    let floor = map(|x, y| {
        let x = x + (y / 64 % 2) * 64;
        let hash = |i: u32| i.wrapping_mul(2654435761) >> 27;
        let k = if x % 128 < 3 || y % 64 < 3 {
            24
        } else {
            42 + hash(x / 128 + y / 64 * 9) as u8 + hash(x + y * 77) as u8 / 3
        };
        [k, k + 5, k + 12, 255]
    });
    let maps = [[
        floor,
        map(|_, _| [128, 128, 255, 255]),
        map(|_, _| [255, 190, 0, 255]),
    ]; 6];
    let mut vertices = vec![];
    let mut indices = vec![];
    for j in 0..=96u32 {
        for i in 0..=96u32 {
            let (x, z) = (i as f32 - 48., j as f32 - 48.);
            let distance = x.hypot(z);
            let noise = (x * 0.62 + z * 0.47).sin() + (z * 0.81).cos() + 0.5 * (z * 1.9 + x).sin();
            let y = ((distance - 12.) * 0.25).clamp(0., 1.) * (2.2 + noise * 0.75)
                + ((distance - 24.) * 0.3).clamp(0., 1.)
                    * (4. + noise * 1.25 + 3. * (x * 0.3).sin());
            let shade = if distance > 12. { 0.04 } else { 0.18 };
            vertices.push([
                x,
                y,
                z,
                shade,
                shade * 1.12,
                shade * 1.5,
                0.,
                x * 0.62,
                z * 0.62,
            ]);
            if i < 96 && j < 96 {
                let k = j * 97 + i;
                indices.extend([k, k + 97, k + 1, k + 1, k + 97, k + 98]);
            }
        }
    }
    let mut s = Landscape::configured(r, &vertices, &indices, &maps, false, true);
    s.night = true;
    s.twilight = 1.;
    s
}
#[test]
fn portal_lifecycle_on_gpu_and_in_mixer() -> Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(1280, 800);
    r.enable_post(Settings {
        tonemap: Tonemap::Aces,
        bloom: Some(Bloom {
            threshold: 0.7,
            knee: 0.4,
            strength: 0.32,
        }),
        exposure: 0.72,
        vignette: 0.44,
        ..Default::default()
    });
    let mut s = stage(&r);
    let mut m = Mixer::default();
    let eye = Vec3::new(1.4, 3.1, 7.6);
    m.listen(
        Listener {
            position: eye.to_array(),
            ..Default::default()
        },
        Duration::ZERO,
    );
    let mut w = World::parse(PORTALS, assets(&r)?)?;
    let lamp = Light::point(Vec3::new(2., 5., 4.), 16., Vec3::new(6., 4., 3.));
    s.lights.push(lamp);
    let draw = |w: &World, s: &Landscape| -> Result<_> {
        let sight = Sight {
            eye,
            forward: (Vec3::new(-1.27, 1.75, 0.) - eye).normalize(),
        };
        s.draw(
            &r,
            None,
            Vec3::ZERO,
            Camera::Walk {
                sight,
                models: w.models(),
            },
            |_| {},
        );
        r.readback()
    };
    let empty = draw(&w, &s)?;
    let first = w.sync(&r, &mut s, &mut m, Duration::ZERO);
    assert_eq!(
        (first.models, first.lights, first.voices, first.effects),
        (4, 2, 2, 4)
    );
    let report = w.census(&r, &s, &first);
    assert_eq!((report.instances, report.placements), (2, 4));
    assert!(report.stale.is_empty());
    let magic: Vec<_> = w.inspect("south/magic").collect();
    assert_eq!(magic.len(), 3);
    assert!(magic.iter().any(|node| node.components.contains(&"audio")));
    assert_eq!(w.inspect("south/mag").count(), 0);
    if let Some(dir) = std::env::var_os("GW_WORLD_PREVIEWS") {
        std::fs::write(std::path::Path::new(&dir).join("scene.json"),
            serde_json::to_vec_pretty(&(report, magic))?)?;
    }
    assert_eq!(w.obstacles(0., 1.8).count(), 4);
    assert_eq!(w.obstacles(3., 4.).count(), 0);
    let mut samples = [[0i16; 2]; 2048];
    m.render(&mut samples);
    assert!(samples.iter().flatten().any(|&v| v != 0));
    for _ in 0..75 {
        s.vfx.advance(1. / 60.);
        assert_eq!(
            w.sync(&r, &mut s, &mut m, Duration::from_secs_f64(1. / 60.)),
            first
        );
    }
    let frame = draw(&w, &s)?;
    if let Some(dir) = std::env::var_os("GW_WORLD_PREVIEWS") {
        frame.save(std::path::Path::new(&dir).join("waygates.png"))?;
    }
    assert!(
        frame
            .pixels()
            .zip(empty.pixels())
            .filter(|(a, b)| a != b)
            .count()
            > 25_000
    );
    assert_eq!(s.vfx.stats().systems, 4);
    if let Some(dir) = std::env::var_os("GW_WORLD_MOVIE") {
        capture(&r, &mut s, &mut m, &mut w, eye, std::path::Path::new(&dir))?;
    }
    let south = w.graph().handle("south").unwrap();
    let north = w.graph().handle("north").unwrap();
    w.set_enabled(south, "magic", false)?;
    let stats = w.sync(&r, &mut s, &mut m, Duration::ZERO);
    assert_eq!(
        (stats.models, stats.voices, s.vfx.stats().systems),
        (3, 1, 2)
    );
    w.despawn(north);
    assert!(!w.census(&r, &s, &stats).stale.is_empty());
    let cleaned = w.sync(&r, &mut s, &mut m, Duration::ZERO);
    assert!(w.census(&r, &s, &cleaned).stale.is_empty());
    assert_eq!(s.vfx.stats().systems, 0);
    m.render(&mut samples);
    assert!(samples.iter().flatten().all(|&v| v == 0));
    w.set_enabled(south, "magic", true)?;
    w.set_local(south, "", Transform::default())?;
    let stats = w.sync(&r, &mut s, &mut m, Duration::ZERO);
    assert_eq!((stats.models, stats.effects, stats.voices), (2, 2, 1));
    w.clear(&r, &mut s, &mut m);
    assert!(w.census(&r, &s, &FrameStats::default()).released());
    assert_eq!(s.lights, vec![lamp]);
    assert_eq!(s.vfx.stats().systems, 0);
    assert!(w.models().iter().all(|b| b.placements().next().is_none()));
    assert!(
        empty.as_raw() == draw(&w, &s)?.as_raw(),
        "world left visible resources after clear"
    );
    // Exhaust spatial slots, then ensure a pending emitter starts as soon as one is released.
    let mut ids = vec![];
    for i in 0..17 {
        ids.push(w.spawn_at(&format!("gate_{i}"), "waygate", Transform::default())?);
    }
    let crowded = w.sync(&r, &mut s, &mut m, Duration::ZERO);
    assert_eq!((crowded.voices, crowded.pending_voices), (16, 1));
    w.despawn(ids[0]);
    let recovered = w.sync(&r, &mut s, &mut m, Duration::ZERO);
    assert_eq!((recovered.voices, recovered.pending_voices), (16, 0));
    let other = s
        .vfx
        .play(&Effect::ward(), Vec3::ZERO, Vec3::ZERO, 4)
        .unwrap();
    w.clear(&r, &mut s, &mut m);
    assert_eq!(s.vfx.stats().systems, 1);
    assert!(s.vfx.retarget(other, Vec3::X, Vec3::X));
    Ok(())
}

/// Optional real-time replay at a fixed 30 Hz, including the mixed spatial loops.
fn capture(
    r: &Renderer,
    s: &mut Landscape,
    m: &mut Mixer,
    w: &mut World,
    start: Vec3,
    dir: &std::path::Path,
) -> Result<()> {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let temp = tempfile::tempdir()?;
    let silent = temp.path().join("frames.mp4");
    let pcm = temp.path().join("audio.pcm");
    let mut encoder = Command::new("ffmpeg")
        .args([
            "-loglevel",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            "1280x800",
            "-r",
            "30",
            "-i",
            "-",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-threads",
            "3",
            "-crf",
            "16",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&silent)
        .stdin(Stdio::piped())
        .spawn()?;
    let mut sound = std::io::BufWriter::new(std::fs::File::create(&pcm)?);
    let mut observer = Observer::default();
    let mut arrival = None;
    let south = w.graph().handle("south").unwrap();
    let timeline = timeline::Timeline::parse(include_str!(
        "../../../examples/world/waygate.animation.json"
    ))?;
    let mut player = timeline.bind(w, south)?;
    w.set_enabled(south, "magic/crossing", false)?;
    w.set_enabled(south, "magic/iris", false)?;
    w.sync(r, s, m, Duration::ZERO);
    assert!(player.signal(w, "unlock", Duration::ZERO)?);
    use world_viewer::{
        atmosphere::{Fall, Sample},
        landscape::surface::{Probe, Surface},
        lens::Lens,
    };
    let original = s.surface;
    let weather = s.atmosphere.sample();
    let original_lens = s.lens;
    s.lens = Some(Lens {
        temporal: 0.74,
        shutter: 0.32,
        focus_metres: 5.,
        blur_pixels: 1.7,
        ..Default::default()
    });
    let probe = Probe::bake(Vec3::new(-2., 1., 0.), 18., |_, d| {
        Vec3::new(0.16, 0.5, 0.96) * (0.6 + 0.4 * d.y)
    })
    .unwrap();
    s.surface = Surface {
        wetness: 0.72,
        indirect: 0.34,
        reflection: 0.56,
        probe,
        ..Default::default()
    };
    let mut opened = false;
    let iris = w.graph().find("south/magic/iris").unwrap().world().position;
    for frame in 0..210 {
        let mut events = vec![];
        player.advance(w, Duration::from_secs_f64(1. / 30.), |e| events.push(e))?;
        for e in events {
            match e.marker.event.as_str() {
                "ignite" => w.set_enabled(south, "magic/iris", true)?,
                "opened" => {
                    w.set_enabled(south, e.marker.data["path"].as_str().unwrap(), true)?;
                    opened = true;
                }
                "pulse" => {}
                _ => panic!("unknown marker"),
            }
        }
        let f = frame as f32 / 120.;
        let mut eye = start.lerp(iris, f * f);
        let mut look = Vec3::new(-1.27, 1.75, 0.).lerp(iris, (f * 1.22).min(1.));
        if arrival.is_none() {
            w.observe(&mut observer, eye, 0.12, |event| {
                if let Change::Enter(c) = event {
                    assert!(opened);
                    assert_eq!(c.event, "travel");
                    arrival = Some((frame, w.destination(&c).unwrap().position));
                }
            });
        }
        if let Some((first, target)) = arrival {
            if frame == first {
                // Change worlds at the cut. Resume the old gate with fresh runtime handles.
                let checkpoint = serde_json::to_vec(&(w.graph().snapshot(), player.bookmark(w)?))?;
                let (graph, bookmark) = serde_json::from_slice(&checkpoint)?;
                w.restore(graph)?;
                assert!(w.graph().get(south, "").is_none());
                player = timeline.resume(w, bookmark)?;
                r.reset_history();
                s.surface = Surface {
                    snow: 0.86,
                    frost_line: 0.,
                    mist: 0.009,
                    mist_level: 2.,
                    ..s.surface
                };
                s.atmosphere
                    .set(Sample {
                        kind: Fall::Snow,
                        rate_mm_h: 5.,
                        wind: glam::vec2(0.6, -0.4),
                        ..Default::default()
                    })
                    .map_err(anyhow::Error::msg)?;
            }
            let u = (frame - first) as f32 / (209 - first) as f32;
            eye = target + Vec3::new(0., 1.65, 0.) + Vec3::new(3.7, 2.7, 12.4) * (u * (2. - u));
            look = iris.lerp(Vec3::new(-2.25, 1.75, -1.35), u * (2. - u));
        }
        let forward = (look - eye).normalize();
        m.listen(
            Listener {
                position: eye.to_array(),
                right: forward.cross(Vec3::Y).normalize().to_array(),
            },
            Duration::from_millis(20),
        );
        m.zones(
            &[gw_audio::Zone {
                center: iris.to_array(),
                radius: 12.,
                blend: 9.,
                send: 0.34,
                decay: 0.68,
            }],
            Duration::from_millis(80),
        );
        s.atmosphere.advance(1. / 30.);
        s.vfx.advance(1. / 30.);
        w.sync(r, s, m, Duration::from_secs_f64(1. / 30.));
        s.draw(
            r,
            None,
            eye,
            Camera::Walk {
                sight: Sight { eye, forward },
                models: w.models(),
            },
            |_| {},
        );
        encoder
            .stdin
            .as_mut()
            .unwrap()
            .write_all(r.readback()?.as_raw())?;
        let mut samples = [[0i16; 2]; 1600];
        m.render(&mut samples);
        for sample in samples.into_iter().flatten() {
            sound.write_all(&sample.to_le_bytes())?
        }
    }
    sound.flush()?;
    assert!(arrival.is_some());
    player.reset(w)?;
    s.lens = original_lens;
    s.surface = original;
    m.zones(&[], Duration::ZERO);
    s.atmosphere.set(weather).map_err(anyhow::Error::msg)?;
    s.atmosphere.advance(0.);
    r.reset_history();
    assert!(encoder.wait()?.success());
    assert!(
        Command::new("ffmpeg")
            .args(["-y", "-loglevel", "error", "-i"])
            .arg(silent)
            .args(["-f", "s16le", "-ar", "48000", "-ac", "2", "-i"])
            .arg(pcm)
            .args([
                "-c:v",
                "copy",
                "-c:a",
                "aac",
                "-af",
                "volume=10dB,afade=t=in:d=0.2,afade=t=out:st=6.5:d=0.5",
                "-movflags",
                "+faststart"
            ])
            .arg(dir.join("waygates.mp4"))
            .status()?
            .success()
    );
    Ok(())
}

#[test]
fn nested_lanterns_survive_reloads_and_leave_with_their_owner() -> Result<()> {
    let json = include_str!("../../../examples/world/lanterns.world.json");
    let mut w = World::parse(json, Assets::default())?;
    let lamp = "hook/lantern/flame";
    let east = w.graph().handle("east").unwrap();
    let west = w.graph().handle("west").unwrap();
    let light = |w: &World, h| {
        w.graph()
            .get(h, lamp)
            .unwrap()
            .component()
            .unwrap()
            .light
            .as_ref()
            .unwrap()
            .range
    };
    assert_eq!(light(&w, west), 4.);
    assert_eq!(light(&w, east), 6.);
    assert_eq!(
        w.graph().get(west, lamp).unwrap().world().position,
        Vec3::new(0.4, 2., 0.)
    );
    assert_eq!(
        w.graph().get(east, lamp).unwrap().world().position,
        Vec3::new(9.6, 2., 0.)
    );
    w.set_enabled(east, "hook", false)?;
    let copy = w.duplicate(east, "copy")?;
    assert!(w.duplicate(east, "copy").is_err());
    assert!(!w.graph().get(copy, lamp).unwrap().active());
    w.set_enabled(copy, "hook", true)?;
    assert!(!w.graph().get(east, lamp).unwrap().active());
    assert!(w.graph().get(copy, lamp).unwrap().active());
    w.set_owner(copy, Some(east))?;
    w.set_owner(east, Some(west))?;
    assert!(w.set_owner(west, Some(copy)).is_err());
    let expected = [copy, east, west].map(|h| w.graph().id(h).unwrap());
    assert!(w.queue_free(west));
    assert!(!w.queue_free(west));
    assert!(w.queue_free(east));
    let saved = serde_json::to_vec(&w.graph().snapshot())?;
    let mut corrupt = w.graph().snapshot();
    corrupt.objects[0].owner = Some(expected[0]);
    assert!(w.restore(corrupt).is_err());
    assert_eq!(w.graph().owner(copy), Some(east));
    w.restore(serde_json::from_slice(&saved)?)?;
    assert!(w.graph().get(east, lamp).is_none());
    assert_eq!(light(&w, w.graph().resolve(expected[0]).unwrap()), 6.);
    assert_eq!(w.flush_free(), expected);
    assert!(w.flush_free().is_empty());
    assert_eq!(w.graph().iter().count(), 0);
    for bad in [
        json.replace("\"extends\":\"post\"", "\"extends\":\"frost_post\""),
        json.replace("\"parent\":\"hook\"", "\"parent\":\"absent\""),
        json.replace("\"prefab\":\"lamp\"", "\"prefab\":\"post\""),
        json.replace("hook/lantern/flame", "hook/lantern/absent"),
    ] {
        assert!(World::parse(&bad, Assets::default()).is_err());
    }
    Ok(())
}

#[test]
fn lighting_library_spawns_one_rig_at_a_time() -> Result<()> {
    let library = include_str!("../../../examples/world/lighting.world.json");
    let mut world = World::parse(library, Assets::default())?;
    assert_eq!(world.inspect("").count(), 0);
    for (name, count, first) in [
        ("studio", 4, "overhead"),
        ("moonlit_window", 3, "left_pane"),
        ("hearth", 3, "embers"),
        ("portal", 4, "left"),
    ] {
        let handle = world.spawn_at("rig", name, Transform::default())?;
        let panels: Vec<_> = world
            .inspect("rig")
            .filter(|node| node.components.contains(&"rect_light"))
            .collect();
        assert_eq!(panels.len(), count);
        assert_eq!(panels[0].path, format!("rig/{first}"));
        assert!(panels.iter().all(|node| node.active));
        world.despawn(handle);
        assert_eq!(world.inspect("").count(), 0);
    }
    Ok(())
}

#[test]
fn rectangular_light_tracks_prefab_pose_enable_and_removal() -> Result<()> {
    use glam::Vec2;
    use world_viewer::lights::RectLight;
    let spec = r#"{"version":1,"prefabs":{"room":[
        {"id":"panel","local":{"position":[1,1,0]},"component":{"rect_light":{
          "size":[3,1],"normal":[0,-1,0],"up":[0,0,1],"color":[8,4,2],"range":4
        }}}]},"instances":[]}"#;
    for invalid in [
        spec.replace("[3,1]", "[0,1]"),
        spec.replace("[0,0,1]", "[0,2,0]"),
    ] {
        assert!(World::parse(&invalid, Assets::default()).is_err());
    }
    let mut w = World::parse(spec, Assets::default())?;
    let t = Transform {
        position: Vec3::Y,
        yaw_deg: 90.,
        scale: 2.,
    };
    let h = w.spawn_at("hall", "room", t)?;
    assert!(
        w.inspect("hall/panel")
            .next()
            .unwrap()
            .components
            .contains(&"rect_light")
    );
    let mut r = Renderer::headless()?;
    r.resize_frame(480, 300);
    let mut s = stage(&r);
    let mut mixer = Mixer::default();
    let game = RectLight::new(
        Vec3::new(-3., 1., 2.),
        Vec3::NEG_Y,
        Vec3::X,
        Vec2::splat(1.),
        4.,
        Vec3::new(1., 3., 5.),
    );
    s.rect_lights.push(game);
    let draw = |s: &Landscape| {
        let camera = Camera::Walk {
            sight: Sight::overhead(Vec3::ZERO, 0., 12.),
            models: &[],
        };
        s.draw(&r, None, Vec3::ZERO, camera, |_| {});
        r.readback()
    };
    let before = draw(&s)?;
    s.rect_lights.push(RectLight::new(
        t.point(Vec3::new(1., 1., 0.)),
        Vec3::NEG_Y,
        t.pose().vector3(Vec3::Z),
        Vec2::new(6., 2.),
        8.,
        Vec3::new(8., 4., 2.),
    ));
    let expected = draw(&s)?;
    assert!(expected != before);
    s.rect_lights.pop();
    assert_eq!(w.sync(&r, &mut s, &mut mixer, Duration::ZERO).lights, 1);
    assert!(draw(&s)? == expected);
    w.set_enabled(h, "panel", false)?;
    assert_eq!(w.sync(&r, &mut s, &mut mixer, Duration::ZERO).lights, 0);
    assert!(draw(&s)? == before);
    w.set_enabled(h, "panel", true)?;
    w.set_local(h, "", Transform::default())?;
    assert_eq!(w.sync(&r, &mut s, &mut mixer, Duration::ZERO).lights, 1);
    let moved = draw(&s)?;
    assert!(moved != expected && moved != before);
    w.clear(&r, &mut s, &mut mixer);
    assert_eq!(s.rect_lights, [game]);
    assert!(draw(&s)? == before);
    Ok(())
}
