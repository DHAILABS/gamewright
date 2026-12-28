use super::*;
use glam::Mat4;
fn play(v: &mut Vfx, fx: &Effect) -> Handle {
    v.play(fx, Vec3::Y, Vec3::ZERO, 237).unwrap()
}

#[test]
fn stable_across_render_rates_and_drains() {
    for fx in [Effect::storm(), Effect::ward(), Effect::ember()] {
        let mut a = Vfx::default();
        let mut b = Vfx::default();
        play(&mut a, &fx);
        play(&mut b, &fx);
        for _ in 0..30 {
            a.advance(1. / 30.);
        }
        for _ in 0..144 {
            b.advance(1. / 144.);
        }
        assert_eq!(a.stats(), b.stats());
        assert_eq!(a.casts[0].particles, b.casts[0].particles);
        assert_eq!(a.stats().dropped, 0);
        for _ in 0..8 {
            a.advance(0.5);
        }
        assert_eq!(a.stats().systems, 0);
    }
}
#[test]
fn single_contact_burst_on_height_field() {
    let fx=Effect::parse(r#"{"layers":[{"offset":[0,1,0],"gravity":-20,"bounce":0.5,"on_hit":1},{"anchor":"contact","burst":4}]}"#).unwrap();
    let mut a = Vfx::default();
    play(&mut a, &fx);
    a.advance_over(0.5, Some(&|_, _| 0.7));
    assert_eq!(a.stats().collisions, 1);
    assert_eq!(a.stats().children, 4);
    assert_eq!(a.casts[0].particles[1].p.y, 0.7);
}
#[test]
fn death_emission_and_safe_cancellation() {
    let fx =
        Effect::parse(r#"{"layers":[{"life":0.1,"on_death":1},{"anchor":"contact","burst":5}]}"#)
            .unwrap();
    let mut a = Vfx::default();
    let first = play(&mut a, &fx);
    a.advance(0.2);
    assert_eq!(a.stats().children, 5);
    a.stop(first, true);
    let second = play(&mut a, &fx);
    assert!(!a.retarget(first, Vec3::ZERO, Vec3::Y));
    a.advance(DT);
    a.stop(second, false);
    a.advance(0.2);
    assert_eq!(a.stats().children, 5);
    assert_eq!(a.stats().alive, 0);
}
#[test]
fn reserve_and_caps() {
    let mut a = Vfx::new(64);
    let fx = Effect::parse(r#"{"layers":[{"burst":500,"detail":true},{"delay":0.1,"burst":4}]}"#)
        .unwrap();
    play(&mut a, &fx);
    a.advance(1.);
    assert_eq!(a.stats().alive, 64);
    assert_eq!(a.stats().dropped, 440);
    assert_eq!(a.stats().skipped_ticks, 60);
    assert_eq!(a.casts[0].particles.last().unwrap().layer, 1);
    for _ in 1..MAX_SYSTEMS {
        play(&mut a, &fx);
    }
    assert!(a.play(&fx, Vec3::X, Vec3::Y, 0).is_none());
    a.advance(0.3);
    assert!(a.stats().alive <= 64);
}
#[test]
fn no_cycles_invalid_values_or_typos() {
    for l in [
        r#"{"on_death":0}"#,
        r#"{"on_hit":8}"#,
        r#"{"life":-1}"#,
        r#"{"szie":2}"#,
        r#"{"anchor":"flight"}"#,
    ] {
        assert!(Effect::parse(&format!(r#"{{"layers":[{l}]}}"#)).is_err());
    }
}
#[test]
fn cull_follow_and_reduce() {
    let mut a = Vfx::default();
    let fx =
        Effect::parse(r#"{"layers":[{"follow":true,"light":1},{"detail":true,"follow":true}]}"#)
            .unwrap();
    let h = play(&mut a, &fx);
    a.advance(DT);
    let count = |a: &Vfx, r| a.instances(Mat4::IDENTITY, Mat4::IDENTITY, r).len();
    assert_eq!(count(&a, false), 2);
    assert_eq!(count(&a, true), 1);
    let mut lights = vec![];
    a.lights(&mut lights, Vec3::ZERO, true);
    assert!(lights.is_empty());
    a.retarget(h, Vec3::ZERO, 100. * Vec3::X);
    a.advance(DT);
    assert_eq!(count(&a, false), 0);
}

#[test]
#[ignore = "CPU stress measurement, includes culling and instance preparation"]
fn crowd() {
    let mut a = Vfx::default();
    let fx = [Effect::storm(), Effect::ward(), Effect::ember()];
    let mut times = Vec::new();
    let mut peak = 0;
    for i in 0..360 {
        if i % 3 == 0 {
            play(&mut a, &fx[i / 3 % 3]);
        }
        let t = std::time::Instant::now();
        a.advance(1. / 60.);
        let count = std::hint::black_box(a.instances(
            Mat4::IDENTITY,
            Mat4::from_scale(Vec3::splat(0.1)),
            false,
        ))
        .len();
        times.push(t.elapsed().as_micros());
        peak = peak.max(count);
        assert!(a.stats().alive <= 8192);
    }
    times.sort();
    eprintln!(
        "p95 {} us, peak visible {peak}, {:?}",
        times[342],
        a.stats()
    );
}

#[test]
fn gpu_blocks_have_separate_budget_and_no_cpu_motes() {
    let effect=Effect::parse(r#"{"fields":[{"duration":2,"blocks":1024,"cycle":1,"drift":[1,2,0],"spread":1,"curl":0.2,"radius":0.02,"color":[1,1,1,1]}]}"#).unwrap();
    let mut a = Vfx::new(0);
    let id = play(&mut a, &effect);
    a.field_budget = 12;
    a.advance(0.2);
    let mut rows = vec![];
    a.fields(Mat4::IDENTITY, &mut rows);
    assert_eq!(a.stats().alive, 0);
    assert_eq!(rows.len(), 12);
    assert_ne!(rows[0], rows[1]);
    a.detail = false;
    rows.clear();
    a.fields(Mat4::IDENTITY, &mut rows);
    assert!(rows.is_empty());
    a.detail = true;
    a.stop(id, false);
    a.advance(DT);
    assert_eq!(a.stats().systems, 0);
}

#[test]
fn presets_are_unique_editable_and_round_trip() -> anyhow::Result<()> {
    assert!(PRESETS.len() >= 100);
    let mut distinct = std::collections::HashSet::new();
    let mut names = std::collections::HashSet::new();
    for p in PRESETS {
        assert!(names.insert(p.name));
        let fx = Effect::preset(p.name)?;
        let expanded = fx.to_json()?;
        assert!(
            distinct.insert(expanded.clone()),
            "duplicate recipe {}",
            p.name
        );
        assert_eq!(Effect::parse(&expanded)?.to_json()?, expanded);
        let mut v = Vfx::default();
        let h = play(&mut v, &fx);
        for _ in 0..(p.preview_time * HZ).round() as u32 {
            v.advance(DT);
        }
        assert_eq!(v.stats().systems, 1, "{}", p.name);
        assert_eq!(v.stats().dropped, 0);
        v.stop(h, false);
        for _ in 0..16 {
            v.advance(0.5);
        }
        assert_eq!(v.stats().systems, 0, "{}", p.name);
    }
    let fx = Effect::preset("scorch")?;
    let variant = fx.tuned(|_, a| a.decals[0].radius = 3.)?;
    assert_ne!(
        variant.parts().1.decals[0].radius,
        fx.parts().1.decals[0].radius
    );
    assert!(fx.tuned(|_, a| a.decals[0].normal = Vec3::ZERO).is_err());
    assert!(
        Effect::eruption()
            .tuned(|_, a| a.debris.as_mut().unwrap().count = 65536)
            .is_err()
    );
    assert!(
        Effect::eruption()
            .tuned(|_, a| a.volumes[0].density = f32::NAN)
            .is_err()
    );
    assert!(Effect::preset("unknown").is_err());
    assert!(Effect::parse(r#"{"layers":[{}],"advanced":{"typo":3}}"#).is_err());
    assert!(Effect::parse(r#"{"layers":[{}],"typo":3}"#).is_err());
    Ok(())
}

#[test]
fn decals_have_separate_budget_and_hold_until_stopped() {
    let mut v = Vfx::new(0);
    let fx = Effect::preset("arrow").unwrap();
    let mut ids = vec![];
    for i in 0..19 {
        ids.push(
            v.play(&fx, Vec3::ZERO, Vec3::X * (i as f32 * 0.01), 1)
                .unwrap(),
        );
    }
    let last = ids[18];
    assert!(!v.orient(last, Vec3::ZERO));
    assert!(v.orient(last, Vec3::Z));
    for _ in 0..32 {
        v.advance(0.5);
    }
    let mut buf = [0.; decal::FLOATS];
    v.decals(&mut buf, Mat4::IDENTITY, &Default::default());
    assert_eq!(buf[0], 16.);
    assert!((buf[4] - 0.18).abs() < 0.001);
    assert_eq!(buf[10], 0.);
    assert_eq!(buf[14], 0.);
    for id in ids {
        v.stop(id, true);
    }
    assert!(!v.orient(last, Vec3::Y));
    assert!(!v.active());
}

#[test]
fn material_decals_validate_and_preserve_legacy_defaults() -> anyhow::Result<()> {
    let old = Effect::preset("scorch")?;
    assert!(!old.to_json()?.contains("material"));
    let mark = Effect::preset("gilt_seal")?;
    for bad in [
        DecalMaterial {
            orm: Some(Vec3::splat(1.1)),
            ..Default::default()
        },
        DecalMaterial {
            orm: Some(Vec3::NAN),
            ..Default::default()
        },
        DecalMaterial {
            emission: Vec3::NEG_Y,
            ..Default::default()
        },
        DecalMaterial {
            emission: Vec3::splat(f32::INFINITY),
            ..Default::default()
        },
        DecalMaterial {
            relief: -0.26,
            ..Default::default()
        },
    ] {
        assert!(mark.tuned(|_, a| a.decals[0].material = bad).is_err());
    }
    assert!(Effect::parse(r#"{"advanced":{"decals":[{"material":{"roughnes":1}}]}}"#).is_err());
    Ok(())
}

#[test]
fn reserved_cues_survive_delayed_bursts_and_release_slots() {
    let mut v = Vfx::new(10);
    v.reserve_cues(2, 4);
    let cloud = Effect::parse(r#"{"layers":[{"burst":20}]}"#).unwrap();
    let cue = Effect::parse(
        r#"{"layers":[{"detail":true,"burst":8},{"delay":0.1,"burst":2,"life":0.2}]}"#,
    )
    .unwrap();
    for _ in 0..MAX_SYSTEMS - 2 {
        play(&mut v, &cloud);
    }
    assert!(v.play(&cloud, Vec3::ZERO, Vec3::ZERO, 3).is_none());
    let cast = |v: &mut Vfx| v.play_cue(&cue, Vec3::ZERO, Vec3::ZERO, 1);
    let first = cast(&mut v).unwrap();
    cast(&mut v).unwrap();
    assert!(cast(&mut v).is_none());
    v.advance(0.2);
    assert_eq!(
        (v.stats().alive, v.stats().cue_drops, v.stats().cue_refusals),
        (10, 0, 1)
    );
    v.stop(first, true);
    cast(&mut v).unwrap();
    v.advance(0.4);
    assert_eq!((v.stats().alive, v.stats().cue_drops), (6, 0));
}

#[test]
fn plane_and_beam_follow_in_reduced_motion() {
    let mut v = Vfx::default();
    let fx=Effect::parse(r#"{"layers":[{"shape":"beam","follow":true},{"shape":"sigil","follow":true},{"shape":"bolt","follow":true}]}"#).unwrap();
    let a = Vec3::new(-0.5, 0., 0.5);
    let b = Vec3::new(0.5, 0., 0.5);
    let h = v.play_cue(&fx, a, Vec3::ZERO, 42).unwrap();
    assert!(v.face(h, Vec3::Z));
    assert!(!v.face(h, Vec3::ZERO));
    assert!(v.aim(h, b));
    assert!(!v.aim(h, Vec3::NAN));
    v.advance(DT);
    let rows = v.instances(Mat4::IDENTITY, Mat4::IDENTITY, true);
    assert_eq!(rows.len(), 2);
    let centre = Vec3::from_slice(&rows[0][0]);
    let axis = Vec3::from_slice(&rows[0][2]);
    assert_eq!((centre + axis, centre - axis), (a, b));
    assert_eq!(rows[0][0][3], 11.);
    assert!(rows[1][1][2].abs() + rows[1][2][2].abs() < 1e-5);
    v.stop(h, true);
    assert!(!v.aim(h, b));
}

#[test]
fn protected_score_admission_is_atomic_and_overflow_is_counted() {
    let mut v = Vfx::new(1);
    v.reserve_cues(MAX_SYSTEMS - 1, 1);
    let mut cue = score::Cue::preset("ember", 0.).unwrap();
    cue.children.push(score::Cue::preset("ward", 0.).unwrap());
    let group = cue.compile(score::Quality::High, 0.).unwrap();
    assert!(group.play(&mut v, Vec3::X, Vec3::Y, 0).is_none());
    assert_eq!(v.stats().systems, 0);
    v.play_cue(
        &Effect::parse(r#"{"layers":[{"burst":3}]}"#).unwrap(),
        Vec3::X,
        Vec3::Y,
        4,
    )
    .unwrap();
    v.advance(DT);
    assert_eq!(v.stats().cue_drops, 2);
}

#[test]
fn ambient_field_lifetime_validation_and_stop() {
    let bad = r#"{"fields":[{"duration":100000,"blocks":1,"cycle":2,"drift":[1,2,0],"spread":1,"curl":0.2,"radius":0.02,"color":[1,1,1,1]}]}"#;
    let why = Effect::parse(bad).unwrap_err().to_string();
    assert!(why.contains("fields[0].duration") && why.contains("120") && why.contains("forever"));
    let json = bad.replace("100000", r#""forever""#);
    let fx = Effect::parse(&json).unwrap();
    let encoded = serde_json::to_string(fx.parts().0).unwrap();
    assert!(encoded.contains("forever"));
    let mut v = Vfx::new(0);
    v.field_budget = 2;
    let id = play(&mut v, &Effect::parse(&encoded).unwrap());
    play(&mut v, &Effect::parse(&bad.replace("100000", "120")).unwrap());
    for _ in 0..(121 * 60) { v.advance(1. / 60.); }
    let mut rows = vec![];
    v.fields(Mat4::IDENTITY, &mut rows);
    assert_eq!(v.stats().systems, 1);
    assert_eq!(rows.len(), 1);
    assert!((0.0..2.).contains(&rows[0][0][3]));
    v.stop(id, false);
    v.advance(0.1);
    assert_eq!(v.stats().systems, 0);
}

#[test]
fn media_light_falls_off_like_a_lamp_and_quarters_it() {
    let lamp = crate::lights::Light::point(Vec3::new(0., 2., 0.), 8., Vec3::splat(10.));
    let air = MediaLight { ambient: Vec3::splat(0.05), lamps: vec![lamp] };
    // One metre below: window (1 - (1/8)^4)^2, inverse square 1 / (1 + 1), a quarter.
    let near = air.at(Vec3::new(0., 1., 0.));
    let window = (1. - (1f32 / 8.).powi(4)).powi(2);
    assert!((near.x - (0.05 + 10. * window / 2. * 0.25)).abs() < 1e-4, "{near}");
    // Past its range only the ambient is left.
    assert_eq!(air.at(Vec3::new(9., 2., 0.)), Vec3::splat(0.05));
    // A spot lights only what is inside its cone.
    let spot = crate::lights::Light::spot(Vec3::new(0., 3., 0.), Vec3::NEG_Y, 8., Vec3::ONE, [0.2, 0.3]);
    let air = MediaLight { ambient: Vec3::ZERO, lamps: vec![spot] };
    assert!(air.at(Vec3::new(0., 1., 0.)).x > 0.);
    assert_eq!(air.at(Vec3::new(3., 3., 0.)), Vec3::ZERO);
}

#[test]
fn volumes_take_the_media_light_but_keep_their_heat() {
    let fx = Effect::preset("ground_fog").unwrap();
    let view = Mat4::look_at_rh(Vec3::new(0., 1.5, 6.), Vec3::ZERO, Vec3::Y);
    let proj = Mat4::perspective_rh(1., 1.6, 0.1, 100.);
    let mut v = Vfx::default();
    play(&mut v, &fx);
    v.advance(1.);
    let own = v.media(view, proj, false).expect("fog volumes in view");
    v.media_light = Some(MediaLight { ambient: Vec3::splat(0.1), lamps: vec![] });
    let lit = v.media(view, proj, false).unwrap();
    let count = own.data[3][1] as usize;
    assert!(count > 0);
    for i in 0..count {
        let (a, b) = (own.data[4 + i * 4 + 2], lit.data[4 + i * 4 + 2]);
        for c in 0..3 {
            assert!((b[c] - a[c] * 0.1).abs() < 1e-5, "{a:?} {b:?}");
        }
        assert_eq!(a[3], b[3], "heat is its own light");
    }
}

#[test]
fn water_ripples_select_nearest_eight_live_impacts_and_expire() {
    let mut impacts: Vec<_> = (1..=10).rev().map(|x| (Vec3::X * x as f32, 59.75)).collect();
    impacts.extend([(Vec3::ZERO, 59.), (Vec3::ZERO, 61.)]);
    let frame = Ripples::nearest(impacts.clone(), Vec3::ZERO, 60.5);
    assert_eq!(frame.data[0][1], 8.);
    for (i, point) in frame.data[1..].iter().enumerate() {
        assert_eq!(point[0], (i + 1) as f32);
        assert_eq!(frame.data[0][0] - point[3], 0.75);
    }
    assert_eq!(Ripples::nearest(impacts.clone(), Vec3::X * 10., 60.5).data[1][0], 10.);
    assert_eq!(Ripples::nearest(impacts.clone(), Vec3::ZERO, 61.25).data[0][1], 1.);
    assert_eq!(Ripples::nearest(impacts, Vec3::ZERO, 62.5).data[0][1], 0.);
}

#[test]
fn shaft_dust_uses_close_range_limits_without_changing_other_fields() -> anyhow::Result<()> {
    let dust = Effect::preset("cave_dust")?;
    let mut vfx = Vfx::default();
    vfx.play_shaft_dust(&dust, Vec3::Y, Vec3::ZERO, 5).unwrap();
    vfx.play(&dust, Vec3::Y, Vec3::ZERO, 5).unwrap();
    vfx.advance(0.2);
    let mut rows = vec![];
    vfx.fields(Mat4::IDENTITY, &mut rows);
    let blocks = dust.parts().0.fields[0].blocks as usize;
    assert_eq!(rows.len(), blocks * 2);
    assert!(rows[0][2][3] < 0.);
    assert_eq!(rows[0][2][3], -rows[blocks][2][3]);

    // Mote positions and optical depth exist only on the GPU. Validate
    // the linked shaders and guard the distance, clip-space and mix limits.
    let wgpu::ShaderSource::Wgsl(scene) = crate::landscape::shader().source else { unreachable!() };
    let lens = concat!(include_str!("../ripples.wgsl"), include_str!("../lens.wgsl"));
    crate::materialx::validate_wgsl(&scene)?;
    crate::materialx::validate_wgsl(lens)?;
    assert!(scene.contains("near_fade=smoothstep(0.3,1.5,distance(p,cam.eye_time.xyz))"));
    assert!(scene.contains("size=min(size,0.0045*max(clip.w,0.)/length(axes[1].xyz))"));
    assert!(lens.contains("select(amount,min(amount,0.6),beam)"));
    Ok(())
}

#[test]
fn only_the_nearest_effects_cast_light() {
    let mut v = Vfx::default();
    let fx = Effect::parse(r#"{"layers":[{"follow":true,"light":1}]}"#).unwrap();
    for x in [9., 1., 5., 3.] {
        v.play(&fx, Vec3::X * x, Vec3::X * x, 1).unwrap();
    }
    v.advance(DT);
    let lit = |v: &Vfx| {
        let mut lights = vec![];
        v.lights(&mut lights, Vec3::ZERO, false);
        lights.iter().map(|l| (l.position.x, l.range)).collect::<Vec<_>>()
    };
    assert_eq!(lit(&v).len(), 4);
    (v.light_budget, v.light_reach) = (2, 3.);
    assert_eq!(lit(&v), [(1., 3.), (3., 3.)]);
}

/// Seen from the side with an identity camera: the picture's plane is X and Y.
fn flying(json: &str) -> (Vfx, Handle) {
    let mut v = Vfx::default();
    let h = v.play_cue(&Effect::parse(json).unwrap(), Vec3::ZERO, Vec3::X * 10., 3).unwrap();
    v.advance(DT);
    (v, h)
}

#[test]
fn a_ball_lies_along_its_flight_and_keeps_a_round_head_from_behind() {
    let json = r#"{"flight":1,"layers":[{"shape":"ball","anchor":"flight","follow":true,"stretch":3,"size":[0.5,0.5,0.5]}]}"#;
    let (mut v, h) = flying(json);
    // Just thrown it is only a head: the tail is no longer than the way behind it.
    let row = v.instances(Mat4::IDENTITY, Mat4::from_scale(Vec3::splat(0.01)), false)[0];
    let young = Vec3::from_slice(&row[2]).length();
    assert!((0.5..0.56).contains(&young), "{young}");
    assert!(v.sample_flight(h, Vec3::X * 10., 0.5));
    v.advance(DT);
    let row = v.instances(Mat4::IDENTITY, Mat4::from_scale(Vec3::splat(0.01)), false)[0];
    let (centre, x, y) = (Vec3::from_slice(&row[0]), Vec3::from_slice(&row[1]), Vec3::from_slice(&row[2]));
    assert_eq!(row[0][3], 12.);
    // Half a metre wide, three widths long, the tail behind.
    assert!((x.length() - 0.5).abs() < 1e-4 && (y - Vec3::NEG_X * 1.5).length() < 1e-3, "{x} {y}");
    let front = (centre - y).x;
    assert!((front - 5.5).abs() < 0.1, "the head is where the flight is: {front}");
    // From behind the length closes up, the head stays as wide.
    // Turned so that the ball stays on the side this flat picture shows.
    let behind = Mat4::from_rotation_y(-std::f32::consts::FRAC_PI_2);
    let row = v.instances(behind, Mat4::from_scale(Vec3::splat(0.01)), false)[0];
    let (x, y) = (Vec3::from_slice(&row[1]).length(), Vec3::from_slice(&row[2]).length());
    assert!((x - 0.5).abs() < 1e-4 && y > 0.5 && y < 1., "{x} {y}");
}

#[test]
fn a_landed_flight_loses_its_head_and_keeps_its_smoke() {
    let (mut v, h) = flying(r#"{"flight":1,"layers":[{"shape":"ball","anchor":"flight","follow":true},
        {"shape":"mist","anchor":"flight","burst":0,"rate":120,"duration":1,"life":0.3}]}"#);
    v.advance(0.1);
    let before = v.stats().alive;
    v.land(h);
    assert_eq!(v.stats().alive, before - 1);
    v.advance(0.1);
    assert!(v.alive(h) && v.stats().alive < before);
    v.advance(0.4);
    assert!(!v.alive(h) && v.stats().alive == 0);
}

#[test]
fn a_thing_to_be_found_keeps_its_size_on_the_picture() {
    let fx = Effect::parse(r#"{"layers":[{"size":[0.02,0.02,0.02],"seen":0.005}]}"#).unwrap();
    let proj = Mat4::perspective_rh(1., 1., 0.1, 500.);
    let width = |far: f32| {
        let mut v = Vfx::default();
        v.play(&fx, Vec3::NEG_Z * far, Vec3::NEG_Z * far, 1);
        v.advance(DT);
        Vec3::from_slice(&v.instances(Mat4::IDENTITY, proj, false)[0][1]).length()
    };
    assert!((width(1.) - 0.02).abs() < 1e-5, "near, its own size");
    let (a, b) = (width(20.), width(40.));
    assert!((b / a - 2.).abs() < 1e-3 && (b - 0.005 * 80. * 0.5_f32.tan()).abs() < 1e-3, "{a} {b}");
}

#[test]
fn an_orbit_spaces_its_burst_evenly_around_the_path() {
    let (v, _) = flying(r#"{"flight":1,"layers":[{"anchor":"flight","follow":true,"burst":3,"orbit":0.2,"spin":9}]}"#);
    let sum: Vec3 = v.casts[0].particles.iter().map(|p| p.p - Vec3::X * p.p.x).sum();
    assert_eq!(v.casts[0].particles.len(), 3);
    assert!(sum.length() < 1e-4, "{sum}");
    let far = Effect::parse(r#"{"layers":[{"orbit":0.2}]}"#);
    assert!(far.is_err(), "nothing circles without being pinned");
}
