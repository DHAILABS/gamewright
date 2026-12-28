use glam::{Vec2, vec2};
use gw_physics::*;
use gw_scene::Rect;

fn block(id: &str, position: [f32; 3], size: [f32; 3]) -> Body {
    Body {
        id: id.into(),
        shape: Shape::Box { size },
        position,
        mode: Mode::Fixed,
        layers: Default::default(),
        roll_deg: 0.,
        yaw_deg: 0.,
        velocity: [0.; 3],
        restitution: 0.,
        sensor: false,
        continuous: false,
    }
}
fn floor() -> Body {
    block("floor", [0., -0.1, 0.], [20., 0.2, 20.])
}

#[test]
fn immediate_queries_skip_sensors_and_removed_bodies() {
    let mut world = World::default();
    let mut trigger = block("trigger", [0.; 3], [1.; 3]);
    trigger.sensor = true;
    world.insert(&trigger).unwrap();
    let wall = block("wall", [2., 0., 0.], [1.; 3]);
    world.insert(&wall).unwrap();
    assert!(world.insert(&wall).is_err());
    let cast = |w: &mut World| w.sweep([-2., 0., 0.], [6., 0., 0.], 0.1);
    assert_eq!(cast(&mut world).unwrap().id, "wall");
    assert!(world.remove("wall"));
    assert!(cast(&mut world).is_none());
    world.insert(&wall).unwrap();
    assert_eq!(cast(&mut world).unwrap().id, "wall");
    assert_eq!(world.tick(), 0);
}

#[test]
fn planar_contact_comparison() {
    let mut wall = block("wall", [0.; 3], [3., 2., 0.6]);
    for yaw in [0f32, 17., 45., 72., 90., 137., -35.] {
        wall.yaw_deg = yaw;
        let mut w = World::default();
        w.insert(&wall).unwrap();
        let rect = Rect {
            center: Vec2::ZERO,
            axis: Vec2::from_angle(yaw.to_radians()),
            half: vec2(1.5, 0.3),
        };
        for i in -20..=20 {
            let z = i as f32 * 0.1;
            let a = rect.cast_disk(vec2(-4., z), vec2(8., 0.), 0.26);
            let b = w.sweep([-4., 0., z], [8., 0., 0.], 0.26);
            assert_eq!(a.is_some(), b.is_some(), "{yaw} {z}");
            if let (Some(a), Some(b)) = (a, b) {
                assert!(
                    (a.fraction - b.fraction).abs() < 0.0005,
                    "{yaw} {z} {a:?} {b:?}"
                );
                assert!(
                    a.normal.dot(vec2(b.normal[0], b.normal[2])) > 0.995,
                    "{yaw} {z} {a:?} {b:?}"
                );
            }
        }
    }
}

#[test]
fn small_step_then_high_barrier() {
    let mut w = World::default();
    for body in [
        floor(),
        block("step", [2., 0.09, 0.], [2., 0.18, 3.]),
        block("wall", [3.5, 1., 0.], [1., 2., 3.]),
    ] {
        w.insert(&body).unwrap();
    }
    let walker = Walker {
        height: 1.8,
        radius: 0.26,
        step_height: 0.3,
        max_slope_deg: 45.,
        layers: Default::default(),
    };
    let mut feet = [0., 0.005, 0.];
    let mut wall = false;
    for _ in 0..100 {
        let m = w.walk(walker, feet, [0.05, -0.01, 0.]).unwrap();
        wall |= m.contacts.iter().any(|id| id == "wall");
        feet = m.feet;
    }
    assert!(
        wall && (2.70..2.75).contains(&feet[0]) && (0.175..0.20).contains(&feet[1]),
        "{feet:?}"
    );
}

#[test]
fn continuous_drop_and_lift() {
    let mut w = World::default();
    let mut lift = floor();
    lift.mode = Mode::Platform;
    let mut ball = block("ball", [0., 2., 0.], [1.; 3]);
    ball.shape = Shape::Sphere { radius: 0.2 };
    ball.velocity = [0., -240., 0.];
    ball.mode = Mode::Dynamic;
    ball.continuous = true;
    w.insert(&lift).unwrap();
    w.insert(&ball).unwrap();
    for _ in 0..240 {
        w.step();
    }
    let s = w.state("ball").unwrap();
    assert!(s.sleeping && (0.19..0.21).contains(&s.position[1]), "{s:?}");
    for i in 1..=60 {
        w.move_platform("floor", [0., i as f32 / 60. - 0.1, 0.])
            .unwrap();
        w.step();
    }
    let s = w.state("ball").unwrap();
    assert!(
        !s.sleeping && (1.17..1.23).contains(&s.position[1]),
        "{s:?}"
    );
}

