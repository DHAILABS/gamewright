//! Adversarial checks on the actual generated project assets. No shader,
//! camera or input special cases are enabled by this module.
use crate::world::*;
use glam::{Vec2, Vec3};
use gw_scene::character::{
    Root,
    locomotion::Player,
    performer::{Intent, Performer},
};
use std::{fs, path::PathBuf};
struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("gw-perform-{}-{name}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../gw/templates");
        for e in fs::read_dir(repo.join("world")).unwrap() {
            let path = e.unwrap().path();
            fs::copy(&path, root.join(path.file_name().unwrap())).unwrap();
        }
        fs::copy(repo.join("forest/far.glb"), root.join("pine.glb")).unwrap();
        Self(root)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn walk_run_turn_stop_support_and_teleport() {
    let f = Fixture::new("gait");
    let g = Game::open(&f.0).unwrap();
    for a in g.cast.actors.values() {
        let mut player = Player::default();
        let mut solver = Performer::default();
        let mut pos = Vec3::ZERO;
        let mut prior = [None; 2];
        let mut plants = 0;
        let mut worst = 0f32;
        let mut cloth = 0f32;
        let mut max_jump = 0f32;
        let mut prev: Option<Vec3> = None;
        let mut phases = [0u32; 3];
        for tick in 0..1800 {
            let velocity = match tick % 600 {
                0..=49 => 0.,
                50..=239 => 1.12,
                240..=439 => 3.25,
                440..=539 => 1.18,
                _ => 0.,
            };
            let time = tick as f32 / 60.;
            let yaw = (tick as f32 / 100.).sin() * 1.4;
            let base = Root {
                at: Vec3::X * time * 0.32,
                yaw: time * 0.05,
            };
            pos += glam::Quat::from_rotation_y(-yaw) * Vec3::Z * velocity / 60.;
            let ground = |p: Vec3| base.local(p).x * 0.07;
            let root = Root {
                at: base.world(pos).with_y(pos.x * 0.07),
                yaw: yaw + base.yaw,
            };
            let track = player
                .step(&g.motions, root, (2, base), Vec2::Y * velocity, ground)
                .unwrap();
            let pose = solver
                .matched(
                    &a.rig,
                    Intent {
                        dt: 1. / 60.,
                        time,
                        root,
                        wind: Vec3::X * 2.,
                        ..Default::default()
                    },
                    &track,
                    Vec3::ZERO,
                )
                .unwrap();
            phases[player.clip] += 1;
            assert!(pose.bones.iter().all(|b| b.is_finite()));
            cloth = cloth.max(pose.penetration);
            if let Some(p) = prev {
                max_jump = max_jump.max(p.distance(pose.soles[0]))
            }
            prev = Some(pose.soles[0]);
            for i in 0..2 {
                if pose.contacts[i] {
                    let local = base.local(pose.soles[i]);
                    if prior[i].is_none() {
                        plants += 1;
                    }
                    let start = prior[i].get_or_insert(local);
                    worst = worst.max(local.distance(*start));
                } else {
                    prior[i] = None
                }
            }
        }
        eprintln!(
            "height {:.2}, phase samples {phases:?}, plants {plants}, max slip {worst:.5}, max delta {max_jump:.4}, garment {cloth:.4}, searches {}, transitions {}",
            a.rig.height, player.searches, player.switches
        );
        assert!(plants >= 45 && phases.iter().all(|n| *n > 180));
        assert!(worst < 0.02 && cloth <= 0.01 && max_jump < 0.19);
        assert!(player.searches <= 330 && player.switches <= 20);
        let root = Root {
            at: Vec3::X * 80.,
            yaw: 2.,
        };
        let p = player
            .step(&g.motions, root, (99, Root::default()), Vec2::ZERO, |_| 0.)
            .unwrap();
        assert!(p.feet.iter().all(|j| j.at.distance(root.at) < 0.35));
    }
}
#[test]
fn slow_patrol_then_turn_in_place() {
    let f = Fixture::new("pivot");
    let g = Game::open(&f.0).unwrap();
    let mut player = Player::default();
    let mut previous: Option<gw_scene::character::locomotion::Performance> = None;
    let mut steps = [0; 2];
    let mut lift = 0f32;
    for i in 0_i32..660 {
        let yaw = (i - 360).clamp(0, 180) as f32 * 0.016;
        let root = Root {
            at: Vec3::Z * (i.min(360) as f32 / 720.),
            yaw,
        };
        let v = if i < 360 { Vec2::Y / 12. } else { Vec2::ZERO };
        let next = player
            .step(&g.motions, root, (1, Root::default()), v, |_| 0.)
            .unwrap();
        assert!(next.planted.iter().any(|b| *b));
        for k in 0..2 {
            if let Some(old) = previous {
                let travel = next.feet[k].at.distance(old.feet[k].at);
                assert!(travel < 0.045);
                if old.planted[k] && next.planted[k] {
                    assert!(travel < 0.0001)
                }
                if old.planted[k] && !next.planted[k] {
                    steps[k] += 1;
                }
            }
            lift = lift.max(next.feet[k].at.y);
        }
        previous = Some(next);
    }
    eprintln!("slow steps {steps:?}, max lift {lift:.3}");
    assert!(steps.iter().all(|n| *n >= 6) && lift > 0.04);
    assert!(previous.unwrap().planted == [true; 2]);
}

