use anyhow::Result;
use std::time::Duration;
use world_viewer::world::{Assets, Handle, Transform, World, timeline::Timeline};
const GATE: &str = include_str!("../../../examples/world/waygate.animation.json");
fn fixture() -> Result<(World, Handle)> {
    let w = World::parse(
        r#"{"version":1,"prefabs":{"gate":[{"id":"magic","children":[{"id":"iris","local":{"position":[0,2,0]}},{"id":"crossing"}]}]},"instances":[{"id":"gate","prefab":"gate","local":{"scale":2}}]}"#,
        Assets::default(),
    )?;
    let h = w.graph().handle("gate").unwrap();
    Ok((w, h))
}
fn iris(w: &World) -> Transform {
    w.graph().find("gate/magic/iris").unwrap().world()
}
#[test]
fn signals_wraps_pause_seek_and_interruptions() -> Result<()> {
    let (mut w, h) = fixture()?;
    let mut p = Timeline::parse(GATE)?.bind(&mut w, h)?;
    assert_eq!(iris(&w).scale, 0.08);
    assert!(!p.signal(&mut w, "wrong", Duration::ZERO)?);
    assert!(p.signal(&mut w, "unlock", Duration::ZERO)?);
    let mut events = vec![];
    p.advance(&mut w, Duration::from_millis(6500), |e| {
        events.push(e.marker.event)
    })?;
    assert_eq!(events, ["ignite", "opened", "pulse", "pulse"]);
    assert_eq!(p.state(), "open");
    assert_eq!(p.seconds(), 1.);
    assert_eq!(iris(&w).scale, 1.82);
    let before = iris(&w);
    p.pause(true);
    p.advance(&mut w, Duration::from_secs(3), |_| panic!())?;
    assert_eq!(iris(&w), before);
    p.pause(false);
    assert!(p.signal(&mut w, "lock", Duration::from_secs(1))?);
    assert_eq!(iris(&w), before);
    p.set_speed(2.)?;
    p.advance(&mut w, Duration::from_millis(250), |_| panic!())?;
    let halfway = iris(&w);
    assert!((halfway.scale - 0.95).abs() < 1e-5);
    p.play(&mut w, "opening", Duration::from_millis(200))?;
    assert_eq!(iris(&w), halfway);
    p.seek(&mut w, 1.15)?;
    assert_eq!(iris(&w).scale, 2.24);
    assert!(p.seek(&mut w, 2.).is_err());
    assert!(p.play(&mut w, "missing", Duration::ZERO).is_err());
    assert_eq!(p.seconds(), 1.15);
    p.reset(&mut w)?;
    assert_eq!(iris(&w).scale, 2.);
    Ok(())
}
#[test]
fn same_markers_for_large_and_small_ticks() -> Result<()> {
    let run = |steps: u64| -> Result<_> {
        let (mut w, h) = fixture()?;
        let mut p = Timeline::parse(GATE)?.bind(&mut w, h)?;
        p.signal(&mut w, "unlock", Duration::ZERO)?;
        let mut events = vec![];
        for _ in 0..steps {
            p.advance(&mut w, Duration::from_millis(5500 / steps), |e| {
                events.push(e.marker.event)
            })?
        }
        Ok((events, iris(&w)))
    };
    assert_eq!(run(1)?, run(550)?);
    assert_eq!(run(1)?, run(55)?);
    Ok(())
}
#[test]
fn invalid_bind_stale_handles_and_bad_poses_cannot_partially_apply() -> Result<()> {
    let (mut w, h) = fixture()?;
    let initial = iris(&w);
    assert!(
        Timeline::parse(&GATE.replace("magic/iris", "absent"))?
            .bind(&mut w, h)
            .is_err()
    );
    assert!(Timeline::parse(&GATE.replace("\"next\": \"open\"", "\"next\": \"missing\"")).is_err());
    assert!(Timeline::parse(&GATE.replace("1.15", "1.6")).is_err());
    let bad = Timeline::parse(
        r#"{"version":1,"initial":"a","states":{"a":{"duration":1,"tracks":{"magic":[{"at":0,"value":{}},{"at":1,"value":{"scale":1e30}}],"magic/iris":[{"at":0,"value":{}},{"at":1,"value":{"scale":1e30}}]},"events":[{"at":1,"event":"bad"}]}}}"#,
    )?;
    let mut p = bad.bind(&mut w, h)?;
    assert!(
        p.advance(&mut w, Duration::from_secs(1), |_| panic!())
            .is_err()
    );
    assert_eq!(p.seconds(), 0.);
    assert_eq!(iris(&w), initial);
    w.despawn(h);
    w.spawn_at("gate", "gate", Transform::default())?;
    assert!(
        p.advance(&mut w, Duration::from_millis(100), |_| panic!())
            .is_err()
    );
    Ok(())
}
#[test]
fn decimal_loop_boundaries_and_authored_turns() -> Result<()> {
    let (mut w, h) = fixture()?;
    let mut p=Timeline::parse(r#"{"version":1,"initial":"turn","states":{"turn":{"duration":0.1,"repeat":true,"events":[{"at":0.1,"event":"end"}],"tracks":{"magic":[{"at":0,"value":{}},{"at":0.1,"value":{"yaw_deg":360}}]}}}}"#)?.bind(&mut w,h)?;
    let mut ends = 0;
    p.advance(&mut w, Duration::from_millis(300), |_| ends += 1)?;
    assert_eq!(ends, 3);
    assert_eq!(p.seconds(), 0.);
    p.advance(&mut w, Duration::from_millis(50), |_| panic!())?;
    assert_eq!(iris(&w).yaw_deg, 180.);
    Ok(())
}

#[test]
fn save_migrate_restore_and_reject_broken_replacements() -> Result<()> {
    use gamewright::save::{self, Checkpoint};
    use world_viewer::world::{Components, Snapshot};
    let (mut world, h) = fixture()?;
    let id = world.graph().id(h).unwrap();
    world.set_enabled(h, "magic", false)?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("slot.json");
    save::publish(
        &path,
        &Checkpoint {
            version: 1,
            game: "demo".into(),
            data: world.graph().snapshot(),
        },
    )?;
    let migrations: [save::Migration; 2] = [
        |v| {
            v["objects"][0]["instance"]["id"] = "renamed".into();
            Ok(())
        },
        |v| {
            if v["objects"][0]["instance"]["id"] != "renamed" {
                return Err("wrong migration order".into());
            }
            Ok(())
        },
    ];
    let read = |game, limit| save::read::<Snapshot<Components>>(&path, game, &migrations, limit);
    assert!(read("wrong", 65536).is_err() && read("demo", 5).is_err());
    let mut snap = read("demo", 65536).unwrap();
    world.restore(snap.clone())?;
    let new = world.graph().resolve(id).unwrap();
    assert_ne!(new, h);
    assert_eq!(Some(new), world.graph().handle("renamed"));
    assert!(!world.graph().get(new, "magic/iris").unwrap().active());
    snap.objects[0]
        .instance
        .overrides
        .get_mut("magic/iris")
        .unwrap()
        .component = Some(Components {
        mesh: Some("missing".into()),
        ..Default::default()
    });
    assert!(world.restore(snap).is_err());
    assert_eq!(world.graph().resolve(id), Some(new));
    Ok(())
}

#[test]
fn behaviour_survives_restore_and_disabled_time() -> Result<()> {
    use gw_scene::gameplay::*;
    #[derive(serde::Serialize, serde::Deserialize)]
    enum Gate {
        Alarm(Pulse<String>),
        Latch,
    }
    impl Behaviour<String, Vec<String>> for Gate {
        fn react(
            &mut self,
            event: Event<'_, String>,
            cx: &mut Context<'_, String>,
            out: &mut Vec<String>,
        ) {
            match self {
                Gate::Alarm(timer) => timer.react(event, cx, out),
                Gate::Latch => match event {
                    Event::Signal(s) => out.push(s.clone()),
                    Event::Ready => out.push("ready".into()),
                    Event::Removed => out.push("removed".into()),
                    _ => {}
                },
            }
        }
    }
    let (mut w, h) = fixture()?;
    let owner = Target {
        id: w.graph().id(h).unwrap(),
        path: "magic".into(),
    };
    let mut r = Runtime::<Gate, String>::default();
    r.attach(w.graph(), owner.clone(), "latch", Gate::Latch)
        .unwrap();
    r.attach(
        w.graph(),
        owner.clone(),
        "delay",
        Gate::Alarm(Pulse {
            period: Duration::from_secs(1),
            repeat: false,
            signal: "unlock".into(),
            target: Some(owner.clone()),
        }),
    )
    .unwrap();
    let mut out = vec![];
    let half = Duration::from_millis(500);
    r.step(w.graph(), half, &mut out);
    let saved = serde_json::to_vec(&(w.graph().snapshot(), r))?;
    let (snapshot, mut r): (_, Runtime<Gate, String>) = serde_json::from_slice(&saved)?;
    w.restore(snapshot)?;
    let h = w.graph().resolve(owner.id).unwrap();
    w.set_enabled(h, "", false)?;
    r.step(w.graph(), Duration::from_secs(10), &mut out);
    w.set_enabled(h, "", true)?;
    r.step(w.graph(), half, &mut out);
    assert_eq!(out, ["ready"]);
    r.step(w.graph(), Duration::ZERO, &mut out);
    assert_eq!(out, ["ready", "unlock"]);
    let mut p = Timeline::parse(GATE)?.bind(&mut w, h)?;
    assert!(p.signal(&mut w, &out[1], Duration::ZERO)?);
    assert!(w.despawn(h));
    r.step(w.graph(), half, &mut out);
    assert_eq!(out, ["ready", "unlock", "removed"]);
    assert!(r.get(&owner, "latch").is_none());
    Ok(())
}

#[test]
fn resume_mid_fade_without_replaying_or_compounding_pose() -> Result<()> {
    let (mut w, h) = fixture()?;
    let t = Timeline::parse(GATE)?;
    let mut p = t.bind(&mut w, h)?;
    p.signal(&mut w, "unlock", Duration::from_secs(1))?;
    p.advance(&mut w, Duration::from_millis(500), |e| {
        assert_eq!(e.marker.event, "ignite")
    })?;
    let bytes = serde_json::to_vec(&(w.graph().snapshot(), p.bookmark(&w)?))?;
    let before = iris(&w);
    let (scene, book) = serde_json::from_slice(&bytes)?;
    w.restore(scene)?;
    let mut resumed = t.resume(&mut w, book)?;
    assert_eq!(iris(&w), before);
    let mut events = vec![];
    resumed.advance(&mut w, Duration::from_secs(1), |e| {
        events.push(e.marker.event)
    })?;
    assert_eq!(events, ["opened"]);
    assert_eq!(iris(&w).scale, 2.);
    Ok(())
}

#[test]
fn one_slot_resumes_inventory_clock_animation_and_motion() -> Result<()> {
    use gamewright::save::{self, Checkpoint};
    use gw_physics::{Body, Layers, Mode, Shape, World as Physics};
    use gw_scene::gameplay::{Behaviour, Context, Event, Runtime, Target};
    use std::collections::BTreeMap;
    use world_viewer::world::session::{Save, Session};
    #[derive(Clone, serde::Serialize, serde::Deserialize)]
    struct Reward;
    impl Behaviour<(), Vec<String>> for Reward {
        fn react(&mut self, event: Event<'_, ()>, cx: &mut Context<'_, ()>, out: &mut Vec<String>) {
            match event {
                Event::Ready => cx.start("gift", Duration::from_millis(700), false).unwrap(),
                Event::Timer { .. } => out.push("rune".into()),
                _ => {}
            }
        }
    }
    let (mut world, h) = fixture()?;
    let mut behaviours = Runtime::default();
    behaviours
        .attach(
            world.graph(),
            Target {
                id: world.graph().id(h).unwrap(),
                path: "magic".into(),
            },
            "gift",
            Reward,
        )
        .map_err(anyhow::Error::msg)?;
    let mut physics = Physics::default();
    physics
        .insert(&Body {
            id: "orb".into(),
            shape: Shape::Sphere { radius: 0.3 },
            position: [0., 12., 0.],
            velocity: [1., 0., 0.],
            mode: Mode::Dynamic,
            layers: Layers::default(),
            roll_deg: 0.,
            yaw_deg: 0.,
            restitution: 0.,
            sensor: false,
            continuous: true,
        })
        .map_err(anyhow::Error::msg)?;
    let timeline = Timeline::parse(GATE)?;
    let mut player = timeline.bind(&mut world, h)?;
    player.signal(&mut world, "unlock", Duration::ZERO)?;
    let players = BTreeMap::from([("door".into(), player)]);
    let mut live = Session {
        world,
        behaviours,
        players,
        physics,
        game: vec!["key".to_string()],
    };
    let step = |s: &mut Session<Reward, (), Vec<String>, Physics>| -> Result<()> {
        let dt = Duration::from_millis(100);
        s.players
            .get_mut("door")
            .unwrap()
            .advance(&mut s.world, dt, |_| {})?;
        s.behaviours.step(s.world.graph(), dt, &mut s.game);
        for _ in 0..6 {
            s.physics.step();
        }
        Ok(())
    };
    for _ in 0..4 {
        step(&mut live)?;
    }
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("slot.json");
    let data = live.capture(|p| p.snapshot().map_err(anyhow::Error::msg))?;
    save::publish(
        &path,
        &Checkpoint {
            version: 1,
            game: "gate".into(),
            data,
        },
    )?;
    type Slot = Save<Reward, (), Vec<String>, gw_physics::snapshot::Snapshot>;
    let read = || save::read::<Slot>(&path, "gate", &[], 1 << 20).map_err(anyhow::Error::msg);
    let restore =
        |p, _: &Vec<String>, _: &World| Physics::from_snapshot(p).map_err(anyhow::Error::msg);
    assert!(
        read()?
            .stage(fixture()?.0, &BTreeMap::new(), restore)
            .is_err()
    );
    assert_eq!(live.physics.tick(), 24);
    let mut resumed = read()?.stage(
        fixture()?.0,
        &BTreeMap::from([("door".into(), timeline)]),
        restore,
    )?;
    for _ in 0..20 {
        step(&mut resumed)?;
        step(&mut live)?;
        assert_eq!(resumed.game, live.game);
        assert_eq!(resumed.physics.states(), live.physics.states());
        assert_eq!(iris(&resumed.world), iris(&live.world));
    }
    assert_eq!(resumed.game, ["key", "rune"]);
    Ok(())
}