#[test]
fn observation_does_not_change_simulation() {
    let run = |observe: bool| {
        let mut world = World::default();
        world.insert(&floor()).unwrap();
        for i in 0..2 {
            let mut body = block(&format!("box{i}"), [0., 2. + i as f32, 0.], [1.; 3]);
            body.mode = Mode::Dynamic;
            world.insert(&body).unwrap();
            if observe {
                assert!(world.sweep([0., 5., 0.], [0., -6., 0.], 0.2).is_some());
                world.pairs();
            }
            for _ in 0..10 {
                world.step();
            }
        }
        for _ in 0..280 {
            world.step();
        }
        (world.state("box0").unwrap(), world.state("box1").unwrap())
    };
    let observed = run(true);
    assert_eq!(observed, run(false));
    assert!((observed.1.position[1] - 1.5).abs() < 0.02);
}

#[test]
fn malformed_shapes_leave_no_partial_body() {
    let mut w = World::default();
    let mut b = block("bad", [0.; 3], [1.; 3]);
    for shape in [
        Shape::Box { size: [1., 0., 1.] },
        Shape::Capsule {
            height: 1.,
            radius: 0.6,
        },
        Shape::Sphere { radius: f32::NAN },
    ] {
        b.shape = shape;
        assert!(w.insert(&b).is_err());
    }
    assert!(w.states().is_empty());
}

#[test]
fn filters_must_agree_for_sweeps_and_simulation() {
    let mut w = World::default();
    let mut ground = floor();
    ground.layers = Layers { member: 1, mask: 2 };
    w.insert(&ground).unwrap();
    for (member, mask, hit) in [(2, 1, true), (2, 4, false), (4, 1, false)] {
        let cast = w.sweep_in([0., 2., 0.], [0., -4., 0.], 0.1, Layers { member, mask });
        assert_eq!(cast.is_some(), hit);
    }
    for (id, x, member) in [("ghost", 0., 4), ("solid", 2., 2)] {
        let mut cube = block(id, [x, 1., 0.], [1.; 3]);
        cube.layers = Layers { member, mask: 1 };
        cube.mode = Mode::Dynamic;
        w.insert(&cube).unwrap();
    }
    for _ in 0..60 {
        w.step();
    }
    assert!(w.state("ghost").unwrap().position[1] < -1.);
    assert!((w.state("solid").unwrap().position[1] - 0.5).abs() < 0.01);
}

#[test]
fn limited_hinge_holds_releases_and_reuses_name() {
    let mut w = World::default();
    let anchor = block("pivot", [0., 2., 0.], [0.2; 3]);
    let mut leaf = block("leaf", [1., 2., 0.], [2., 0.1, 1.]);
    leaf.mode = Mode::Dynamic;
    w.insert(&anchor).unwrap();
    w.insert(&leaf).unwrap();
    let mut h = Hinge {
        id: "joint".into(),
        bodies: [anchor.id.clone(), leaf.id.clone()],
        anchors: [[0.; 3], [-1., 0., 0.]],
        axis: [0.; 3],
        limits_deg: [-30., 30.],
    };
    assert!(w.hinge(&h).is_err());
    h.axis = [0., 0., 1.];
    w.hinge(&h).unwrap();
    assert!(w.hinge(&h).is_err());
    for _ in 0..240 {
        w.step();
    }
    let s = w.state("leaf").unwrap();
    assert!((s.position[1] - 1.5).abs() < 0.015, "{s:?}");
    assert!(w.release_hinge("joint"));
    assert!(!w.release_hinge("joint"));
    for _ in 0..60 {
        w.step();
    }
    assert!(w.state("leaf").unwrap().position[1] < 0.);
    assert!(w.remove("leaf"));
    w.insert(&leaf).unwrap();
    w.hinge(&h).unwrap();
    assert!(w.remove("pivot"));
    assert!(!w.release_hinge("joint"));
}