#[test]
fn lift_walk_turn_drop_speak_restore() {
    let f = Fixture::new("grip");
    let mut g = Game::open(&f.0).unwrap();
    g.step(Vec2::ZERO, true).unwrap();
    let mut peak = 0f32;
    for _ in 0..180 {
        g.step(Vec2::ZERO, false).unwrap();
        let face = g.state.cast["keeper"].pose.as_ref().unwrap();
        peak = peak.max(face.mouth.jaw);
    }
    assert!(peak > 0.4);
    for _ in 0..19 {
        g.step(Vec2::Y, false).unwrap()
    }
    assert_eq!(g.nearest().as_deref(), Some("crate"));
    g.step(Vec2::ZERO, true).unwrap();
    let mut worst = 0f32;
    for tick in 0..170 {
        let dir = if tick < 32 {
            Vec2::ZERO
        } else if tick < 107 {
            Vec2::X
        } else {
            -Vec2::X
        };
        g.step(dir, false).unwrap();
        assert_eq!(g.state.carried.as_deref(), Some("crate"));
        let live = &g.state.cast["player"];
        let center = g.state.props["crate"].at;
        if tick > 22 {
            for (i, hand) in live.pose.as_ref().unwrap().wrists.iter().enumerate() {
                let socket = center
                    + live.root.rotation()
                        * Vec3::new(if i == 0 { 0.316 } else { -0.316 }, 0., -0.18);
                worst = worst.max(socket.distance(*hand));
                let asset = &g.cast.actors["traveller.actor"];
                for finger in [13, 16, 19, 22, 25] {
                    let j = finger + 23 * i;
                    let edge =
                        live.pose.as_ref().unwrap().bones[j].transform_point3(asset.rig.pivots[j]);
                    let depth = (edge.x - live.root.local(center).x).abs() - 0.30;
                    assert!(
                        (0.004..0.009).contains(&depth),
                        "tick {tick}, tip {j}, depth {depth}"
                    );
                }
            }
        }
    }
    let before_drop = g.state.props["crate"].at;
    let yaw = g.state.yaw;
    let mut broken = g.state.clone();
    broken.props.clear();
    assert!(Game::load(g.root.clone(), g.config.clone(), Some(broken)).is_err());
    let save = serde_json::to_vec(&g.state).unwrap();
    let mut copy = Game::load(
        g.root.clone(),
        g.config.clone(),
        Some(serde_json::from_slice(&save).unwrap()),
    )
    .unwrap();
    for i in 0..48 {
        g.step(Vec2::ZERO, i == 0).unwrap();
        copy.step(Vec2::ZERO, i == 0).unwrap();
        if i == 0 {
            assert!(before_drop.distance(g.state.props["crate"].at) < 0.05);
        }
        assert_eq!(g.state.prop_yaw["crate"], yaw);
        assert_eq!(g.state.props["crate"].at, copy.state.props["crate"].at);
        assert_eq!(g.observe(), copy.observe());
        assert_eq!(
            g.state.cast["player"].pose.as_ref().unwrap().bones,
            copy.state.cast["player"].pose.as_ref().unwrap().bones
        );
    }
    assert!((g.state.props["crate"].at.y - 0.30).abs() < 0.005);
    eprintln!("max wrist error {worst:.5}, voice peak {peak:.3}");
    assert!(g.state.carried.is_none() && worst < 0.015);
}
#[test]
fn damaged_actor_and_failed_reload_are_rejected() {
    let f = Fixture::new("damaged");
    let mut g = Game::open(&f.0).unwrap();
    let before = g.observe();
    fs::write(f.0.join("keeper.actor"), b"bad").unwrap();
    assert!(g.refresh().is_err());
    assert_eq!(g.observe(), before);
    g.step(Vec2::X, true).unwrap();
}