#[test]
fn climb_only_supported_grade() {
    let climb = |angle: f32| {
        let mut w = World::default();
        let mut ramp = block("ramp", [0., -0.1, 0.], [8., 0.2, 4.]);
        ramp.roll_deg = angle;
        w.insert(&ramp).unwrap();
        let actor = Walker {
            height: 1.8,
            radius: 0.26,
            step_height: 0.,
            max_slope_deg: 42.,
            layers: Default::default(),
        };
        let mut pos = [
            0.,
            (0.1 + actor.radius) * (1. / angle.to_radians().cos() - 1.) + 0.005,
            0.,
        ];
        for _ in 0..40 {
            pos = w.walk(actor, pos, [0.05, -0.01, 0.]).unwrap().feet;
        }
        pos
    };
    let gentle = climb(20.);
    let steep = climb(60.);
    assert!(gentle[0] > 1. && gentle[1] > 0.4, "{gentle:?}");
    assert!(steep[0] < 0.1, "{steep:?}");
}

#[test]
fn event_stream_retains_short_overlaps_and_removal() {
    let mut world = World::default();
    let mut sensor = block("zone", [0.; 3], [2.; 3]);
    sensor.sensor = true;
    world.insert(&sensor).unwrap();
    let mut actor = block("runner", [0.; 3], [0.5; 3]);
    actor.mode = Mode::Dynamic;
    world.insert(&actor).unwrap();
    let mut contacts = Contacts::default();
    let enter = contacts.sample(&mut world);
    assert_eq!(enter.len(), 1);
    assert!(enter[0].entered && enter[0].pair.sensor);
    assert!(contacts.sample(&mut world).is_empty());
    world.step();
    assert!(contacts.sample(&mut world).is_empty());
    world
        .apply(&Action::Remove {
            id: "runner".into(),
        })
        .unwrap();
    let exit = contacts.sample(&mut world);
    assert_eq!(exit.len(), 1);
    assert!(!exit[0].entered);
    assert_eq!(exit[0].tick, 1);
    assert_eq!(exit[0].pair, enter[0].pair);
    assert!(contacts.sample(&mut world).is_empty());
}

#[test]
fn impulses_wake_only_dynamic_bodies() {
    let mut world = World::default();
    let mut cube = block("cube", [0., 1., 0.], [1.; 3]);
    cube.mode = Mode::Dynamic;
    world.insert(&floor()).unwrap();
    world.insert(&cube).unwrap();
    for _ in 0..300 {
        world.step();
    }
    assert!(world.state("cube").unwrap().sleeping);
    for (name, y) in [("missing", 3.), ("floor", 3.), ("cube", f32::INFINITY)] {
        assert!(
            world
                .apply(&Action::Impulse {
                    id: name.into(),
                    impulse: [0., y, 0.]
                })
                .is_err()
        );
    }
    world
        .apply(&Action::Impulse {
            id: "cube".into(),
            impulse: [0., 4., 0.],
        })
        .unwrap();
    world.step();
    let state = world.state("cube").unwrap();
    assert!(!state.sleeping && state.velocity[1] > 3.);
}

fn tile(x: f32, height: f32) -> Surface {
    Surface::prepare(
        [
            [x, height, 2.],
            [x + 2., height, 2.],
            [x, height, -2.],
            [x + 2., height, -2.],
        ],
        &[0, 1, 3, 3, 2, 0],
        Layers::default(),
    )
    .unwrap()
}
#[test]
fn cross_streamed_seam_and_refresh_underfoot() {
    let mut w = World::default();
    w.set_surface("west", tile(-2., 0.)).unwrap();
    let walker = Walker {
        height: 1.8,
        radius: 0.26,
        step_height: 0.25,
        max_slope_deg: 45.,
        layers: Layers::default(),
    };
    let mut feet = [-1.5, 0.005, 0.];
    for i in 0..60 {
        if i == 12 {
            w.set_surface("east", tile(0., 0.)).unwrap();
        }
        if i == 28 {
            w.set_surface("east", tile(0., 0.)).unwrap();
        }
        if i == 45 {
            assert!(w.remove("west"));
        }
        let step = w.walk(walker, feet, [0.05, -0.015, 0.]).unwrap();
        feet = step.feet;
        assert!(feet[1].abs() < 0.015, "seam at step {i}: {feet:?}");
        w.step();
    }
    assert!(feet[0] > 1.47, "blocked by internal edge: {feet:?}");
    let cast = |w: &mut World| w.sweep([1., 2., 0.], [0., -3., 0.], 0.1).unwrap();
    let before = cast(&mut w);
    assert_eq!(before.id, "east");
    for invalid in [&[0, 1, 5][..], &[0, 1], &[0, 1, 1]] {
        assert!(Surface::prepare([[0.; 3]; 3], invalid, Default::default()).is_err());
        assert_eq!(cast(&mut w).fraction, before.fraction);
    }
    w.set_surface("east", tile(0., 0.5)).unwrap();
    assert!((before.fraction - cast(&mut w).fraction - 0.5 / 3.).abs() < 0.001);
    w.insert(&floor()).unwrap();
    assert!(w.set_surface("floor", tile(-2., 0.)).is_err());
}

fn passenger() -> Walker {
    Walker {
        height: 1.8,
        radius: 0.26,
        step_height: 0.3,
        max_slope_deg: 45.,
        layers: Layers::default(),
    }
}
fn ferry() -> (World, Character) {
    let mut w = World::default();
    let mut platform = block("ferry", [0., -0.1, 0.], [4., 0.2, 4.]);
    platform.mode = Mode::Platform;
    w.insert(&platform).unwrap();
    let actor = Character::new(&mut w, passenger(), [0., 0.005, 0.]).unwrap();
    (w, actor)
}
#[test]
fn platform_tracks_translations_and_respects_walls() {
    for dir in [[1., 0., 0.], [0., 1., 0.], [0., -1., 0.], [1., 0.5, -1.]] {
        let (mut w, mut actor) = ferry();
        for i in 1..=60 {
            let mut to = dir.map(|v| v * i as f32 / 60.);
            to[1] -= 0.1;
            w.move_platform("ferry", to).unwrap();
            w.step();
            let f = actor.advance(&mut w, [0., 0.], 0.).unwrap();
            assert_eq!(f.platform.as_deref(), Some("ferry"));
            assert!(f.movement.grounded && !f.movement.sliding);
            to[1] += 0.105;
            for (actual, want) in f.movement.feet.into_iter().zip(to) {
                assert!((actual - want).abs() < 0.002, "{i} {f:?}");
            }
        }
    }
    let (mut w, mut actor) = ferry();
    w.insert(&block("wall", [1., 1., 0.], [0.2, 2., 4.]))
        .unwrap();
    w.move_platform("ferry", [1., -0.1, 0.]).unwrap();
    w.step();
    let f = actor.advance(&mut w, [0., 0.], 0.).unwrap();
    assert!((0.62..0.65).contains(&f.movement.feet[0]), "{f:?}");
    assert!(f.movement.contacts.iter().any(|v| v == "wall"));
}
#[test]
fn jump_detaches_lands_and_rejects_stale_ticks() {
    let (mut w, mut actor) = ferry();
    assert!(actor.advance(&mut w, [0., 0.], 0.).is_err());
    for i in 1..=60 {
        w.move_platform("ferry", [i as f32 / 60., -0.1, 0.])
            .unwrap();
        w.step();
        assert!(actor.advance(&mut w, [f32::NAN, 0.], 0.).is_err());
        let f = actor
            .advance(&mut w, [0., 0.], if i == 1 || i == 12 { 4. } else { 0. })
            .unwrap();
        if i == 24 {
            assert!(f.platform.is_none());
            assert!((0.83..0.87).contains(&f.movement.feet[1]));
            assert!((f.movement.feet[0] - 1. / 60.).abs() < 0.001);
        }
        if i == 60 {
            assert_eq!(f.platform.as_deref(), Some("ferry"));
            assert!(f.movement.feet[0] > 0.15);
        }
    }
    w.remove("ferry");
    let mut other = floor();
    other.id = "ferry".into();
    other.position = [100., -0.1, 0.];
    other.mode = Mode::Platform;
    w.insert(&other).unwrap();
    w.step();
    let f = actor.advance(&mut w, [0., 0.], 0.).unwrap();
    assert_eq!(f.carried, [0.; 3]);
    assert!(!f.movement.grounded && f.vertical_speed < 0.);
}