#[cfg(feature = "cinema")]
#[test]
#[ignore = "requires hardware graphics, measures blocking GPU submission"]
fn graphics_route_and_reload() {
    use crate::cinema::Offscreen;
    use serde_json::json;
    use std::time::Instant;
    let f = Fixture::new("gpu");
    let mut g = Game::open(&f.0).unwrap();
    let mut gpu = Offscreen::new(&g).unwrap();
    let (image, info) = gpu.capture(&g, true).unwrap();
    assert_eq!(info["renderer"], "cinema");
    assert_eq!(image.len(), 1280 * 720 * 4);
    let original = fs::read(f.0.join("surfaces.json")).unwrap();
    // A failed shader compile must leave gameplay and the active GPU pipeline intact.
    fs::write(
        f.0.join("surfaces.json"),
        r#"{"graphs":{},"slots":[],"materials":{}}"#,
    )
    .unwrap();
    assert!(g.refresh_with(|candidate| gpu.reload(candidate)).is_err());
    let (again, _) = gpu.capture(&g, false).unwrap();
    assert_eq!(image.iter().zip(&again).filter(|(a, b)| a != b).count(), 0);
    let mut recipe: serde_json::Value = serde_json::from_slice(&original).unwrap();
    recipe["graphs"]["soil"]["nodes"]["tone"]["fg"] = json!([1.0, 0.0, 0.0]);
    fs::write(f.0.join("surfaces.json"), recipe.to_string()).unwrap();
    assert!(g.refresh_with(|candidate| gpu.reload(candidate)).unwrap());
    let (changed, _) = gpu.capture(&g, false).unwrap();
    let count = image
        .chunks_exact(4)
        .zip(changed.chunks_exact(4))
        .filter(|(a, b)| a[1].abs_diff(b[1]) > 5)
        .count();
    assert!(count > 5000, "material edit changed {count} pixels");
    fs::write(f.0.join("surfaces.json"), original).unwrap();
    assert!(g.refresh_with(|candidate| gpu.reload(candidate)).unwrap());
    assert!(gpu.hits() > 0);
    // Isolate the face stream. Keep bones, time, camera, lighting, weather
    // and UI fixed, with a fresh temporal history for each exposure.
    g.look.as_mut().unwrap().distance = 2.35;
    gpu.reload(&g).unwrap();
    let (rest, _) = gpu.capture(&g, false).unwrap();
    g.state
        .cast
        .get_mut("player")
        .unwrap()
        .pose
        .as_mut()
        .unwrap()
        .mouth
        .jaw = 1.;
    gpu.reload(&g).unwrap();
    let (vowel, _) = gpu.capture(&g, false).unwrap();
    let moving = rest
        .chunks_exact(4)
        .zip(vowel.chunks_exact(4))
        .filter(|(a, b)| a[..3].iter().zip(&b[..3]).any(|(x, y)| x.abs_diff(*y) > 3))
        .count();
    eprintln!("jaw-only change: {moving} pixels");
    assert!(moving > 12 && moving < 30000);
    g = Game::open(&f.0).unwrap();
    gpu.reload(&g).unwrap();
    // Deliberately inject a tighter target than the authoring range so
    // even faster adapters exercise the asynchronous downscale path.
    g.look.as_mut().unwrap().target_ms = Some(0.001);
    let scale = gpu.test_resolution(&g).unwrap();
    assert!(scale < 0.78 && scale >= 0.4);
    eprintln!("forced pressure: scale={scale}");
    let route: gw_cases::Scenario = parse(&f.0, "route.json").unwrap();
    for quality in ["economy", "full"] {
        let mut config: serde_json::Value = parse(&f.0, "render.json").unwrap();
        config["quality"] = json!(quality);
        if quality == "full" {
            config["scale"] = json!(1.0)
        }
        fs::write(f.0.join("render.json"), config.to_string()).unwrap();
        g = Game::open(&f.0).unwrap();
        gpu.reload(&g).unwrap();
        // Warm graphics and the temporal history before timing the route.
        for _ in 0..12 {
            gpu.measure(&g).unwrap();
        }
        let mut stats = [vec![], vec![], vec![]];
        let mut slow = 0;
        for segment in &route.frames {
            for i in 0..segment.ticks {
                let start = Instant::now();
                g.step(segment.stick.into(), i == 0 && segment.accept)
                    .unwrap();
                g.stream(true).unwrap();
                if g.state.tick % 2 == 0 {
                    let (cpu, ms) = gpu.measure(&g).unwrap();
                    let frame = start.elapsed().as_secs_f64() * 1000.;
                    stats[0].push(cpu);
                    stats[1].push(ms);
                    stats[2].push(frame);
                    slow += usize::from(frame > 16.67);
                }
            }
            for (key, value) in &segment.expect {
                assert_eq!(g.observe().pointer(key), Some(value));
            }
        }
        assert!(gpu.uploads() >= 3 && gpu.uploads() <= 6);
        assert!(g.observe()["complete"] == true);
        let summary = stats.map(|mut v| {
            v.sort_by(f64::total_cmp);
            [50, 95, 99].map(|p| v[v.len() * p / 100])
        });
        eprintln!(
            "{}",
            json!({"quality":quality,"samples":g.state.tick/2,"cpu_submit_ms":summary[0],"gpu_ms":summary[1],"blocking_ms":summary[2],"above_16_67":slow,"material_pixels":count,"geometry_uploads":gpu.uploads()})
        );
    }
}