#[test]
fn walking_flat_keeps_requested_speed() {
    let mut w = World::default();
    w.insert(&floor()).unwrap();
    let mut actor = Character::new(&mut w, passenger(), [0., 0.005, 0.]).unwrap();
    for i in 1..=120 {
        w.step();
        let f = actor.advance(&mut w, [3., 0.], 0.).unwrap();
        assert!(
            (f.movement.feet[0] - i as f32 * 0.05).abs() < 0.01,
            "{i} {f:?}"
        );
    }
}

#[test]
fn crosses_joined_platform_and_pier_at_speed() {
    let (mut w, mut actor) = ferry();
    w.insert(&block("pier", [4., -0.1, 0.], [4., 0.2, 4.]))
        .unwrap();
    for i in 1..=65 {
        w.step();
        let f = actor.advance(&mut w, [3., 0.], 0.).unwrap();
        assert!(
            (f.movement.feet[0] - i as f32 * 0.05).abs() < 0.01,
            "{i} {f:?}"
        );
    }
}

#[test]
fn character_climbs_stairs_and_cancels_upward_motion_on_ceiling() {
    let mut w = World::default();
    for b in [
        floor(),
        block("step", [2., 0.09, 0.], [2., 0.18, 4.]),
        block("ceiling", [2., 2.4, 0.], [2., 0.2, 4.]),
    ] {
        w.insert(&b).unwrap();
    }
    let mut actor = Character::new(&mut w, passenger(), [0., 0.005, 0.]).unwrap();
    for _ in 0..40 {
        w.step();
        actor.advance(&mut w, [3., 0.], 0.).unwrap();
    }
    let mut touched = false;
    for tick in 0..60 {
        w.step();
        let f = actor
            .advance(&mut w, [0., 0.], if tick == 0 { 5. } else { 0. })
            .unwrap();
        assert!((0.17..0.51).contains(&f.movement.feet[1]), "{f:?}");
        if f.movement.contacts.iter().any(|v| v == "ceiling") {
            touched = true;
            assert_eq!(f.vertical_speed, 0.);
        }
        if tick == 59 {
            assert!(f.movement.grounded);
        }
    }
    assert!(touched);
}

#[test]
fn turning_support_tracks_local_offset_and_detaches_on_jump() {
    let (mut w, _) = ferry();
    let mut actor = Character::new(&mut w, passenger(), [1., 0.005, 0.]).unwrap();
    for tick in 1..=360 {
        let advance = tick as f32 / 120.;
        w.turn_platform("ferry", 1.).unwrap();
        w.move_platform("ferry", [advance, -0.1, 0.]).unwrap();
        w.step();
        let f = actor.advance(&mut w, [0.; 2], 0.).unwrap();
        let [x, _, z] = f.movement.feet;
        let expected = Vec2::from_angle((tick as f32).to_radians());
        assert!(
            vec2(x - advance, z).distance(expected) < 0.001,
            "{tick} {f:?}"
        );
        assert_eq!(f.platform.as_deref(), Some("ferry"));
        assert!(!f.carry_blocked && f.penetrating.is_empty());
    }
    w.turn_platform("ferry", 90.).unwrap();
    w.step();
    let jump = actor.advance(&mut w, [0.; 2], 4.).unwrap();
    assert!(jump.platform.is_none());
    assert!((jump.movement.feet[2] - 1.).abs() < 0.001);
    w.turn_platform("ferry", 90.).unwrap();
    w.step();
    let air = actor.advance(&mut w, [0.; 2], 0.).unwrap();
    assert_eq!(air.carried, [0.; 3]);
    assert_eq!(air.movement.feet[2], jump.movement.feet[2]);
}
#[test]
fn turning_platform_checks_the_arc_instead_of_the_chord() {
    let (mut w, _) = ferry();
    let mut actor = Character::new(&mut w, passenger(), [1.5, 0.005, 0.]).unwrap();
    w.insert(&block("post", [1.06, 1., 1.06], [0.08, 2., 0.08]))
        .unwrap();
    w.turn_platform("ferry", 90.).unwrap();
    w.step();
    let f = actor.advance(&mut w, [0.; 2], 0.).unwrap();
    assert!(f.movement.contacts.iter().any(|id| id == "post"), "{f:?}");
    assert!(f.carry_blocked && f.penetrating.is_empty(), "{f:?}");
}
#[test]
fn lift_reports_blocked_passenger_and_clears_on_return() {
    let (mut w, mut actor) = ferry();
    w.insert(&block("ceiling", [0., 2.1, 0.], [3., 0.2, 3.]))
        .unwrap();
    let mut sensor = block("trigger", [0., 1., 0.], [3.; 3]);
    sensor.sensor = true;
    w.insert(&sensor).unwrap();
    for degrees in [180., -180., f32::NAN] {
        assert!(w.turn_platform("ferry", degrees).is_err());
    }
    assert!(w.turn_platform("ceiling", 1.).is_err());
    w.move_platform("ferry", [0., 0.25, 0.]).unwrap();
    w.step();
    let f = actor.advance(&mut w, [0.; 2], 0.).unwrap();
    assert!(f.carry_blocked && f.movement.feet[1] < 0.201, "{f:?}");
    assert_eq!(f.penetrating, ["ferry"]);
    assert!(!f.movement.grounded && f.platform.is_none());
    w.move_platform("ferry", [0., -0.1, 0.]).unwrap();
    w.step();
    let f = actor.advance(&mut w, [0.; 2], 0.).unwrap();
    assert!(f.penetrating.is_empty(), "{f:?}");
    assert!(f.movement.feet[1] > 0.);
    for _ in 0..18 {
        w.step();
        let f = actor.advance(&mut w, [0.; 2], 0.).unwrap();
        assert!(
            f.penetrating.is_empty() && f.movement.feet[1] >= 0.,
            "{f:?}"
        );
        if f.movement.grounded {
            assert_eq!(f.platform.as_deref(), Some("ferry"));
            return;
        }
    }
    panic!("did not regain support");
}

#[test]
fn protected_turn_aborts_the_whole_pose_then_retries_after_clearance() {
    let (mut w, mut center) = ferry();
    let mut outer = Character::new(&mut w, passenger(), [1.5, 0.005, 0.]).unwrap();
    w.insert(&block("post", [1.10, 1., 1.06], [0.08, 2., 0.08]))
        .unwrap();
    for blocked in [true, false] {
        w.turn_platform("ferry", 90.).unwrap();
        w.move_platform("ferry", [0.08, -0.1, 0.]).unwrap();
        let result = w
            .protect_passengers("ferry", [("center", &center), ("outer", &outer)])
            .unwrap();
        if blocked {
            assert_eq!(
                result,
                Some(BlockedPassenger {
                    passenger: "outer".into(),
                    contacts: vec!["post".into()]
                })
            );
        } else {
            assert_eq!(result, None);
        }
        w.step();
        let f = outer.advance(&mut w, [0.; 2], 0.).unwrap();
        center.advance(&mut w, [0.; 2], 0.).unwrap();
        assert!(!f.carry_blocked && f.penetrating.is_empty());
        if blocked {
            assert_eq!(f.carried, [0.; 3]);
            assert_eq!(w.state("ferry").unwrap().position, [0., -0.1, 0.]);
            w.remove("post");
        } else {
            let [x, _, z] = f.movement.feet;
            assert!(vec2(x, z).distance(vec2(0.08, 1.5)) < 0.001);
        }
    }
}

#[test]
fn velocity_motor_turns_and_consumes_local_root_once() {
    let mut w = World::default();
    w.insert(&floor()).unwrap();
    let mut c = Character::new(&mut w, passenger(), [0., 0.005, 0.]).unwrap();
    let mut motor = Motor::default();
    w.step();
    motor
        .drive(&mut c, &mut w, Vec2::Y * 3., 6., 3., None, 0.)
        .unwrap();
    assert!((motor.yaw - 0.05).abs() < 0.001);
    assert!((motor.velocity.y - 0.1).abs() < 0.002);
    let old = motor;
    assert!(
        motor
            .drive(&mut c, &mut w, Vec2::Y, 6., 3., None, 0.)
            .is_err()
    );
    assert_eq!(old.yaw, motor.yaw);
    w.step();
    let step = motor
        .drive(
            &mut c,
            &mut w,
            Vec2::Y * 3.,
            6.,
            100.,
            Some(Vec2::X * 0.04),
            3.,
        )
        .unwrap();
    assert!(step.vertical_speed > 0.);
    assert!(motor.velocity.x.abs() < 0.001);
    assert!((motor.velocity.y - 2.4).abs() < 0.001);
}

#[test]
fn joint_limits_release_and_restore() {
    for kind in [
        Constraint::Ball {
            limits_deg: Some([[-25., 25.]; 3]),
        },
        Constraint::Slider {
            axis: [0., 1., 0.],
            limits: [-0.42, 0.42],
        },
        Constraint::Spring {
            length: 0.55,
            stiffness: 120.,
            damping: 12.,
        },
    ] {
        let mut w = World::default();
        w.insert(&block("post", [0., 3., 0.], [0.1; 3])).unwrap();
        let mut weight = block("bob", [0., 3., 0.], [0.35; 3]);
        weight.mode = Mode::Dynamic;
        weight.velocity = [0.1, -0.5, 0.];
        if matches!(kind, Constraint::Spring { .. }) {
            weight.position[1] = 2.2
        }
        w.insert(&weight).unwrap();
        let j = Joint {
            id: "pivot".into(),
            bodies: ["post".into(), "bob".into()],
            anchors: [[0.; 3]; 2],
            kind,
        };
        for bad in [
            Constraint::Ball {
                limits_deg: Some([[10., -10.]; 3]),
            },
            Constraint::Spring {
                length: 0.,
                stiffness: 0.,
                damping: -1.,
            },
            Constraint::Slider {
                axis: [0.; 3],
                limits: [0., 1.],
            },
        ] {
            assert!(
                w.joint(&Joint {
                    kind: bad,
                    ..j.clone()
                })
                .is_err()
            )
        }
        w.joint(&j).unwrap();
        assert!(w.joint(&j).is_err());
        for _ in 0..120 {
            w.step()
        }
        let gap = 3. - w.state("bob").unwrap().position[1];
        let expected = match kind {
            Constraint::Ball { .. } => 0.,
            Constraint::Slider { .. } => 0.42,
            _ => 0.55,
        };
        assert!((gap - expected).abs() < 0.06, "{kind:?} {gap}");
        #[cfg(feature = "snapshot")]
        {
            let mut restored = World::from_snapshot(w.snapshot().unwrap()).unwrap();
            for _ in 0..20 {
                w.step();
                restored.step()
            }
            assert_eq!(w.states(), restored.states());
            assert!(restored.release_joint("pivot"));
        }
        assert!(w.release_joint("pivot"));
        w.joint(&j).unwrap();
        assert!(w.remove("bob"));
        assert!(!w.release_joint("pivot"));
    }
}

#[test]
fn feet_probe_independent_steps_and_buffer_one_jump() {
    let (mut w, mut actor) = ferry();
    w.insert(&block("step", [0.55, 0.09, 0.], [0.4, 0.18, 1.]))
        .unwrap();
    let feet = actor.foot_contacts(&mut w, [[-0.5, 0.], [0.5, 0.]]);
    assert_eq!(feet[0].as_ref().unwrap().body, "ferry");
    assert!((feet[1].as_ref().unwrap().point[1] - 0.18).abs() < 0.001);
    let mut jump = JumpBuffer::default();
    let mut starts = 0;
    let mut falling = false;
    for i in 0..130 {
        let old = actor.feet()[1];
        w.step();
        let press = i == 0 || i == 10 || (starts == 1 && falling && old < 0.13);
        let f = jump
            .advance(&mut actor, &mut w, [0.; 2], press, 3.)
            .unwrap();
        if f.vertical_speed >= 3. {
            starts += 1;
            assert!(actor.foot_contacts(&mut w, [[0.; 2]])[0].is_none());
        }
        falling = f.vertical_speed < 0.;
    }
    assert_eq!(starts, 2);
    assert!(actor.grounded());
}
