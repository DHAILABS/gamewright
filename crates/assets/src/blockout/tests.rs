use super::*;
use glam::{Vec3, Vec3Swizzles};
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn example(steps: serde_json::Value) -> Plan {
    serde_json::from_value(
        json!({"version":1,"unit":1.0,"palette":{"a":[1,0,0],"b":[0,0,1]},"steps":steps}),
    )
    .unwrap()
}

#[test]
fn adjoining_solids_merge_across_paint_for_collision_only() -> Result<(), String> {
    let mut plan = example(json!([
        {"op":"add","min":[-2,-1,0],"max":[0,3,5],"paint":"a"},
        {"op":"add","min":[0,-1,0],"max":[4,3,5],"paint":"b"}
    ]));
    plan.unit = 0.1;
    let level = plan.build()?;
    assert_eq!(
        (level.cells, level.solids.len(), level.mesh.len()),
        (120, 1, 60)
    );
    assert_eq!(level.solids[0].min, [-0.2, -0.1, 0.]);
    assert_eq!(level.solids[0].max, [0.4, 0.3, 0.5]);
    let glb = level.glb()?;
    assert_eq!(glb, plan.build()?.glb()?);
    // The GLB carries everything but the views' paint index.
    let back = Level::from_glb(&glb)?;
    assert!(back.paint.is_empty());
    assert_eq!(
        Level {
            paint: level.paint.clone(),
            ..back
        },
        level
    );
    let mut invalid = glb.clone();
    let label = br#""version":1"#;
    let pos = invalid
        .windows(label.len())
        .position(|w| w == label)
        .unwrap();
    invalid[pos + label.len() - 1] = b'2';
    assert!(Level::from_glb(&invalid).is_err());
    let painted = crate::rigid::import_painted(&glb)?;
    assert_eq!(painted.mesh, level.mesh);
    assert_eq!(painted.uv, level.uv);
    let doc = gltf::Gltf::from_slice(&glb).unwrap();
    let meta: serde_json::Value =
        serde_json::from_str(doc.document.as_json().extras.as_ref().unwrap().get()).unwrap();
    assert_eq!(meta["gamewright"], level.metadata());
    Ok(())
}

#[test]
fn nested_tiles_rotate_about_corners_and_preserve_openings() -> Result<(), String> {
    let mut p = example(
        json!([{"op":"grid","at":[0,0,-3],"pitch":[7,4],"rows":["R.R"],
        "legend":{"R":{"part":"arch","turn":1}}}]),
    );
    p.parts = serde_json::from_value(json!({"arch":[
        {"op":"add","min":[-2,0,0],"max":[2,4,1],"paint":"a"},
        {"op":"place","at":[0,0,0],"part":"gap","turn":2}],
        "gap":[{"op":"cut","min":[-1,0,-1],"max":[1,3,0]},
        {"op":"mark","at":[1,1,0],"turn":2,"kind":"bell"}]}))
    .unwrap();
    let level = p.build()?;
    assert_eq!(level.cells, 20);
    assert_eq!(level.markers[0].position, [0., 1., -2.]);
    assert_eq!(level.markers[1].position, [14., 1., -2.]);
    assert_eq!(level.markers[0].turn, 1);
    assert!(
        level
            .solids
            .iter()
            .all(|b| b.min[1] >= 3. || b.max[2] <= -4. || b.min[2] >= -2.)
    );
    Ok(())
}

#[test]
fn surfaces_and_boxes_exactly_cover_boolean_result() -> Result<(), String> {
    // The reference tests the final predicate at cell centres. It never
    // constructs a triangle or replays the builder's box loops.
    for seed in -3..=3 {
        let level = example(json!([
            {"op":"add","min":[-4,-3,-4],"max":[4,5,4],"paint":"a"},
            {"op":"cut","min":[seed,-5,-2],"max":[4,4,1]},
            {"op":"add","min":[-5,0,-1],"max":[2,2,6],"paint":"b"},
            {"op":"keep","min":[-6,-2,-3],"max":[3,8,5]}
        ]))
        .build()?;
        let mut reference = BTreeSet::new();
        for x in -6..3 {
            for y in -2..8 {
                for z in -3..5 {
                    if (x >= -4 && y < 5 && z < 4 && !(x >= seed && y < 4 && (-2..1).contains(&z)))
                        || ((-5..2).contains(&x) && (0..2).contains(&y) && z >= -1)
                    {
                        reference.insert([x, y, z]);
                    }
                }
            }
        }
        let mut actual = BTreeSet::new();
        for b in &level.solids {
            let [l, d, n] = b.min.map(|v| v as i32);
            let [r, u, f] = b.max.map(|v| v as i32);
            for x in l..r {
                for y in d..u {
                    for z in n..f {
                        assert!(actual.insert([x, y, z]));
                    }
                }
            }
        }
        assert_eq!(actual, reference);
        let mut expected = BTreeSet::new();
        for &p in &reference {
            for i in 0..3 {
                for sign in [-1, 1] {
                    let mut q = p;
                    q[i] += sign;
                    if !reference.contains(&q) {
                        expected.insert((p, i, sign));
                    }
                }
            }
        }
        let mut faces = BTreeSet::new();
        for quad in level.mesh.as_chunks::<6>().0 {
            let [a, b, c, d, e, f] = quad.map(|v| Vec3::from_slice(&v));
            assert_eq!((a, c), (d, e));
            let n = (b - a).cross(c - a).normalize();
            assert_eq!(n, (e - d).cross(f - d).normalize());
            let axis = n.to_array().iter().position(|v| v.abs() > 0.5).unwrap();
            let sign = n[axis] as i32;
            let lo = a.min(c) - n.max(Vec3::ZERO);
            let hi = a.max(c) + (-n).max(Vec3::ZERO);
            for x in lo.x as i32..hi.x as i32 {
                for y in lo.y as i32..hi.y as i32 {
                    for z in lo.z as i32..hi.z as i32 {
                        assert!(faces.insert(([x, y, z], axis, sign)));
                    }
                }
            }
        }
        assert_eq!(faces, expected);
    }
    Ok(())
}

#[test]
fn reject_bad_parts_and_bound_expansion() {
    for bad in [
        json!({"op":"place","at":[0,0,0],"part":"loop"}),
        json!({"op":"place","at":[0,0,0],"part":"missing"}),
        json!({"op":"add","min":[1,0,0],"max":[0,1,1],"paint":"a"}),
        json!({"op":"add","min":[0,0,0],"max":[1,1,1],"paint":"z"}),
        json!({"op":"cut","min":[-1000000,-1000000,-1000000],"max":[1000000,1000000,1000000]}),
        json!({"op":"grid","at":[0,0,0],"pitch":[1,1],"rows":["..","."],"legend":{}}),
        json!({"op":"grid","at":[0,0,0],"pitch":[1,1],"rows":["X"],"legend":{}}),
        json!({"op":"mark","kind":"x","at":[0,0,0],"turn":9}),
        json!({"op":"mark","kind":"x","at":[i32::MIN,0,0]}),
    ] {
        let mut p = example(json!([{"op":"add","min":[0,0,0],"max":[1,1,1],"paint":"a"},bad]));
        p.parts.insert("loop".into(), vec![p.steps[1].clone()]);
        assert!(p.build().unwrap_err().starts_with("step 1:"));
    }
}

#[test]
fn model_markers_name_a_model_and_turn_freely() -> Result<(), String> {
    let p: Plan = serde_json::from_value(json!({
        "version": 1, "unit": 0.5, "palette": {"a": [1, 0, 0]},
        "models": {"wheel": {"path": "models/wheel.glb"}, "moss": {"path": "moss.glb", "solid": false}},
        "parts": {"room": [
            {"op":"add","min":[0,0,0],"max":[8,1,8],"paint":"a"},
            {"op":"mark","kind":"model:wheel","at":[2,1,2],"yaw":30},
            {"op":"mark","kind":"model:moss","at":[4,1,4],"turn":1,"yaw":-100}
        ]},
        "steps": [{"op":"place","part":"room","at":[0,0,0],"turn":1}]
    }))
    .unwrap();
    let level = p.build()?;
    let wheel = &level.markers[0];
    assert_eq!(
        (wheel.model(), wheel.turn, wheel.yaw),
        (Some("wheel"), 1, 30.)
    );
    assert!((wheel.angle() - 120f32.to_radians()).abs() < 1e-5);
    // Degrees are kept in 0..360, and quarter turns add up through parts.
    assert_eq!((level.markers[1].turn, level.markers[1].yaw), (2, 260.));
    assert!(p.models["wheel"].solid && !p.models["moss"].solid);
    // Both survive the GLB the game loads.
    let back = Level::from_glb(&level.glb()?)?;
    assert_eq!(back.markers, level.markers);
    // A model id the plan does not list fails, naming the part.
    let mut bad = p.clone();
    bad.models.remove("moss");
    let e = bad.build().unwrap_err();
    assert!(e.contains("part room") && e.contains("\"moss\""), "{e}");
    // Files are checked beside the plan.
    let dir = std::env::temp_dir().join(format!("gw-models-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("models")).unwrap();
    std::fs::write(dir.join("models/wheel.glb"), b"glTF").unwrap();
    let e = p.model_files(&dir).unwrap_err();
    assert!(e.starts_with("model moss: no file at"), "{e}");
    std::fs::write(dir.join("moss.glb"), b"glTF").unwrap();
    assert_eq!(p.model_files(&dir)?.len(), 2);
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn surfaces_name_palette_entries_and_triangles_keep_their_paint() -> Result<(), String> {
    let mut p = example(json!([
        {"op":"add","min":[0,0,0],"max":[2,1,1],"paint":"b"},
        {"op":"add","min":[0,0,0],"max":[1,1,1],"paint":"a"}
    ]));
    let level = p.build()?;
    assert_eq!(level.paint.len(), level.mesh.len() / 3);
    // Palette slots follow name order: "a" is 0, "b" is 1, and each
    // triangle's paint matches its colour.
    for (i, &slot) in level.paint.iter().enumerate() {
        let colour = &level.mesh[i * 3][3..6];
        assert_eq!(
            colour,
            if slot == 0 {
                [1., 0., 0.]
            } else {
                [0., 0., 1.]
            }
        );
    }
    assert!(level.paint.contains(&0) && level.paint.contains(&1));
    p.surfaces = serde_json::from_value(json!({"a": {"albedo": "a.png", "size": 0.5}})).unwrap();
    assert_eq!(p.surfaces["a"].normal, None);
    assert_eq!(p.surfaces["a"].projection, Projection::Uv);
    let plain = p.build()?;
    // Laying images by world position is the views' business: the level
    // does not change, and the default is not written back.
    p.surfaces = serde_json::from_value(
        json!({"a": {"albedo": "a.png", "size": 0.5, "projection": "world"}}),
    )
    .unwrap();
    assert_eq!(p.surfaces["a"].projection, Projection::World);
    assert_eq!(p.build()?.glb()?, plain.glb()?);
    let written = serde_json::to_value(&p.surfaces["a"]).unwrap();
    assert_eq!(written["projection"], "world");
    assert!(
        serde_json::from_value::<Surface>(json!({"albedo": "a.png", "projection": "sky"})).is_err()
    );
    p.surfaces = serde_json::from_value(json!({"a": {"albedo": "a.png", "size": 0.5}})).unwrap();
    assert!(
        serde_json::to_value(&p.surfaces["a"])
            .unwrap()
            .get("projection")
            .is_none()
    );
    // A broken repeat is the views' business too, and reads back as written.
    p.surfaces = serde_json::from_value(json!({
        "a": {"albedo": "a.png", "size": 0.5,
              "vary": {"tiles": "course", "courses": 6, "step": 0.25, "phase": 0.1, "tint": 0.2}},
        "b": {"albedo": "b.png", "vary": {"tiles": "shift", "angle": 10, "damp": 0.3, "scale": 4}}
    }))
    .unwrap();
    let course = p.surfaces["a"].vary.clone().unwrap();
    assert_eq!(
        (
            course.tiles,
            course.courses,
            course.step,
            course.phase,
            course.scale
        ),
        (Some(Tiles::Course), 6, 0.25, Some(0.1), 8.)
    );
    let shift = p.surfaces["b"].vary.clone().unwrap();
    assert_eq!(
        (shift.tiles, shift.angle, shift.courses, shift.damp),
        (Some(Tiles::Shift), 10., 1, 0.3)
    );
    assert_eq!(p.build()?.glb()?, plain.glb()?);
    let written = serde_json::to_value(&p.surfaces["b"]).unwrap();
    assert_eq!(
        written["vary"],
        json!({"tiles": "shift", "angle": 10.0, "scale": 4.0, "damp": 0.30000001192092896})
    );
    assert!(
        serde_json::from_value::<Surface>(json!({"albedo": "a.png", "vary": {"tiles": "turn"}}))
            .is_err()
    );
    assert!(
        serde_json::from_value::<Surface>(json!({"albedo": "a.png", "vary": {"wobble": 1}}))
            .is_err()
    );
    // Coats are the views' business as well. A surface only a layer takes
    // pictures from needs no palette entry.
    p.surfaces = serde_json::from_value(json!({
        "a": {"albedo": "a.png", "layers": [
            {"tint": [0.2, 0.17, 0.14], "damp": 0.6, "foot": 1, "noise": 0.4},
            {"surface": "slime", "top": 1.5, "up": 0.5}
        ]},
        "slime": {"albedo": "slime.png", "size": 1.5}
    }))
    .unwrap();
    assert_eq!(p.build()?.glb()?, plain.glb()?);
    assert_eq!(
        p.surfaces["a"].layers[1].coat().unwrap().surface.as_deref(),
        Some("slime")
    );
    let written = serde_json::to_value(&p.surfaces["a"]).unwrap();
    assert_eq!(
        written["layers"][1],
        json!({"surface": "slime", "top": 1.5, "up": 0.5})
    );
    assert!(
        serde_json::from_value::<Layer>(json!({"tint": [1, 1, 1], "foot": 1, "wet": 1})).is_err()
    );
    for bad in [
        json!({"a": {"albedo": "x.png", "layers": [{"tint": [1, 1, 1]}]}}),
        json!({"a": {"albedo": "x.png", "layers": [{"foot": 1}]}}),
        json!({"a": {"albedo": "x.png", "layers": [{"damp": 1.5, "foot": 1}]}}),
        json!({"a": {"albedo": "x.png", "layers": [{"damp": 1, "foot": -1}]}}),
        json!({"a": {"albedo": "x.png", "layers": [{"damp": 1, "up": 2}]}}),
        json!({"a": {"albedo": "x.png", "layers": [{"tint": [1, -1, 1], "up": 1}]}}),
        json!({"a": {"albedo": "x.png", "layers": [{"surface": "a", "up": 1}]}}),
        json!({"a": {"albedo": "x.png", "layers": [{"surface": "none", "up": 1}]}}),
        json!({"a": {"albedo": "x.png", "layers": [{"damp": 1, "up": 1}, {"damp": 1, "up": 1}, {"damp": 1, "up": 1}]}}),
        json!({"a": {"albedo": "x.png", "layers": [{"surface": "s", "up": 1}, {"surface": "s", "foot": 1}]},
               "s": {"albedo": "s.png"}}),
        json!({"a": {"albedo": "x.png"}, "loose": {"albedo": "l.png"}}),
    ] {
        p.surfaces = serde_json::from_value(bad.clone()).unwrap();
        assert!(p.build().unwrap_err().starts_with("surface"), "{bad}");
    }
    for bad in [
        json!({"zz": {"albedo": "x.png"}}),
        json!({"a": {"albedo": "x.png", "size": 0}}),
        json!({"a": {"albedo": " "}}),
        json!({"a": {"albedo": "x.png", "tint": [1, -1, 1]}}),
        json!({"a": {"albedo": "x.png", "vary": {"courses": 0}}}),
        json!({"a": {"albedo": "x.png", "vary": {"courses": 65}}}),
        json!({"a": {"albedo": "x.png", "vary": {"step": 1.5}}}),
        json!({"a": {"albedo": "x.png", "vary": {"phase": 1}}}),
        json!({"a": {"albedo": "x.png", "vary": {"angle": 190}}}),
        json!({"a": {"albedo": "x.png", "vary": {"scale": 0}}}),
        json!({"a": {"albedo": "x.png", "vary": {"tint": 1.5}}}),
        json!({"a": {"albedo": "x.png", "vary": {"damp": -0.1}}}),
    ] {
        p.surfaces = serde_json::from_value(bad).unwrap();
        assert!(p.build().unwrap_err().starts_with("surface"));
    }
    let dir = std::env::temp_dir().join(format!("gw-surfaces-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    p.surfaces =
        serde_json::from_value(json!({"a": {"albedo": "a.png", "orm": "a_orm.png"}})).unwrap();
    std::fs::write(dir.join("a.png"), b"png").unwrap();
    let e = p.surface_files(&dir).unwrap_err();
    assert!(
        e.starts_with("surface a: no file at") && e.ends_with("a_orm.png"),
        "{e}"
    );
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn water_surface_validates_round_trips_and_leaves_glb_unchanged() -> Result<(), String> {
    let mut p = example(json!([
        {"op":"add","min":[0,0,0],"max":[4,1,4],"paint":"a"}
    ]));
    p.surfaces = serde_json::from_value(json!({"a": {"albedo": "a.png", "size": 2}})).unwrap();
    let plain_glb = p.build()?.glb()?;

    // Empty water block fills defaults and writes back as `{}`.
    p.surfaces =
        serde_json::from_value(json!({"a": {"albedo": "a.png", "size": 2, "water": {}}})).unwrap();
    assert_eq!(p.surfaces["a"].water, Some(Water::default()));
    assert_eq!(p.build()?.glb()?, plain_glb);
    let written = serde_json::to_value(&p.surfaces["a"]).unwrap();
    assert_eq!(written["water"], json!({}));

    // Explicit fields, including negative flow and vary alongside water, round-trip and leave GLB identical.
    p.surfaces = serde_json::from_value(json!({
        "a": {
            "albedo": "a.png",
            "size": 2,
            "vary": {"tiles": "shift", "tint": 0.1},
            "water": {
                "flow": [-0.25, 0.5],
                "colour": [0.02, 0.04, 0.03],
                "clarity": 0.75,
                "ripples": 0.5,
                "foam": 0.6,
                "reflect": 0.7,
                "roughness": 0.1
            }
        }
    }))
    .unwrap();
    let w = p.surfaces["a"].water.clone().unwrap();
    assert_eq!(w.flow, [-0.25, 0.5]);
    assert_eq!(w.colour, [0.02, 0.04, 0.03]);
    assert_eq!(w.clarity, 0.75);
    assert_eq!(w.ripples, 0.5);
    assert_eq!(w.foam, 0.6);
    assert_eq!(w.reflect, 0.7);
    assert_eq!(w.roughness, 0.1);
    assert_eq!(p.build()?.glb()?, plain_glb);
    let written = serde_json::to_value(&p.surfaces["a"]).unwrap();
    let reread: Surface = serde_json::from_value(written.clone()).unwrap();
    assert_eq!(reread, p.surfaces["a"]);
    assert_eq!(written["water"]["flow"], json!([-0.25, 0.5]));
    assert_eq!(written["water"]["clarity"], json!(0.75));
    assert_eq!(written["water"]["ripples"], json!(0.5));

    // Unknown field is refused.
    assert!(
        serde_json::from_value::<Surface>(json!({"albedo": "a.png", "water": {"waves": 1}}))
            .is_err()
    );

    // Water with layers and every out-of-range field fail with `surface "a": water:`.
    for bad in [
        json!({"a": {"albedo": "a.png", "water": {}, "layers": [{"damp": 0.5, "up": 0.5}]}}),
        json!({"a": {"albedo": "a.png", "water": {"flow": [101, 0]}}}),
        json!({"a": {"albedo": "a.png", "water": {"flow": [0, -101]}}}),
        json!({"a": {"albedo": "a.png", "water": {"colour": [-0.1, 0.1, 0.1]}}}),
        json!({"a": {"albedo": "a.png", "water": {"colour": [0.1, 1.2, 0.1]}}}),
        json!({"a": {"albedo": "a.png", "water": {"clarity": 0}}}),
        json!({"a": {"albedo": "a.png", "water": {"clarity": -1}}}),
        json!({"a": {"albedo": "a.png", "water": {"clarity": 101}}}),
        json!({"a": {"albedo": "a.png", "water": {"ripples": -0.1}}}),
        json!({"a": {"albedo": "a.png", "water": {"ripples": 1.1}}}),
        json!({"a": {"albedo": "a.png", "water": {"foam": -0.1}}}),
        json!({"a": {"albedo": "a.png", "water": {"foam": 1.1}}}),
        json!({"a": {"albedo": "a.png", "water": {"reflect": -0.1}}}),
        json!({"a": {"albedo": "a.png", "water": {"reflect": 1.1}}}),
        json!({"a": {"albedo": "a.png", "water": {"roughness": 0.005}}}),
        json!({"a": {"albedo": "a.png", "water": {"roughness": 0.6}}}),
    ] {
        p.surfaces = serde_json::from_value(bad.clone()).unwrap();
        let err = p.build().unwrap_err();
        assert!(
            err.starts_with("surface \"a\": water:"),
            "unexpected error for {bad}: {err}"
        );
    }
    Ok(())
}

#[test]
fn connections_have_their_marks() -> Result<(), String> {
    let mut p = example(json!([
        {"op":"add","min":[0,0,0],"max":[8,1,8],"paint":"a"},
        {"op":"mark","kind":"entry:in","at":[1,1,1]},
        {"op":"mark","kind":"link:V1","at":[2,1,2]},
        {"op":"mark","kind":"link:V1","at":[6,1,6]}
    ]));
    p.connections = serde_json::from_value(json!({
        "in": {"name": "Deep Lake chute", "leads_to": "High Moor", "one_way": true},
        "V1": {"one_way": true, "leads_to": "L01"}
    }))
    .unwrap();
    let level = p.build()?;
    let ways: Vec<_> = level.markers.iter().filter_map(|m| m.way()).collect();
    assert_eq!(
        ways,
        [(Way::Entry, "in"), (Way::Link, "V1"), (Way::Link, "V1")]
    );
    let fails = |connections: serde_json::Value, steps: Option<serde_json::Value>| {
        let mut q = p.clone();
        q.connections = serde_json::from_value(connections).unwrap();
        if let Some(steps) = steps {
            q.steps = serde_json::from_value(steps).unwrap();
        }
        q.build().unwrap_err()
    };
    let e = fails(json!({"in": {}}), None);
    assert!(e.contains("no connection \"V1\""), "{e}");
    let e = fails(json!({"in": {}, "V1": {}, "out": {}}), None);
    assert!(e.contains("connection out: no entry:"), "{e}");
    let e = fails(json!({"in": {}, "V1": {"one_way": true}}), None);
    assert!(e.contains("needs leads_to"), "{e}");
    let one_end = json!([
        {"op":"add","min":[0,0,0],"max":[8,1,8],"paint":"a"},
        {"op":"mark","kind":"link:V1","at":[2,1,2]}
    ]);
    let e = fails(json!({"V1": {}}), Some(one_end));
    assert!(e.contains("a link needs two marks, it has 1"), "{e}");
    let mixed = json!([
        {"op":"add","min":[0,0,0],"max":[8,1,8],"paint":"a"},
        {"op":"mark","kind":"exit:V1","at":[2,1,2]},
        {"op":"mark","kind":"link:V1","at":[3,1,3]}
    ]);
    let e = fails(json!({"V1": {}}), Some(mixed));
    assert!(e.contains("more than one kind"), "{e}");
    Ok(())
}

#[test]
fn a_part_alone_builds_without_the_connections_marked_inside_it() -> Result<(), String> {
    // Two rooms, each holding one end of a link, and an entry in the first.
    let mut p = example(json!([
        {"op":"place","part":"A","at":[0,0,0]},
        {"op":"place","part":"B","at":[20,-10,0]}
    ]));
    p.parts = serde_json::from_value(json!({
        "A": [
            {"op":"add","min":[0,0,0],"max":[8,1,8],"paint":"a"},
            {"op":"mark","kind":"room","at":[4,1,4]},
            {"op":"mark","kind":"entry:in","at":[1,1,1]},
            {"op":"mark","kind":"link:V1","at":[6,1,6]}
        ],
        "B": [
            {"op":"add","min":[0,0,0],"max":[8,1,8],"paint":"b"},
            {"op":"mark","kind":"link:V1","at":[6,1,6]}
        ]
    }))
    .unwrap();
    p.connections = serde_json::from_value(json!({"in": {}, "V1": {}})).unwrap();
    assert_eq!(p.build()?.markers.len(), 4);
    let a = p.alone(&p.steps[0]).build()?;
    assert_eq!(
        a.markers
            .iter()
            .map(|m| m.kind.as_str())
            .collect::<Vec<_>>(),
        ["room"],
        "the room's own marks stay, its connection marks go"
    );
    assert_eq!(p.alone(&p.steps[1]).build()?.solids.len(), 1);
    Ok(())
}

#[test]
fn lights_stand_on_models_and_marks_with_checked_values() -> Result<(), String> {
    let mut p = example(json!([
        {"op":"add","min":[0,0,0],"max":[8,1,8],"paint":"a"},
        {"op":"mark","kind":"model:kiln","at":[2,1,2]},
        {"op":"mark","kind":"light:shaft","at":[6,1,6]},
        {"op":"mark","kind":"light:shaft","at":[7,1,6]}
    ]));
    let plan = |p: &mut Plan, extra: serde_json::Value| {
        let mut v = serde_json::to_value(&*p).unwrap();
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        *p = serde_json::from_value(v).unwrap();
    };
    plan(
        &mut p,
        json!({
            "models": {"kiln": {"path": "kiln.glb", "lights": [
                {"at": [0, 0.95, 2.75], "colour": [0.89, 0.14, 0.01], "strength": 8.1, "reach": 9, "flicker": 0.35}
            ]}},
            "lights": {"shaft": {"colour": [0.27, 0.4, 0.51], "strength": 2.7, "reach": 5.5,
                "shadow": false, "cone": {"toward": [0, -1, 0], "angle": 40}}},
            "ambient": {"colour": [0.016, 0.025, 0.037], "strength": 0.06,
                "fog": {"colour": [0.01, 0.012, 0.015], "density": 0.04}}
        }),
    );
    let level = p.build()?;
    let lit: Vec<_> = level.markers.iter().filter_map(|m| m.light()).collect();
    assert_eq!(lit, ["shaft", "shaft"], "two marks share one light");
    let kiln = &p.models["kiln"].lights[0];
    assert!(
        kiln.shadow && kiln.cone.is_none(),
        "shadows by default, a point"
    );
    // Written back, the defaults stay out.
    let text = serde_json::to_string(&p.models["kiln"]).unwrap();
    assert!(!text.contains("shadow") && !text.contains("cone"), "{text}");
    // A mark with no light, and values that cannot light anything.
    let mut q = p.clone();
    q.lights.clear();
    let e = q.build().unwrap_err();
    assert!(e.contains("no light \"shaft\""), "{e}");
    let fails = |change: &dyn Fn(&mut Plan)| {
        let mut q = p.clone();
        change(&mut q);
        q.build().unwrap_err()
    };
    let e = fails(&|q| q.lights.get_mut("shaft").unwrap().reach = 0.);
    assert!(e.contains("light shaft: reach"), "{e}");
    let e = fails(&|q| q.models.get_mut("kiln").unwrap().lights[0].flicker = 1.5);
    assert!(e.contains("model kiln: light 0: flicker"), "{e}");
    let e = fails(&|q| {
        q.lights
            .get_mut("shaft")
            .unwrap()
            .cone
            .as_mut()
            .unwrap()
            .angle = 180.
    });
    assert!(e.contains("a cone needs"), "{e}");
    let e = fails(&|q| q.ambient.as_mut().unwrap().strength = -1.);
    assert!(e.contains("ambient"), "{e}");
    let e = fails(&|q| q.ambient.as_mut().unwrap().fog.as_mut().unwrap().density = 20.);
    assert!(e.contains("fog needs"), "{e}");
    Ok(())
}

#[test]
fn room_airs_validate_names_values_and_serialisation() -> Result<(), String> {
    let mut p: Plan = serde_json::from_value(json!({
        "version": 1,
        "unit": 0.5,
        "palette": {"a": [0.4, 0.4, 0.4]},
        "parts": {
            "U09": [
                {"op": "add", "min": [0, 0, 0], "max": [8, 1, 8], "paint": "a"},
                {"op": "mark", "kind": "room", "at": [4, 1, 4]}
            ],
            "U10_mark": [
                {"op": "mark", "kind": "room", "at": [4, 1, 4]}
            ],
            "U10": [
                {"op": "add", "min": [0, 0, 0], "max": [8, 1, 8], "paint": "a"},
                {"op": "place", "part": "U10_mark", "at": [0, 0, 0]}
            ],
            "join": [
                {"op": "add", "min": [0, 0, 0], "max": [4, 1, 4], "paint": "a"}
            ]
        },
        "steps": [
            {"op": "place", "part": "U09", "at": [0, 0, 0]},
            {"op": "place", "part": "U10", "at": [12, 0, 0]},
            {"op": "place", "part": "join", "at": [8, 0, 2]}
        ],
        "ambient": {
            "colour": [0.013, 0.022, 0.024],
            "strength": 14,
            "fog": {"colour": [0.009, 0.016, 0.015], "density": 0.04}
        }
    }))
    .unwrap();
    // Without room airs, serialisation omits `rooms`.
    let plain_json = serde_json::to_string(&p.ambient).unwrap();
    assert!(!plain_json.contains("\"rooms\""), "{plain_json}");

    // Two rooms (one with a direct room mark, one via a nested place) validate.
    let entry = RoomAir {
        rooms: vec!["U09".into(), "U10".into()],
        colour: [0.02, 0.03, 0.01],
        strength: 10.,
        fog: Some(Fog {
            colour: [0.01, 0.02, 0.005],
            density: 0.08,
        }),
    };
    p.ambient.as_mut().unwrap().rooms.push(entry.clone());
    p.build()?;
    // Building one part alone still works when the plan has room airs.
    p.alone(&p.steps[0]).build()?;

    let fails = |change: &dyn Fn(&mut Plan)| {
        let mut q = p.clone();
        change(&mut q);
        q.build().unwrap_err()
    };

    // 1. Bad colour, strength or fog names the entry's rooms.
    let e = fails(&|q| q.ambient.as_mut().unwrap().rooms[0].strength = -1.);
    assert!(
        e.starts_with("ambient: rooms U09, U10:") && e.contains("colour and strength"),
        "{e}"
    );
    let e = fails(&|q| {
        q.ambient.as_mut().unwrap().rooms[0]
            .fog
            .as_mut()
            .unwrap()
            .density = 11.
    });
    assert!(
        e.starts_with("ambient: rooms U09, U10:") && e.contains("fog needs"),
        "{e}"
    );

    // 2. Entry with no rooms.
    let e = fails(&|q| q.ambient.as_mut().unwrap().rooms[0].rooms.clear());
    assert!(e.contains("ambient:") && e.contains("room"), "{e}");

    // 3. Name that is not a room of the plan (unknown or a non-room join).
    let e = fails(&|q| {
        q.ambient.as_mut().unwrap().rooms[0]
            .rooms
            .push("U99".into())
    });
    assert_eq!(e, "ambient: no room U99");
    let e = fails(&|q| q.ambient.as_mut().unwrap().rooms[0].rooms = vec!["join".into()]);
    assert_eq!(e, "ambient: no room join");

    // 4. Room named twice in one entry or in two entries.
    let e = fails(&|q| {
        q.ambient.as_mut().unwrap().rooms[0].rooms = vec!["U09".into(), "U09".into()];
    });
    assert_eq!(e, "ambient: room U09 has two airs");
    let e = fails(&|q| {
        q.ambient.as_mut().unwrap().rooms.push(RoomAir {
            rooms: vec!["U09".into()],
            ..entry.clone()
        });
    });
    assert_eq!(e, "ambient: room U09 has two airs");
    Ok(())
}

/// Points round a circle in cells, starting east, counter-clockwise from above.
fn circle(centre: [f64; 2], radius: f64, n: usize) -> Vec<[f64; 2]> {
    (0..n)
        .map(|i| {
            let a = i as f64 / n as f64 * std::f64::consts::TAU;
            [centre[0] + radius * a.cos(), centre[1] - radius * a.sin()]
        })
        .collect()
}

/// Triangles with their corners, normals and lengthwise texture positions.
/// Corners, normals, lengthwise texture positions and paint.
type Triangle = ([Vec3; 3], [Vec3; 3], [f32; 3], u16);
fn triangles(level: &Level) -> Vec<Triangle> {
    (0..level.mesh.len() / 3)
        .map(|t| {
            let v = [0, 1, 2].map(|k| Vec3::from_slice(&level.mesh[t * 3 + k][..3]));
            let n = [0, 1, 2].map(|k| Vec3::from(level.normals[t * 3 + k]));
            let u = [0, 1, 2].map(|k| level.uv[t * 3 + k][0]);
            (v, n, u, level.paint[t])
        })
        .collect()
}
fn area(v: &[Vec3; 3]) -> f32 {
    (v[1] - v[0]).cross(v[2] - v[0]).length() / 2.
}
fn solid_at(level: &Level, p: Vec3) -> bool {
    level
        .solids
        .iter()
        .any(|s| (p.cmpge(s.min.into()) & p.cmplt(s.max.into())).all())
}

#[test]
fn an_outline_cuts_a_round_room_with_smooth_walls_and_collides_with_them() -> Result<(), String> {
    let mut plan = example(json!([
        {"op":"add","min":[-12,0,-12],"max":[12,8,12],"paint":"a"},
        {"op":"cut_outline","outline":circle([0., 0.], 8., 48),"y":[1,7]}
    ]));
    plan.unit = 0.5;
    let level = plan.build()?;
    assert_eq!(level.normals.len(), level.mesh.len());
    let (radius, apothem) = (4., 4. * (std::f32::consts::PI / 48.).cos());
    let inside = |v: &Vec3| v.xz().length() < 5.;
    let (mut floor, mut wall, mut round) = (0., 0., (f32::MAX, f32::MIN));
    for (v, n, u, _) in triangles(&level) {
        let face = (v[1] - v[0]).cross(v[2] - v[0]).normalize();
        if !v.iter().all(inside) {
            continue;
        }
        if face.y > 0.9 && (v[0].y - 0.5).abs() < 1e-4 {
            floor += area(&v);
        }
        if face.y.abs() < 0.1 {
            wall += area(&v);
            for k in 0..3 {
                // Every wall corner is on the circle's polygon, its normal
                // facing the middle: smooth, not faceted.
                let r = v[k].xz().length();
                assert!((apothem - 0.01..=radius + 0.01).contains(&r), "{r}");
                let towards = -v[k].xz().normalize();
                assert!(n[k].xz().dot(towards) > 0.995, "{:?} at {:?}", n[k], v[k]);
                assert!(n[k].y.abs() < 1e-6);
                round = (round.0.min(u[k]), round.1.max(u[k]));
            }
        }
    }
    let sides = 48. * 2. * radius * (std::f32::consts::PI / 48.).sin();
    let polygon = 24. * radius * radius * (std::f32::consts::TAU / 48.).sin();
    assert!((floor - polygon).abs() < 0.01, "floor {floor} of {polygon}");
    assert!(
        (wall - sides * 3.).abs() < 0.02,
        "wall {wall} of {}",
        sides * 3.
    );
    // The texture runs once round the wall, not stretched.
    assert!((round.1 - round.0 - sides).abs() < 0.01, "{round:?}");
    // One walks right up to the curved wall and no further.
    for a in 0..36 {
        let d = Vec3::new((a as f32 * 0.17).cos(), 0., (a as f32 * 0.17).sin());
        let at = |r: f32| d * r + Vec3::Y * 1.75;
        assert!(
            !solid_at(&level, at(apothem - 0.13)),
            "free at {:?}",
            at(apothem - 0.13)
        );
        assert!(
            solid_at(&level, at(radius + 0.13)),
            "solid at {:?}",
            at(radius + 0.13)
        );
    }
    // The same plan always gives the same level.
    assert_eq!(level.glb()?, plan.build()?.glb()?);
    // The GLB carries the smooth normals.
    let back = Level::from_glb(&level.glb()?)?;
    assert_eq!(back.solids, level.solids);
    for (a, b) in back.normals.iter().zip(&level.normals) {
        assert!(Vec3::from(*a).abs_diff_eq(Vec3::from(*b).normalize(), 1e-5));
    }
    // A level of boxes alone stays as it was: flat faces, no normals.
    assert!(
        example(json!([{"op":"add","min":[0,0,0],"max":[2,2,2],"paint":"a"}]))
            .build()?
            .normals
            .is_empty()
    );
    Ok(())
}

#[test]
fn an_outline_in_a_part_moves_and_turns_with_it() -> Result<(), String> {
    let shape = [[1., 1.], [9., 1.], [9., 3.5], [5.25, 5.], [1., 3.5]];
    let mut placed = example(json!([{"op":"place","part":"r","at":[20,0,0],"turn":1}]));
    placed.parts.insert(
        "r".into(),
        serde_json::from_value(json!([
            {"op":"add","min":[0,0,0],"max":[10,4,6],"paint":"a"},
            {"op":"cut_outline","outline":shape,"y":[1,3]}
        ]))
        .unwrap(),
    );
    // A quarter turn takes local X, Z to Z, -X.
    let turned: Vec<[f64; 2]> = shape.iter().map(|&[x, z]| [z + 20., -x]).collect();
    let direct = example(json!([
        {"op":"add","min":[20,0,-10],"max":[26,4,0],"paint":"a"},
        {"op":"cut_outline","outline":turned,"y":[1,3]}
    ]));
    let (a, b) = (placed.build()?, direct.build()?);
    let sorted = |l: &Level| {
        let mut s: Vec<String> = l.solids.iter().map(|c| format!("{c:?}")).collect();
        s.sort();
        s
    };
    assert_eq!(sorted(&a), sorted(&b));
    let total = |l: &Level| triangles(l).iter().map(|t| area(&t.0)).sum::<f32>();
    assert!((total(&a) - total(&b)).abs() < 1e-3);
    assert!(!solid_at(&a, Vec3::new(22.5, 1.5, -5.)), "the room is open");
    Ok(())
}

#[test]
fn an_outline_must_close_round_some_area_without_crossing() {
    let fails = |outline: serde_json::Value, y: [i32; 2]| {
        example(json!([
            {"op":"add","min":[0,0,0],"max":[8,4,8],"paint":"a"},
            {"op":"cut_outline","outline":outline,"y":y}
        ]))
        .build()
        .unwrap_err()
    };
    let e = fails(json!([[1, 1], [6, 6], [6, 1], [1, 6]]), [1, 3]);
    assert!(e.contains("crosses"), "{e}");
    let e = fails(json!([[1, 1], [6, 6]]), [1, 3]);
    assert!(e.contains("3 to 4096"), "{e}");
    let e = fails(json!([[1, 1], [3, 3], [6, 6]]), [1, 3]);
    assert!(e.contains("no area"), "{e}");
    let e = fails(json!([[1, 1], [6, 1], [6, 6]]), [3, 3]);
    assert!(e.contains("lower height"), "{e}");
    let e =
        example(json!([{"op":"add_outline","outline":[[0,0],[1,0],[0,1]],"y":[0,1],"paint":"c"}]))
            .build()
            .unwrap_err();
    assert!(e.contains("unknown paint c"), "{e}");
}

#[test]
fn a_pillar_holes_the_floor_and_paints_meet_without_a_wall() -> Result<(), String> {
    let mut plan = example(json!([
        {"op":"add","min":[0,0,0],"max":[10,6,10],"paint":"a"},
        {"op":"cut","min":[1,1,1],"max":[9,5,9]},
        {"op":"add_outline","outline":circle([5., 5.], 1.2, 8),"y":[1,5],"paint":"b"},
        {"op":"add_outline","outline":[[0, 0], [4.5, 0], [4.5, 1], [0, 1]],"y":[0,6],"paint":"b"}
    ]));
    plan.unit = 0.5;
    let level = plan.build()?;
    let octagon = 4. * 0.6f32 * 0.6 * (std::f32::consts::TAU / 8.).sin();
    let floor: f32 = triangles(&level)
        .iter()
        .filter(|(v, ..)| {
            v.iter().all(|p| {
                (p.y - 0.5).abs() < 1e-4
                    && (0.49..4.51).contains(&p.x)
                    && (0.49..4.51).contains(&p.z)
            })
        })
        .map(|(v, ..)| area(v))
        .sum();
    // Its points round to 2 mm steps.
    assert!((floor - (16. - octagon)).abs() < 5e-3, "floor {floor}");
    // The b strip along the north wall meets a at x 2.25 m with no face there.
    for (v, _, _, paint) in triangles(&level) {
        let face = (v[1] - v[0]).cross(v[2] - v[0]).normalize();
        assert!(
            !(face.x.abs() > 0.9 && v.iter().all(|p| (p.x - 2.25).abs() < 1e-4)),
            "a seam wall of paint {paint} at {v:?}"
        );
    }
    // Inside a cell the strip splits, both paints show on the outer wall.
    let north: Vec<u16> = triangles(&level)
        .iter()
        .filter(|(v, ..)| v.iter().all(|p| p.z.abs() < 1e-4))
        .map(|t| t.3)
        .collect();
    assert!(north.contains(&0) && north.contains(&1), "{north:?}");
    assert!(
        solid_at(&level, Vec3::new(2.5, 1.5, 2.5)),
        "the pillar stands"
    );
    Ok(())
}

#[test]
fn outline_crossing_block_boundaries_meets_without_seams() -> Result<(), String> {
    // A tilted polygon spanning x = 0, x = 8 and z = 0, z = 8 block lines.
    let poly = [[1.3, -2.7], [13.7, 3.1], [11.2, 14.4], [-3.4, 9.8]];
    let mut plan = example(json!([
        {"op": "add", "min": [-6, 0, -6], "max": [18, 4, 18], "paint": "a"},
        {"op": "cut_outline", "outline": poly, "y": [1, 3]}
    ]));
    plan.unit = 0.5;
    let level = plan.build()?;
    // No vertical seam face may appear along the x = 0, 4 m or z = 0, 4 m
    // block boundaries inside the cut cavity.
    for (v, _, _, _) in triangles(&level) {
        let face = (v[1] - v[0]).cross(v[2] - v[0]).normalize();
        if face.y.abs() >= 0.1 {
            continue;
        }
        let on_x_seam = face.x.abs() > 0.9
            && (v.iter().all(|p| p.x.abs() < 1e-4) || v.iter().all(|p| (p.x - 4.).abs() < 1e-4));
        let on_z_seam = face.z.abs() > 0.9
            && (v.iter().all(|p| p.z.abs() < 1e-4) || v.iter().all(|p| (p.z - 4.).abs() < 1e-4));
        assert!(!on_x_seam && !on_z_seam, "block seam wall at {v:?}");
    }
    assert_eq!(level.glb()?, plan.build()?.glb()?);
    Ok(())
}

/// Evaluate the same 1D cubic Hermite (Catmull-Rom for uneven spacing) as
/// `sections` uses for each coordinate.
fn hermite_1d(ys: &[f64], vs: &[f64], h: f64) -> f64 {
    let m = ys.len();
    let tangents: Vec<f64> = (0..m)
        .map(|k| {
            let (a, b) = if k == 0 {
                (0, 1)
            } else if k + 1 == m {
                (m - 2, m - 1)
            } else {
                (k - 1, k + 1)
            };
            (vs[b] - vs[a]) / (ys[b] - ys[a])
        })
        .collect();
    let k = ys.partition_point(|&y| y <= h).saturating_sub(1).min(m - 2);
    let dy = ys[k + 1] - ys[k];
    let t = ((h - ys[k]) / dy).clamp(0., 1.);
    let (t2, t3) = (t * t, t * t * t);
    let (p0, p1) = (vs[k], vs[k + 1]);
    let (v0, v1) = (tangents[k] * dy, tangents[k + 1] * dy);
    p0 * (2. * t3 - 3. * t2 + 1.)
        + v0 * (t3 - 2. * t2 + t)
        + p1 * (-2. * t3 + 3. * t2)
        + v1 * (t3 - t2)
}

#[test]
fn sections_build_a_smooth_dome_without_ledges() -> Result<(), String> {
    let cav_y = [0., 2., 5., 7.];
    let cav_r = [8., 8., 6., 2.];
    let sh_y = [0., 2., 5., 8.];
    let sh_r = [9., 9., 7., 3.];
    let ring = |r: f64| circle([0., 0.], r, 48);
    let mut plan = example(json!([
        {"op": "add_outline", "outline": ring(9.), "y": [-1, 0], "paint": "a"},
        {"op": "add_sections", "paint": "a", "sections": [
            {"y": 0, "outline": ring(9.)},
            {"y": 2, "outline": ring(9.)},
            {"y": 5, "outline": ring(7.)},
            {"y": 8, "outline": ring(3.)}
        ]},
        {"op": "cut_sections", "sections": [
            {"y": 0, "outline": ring(8.)},
            {"y": 2, "outline": ring(8.)},
            {"y": 5, "outline": ring(6.)},
            {"y": 7, "outline": ring(2.)}
        ]},
        {"op": "mark", "kind": "room", "at": [0, 0, 0]}
    ]));
    plan.unit = 0.5;
    let level = plan.build()?;
    let unit = plan.unit;

    // Two builds give identical GLBs.
    assert_eq!(level.glb()?, plan.build()?.glb()?);

    // For every layer 0..7 on +X, 0.9 * middle radius is air and 1.1 * is solid.
    for layer in 0..7 {
        let h_mid = layer as f64 + 0.5;
        let r_mid = hermite_1d(&cav_y, &cav_r, h_mid) as f32;
        let y_m = h_mid as f32 * unit;
        assert!(
            !solid_at(&level, Vec3::new(0.9 * r_mid * unit, y_m, 0.)),
            "layer {layer}: expected air at r = {}",
            0.9 * r_mid
        );
        assert!(
            solid_at(&level, Vec3::new(1.1 * r_mid * unit, y_m, 0.)),
            "layer {layer}: expected solid at r = {}",
            1.1 * r_mid
        );
    }

    let tris = triangles(&level);
    let mut leaning = 0usize;
    for (v, n, _, _) in &tris {
        // Every vertex normal is unit length.
        for nk in n {
            assert!(
                (nk.length() - 1.).abs() < 1e-4,
                "non-unit normal {nk:?} (len {})",
                nk.length()
            );
        }
        let face = (v[1] - v[0]).cross(v[2] - v[0]).normalize();
        let centroid = (v[0] + v[1] + v[2]) / 3.;
        if face.y.abs() > 0.3 && centroid.y > 2.5 && centroid.y < 3.5 {
            leaning += 1;
        }
        // No horizontal triangle at an internal layer boundary strictly between
        // 0 and 3.5 m has its centroid between radius 1.5 and 9.5 cells.
        if face.y.abs() > 0.99 && centroid.y > 0.01 && centroid.y < 3.49 {
            let r_cells = centroid.xz().length() / unit;
            assert!(
                !(1.5..=9.5).contains(&r_cells),
                "ledge triangle at y={} m, r={r_cells} cells: {v:?}",
                centroid.y
            );
        }
        // Skin vertices strictly inside an op's range lie on either surface.
        for vk in v {
            let h = vk.y as f64 / unit as f64;
            if h > 0.01 && h < 7.99 {
                let r_cells = vk.xz().length() as f64 / unit as f64;
                let r_c = hermite_1d(&cav_y, &cav_r, h.clamp(0.5, 6.5));
                let r_s = hermite_1d(&sh_y, &sh_r, h.clamp(0.5, 7.5));
                assert!(
                    (r_cells - r_c).abs() <= 0.05 || (r_cells - r_s).abs() <= 0.05,
                    "vertex {vk:?} (h={h}, r={r_cells}) not near cavity {r_c} or shell {r_s}"
                );
            }
        }
    }
    assert!(
        leaning > 0,
        "expected leaning skin triangles between 2.5 and 3.5 m"
    );
    Ok(())
}

#[test]
fn sections_inset_and_shift_place_solid_and_air_as_expected() -> Result<(), String> {
    let square = [[-10., -10.], [10., -10.], [10., 10.], [-10., 10.]];
    let plan = example(json!([
        {"op": "add", "min": [-15, -1, -15], "max": [18, 8, 15], "paint": "a"},
        {"op": "cut_sections", "outline": square, "sections": [
            {"y": 0, "inset": 0},
            {"y": 4, "inset": 2, "shift": [3, 0]},
            {"y": 6, "inset": 2, "shift": [3, 0]}
        ]}
    ]));
    let level = plan.build()?;
    let ys = [0., 4., 6.];
    // At y=0: [-10, 10] x [-10, 10]; at y=4 and y=6: [-5, 11] x [-8, 8].
    let x_lo = [-10., -5., -5.];
    let x_hi = [10., 11., 11.];
    let z_lo = [-10., -8., -8.];
    let z_hi = [10., 8., 8.];
    let eps = 0.35f32;
    for layer in [0, 3, 5] {
        let h = layer as f64 + 0.5;
        let y = h as f32;
        let x0 = hermite_1d(&ys, &x_lo, h) as f32;
        let x1 = hermite_1d(&ys, &x_hi, h) as f32;
        let z0 = hermite_1d(&ys, &z_lo, h) as f32;
        let z1 = hermite_1d(&ys, &z_hi, h) as f32;
        let xm = (x0 + x1) * 0.5;
        let zm = (z0 + z1) * 0.5;
        for (p, expect_solid) in [
            (Vec3::new(x0 + eps, y, zm), false),
            (Vec3::new(x0 - eps, y, zm), true),
            (Vec3::new(x1 - eps, y, zm), false),
            (Vec3::new(x1 + eps, y, zm), true),
            (Vec3::new(xm, y, z0 + eps), false),
            (Vec3::new(xm, y, z0 - eps), true),
            (Vec3::new(xm, y, z1 - eps), false),
            (Vec3::new(xm, y, z1 + eps), true),
        ] {
            assert_eq!(
                solid_at(&level, p),
                expect_solid,
                "layer {layer} at {p:?}: expected solid={expect_solid}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_doorway_cuts_cleanly_through_an_upright_sections_wall() -> Result<(), String> {
    // +X wall stays fixed at x = 8 from z = -6 to z = 6; the other sides lean in.
    let s0 = [[-8., -6.], [8., -6.], [8., 6.], [-8., 6.]];
    let s1 = [[-6., -4.], [8., -6.], [8., 6.], [-6., 4.]];
    let s2 = [[-4., -3.], [8., -6.], [8., 6.], [-4., 3.]];
    let mut plan = example(json!([
        {"op": "add", "min": [-10, -1, -8], "max": [12, 7, 8], "paint": "a"},
        {"op": "cut_sections", "sections": [
            {"y": 0, "outline": s0},
            {"y": 3, "outline": s1},
            {"y": 6, "outline": s2}
        ]},
        {"op": "cut", "min": [7, 0, -2], "max": [12, 4, 2]}
    ]));
    plan.unit = 0.5;
    let level = plan.build()?;
    let unit = plan.unit;
    // The doorway [7..12] x [0..4] x [-2..2] is air in every layer it spans.
    for y in 0..4 {
        for x in [7.5, 8.5, 10.5] {
            for z in [-1.5, 0.0, 1.5] {
                let p = Vec3::new(x * unit, (y as f32 + 0.5) * unit, z * unit);
                assert!(!solid_at(&level, p), "doorway blocked at {p:?}");
            }
        }
    }
    // No triangle's centroid lies strictly inside the doorway box.
    let lo = Vec3::new(7. * unit, 0., -2. * unit) + Vec3::splat(1e-3);
    let hi = Vec3::new(12. * unit, 4. * unit, 2. * unit) - Vec3::splat(1e-3);
    for (v, ..) in triangles(&level) {
        let c = (v[0] + v[1] + v[2]) / 3.;
        assert!(
            !(c.cmpgt(lo) & c.cmplt(hi)).all(),
            "triangle inside doorway: centroid {c:?}, verts {v:?}"
        );
    }
    Ok(())
}

#[test]
fn sections_reject_invalid_inputs_naming_the_section() {
    let sq = [[0., 0.], [10., 0.], [10., 10.], [0., 10.]];
    let sq_rev = [[0., 0.], [0., 10.], [10., 10.], [10., 0.]];
    let fails = |step: serde_json::Value| {
        example(json!([
            {"op": "add", "min": [-2, 0, -2], "max": [12, 8, 12], "paint": "a"},
            step
        ]))
        .build()
        .unwrap_err()
    };
    // One section.
    let e = fails(json!({"op": "cut_sections", "sections": [{"y": 0, "outline": sq}]}));
    assert!(e.contains("section"), "{e}");
    // Heights not ascending.
    let e = fails(json!({"op": "cut_sections", "sections": [
        {"y": 0, "outline": sq},
        {"y": 3, "outline": sq},
        {"y": 2, "outline": sq}
    ]}));
    assert!(e.contains("section 2"), "{e}");
    // Fractional lowest height.
    let e = fails(json!({"op": "cut_sections", "sections": [
        {"y": 0.5, "outline": sq},
        {"y": 4, "outline": sq}
    ]}));
    assert!(e.contains("section 0"), "{e}");
    // Both outline and inset.
    let e = fails(json!({"op": "cut_sections", "outline": sq, "sections": [
        {"y": 0, "inset": 0},
        {"y": 4, "outline": sq, "inset": 1}
    ]}));
    assert!(e.contains("section 1"), "{e}");
    // Neither outline nor top-level outline.
    let e = fails(json!({"op": "cut_sections", "sections": [
        {"y": 0, "outline": sq},
        {"y": 4, "inset": 1}
    ]}));
    assert!(e.contains("section 1"), "{e}");
    // Inset that makes the outline cross itself.
    let l_shape = [
        [0., 0.],
        [10., 0.],
        [10., 3.],
        [3., 3.],
        [3., 10.],
        [0., 10.],
    ];
    let e = fails(
        json!({"op": "cut_sections", "outline": l_shape, "sections": [
            {"y": 0, "inset": 0},
            {"y": 4, "inset": 2.5}
        ]}),
    );
    assert!(e.contains("section 1"), "{e}");
    // Equal point counts running opposite ways.
    let e = fails(json!({"op": "cut_sections", "sections": [
        {"y": 0, "outline": sq},
        {"y": 4, "outline": sq_rev}
    ]}));
    assert!(e.contains("section 1 runs the other way round"), "{e}");
}

#[test]
fn sections_in_a_part_turn_and_resample_mismatched_counts() -> Result<(), String> {
    let base = [[1., 1.], [9., 1.], [9., 4.], [1., 4.]];
    let mut placed = example(json!([{"op": "place", "part": "r", "at": [20, 0, 0], "turn": 1}]));
    placed.parts.insert(
        "r".into(),
        serde_json::from_value(json!([
            {"op": "add", "min": [0, 0, 0], "max": [10, 5, 6], "paint": "a"},
            {"op": "cut_sections", "outline": base, "sections": [
                {"y": 1, "inset": 0},
                {"y": 4, "inset": 0.5, "shift": [1, 0]}
            ]}
        ]))
        .unwrap(),
    );
    let level = placed.build()?;
    // Turn 1 maps local (x, z) to (z + 20, -x): local [5, 2.5] -> world [22.5, -5].
    assert!(
        !solid_at(&level, Vec3::new(22.5, 1.5, -5.)),
        "open inside turned room"
    );
    // Shifted +1 in local X moves toward -Z after turn 1, so local x=9.5 (world z=-9.5) opens at top.
    assert!(
        !solid_at(&level, Vec3::new(22.5, 3.5, -9.2)),
        "shifted cut at top"
    );
    assert!(
        solid_at(&level, Vec3::new(22.5, 1.5, -9.5)),
        "solid at bottom"
    );

    // Different point counts resample cleanly regardless of winding.
    let mut top = circle([0., 0.], 4., 16);
    top.reverse();
    let resampled = example(json!([
        {"op": "add", "min": [-10, 0, -10], "max": [10, 5, 10], "paint": "a"},
        {"op": "cut_sections", "sections": [
            {"y": 1, "outline": circle([0., 0.], 7., 24)},
            {"y": 4, "outline": top}
        ]}
    ]))
    .build()?;
    assert!(!solid_at(&resampled, Vec3::new(5.5, 1.5, 0.)));
    assert!(solid_at(&resampled, Vec3::new(5.5, 3.5, 0.)));
    assert!(!solid_at(&resampled, Vec3::new(2.5, 3.5, 0.)));
    Ok(())
}

/// Independent uniform bicubic Catmull-Rom evaluator for ground tests.
fn bicubic_rise(heights: &[&[f64]], step: f64, at: [f64; 2], x: f64, z: f64) -> f64 {
    let eval_1d = |vals: &[f64], u: f64| -> f64 {
        let n = vals.len();
        if n <= 1 || u <= 0. {
            return vals[0];
        }
        if u >= (n - 1) as f64 {
            return vals[n - 1];
        }
        let i = (u.floor() as usize).min(n - 2);
        let t = u - i as f64;
        let (t2, t3) = (t * t, t * t * t);
        let p0 = vals[i.saturating_sub(1)];
        let p1 = vals[i];
        let p2 = vals[i + 1];
        let p3 = vals[(i + 2).min(n - 1)];
        0.5 * ((-t + 2. * t2 - t3) * p0
            + (2. - 5. * t2 + 3. * t3) * p1
            + (t + 4. * t2 - 3. * t3) * p2
            + (-t2 + t3) * p3)
    };
    let u = (x - at[0]) / step;
    let v = (z - at[1]) / step;
    let row_vals: Vec<f64> = heights.iter().map(|r| eval_1d(r, u)).collect();
    eval_1d(&row_vals, v)
}

/// Highest collider top over column `(x, z)`'s centre, if any.
fn column_top(level: &Level, unit: f32, x: i32, z: i32) -> Option<f32> {
    let px = (x as f32 + 0.5) * unit;
    let pz = (z as f32 + 0.5) * unit;
    level
        .solids
        .iter()
        .filter(|s| px >= s.min[0] && px < s.max[0] && pz >= s.min[2] && pz < s.max[2])
        .map(|s| s.max[1])
        .max_by(f32::total_cmp)
}

#[test]
fn ground_hump_is_smooth_deterministic_and_walkable() -> Result<(), String> {
    let mut plan = example(json!([
        {
            "op": "add_ground",
            "outline": circle([0., 0.], 10., 48),
            "y": [-2, 0],
            "paint": "a",
            "rise": {
                "step": 5,
                "at": [-5, -5],
                "heights": [
                    [0, 0, 0],
                    [0, 1, 0],
                    [0, 0, 0]
                ]
            }
        }
    ]));
    plan.unit = 0.5;
    let unit = plan.unit;
    let level = plan.build()?;

    // Two builds give identical GLBs.
    let glb = level.glb()?;
    assert_eq!(glb, plan.build()?.glb()?);
    let back = Level::from_glb(&glb)?;
    assert_eq!(back.solids, level.solids);

    // Highest collider top in several columns matches bicubic within 0.011 m.
    let grid: [&[f64]; 3] = [&[0., 0., 0.], &[0., 1., 0.], &[0., 0., 0.]];
    for [x, z] in [[0, 0], [-1, -1], [2, 0], [-3, 1], [6, 0], [-7, 2]] {
        let expected =
            bicubic_rise(&grid, 5., [-5., -5.], x as f64 + 0.5, z as f64 + 0.5) as f32 * unit;
        let got = column_top(&level, unit, x, z).expect("column inside round ground");
        assert!(
            (got - expected).abs() <= 0.011,
            "col ({x}, {z}): got {got}, expected {expected}"
        );
    }

    // No neighbouring columns inside the ground differ by more than 0.3 m.
    let mut tops = BTreeMap::new();
    for x in -11..=11 {
        for z in -11..=11 {
            if let Some(t) = column_top(&level, unit, x, z) {
                tops.insert((x, z), t);
            }
        }
    }
    assert!(tops.len() > 250, "expected round ground columns");
    for (&(x, z), &t) in &tops {
        for nb in [(x + 1, z), (x, z + 1)] {
            if let Some(&nt) = tops.get(&nb) {
                assert!(
                    (nt - t).abs() <= 0.3 + 1e-5,
                    "step ({x},{z})->{nb:?}: {t} vs {nt}"
                );
            }
        }
    }

    // Triangle nearest the middle is higher than ones at the edge, and vertex
    // normals are unit length and tilt on the slope.
    let tris = triangles(&level);
    let mut mid_tri: Option<(f32, f32)> = None;
    let mut edge_tri: Option<(f32, f32)> = None;
    let mut tilted = 0usize;
    for (v, n, _, _) in &tris {
        for nk in n {
            assert!(
                (nk.length() - 1.).abs() < 1e-4,
                "non-unit normal {nk:?} (len {})",
                nk.length()
            );
        }
        let face = (v[1] - v[0]).cross(v[2] - v[0]).normalize();
        if face.y <= 0.5 {
            continue;
        }
        let c = (v[0] + v[1] + v[2]) / 3.;
        let r = c.xz().length();
        if mid_tri.is_none_or(|(best_r, _)| r < best_r) {
            mid_tri = Some((r, c.y));
        }
        if edge_tri.is_none_or(|(best_r, _)| r > best_r) {
            edge_tri = Some((r, c.y));
        }
        if (0.5..2.4).contains(&r) && n.iter().any(|nk| nk.xz().length() > 0.05) {
            tilted += 1;
        }
    }
    let (_, mid_y) = mid_tri.unwrap();
    let (_, edge_y) = edge_tri.unwrap();
    assert!(
        mid_y > edge_y + 0.3,
        "middle {mid_y} should be higher than edge {edge_y}"
    );
    assert!(tilted > 0, "expected tilted normals on the hump slope");
    Ok(())
}

#[test]
fn ground_rejects_invalid_grids_heights_and_steep_steps() {
    let sq = [[0., 0.], [10., 0.], [10., 10.], [0., 10.]];
    let fails = |step_json: serde_json::Value| {
        let mut p = example(json!([step_json]));
        p.unit = 0.5;
        p.build().unwrap_err()
    };

    // step 0
    let e = fails(json!({
        "op": "add_ground", "outline": sq, "y": [-2, 0], "paint": "a",
        "rise": {"step": 0, "at": [0, 0], "heights": [[0, 0], [0, 0]]}
    }));
    assert!(e.contains("step"), "{e}");

    // ragged rows
    let e = fails(json!({
        "op": "add_ground", "outline": sq, "y": [-2, 0], "paint": "a",
        "rise": {"step": 2, "at": [0, 0], "heights": [[0, 0], [0]]}
    }));
    assert!(e.contains("row 1"), "{e}");

    // surface below half a cell above base y[0] (-2 + 0.5 = -1.5; rise -1.6 -> -1.6)
    let e = fails(json!({
        "op": "add_ground", "outline": sq, "y": [-2, 0], "paint": "a",
        "rise": {"step": 5, "at": [0, 0], "heights": [[-1.6]]}
    }));
    assert!(e.contains("base"), "{e}");

    // surface above 2 cells above y[1]
    let e = fails(json!({
        "op": "add_ground", "outline": sq, "y": [-2, 0], "paint": "a",
        "rise": {"step": 5, "at": [0, 0], "heights": [[2.1]]}
    }));
    assert!(e.contains("2 cells"), "{e}");

    // too steep: 0 to 2 cell jump in one step (1.0 m > 0.3 m), naming position
    let e = fails(json!({
        "op": "add_ground", "outline": sq, "y": [-2, 0], "paint": "a",
        "rise": {"step": 1, "at": [4, 4], "heights": [[0, 2]]}
    }));
    assert!(
        e.contains("ground at x ") && e.contains("rises") && e.contains("past 0.3 m"),
        "{e}"
    );
}

#[test]
fn later_cut_removes_ground_and_later_add_covers_it() -> Result<(), String> {
    let sq = [[0., 0.], [12., 0.], [12., 12.], [0., 12.]];
    let mut plan = example(json!([
        {
            "op": "add_ground",
            "outline": sq,
            "y": [-2, 0],
            "paint": "a",
            "rise": {"step": 6, "at": [0, 0], "heights": [[0.4, 0.4], [0.4, 0.4]]}
        },
        // Cut right through part of the ground.
        {"op": "cut", "min": [2, -2, 2], "max": [5, 2, 5]},
        // Add a block standing on another part of the ground.
        {"op": "add", "min": [7, 0, 7], "max": [10, 2, 10], "paint": "b"}
    ]));
    plan.unit = 0.5;
    let unit = plan.unit;
    let level = plan.build()?;

    // Untouched ground column has top at 0.4 * 0.5 = 0.20 m.
    assert!((column_top(&level, unit, 1, 1).unwrap() - 0.20).abs() < 1e-4);

    // Cut column has no colliders and no surface triangle over it.
    assert_eq!(column_top(&level, unit, 3, 3), None);
    let cut_lo = Vec3::new(2. * unit + 1e-3, -2. * unit, 2. * unit + 1e-3);
    let cut_hi = Vec3::new(5. * unit - 1e-3, 2. * unit, 5. * unit - 1e-3);
    for (v, ..) in triangles(&level) {
        let c = (v[0] + v[1] + v[2]) / 3.;
        assert!(
            !(c.x > cut_lo.x && c.x < cut_hi.x && c.z > cut_lo.z && c.z < cut_hi.z),
            "surface left in cut hole at {c:?}"
        );
    }

    // Covered column has the block's top at 1.0 m, and no ground surface at 0.20 m inside it.
    assert!((column_top(&level, unit, 8, 8).unwrap() - 1.0).abs() < 1e-4);
    for (v, ..) in triangles(&level) {
        let c = (v[0] + v[1] + v[2]) / 3.;
        if c.x > 7. * unit + 1e-3
            && c.x < 10. * unit - 1e-3
            && c.z > 7. * unit + 1e-3
            && c.z < 10. * unit - 1e-3
        {
            assert!(
                (c.y - 0.20).abs() > 0.05,
                "buried ground triangle under block at {c:?}"
            );
        }
    }

    // Also verify outline mesher path: ground enclosed by outline walls.
    let mut room = example(json!([
        {
            "op": "add_ground",
            "outline": circle([0., 0.], 10., 32),
            "y": [-2, 0],
            "paint": "a",
            "rise": {"step": 5, "at": [-5, -5], "heights": [[0, 0, 0], [0, 0.8, 0], [0, 0, 0]]}
        },
        {"op": "add_outline", "outline": circle([0., 0.], 10., 32), "y": [0, 6], "paint": "b"},
        {"op": "cut_outline", "outline": circle([0., 0.], 8., 32), "y": [0, 6]}
    ]));
    room.unit = 0.5;
    let room_level = room.build()?;
    assert_eq!(room_level.glb()?, room.build()?.glb()?);
    // Inside the room at centre, ground rises above 0.35 m; under the wall at r=9, wall reaches 3.0 m.
    assert!(column_top(&room_level, 0.5, 0, 0).unwrap() > 0.35);
    assert!((column_top(&room_level, 0.5, 9, 0).unwrap() - 3.0).abs() < 1e-4);
    Ok(())
}

#[test]
fn flat_ground_matches_add_outline_collider_tops() -> Result<(), String> {
    let poly = circle([0., 0.], 8., 32);
    let mut ground_plan = example(json!([
        {
            "op": "add_ground",
            "outline": poly,
            "y": [-2, 0],
            "paint": "a",
            "rise": {"step": 4, "at": [-4, -4], "heights": [[0, 0], [0, 0]]}
        }
    ]));
    ground_plan.unit = 0.5;
    let mut outline_plan = example(json!([
        {"op": "add_outline", "outline": poly, "y": [-2, 0], "paint": "a"}
    ]));
    outline_plan.unit = 0.5;

    let g = ground_plan.build()?;
    let o = outline_plan.build()?;
    // Every column well inside the outline has identical top (0.0 m).
    for x in -9..=9 {
        for z in -9..=9 {
            let r = ((x as f64 + 0.5).hypot(z as f64 + 0.5)) as f32;
            if r < 7.0 || r > 9.0 {
                assert_eq!(
                    column_top(&g, 0.5, x, z),
                    column_top(&o, 0.5, x, z),
                    "mismatch at ({x}, {z})"
                );
            }
        }
    }
    assert_eq!(g.glb()?, ground_plan.build()?.glb()?);
    Ok(())
}

#[test]
fn ground_in_a_turned_part_turns_its_hump_with_the_part() -> Result<(), String> {
    let mut plan = example(json!([
        {"op": "place", "part": "pad", "at": [20, 0, 10], "turn": 1}
    ]));
    plan.unit = 0.5;
    // Asymmetric hump centred at local (6, 2) inside local [0..10] x [0..10].
    // Turn 1 maps local (x, z) -> (z, -x), plus at [20, 10] -> world (20 + z, 10 - x).
    // Local (6, 2) -> world (22, 4).
    plan.parts.insert(
        "pad".into(),
        serde_json::from_value(json!([
            {
                "op": "add_ground",
                "outline": [[0, 0], [10, 0], [10, 10], [0, 10]],
                "y": [-2, 0],
                "paint": "a",
                "rise": {
                    "step": 4,
                    "at": [2, -2],
                    "heights": [
                        [0, 0, 0],
                        [0, 1, 0],
                        [0, 0, 0]
                    ]
                }
            }
        ]))
        .unwrap(),
    );
    let level = plan.build()?;
    let unit = plan.unit;
    // Peak is at world (22, 4); columns (21, 3) and (22, 4) are near the hump peak.
    let at_peak = column_top(&level, unit, 22, 4).expect("peak column inside turned pad");
    // Far corner local (1, 8) -> world (28, 9) should be flat near 0.
    let far = column_top(&level, unit, 28, 8).expect("far column inside turned pad");
    assert!(
        at_peak > 0.40 && far < 0.05,
        "turned peak {at_peak} vs far {far}"
    );
    Ok(())
}

fn tweak_sample() -> Plan {
    serde_json::from_value(json!({
        "version": 1,
        "unit": 0.5,
        "palette": {"stone": [0.4, 0.4, 0.4]},
        "models": {
            "boulder": {"path": "boulder.glb"},
            "brazier": {"path": "brazier.glb"}
        },
        "lights": {
            "lamp_nw": {"colour": [1.0, 0.6, 0.2], "strength": 15.84, "reach": 8.0}
        },
        "connections": {
            "gate": {"name": "North gate", "leads_to": "Moor"}
        },
        "ambient": {
            "colour": [0.2, 0.2, 0.25],
            "strength": 0.1,
            "rooms": [
                {"rooms": ["U03", "U04"], "colour": [0.1, 0.3, 0.2], "strength": 0.2}
            ]
        },
        "handles": {
            "U03.floor": {"label": "U03 floor height", "kind": "height", "value": -12},
            "U03.place": {"label": "U03 position", "kind": "move", "value": [0, 0]},
            "U03.size": {"label": "U03 footprint", "kind": "size", "value": [10, 10], "rooms": ["U03"]}
        },
        "parts": {
            "U03": [
                {"op": "add", "id": "floor", "min": [0, -1, 0], "max": [10, 0, 10], "paint": "stone"},
                {"op": "mark", "id": "room", "kind": "room", "at": [5, 0, 5]},
                {"op": "mark", "id": "boulder-2", "kind": "model:boulder", "at": [4, 0, 6], "yaw": 180},
                {"op": "mark", "id": "boulder-3", "kind": "model:boulder", "at": [6, 0, 6]},
                {"op": "mark", "id": "gate-in", "kind": "entry:gate", "at": [2, 0, 2]}
            ],
            "U04": [
                {"op": "add", "min": [0, -1, 0], "max": [6, 0, 6], "paint": "stone"},
                {"op": "mark", "kind": "room", "at": [3, 0, 3]}
            ]
        },
        "steps": [
            {"op": "place", "part": "U03", "at": [0, 0, 0]},
            {"op": "place", "part": "U04", "at": [12, 0, 0]},
            {"op": "mark", "id": "top-spawn", "kind": "spawn", "at": [2, 0, 2]}
        ]
    }))
    .unwrap()
}

#[test]
fn step_ids_validate_uniqueness_and_charset_without_changing_glb() -> Result<(), String> {
    let plain = example(json!([
        {"op": "add", "min": [0, 0, 0], "max": [4, 1, 4], "paint": "a"},
        {"op": "mark", "kind": "spawn", "at": [2, 1, 2]}
    ]));
    let mut with_ids = plain.clone();
    *with_ids.steps[0].id_mut() = Some("floor_01.a-b".into());
    *with_ids.steps[1].id_mut() = Some("spawn-1".into());
    assert_eq!(plain.build()?.glb()?, with_ids.build()?.glb()?);

    let mut dup = tweak_sample();
    dup.parts.get_mut("U03").unwrap().push(
        serde_json::from_value(
            json!({"op": "mark", "id": "boulder-2", "kind": "x", "at": [1, 0, 1]}),
        )
        .unwrap(),
    );
    assert_eq!(
        dup.build().unwrap_err(),
        "part U03: two steps with id boulder-2"
    );

    let mut bad = tweak_sample();
    *bad.parts.get_mut("U03").unwrap()[0].id_mut() = Some("a b".into());
    assert_eq!(
        bad.build().unwrap_err(),
        "part U03: id \"a b\" may hold only letters, digits, _ - and ."
    );
    Ok(())
}

#[test]
fn fractional_mark_turns_and_offsets_in_floating_point_and_carries_snap() -> Result<(), String> {
    let mut plan = example(json!([
        {"op": "add", "min": [0, 0, 0], "max": [10, 1, 10], "paint": "a"},
        {"op": "place", "part": "room", "at": [10, 2, 20], "turn": 1}
    ]));
    plan.unit = 0.5;
    plan.parts.insert(
        "room".into(),
        serde_json::from_value(json!([
            {"op": "mark", "kind": "frac", "at": [2.5, 0, 1.25], "snap": "wall"},
            {"op": "mark", "kind": "whole", "at": [3, 1, 4]}
        ]))
        .unwrap(),
    );
    let level = plan.build()?;
    // Turn 1 maps local [x, y, z] -> [z, y, -x], then adds part offset [10, 2, 20]:
    // [2.5, 0, 1.25] -> [10 + 1.25, 2 + 0, 20 - 2.5] = [11.25, 2.0, 17.5], times unit 0.5.
    assert_eq!(level.markers[0].position, [5.625, 1.0, 8.75]);
    assert_eq!(level.markers[0].turn, 1);
    assert_eq!(level.markers[0].snap, Snap::Wall);
    // Whole numbers produce the exact same marker as before and default to floor snap.
    assert_eq!(level.markers[1].position, [7.0, 1.5, 8.5]);
    assert_eq!(level.markers[1].snap, Snap::Floor);
    // Floor snap is omitted when serialized; wall snap is kept.
    let meta = level.metadata();
    assert_eq!(meta["markers"][0]["snap"], "wall");
    assert!(meta["markers"][1].get("snap").is_none());
    Ok(())
}

#[test]
fn tweak_paths_resolve_every_form_and_missing_paths_are_gone() -> Result<(), String> {
    use tweak::{Status, TweakFile};
    let plan = tweak_sample();
    let mut file = TweakFile::default();
    // PART/ID
    file = tweak::set(
        &plan,
        &file,
        "U03/boulder-2",
        [("at".into(), json!([4.5, 0, 6.25]))].into(),
    )?;
    // Top-level step by id
    file = tweak::set(
        &plan,
        &file,
        "top-spawn",
        [("at".into(), json!([3, 0, 3]))].into(),
    )?;
    // Top-level unique place step by part name
    file = tweak::set(
        &plan,
        &file,
        "U04",
        [("at".into(), json!([14, 0, 0]))].into(),
    )?;
    // lights/ID
    file = tweak::set(
        &plan,
        &file,
        "lights/lamp_nw",
        [("strength".into(), json!(20))].into(),
    )?;
    // connections/ID
    file = tweak::set(
        &plan,
        &file,
        "connections/gate",
        [("one_way".into(), json!(true))].into(),
    )?;
    // ambient/ROOM (shared air changes for both U03 and U04)
    file = tweak::set(
        &plan,
        &file,
        "ambient/U03",
        [("strength".into(), json!(0.35))].into(),
    )?;
    // handle/NAME
    file = tweak::nudge(&plan, &file, "U03.floor", HandleValue::Scalar(2.0))?;
    // Unknown path added manually to tweak file -> Gone
    file.tweaks.push(tweak::Tweak::Set {
        at: "U03/missing".into(),
        set: [("yaw".into(), json!(90))].into(),
        was: [("yaw".into(), Value::Null)].into(),
    });
    let (tweaked, statuses) = tweak::apply(&plan, &file);
    assert_eq!(
        &statuses[..7],
        &[
            Status::Applied,
            Status::Applied,
            Status::Applied,
            Status::Applied,
            Status::Applied,
            Status::Applied,
            Status::Pending,
        ]
    );
    assert!(matches!(statuses[7], Status::Gone(_)));
    assert_eq!(tweaked.lights["lamp_nw"].strength, 20.0);
    assert!(tweaked.connections["gate"].one_way);
    assert_eq!(tweaked.ambient.as_ref().unwrap().rooms[0].strength, 0.35);
    assert!(matches!(
        tweaked.steps[1],
        Step::Place { at: [14, 0, 0], .. }
    ));
    tweaked.build()?;
    Ok(())
}

#[test]
fn tweak_set_merges_keeps_first_was_and_drops_when_returned_to_was() -> Result<(), String> {
    use tweak::{Tweak, TweakFile};
    let plan = tweak_sample();
    let file = TweakFile::default();
    let file = tweak::set(
        &plan,
        &file,
        "U03/boulder-2",
        [
            ("at".into(), json!([4, 0, 7.5])),
            ("yaw".into(), json!(160)),
        ]
        .into(),
    )?;
    let file = tweak::set(
        &plan,
        &file,
        "lights/lamp_nw",
        [("strength".into(), json!(20))].into(),
    )?;
    assert_eq!(file.tweaks.len(), 2);
    // Second set on same path merges new key and keeps original `was`.
    let file = tweak::set(
        &plan,
        &file,
        "U03/boulder-2",
        [("yaw".into(), json!(120)), ("snap".into(), json!("wall"))].into(),
    )?;
    assert_eq!(file.tweaks.len(), 2);
    let Tweak::Set { set, was, .. } = &file.tweaks[0] else {
        panic!("expected Set");
    };
    assert_eq!(set["yaw"], json!(120));
    assert_eq!(set["snap"], json!("wall"));
    assert!(tweak::json_approx_eq(&was["yaw"], &json!(180)));
    assert_eq!(was["snap"], Value::Null);
    // Returning yaw and snap to their original values drops those keys; returning at drops the tweak.
    let file = tweak::set(
        &plan,
        &file,
        "U03/boulder-2",
        [("yaw".into(), json!(180)), ("snap".into(), json!("floor"))].into(),
    )?;
    let Tweak::Set { set, was, .. } = &file.tweaks[0] else {
        panic!("expected Set");
    };
    assert_eq!(set.len(), 1);
    assert!(set.contains_key("at") && was.contains_key("at"));
    let file = tweak::set(
        &plan,
        &file,
        "U03/boulder-2",
        [("at".into(), json!([4, 0, 6]))].into(),
    )?;
    assert_eq!(file.tweaks.len(), 1);
    assert_eq!(file.tweaks[0].at(), "lights/lamp_nw");
    Ok(())
}

#[test]
fn tweak_changed_underneath_still_wins() -> Result<(), String> {
    use tweak::{Status, TweakFile};
    let plan = tweak_sample();
    let file = tweak::set(
        &plan,
        &TweakFile::default(),
        "lights/lamp_nw",
        [("strength".into(), json!(25))].into(),
    )?;
    // Generator changes strength underneath from 15.84 to 18.0.
    let mut regenerated = plan.clone();
    regenerated.lights.get_mut("lamp_nw").unwrap().strength = 18.0;
    let (tweaked, statuses) = tweak::apply(&regenerated, &file);
    assert_eq!(statuses, vec![Status::Changed(vec!["strength".into()])]);
    assert_eq!(tweaked.lights["lamp_nw"].strength, 25.0);
    Ok(())
}

#[test]
fn tweak_remove_add_ids_monotonic_and_edit_added_step_in_place() -> Result<(), String> {
    use tweak::{DropTarget, Tweak, TweakFile};
    let plan = tweak_sample();
    let file = TweakFile::default();
    // Set then remove on same path: remove replaces set.
    let file = tweak::set(
        &plan,
        &file,
        "U03/boulder-3",
        [("yaw".into(), json!(90))].into(),
    )?;
    let file = tweak::remove(&plan, &file, "U03/boulder-3")?;
    assert_eq!(file.tweaks.len(), 1);
    assert!(matches!(file.tweaks[0], Tweak::Remove { .. }));

    // Add gets edit-1; dropping it does not reuse edit-1, next add gets edit-2.
    let step: Step =
        serde_json::from_value(json!({"op": "mark", "kind": "model:brazier", "at": [3, 0, 3]}))
            .unwrap();
    let (file, id1) = tweak::add(&plan, &file, "U03", step.clone())?;
    assert_eq!(id1, "edit-1");
    assert_eq!(file.next, 2);
    let file = tweak::drop_tweak(&plan, &file, DropTarget::Path("U03/edit-1"))?;
    assert_eq!(file.next, 2);
    let (file, id2) = tweak::add(&plan, &file, "U03", step)?;
    assert_eq!(id2, "edit-2");
    assert_eq!(file.next, 3);

    // Setting a field on the added step edits the `add` in place.
    let file = tweak::set(
        &plan,
        &file,
        "U03/edit-2",
        [
            ("at".into(), json!([3.5, 0, 4.0])),
            ("yaw".into(), json!(45)),
        ]
        .into(),
    )?;
    assert_eq!(file.tweaks.len(), 2);
    let (tweaked, _) = tweak::apply(&plan, &file);
    let level = tweaked.build()?;
    assert!(
        level
            .markers
            .iter()
            .any(|m| m.kind == "model:brazier" && m.position == [1.75, 0.0, 2.0] && m.yaw == 45.0)
    );
    // boulder-3 was removed, boulder-2 remains.
    assert_eq!(
        level
            .markers
            .iter()
            .filter(|m| m.kind == "model:boulder")
            .count(),
        1
    );

    // Removing the added step deletes its `add` tweak completely.
    let file = tweak::remove(&plan, &file, "U03/edit-2")?;
    assert_eq!(file.tweaks.len(), 1);
    Ok(())
}

#[test]
fn handles_statuses_nudge_merging_and_build_invariance() -> Result<(), String> {
    use tweak::{Status, TweakFile};
    let plan = tweak_sample();
    assert_eq!(plan.handle_rooms("U03.floor"), vec!["U03"]);
    assert_eq!(plan.handle_rooms("U03.size"), vec!["U03"]);

    let file = tweak::nudge(
        &plan,
        &TweakFile::default(),
        "U03.floor",
        HandleValue::Scalar(1.0),
    )?;
    let file = tweak::nudge(&plan, &file, "U03.floor", HandleValue::Scalar(2.0))?;
    assert_eq!(file.tweaks.len(), 1);
    // Pending when generator still has -12.
    let (tweaked, statuses) = tweak::apply(&plan, &file);
    assert_eq!(statuses, vec![Status::Pending]);
    assert_eq!(plan.build()?.glb()?, tweaked.build()?.glb()?);

    // Absorbed when generator moves value to -12 + 3 = -9.
    let mut absorbed = plan.clone();
    absorbed.handles.get_mut("U03.floor").unwrap().value = HandleValue::Scalar(-9.0);
    assert_eq!(tweak::apply(&absorbed, &file).1, vec![Status::Absorbed]);

    // Changed when generator sets anything else.
    let mut changed = plan.clone();
    changed.handles.get_mut("U03.floor").unwrap().value = HandleValue::Scalar(-10.0);
    assert_eq!(
        tweak::apply(&changed, &file).1,
        vec![Status::Changed(vec!["value".into()])]
    );

    // Gone when handle disappears.
    let mut gone = plan.clone();
    gone.handles.remove("U03.floor");
    assert!(matches!(tweak::apply(&gone, &file).1[0], Status::Gone(_)));

    // Nudging back to zero drops the tweak.
    let file = tweak::nudge(&plan, &file, "U03.floor", HandleValue::Scalar(-3.0))?;
    assert!(file.tweaks.is_empty());

    // Handle validation rejects mismatched value shape or missing room.
    let mut bad = plan.clone();
    bad.handles.get_mut("U03.floor").unwrap().value = HandleValue::Pair([1.0, 2.0]);
    assert!(bad.build().is_err());
    let mut bad_room = plan.clone();
    bad_room.handles.get_mut("U03.size").unwrap().rooms = vec!["NOPE".into()];
    assert!(bad_room.build().is_err());
    Ok(())
}

#[test]
fn tweak_edits_that_fail_build_are_refused() -> Result<(), String> {
    use tweak::TweakFile;
    let plan = tweak_sample();
    let file = TweakFile::default();
    // Negative light strength fails build.
    assert!(
        tweak::set(
            &plan,
            &file,
            "lights/lamp_nw",
            [("strength".into(), json!(-5))].into()
        )
        .is_err()
    );
    // Changing op or id is refused.
    assert!(
        tweak::set(
            &plan,
            &file,
            "U03/boulder-2",
            [("id".into(), json!("x"))].into()
        )
        .is_err()
    );
    // Adding a mark with unknown model fails build.
    let bad_step: Step =
        serde_json::from_value(json!({"op": "mark", "kind": "model:missing", "at": [1, 0, 1]}))
            .unwrap();
    assert!(tweak::add(&plan, &file, "U03", bad_step).is_err());
    // Removing the only connection mark breaks connection validation.
    assert!(tweak::remove(&plan, &file, "U03/gate-in").is_err());
    Ok(())
}

#[test]
fn read_handles_plain_missing_and_invalid_tweak_files() -> Result<(), String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "gw-tweak-test-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let result = (|| -> Result<(), String> {
        let plain_path = dir.join("plain.plan.json");
        let plan = tweak_sample();
        let bytes = serde_json::to_vec_pretty(&plan).map_err(|e| e.to_string())?;
        std::fs::write(&plain_path, &bytes).map_err(|e| e.to_string())?;
        let loaded = read(&plain_path)?;
        assert_eq!(loaded.plan, plan);
        assert!(loaded.tweaks.is_none() && loaded.statuses.is_empty());

        // Plan naming a tweak file that does not exist yet reads as no tweaks.
        let mut named = plan.clone();
        named.tweaks = Some("named.tweaks.json".into());
        let named_path = dir.join("named.plan.json");
        std::fs::write(
            &named_path,
            serde_json::to_vec_pretty(&named).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let loaded = read(&named_path)?;
        assert_eq!(loaded.plan, named);
        assert!(loaded.tweaks.is_none() && loaded.statuses.is_empty());

        // Wrong version returns an error naming the tweak file.
        let tweak_path = dir.join("named.tweaks.json");
        std::fs::write(&tweak_path, r#"{"version": 2, "next": 1, "tweaks": []}"#)
            .map_err(|e| e.to_string())?;
        let err = read(&named_path).unwrap_err();
        assert!(err.contains("named.tweaks.json"), "{err}");

        // Invalid JSON returns an error naming the tweak file.
        std::fs::write(&tweak_path, "{bad json").map_err(|e| e.to_string())?;
        let err = read(&named_path).unwrap_err();
        assert!(err.contains("named.tweaks.json"), "{err}");

        // Save writes pretty JSON with trailing newline and read applies it.
        let file = tweak::set(
            &named,
            &tweak::TweakFile::default(),
            "lights/lamp_nw",
            [("strength".into(), json!(22))].into(),
        )?;
        tweak::save(&tweak_path, &file)?;
        let raw = std::fs::read_to_string(&tweak_path).map_err(|e| e.to_string())?;
        assert!(raw.ends_with('\n') && raw.contains("\n  \"version\": 1"));
        let loaded = read(&named_path)?;
        assert_eq!(loaded.plan.lights["lamp_nw"].strength, 22.0);
        assert_eq!(loaded.statuses, vec![tweak::Status::Applied]);
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

#[test]
fn marker_sources_track_nested_paths_poses_snaps_and_leave_glb_unchanged() -> Result<(), String> {
    let plan: Plan = serde_json::from_value(json!({
        "version": 1,
        "unit": 0.5,
        "palette": {"stone": [0.4, 0.4, 0.4]},
        "lights": {"torch": {"colour": [1, 0.7, 0.3], "strength": 5, "reach": 6}},
        "parts": {
            "inner": [
                {"op": "mark", "id": "sconce", "kind": "light:torch", "at": [1.5, 2.0, 0.25], "yaw": 15, "snap": "wall"},
                {"op": "mark", "kind": "note", "at": [0, 0, 0]}
            ],
            "outer": [
                {"op": "add", "min": [0, 0, 0], "max": [6, 4, 6], "paint": "stone"},
                {"op": "place", "part": "inner", "at": [2, 1, 3], "turn": 2}
            ]
        },
        "steps": [
            {"op": "place", "part": "outer", "at": [10, 0, 4], "turn": 1},
            {"op": "place", "part": "outer", "at": [20, 0, 4], "turn": 3},
            {"op": "mark", "id": "top-spawn", "kind": "spawn", "at": [1, 0, 2], "snap": "ceiling"}
        ]
    }))
    .unwrap();
    let level = plan.build()?;
    assert_eq!(level.marker_sources.len(), level.markers.len());
    assert_eq!(level.markers.len(), 5);

    // First placement of outer: at [10, 0, 4] turn 1 -> inner at [2, 1, 3] turn 2.
    // Turn 1 maps [2, 1, 3] to [3, 1, -2], so composed pose is [13, 1, 2], turn 3.
    assert_eq!(
        level.marker_sources[0],
        MarkerSource {
            path: Some("inner/sconce".into()),
            named: Some("inner/sconce".into()),
            at: [13, 1, 2],
            turn: 3,
            snap: Snap::Wall,
        }
    );
    // Mark without an id in the same nested part has path None.
    assert_eq!(
        level.marker_sources[1],
        MarkerSource {
            path: None,
            named: None,
            at: [13, 1, 2],
            turn: 3,
            snap: Snap::Floor,
        }
    );
    // Second placement of outer gives the same path with its own composed pose.
    // Turn 3 maps [2, 1, 3] to [-3, 1, 2], so composed pose is [17, 1, 6], turn 1.
    assert_eq!(
        level.marker_sources[2],
        MarkerSource {
            path: Some("inner/sconce".into()),
            named: Some("inner/sconce".into()),
            at: [17, 1, 6],
            turn: 1,
            snap: Snap::Wall,
        }
    );
    assert_eq!(level.marker_sources[3].path, None);
    // Top-level mark has path `ID` and default frame pose.
    assert_eq!(
        level.marker_sources[4],
        MarkerSource {
            path: Some("top-spawn".into()),
            named: Some("top-spawn".into()),
            at: [0, 0, 0],
            turn: 0,
            snap: Snap::Ceiling,
        }
    );

    // GLB bytes do not serialize marker_sources, and a level read from a GLB has none.
    let glb = level.glb()?;
    let back = Level::from_glb(&glb)?;
    assert!(back.marker_sources.is_empty());
    let mut stripped = level.clone();
    stripped.marker_sources.clear();
    assert_eq!(glb, stripped.glb()?);
    Ok(())
}

fn round_arch_profile() -> Value {
    json!([
        [-2, 0],
        [2, 0],
        [2, 4],
        [1.85, 4.77],
        [1.41, 5.41],
        [0.77, 5.85],
        [0, 6],
        [-0.77, 5.85],
        [-1.41, 5.41],
        [-1.85, 4.77],
        [-2, 4]
    ])
}

fn assert_solids_disjoint(solids: &[Collider]) {
    for (i, a) in solids.iter().enumerate() {
        for k in 0..3 {
            assert!(
                a.min[k].is_finite() && a.max[k].is_finite() && a.min[k] < a.max[k],
                "invalid solid {i}: {a:?}"
            );
        }
        for (j, b) in solids.iter().enumerate().skip(i + 1) {
            let overlap = (0..3).all(|k| a.max[k] > b.min[k] + 1e-5 && a.min[k] < b.max[k] - 1e-5);
            assert!(!overlap, "overlapping solids {i} ({a:?}) and {j} ({b:?})");
        }
    }
}

fn count_boxes_containing(solids: &[Collider], p: [f32; 3]) -> usize {
    solids
        .iter()
        .filter(|b| (0..3).all(|k| p[k] > b.min[k] && p[k] < b.max[k]))
        .count()
}

fn dist_point_to_seg3(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 <= 1e-12 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

fn dist_point_to_tri3(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> f32 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return p.distance(a);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return p.distance(b);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return p.distance(a + ab * v);
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return p.distance(c);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return p.distance(a + ac * w);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return p.distance(b + (c - b) * w);
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    p.distance(a + ab * v + ac * w)
}

fn point_in_poly_2d(p: [f32; 2], poly: &[[f32; 2]]) -> bool {
    let n = poly.len();
    let mut inside = false;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
            if p[0] < x {
                inside = !inside;
            }
        }
    }
    inside
}

fn dist_to_poly_boundary_2d(p: [f32; 2], poly: &[[f32; 2]]) -> f32 {
    let pv = Vec3::new(p[0], p[1], 0.0);
    let n = poly.len();
    (0..n)
        .map(|i| {
            let a = Vec3::new(poly[i][0], poly[i][1], 0.0);
            let b = Vec3::new(poly[(i + 1) % n][0], poly[(i + 1) % n][1], 0.0);
            dist_point_to_seg3(pv, a, b)
        })
        .reduce(f32::min)
        .unwrap()
}

#[test]
fn cut_profile_straight_wall_round_arch_is_watertight_and_unchanged_without_cut()
-> Result<(), String> {
    let base_plan: Plan = serde_json::from_value(json!({
        "version": 1,
        "unit": 0.5,
        "palette": {
            "lining": [0.7, 0.5, 0.3],
            "wall": [0.4, 0.4, 0.45]
        },
        "steps": [
            {"op": "add", "min": [0, -1, 14], "max": [20, 0, 28], "paint": "wall"},
            {"op": "add", "min": [0, 0, 20], "max": [20, 10, 22], "paint": "wall"}
        ]
    }))
    .unwrap();
    let uncut = base_plan.build()?;
    let uncut_glb = uncut.glb()?;
    assert!(uncut.normals.is_empty());

    let mut cut_plan = base_plan.clone();
    cut_plan.steps.push(
        serde_json::from_value(json!({
            "op": "cut_profile",
            "id": "u03-arch-n",
            "at": [10, 0, 21],
            "yaw": 0,
            "through": [-1, 1],
            "profile": round_arch_profile(),
            "paint": "lining"
        }))
        .unwrap(),
    );
    let level = cut_plan.build()?;
    assert_solids_disjoint(&level.solids);
    assert_eq!(level.normals.len(), level.mesh.len());
    assert_eq!(level.paint.len(), level.mesh.len() / 3);
    // Uncut plan still builds byte-identically.
    assert_eq!(base_plan.build()?.glb()?, uncut_glb);
    // Cut level round-trips through GLB.
    let back = Level::from_glb(&level.glb()?)?;
    assert_eq!(back.mesh.len(), level.mesh.len());
    assert_eq!(back.solids, level.solids);

    // Prism in world metres: origin (5, 0, 10.5), d in [-0.5, 0.5] => z in [10.0, 11.0].
    let poly_m: Vec<[f32; 2]> = [
        [-2.0, 0.0],
        [2.0, 0.0],
        [2.0, 4.0],
        [1.85, 4.77],
        [1.41, 5.41],
        [0.77, 5.85],
        [0.0, 6.0],
        [-0.77, 5.85],
        [-1.41, 5.41],
        [-1.85, 4.77],
        [-2.0, 4.0],
    ]
    .into_iter()
    .map(|[s, h]| [s * 0.5, h * 0.5])
    .collect();

    // 1. No kept triangle has its centroid strictly inside the prism.
    let mut lining_edges: Vec<(Vec3, Vec3)> = vec![];
    let mut wall_opening_edges: Vec<(Vec3, Vec3)> = vec![];
    let mut lining_tris = 0usize;
    for (ti, tri) in level.mesh.as_chunks::<3>().0.iter().enumerate() {
        let pts = tri.map(|v| Vec3::from_slice(&v));
        let c = (pts[0] + pts[1] + pts[2]) / 3.0;
        let local = [c.x - 5.0, c.y];
        let d = c.z - 10.5;
        let strictly_in = d > -0.5 + 1e-4
            && d < 0.5 - 1e-4
            && point_in_poly_2d(local, &poly_m)
            && dist_to_poly_boundary_2d(local, &poly_m) > 1e-4;
        assert!(
            !strictly_in,
            "triangle {ti} centroid {c:?} lies strictly inside prism"
        );
        if level.paint[ti] == 0 {
            lining_tris += 1;
            // Lining faces inward toward passage centre (5.0, 1.0, z).
            let face = (pts[1] - pts[0]).cross(pts[2] - pts[0]).normalize();
            let to_center = Vec3::new(5.0 - c.x, 1.0 - c.y, 0.0);
            assert!(
                face.dot(to_center) > 0.0,
                "lining tri {ti} faces outward: {face:?} vs {to_center:?}"
            );
            for k in 0..3 {
                let (a, b) = (pts[k], pts[(k + 1) % 3]);
                if (a.z - 10.0).abs() < 1e-4 && (b.z - 10.0).abs() < 1e-4
                    || (a.z - 11.0).abs() < 1e-4 && (b.z - 11.0).abs() < 1e-4
                {
                    lining_edges.push((a, b));
                }
            }
        } else {
            // Clipped wall face at z=10.0 or z=11.0: collect edges lying on opening boundary.
            for k in 0..3 {
                let (a, b) = (pts[k], pts[(k + 1) % 3]);
                let on_face = ((a.z - 10.0).abs() < 1e-4 && (b.z - 10.0).abs() < 1e-4)
                    || ((a.z - 11.0).abs() < 1e-4 && (b.z - 11.0).abs() < 1e-4);
                if !on_face {
                    continue;
                }
                let mid = (a + b) * 0.5;
                let da = dist_to_poly_boundary_2d([a.x - 5.0, a.y], &poly_m);
                let db = dist_to_poly_boundary_2d([b.x - 5.0, b.y], &poly_m);
                let dm = dist_to_poly_boundary_2d([mid.x - 5.0, mid.y], &poly_m);
                if da < 1e-4 && db < 1e-4 && dm < 1e-4 {
                    wall_opening_edges.push((a, b));
                }
            }
        }
    }
    assert!(lining_tris > 40, "expected resampled lining triangles");
    assert!(
        !wall_opening_edges.is_empty(),
        "expected clipped wall edges along opening"
    );

    // 2. Every clipped wall edge along the opening is matched by lining edges within 1e-4 m.
    for &(a, b) in &wall_opening_edges {
        for s in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            let p = a.lerp(b, s);
            let best = lining_edges
                .iter()
                .map(|&(la, lb)| dist_point_to_seg3(p, la, lb))
                .reduce(f32::min)
                .unwrap();
            assert!(
                best <= 1e-4,
                "crack of {best} m at {p:?} along wall opening edge {a:?}->{b:?}"
            );
        }
    }

    // 3. Collision: point in passage is in no box, wall beside it is in one, floor below in one.
    assert_eq!(count_boxes_containing(&level.solids, [5.0, 1.0, 10.5]), 0);
    assert_eq!(count_boxes_containing(&level.solids, [5.0, 2.8, 10.5]), 0);
    assert_eq!(count_boxes_containing(&level.solids, [3.0, 1.0, 10.5]), 1);
    assert_eq!(count_boxes_containing(&level.solids, [7.0, 1.0, 10.5]), 1);
    assert_eq!(count_boxes_containing(&level.solids, [5.0, -0.25, 10.5]), 1);

    // 4. Reversed (CW) winding produces valid inward lining and identical collision.
    let mut rev_prof = round_arch_profile();
    rev_prof.as_array_mut().unwrap().reverse();
    let mut cw_plan = base_plan;
    cw_plan.steps.push(
        serde_json::from_value(json!({
            "op": "cut_profile",
            "at": [10, 0, 21],
            "yaw": 0,
            "through": [-1, 1],
            "profile": rev_prof,
            "paint": "lining"
        }))
        .unwrap(),
    );
    let cw_level = cw_plan.build()?;
    assert_eq!(cw_level.solids, level.solids);
    for (ti, tri) in cw_level.mesh.as_chunks::<3>().0.iter().enumerate() {
        if cw_level.paint[ti] == 0 {
            let pts = tri.map(|v| Vec3::from_slice(&v));
            let c = (pts[0] + pts[1] + pts[2]) / 3.0;
            let face = (pts[1] - pts[0]).cross(pts[2] - pts[0]).normalize();
            assert!(face.dot(Vec3::new(5.0 - c.x, 1.0 - c.y, 0.0)) > 0.0);
        }
    }
    Ok(())
}

#[test]
fn cut_profile_angled_wall_and_yaw_30_trapezoids_meet_both_faces() -> Result<(), String> {
    // Wall along X (z in [10, 12] cells = [5.0, 6.0] m), cut obliquely at yaw 30
    // so every lining quad is a trapezoid meeting both z=5.0 and z=6.0 wall faces.
    let plan: Plan = serde_json::from_value(json!({
        "version": 1,
        "unit": 0.5,
        "palette": {"lining": [0.8, 0.6, 0.4], "wall": [0.4, 0.4, 0.4]},
        "steps": [
            {"op": "add", "min": [0, -1, 4], "max": [24, 0, 18], "paint": "wall"},
            {"op": "add", "min": [0, 0, 10], "max": [24, 10, 12], "paint": "wall"},
            {
                "op": "cut_profile",
                "at": [12, 0, 11],
                "yaw": 30,
                "through": [-4, 4],
                "profile": round_arch_profile(),
                "paint": "lining"
            }
        ]
    }))
    .unwrap();
    let level = plan.build()?;
    assert_solids_disjoint(&level.solids);
    let _ = Level::from_glb(&level.glb()?)?;

    // Check every lining vertex lies on either z = 5.0 m or z = 6.0 m (within 1e-4 m),
    // and check that genuine trapezoidal quads (varying d along an edge) were emitted.
    let angle = 30.0f32.to_radians();
    let e_d = Vec3::new(angle.sin(), 0.0, angle.cos());
    let origin = Vec3::new(6.0, 0.0, 5.5);
    let mut lining_verts = 0usize;
    let mut max_d_skew = 0.0f32;
    for (ti, tri) in level.mesh.as_chunks::<3>().0.iter().enumerate() {
        if level.paint[ti] != 0 {
            continue;
        }
        let pts = tri.map(|v| Vec3::from_slice(&v));
        for p in pts {
            lining_verts += 1;
            let err = (p.z - 5.0).abs().min((p.z - 6.0).abs());
            assert!(
                err <= 1e-4,
                "lining vertex {p:?} misses both angled wall faces by {err} m"
            );
        }
        // Two vertices on the same wall face have different passage depth d.
        for (a, b) in [(pts[0], pts[1]), (pts[1], pts[2]), (pts[2], pts[0])] {
            if (a.z - b.z).abs() < 1e-4 {
                let da = (a - origin).dot(e_d);
                let db = (b - origin).dot(e_d);
                max_d_skew = max_d_skew.max((da - db).abs());
            }
        }
    }
    assert!(lining_verts > 0);
    assert!(
        max_d_skew > 0.02,
        "expected trapezoidal lining quads for oblique yaw 30, got max_d_skew={max_d_skew}"
    );

    // Also test an outline wall built at 30 degrees cut perpendicularly with yaw 30.
    let c30 = 30.0f64.to_radians().cos();
    let s30 = 30.0f64.to_radians().sin();
    // Wall running along e_s = (c30, -s30), thickness 2 cells along e_d = (s30, c30).
    let wpt = |s: f64, d: f64| [12.0 + s * c30 + d * s30, 12.0 - s * s30 + d * c30];
    let outline_plan: Plan = serde_json::from_value(json!({
        "version": 1,
        "unit": 0.5,
        "palette": {"lining": [0.8, 0.6, 0.4], "wall": [0.4, 0.4, 0.4]},
        "steps": [
            {"op": "add", "min": [0, -1, 0], "max": [24, 0, 24], "paint": "wall"},
            {
                "op": "add_outline",
                "outline": [wpt(-8.0, -1.0), wpt(8.0, -1.0), wpt(8.0, 1.0), wpt(-8.0, 1.0)],
                "y": [0, 10],
                "paint": "wall"
            },
            {
                "op": "cut_profile",
                "at": [12, 0, 12],
                "yaw": 30,
                "through": [-3, 3],
                "profile": [[-2, 0], [2, 0], [2, 3], [0, 6], [-2, 3]],
                "paint": "lining"
            }
        ]
    }))
    .unwrap();
    let olevel = outline_plan.build()?;
    assert_solids_disjoint(&olevel.solids);
    let _ = Level::from_glb(&olevel.glb()?)?;
    // Passage centre at (6, 1.1, 6) m must be clear; wall 2.6 m sideways must be solid.
    assert_eq!(count_boxes_containing(&olevel.solids, [6.0, 1.1, 6.0]), 0);
    let side = [6.0 + 2.6 * c30 as f32, 1.1, 6.0 - 2.6 * s30 as f32];
    assert_eq!(count_boxes_containing(&olevel.solids, side), 1);
    Ok(())
}

#[test]
fn cut_profile_curved_wall_meets_sections_skin() -> Result<(), String> {
    let circle = |r: f64, n: usize| -> Vec<[f64; 2]> {
        (0..n)
            .map(|i| {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                [r * a.cos(), r * a.sin()]
            })
            .collect()
    };
    let outer = circle(10.0, 32);
    let inner = circle(8.0, 32);
    let base: Plan = serde_json::from_value(json!({
        "version": 1,
        "unit": 0.5,
        "palette": {"lining": [0.7, 0.55, 0.35], "stone": [0.35, 0.38, 0.42]},
        "steps": [
            {"op": "add", "min": [-14, -1, -14], "max": [14, 0, 14], "paint": "stone"},
            {
                "op": "add_sections",
                "outline": outer,
                "sections": [{"y": 0, "inset": 0}, {"y": 10, "inset": 0}],
                "paint": "stone"
            },
            {
                "op": "cut_sections",
                "outline": inner,
                "sections": [{"y": 0, "inset": 0}, {"y": 10, "inset": 0}]
            }
        ]
    }))
    .unwrap();
    let uncut = base.build()?;

    let mut cut_plan = base;
    cut_plan.steps.push(
        serde_json::from_value(json!({
            "op": "cut_profile",
            "at": [0, 0, 9],
            "yaw": 0,
            "through": [-4, 4],
            "profile": round_arch_profile(),
            "paint": "lining"
        }))
        .unwrap(),
    );
    let level = cut_plan.build()?;
    assert_solids_disjoint(&level.solids);
    let _ = Level::from_glb(&level.glb()?)?;

    // Collect original uncut wall skin triangles near the opening.
    let uncut_wall_tris: Vec<[Vec3; 3]> = uncut
        .mesh
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| t.map(|v| Vec3::from_slice(&v)))
        .filter(|t| {
            let n = (t[1] - t[0]).cross(t[2] - t[0]);
            n.y.abs() < 0.1 * n.length()
        })
        .collect();

    let mut min_z = f32::INFINITY;
    let mut max_z = f32::NEG_INFINITY;
    let mut checked = 0usize;
    for (ti, tri) in level.mesh.as_chunks::<3>().0.iter().enumerate() {
        if level.paint[ti] != 0 {
            continue;
        }
        for v in tri {
            let p = Vec3::from_slice(v);
            min_z = min_z.min(p.z);
            max_z = max_z.max(p.z);
            let dist = uncut_wall_tris
                .iter()
                .map(|t| dist_point_to_tri3(p, t[0], t[1], t[2]))
                .reduce(f32::min)
                .unwrap();
            assert!(
                dist <= 5e-4,
                "curved lining vertex {p:?} is {dist} m from uncut curved skin"
            );
            checked += 1;
        }
    }
    assert!(checked > 100);
    // Curved wall inner radius is 4.0 m and outer radius is 5.0 m; at s = +-1 m the chord curves back.
    assert!(min_z < 3.92 && max_z > 4.98, "min_z={min_z}, max_z={max_z}");
    assert_eq!(count_boxes_containing(&level.solids, [0.0, 1.0, 4.5]), 0);
    Ok(())
}

#[test]
fn cut_profile_full_circle_is_walkable_by_reach_rules() -> Result<(), String> {
    let circle_prof: Vec<[f64; 2]> = (0..32)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / 32.0;
            // Radius 3.0 cells (1.5 m), centre at h = 3.4 cells (1.7 m), bottom at 0.2 m.
            [3.0 * a.cos(), 3.4 + 3.0 * a.sin()]
        })
        .collect();
    let base: Plan = serde_json::from_value(json!({
        "version": 1,
        "unit": 0.5,
        "palette": {"lining": [0.6, 0.5, 0.4], "stone": [0.4, 0.4, 0.45]},
        "steps": [
            {"op": "add", "min": [0, -1, 0], "max": [16, 0, 20], "paint": "stone"},
            // Dividing wall 1.5 m thick (z = 8..11 cells = 4.0..5.5 m) between room A and room B.
            {"op": "add", "min": [0, 0, 8], "max": [16, 10, 11], "paint": "stone"}
        ]
    }))
    .unwrap();

    // Exact reach rules from tools/world-viewer/src/bin/level/reach.rs & desktop/level.rs.
    let can_walk = |level: &Level, from: [f32; 2], to: [f32; 2]| -> bool {
        const RADIUS: f32 = 0.3;
        const STEP: f32 = 0.55;
        const HEIGHT: f32 = 1.8;
        const SPACING: f32 = 0.25;
        let touches = |b: &Collider, x: f32, z: f32, r: f32| {
            x + r > b.min[0] && x - r < b.max[0] && z + r > b.min[2] && z - r < b.max[2]
        };
        let ground = |x: f32, z: f32, feet: f32| -> Option<f32> {
            level
                .solids
                .iter()
                .filter(|b| touches(b, x, z, RADIUS * 0.5) && b.max[1] <= feet + STEP)
                .map(|b| b.max[1])
                .reduce(f32::max)
        };
        let blocked = |x: f32, z: f32, feet: f32| -> bool {
            level.solids.iter().any(|b| {
                touches(b, x, z, RADIUS) && b.max[1] > feet + STEP && b.min[1] < feet + HEIGHT
            })
        };
        let snap = |p: [f32; 2]| {
            (
                (p[0] / SPACING).floor() as i32,
                (p[1] / SPACING).floor() as i32,
            )
        };
        let centre = |ix: i32, iz: i32| ((ix as f32 + 0.5) * SPACING, (iz as f32 + 0.5) * SPACING);
        let start_xz = snap(from);
        let goal_xz = snap(to);
        let (sx, sz) = centre(start_xz.0, start_xz.1);
        let Some(f0) = ground(sx, sz, 0.01) else {
            return false;
        };
        let start = (start_xz.0, start_xz.1, (f0 * 100.0).round() as i32);
        let mut seen = HashSet::from([start]);
        let mut q = std::collections::VecDeque::from([start]);
        while let Some((ix, iz, fi)) = q.pop_front() {
            if (ix, iz) == goal_xz {
                return true;
            }
            let feet = fi as f32 / 100.0;
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, nz) = (ix + dx, iz + dz);
                let (cx, cz) = centre(nx, nz);
                if blocked(cx, cz, feet) {
                    continue;
                }
                let Some(g) = ground(cx, cz, feet) else {
                    continue;
                };
                let next = (nx, nz, (g * 100.0).round() as i32);
                if seen.insert(next) {
                    q.push_back(next);
                }
            }
        }
        false
    };

    assert!(!can_walk(&base.build()?, [4.0, 2.0], [4.0, 8.0]));

    let mut cut_plan = base;
    cut_plan.steps.push(
        serde_json::from_value(json!({
            "op": "cut_profile",
            "at": [8, 0, 9.5],
            "yaw": 0,
            "through": [-2, 2],
            "profile": circle_prof,
            "paint": "lining"
        }))
        .unwrap(),
    );
    let level = cut_plan.build()?;
    assert_solids_disjoint(&level.solids);
    assert!(can_walk(&level, [4.0, 2.0], [4.0, 8.0]));
    // Also verify a round floor step inside the circle sill is higher than 0.0 m.
    let sill_top = level
        .solids
        .iter()
        .filter(|b| {
            4.0 > b.min[0] && 4.0 < b.max[0] && 4.75 > b.min[2] && 4.75 < b.max[2] && b.max[1] < 1.0
        })
        .map(|b| b.max[1])
        .reduce(f32::max)
        .unwrap();
    assert!(
        (sill_top - 0.25).abs() < 1e-4,
        "expected quarter-cell sill at 0.25 m, got {sill_top}"
    );
    Ok(())
}

#[test]
fn cut_profile_in_turned_part_matches_mark_and_runs_after_later_adds() -> Result<(), String> {
    for turn in 0..4u8 {
        let plan: Plan = serde_json::from_value(json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"lining": [0.8, 0.4, 0.2], "wall": [0.4, 0.4, 0.4]},
            "parts": {
                "wing": [
                    // cut_profile written BEFORE the wall add: still cuts the finished level!
                    {
                        "op": "cut_profile",
                        "at": [4.5, 1.0, 3.0],
                        "yaw": 25,
                        "through": [-3, 3],
                        // Non-convex L-shaped profile to exercise concave decomposition too.
                        "profile": [[-2, 0], [2, 0], [2, 2], [0, 2], [0, 4], [-2, 4]],
                        "paint": "lining"
                    },
                    {"op": "mark", "kind": "door", "at": [4.5, 1.0, 3.0], "yaw": 25},
                    {"op": "add", "min": [0, 0, 2], "max": [10, 8, 4], "paint": "wall"}
                ]
            },
            "steps": [
                {"op": "place", "part": "wing", "at": [10, 2, -6], "turn": turn}
            ]
        }))
        .unwrap();
        let level = plan.build()?;
        assert_solids_disjoint(&level.solids);
        let mark = &level.markers[0];
        let origin = Vec3::from(mark.position);
        let rot = glam::Quat::from_rotation_y(mark.angle());
        // Lower-left lobe of the L-profile at local (-0.5 m, +0.5 m, 0) must be clear.
        let clear_pt = origin + rot * Vec3::new(-0.5, 0.5, 0.0);
        assert_eq!(
            count_boxes_containing(&level.solids, clear_pt.to_array()),
            0,
            "turn {turn}: expected clear opening at {clear_pt:?}"
        );
        // Upper-right cutout notch of the L-profile at local (+0.5 m, +1.5 m, 0) must stay solid.
        let notch_pt = origin + rot * Vec3::new(0.5, 1.5, 0.0);
        assert_eq!(
            count_boxes_containing(&level.solids, notch_pt.to_array()),
            1,
            "turn {turn}: expected solid notch at {notch_pt:?}"
        );
        // Check lining triangles exist around the marker.
        let lining_count = level.paint.iter().filter(|&&p| p == 0).count();
        assert!(lining_count > 20, "turn {turn}: expected lining triangles");
    }
    Ok(())
}

#[test]
fn cut_profile_rejects_every_validation_error() {
    let base_wall = json!({"op": "add", "min": [0, 0, 0], "max": [8, 8, 2], "paint": "a"});
    let valid = json!({
        "op": "cut_profile",
        "at": [4, 0, 1],
        "yaw": 0,
        "through": [-1, 1],
        "profile": [[-1, 0], [1, 0], [1, 2], [-1, 2]],
        "paint": "a"
    });
    let too_many: Vec<[f64; 2]> = (0..513)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / 513.0;
            [a.cos(), 1.0 + a.sin()]
        })
        .collect();
    let cases = [
        // Too few points
        json!({"op":"cut_profile","at":[4,0,1],"through":[-1,1],"profile":[[0,0],[1,1]],"paint":"a"}),
        // Too many points
        json!({"op":"cut_profile","at":[4,0,1],"through":[-1,1],"profile":too_many,"paint":"a"}),
        // Zero-area (collinear)
        json!({"op":"cut_profile","at":[4,0,1],"through":[-1,1],"profile":[[0,0],[1,0],[2,0]],"paint":"a"}),
        // Self-crossing (bowtie)
        json!({"op":"cut_profile","at":[4,0,1],"through":[-1,1],"profile":[[-1,0],[1,2],[1,0],[-1,2]],"paint":"a"}),
        // Self-touching (pinch)
        json!({"op":"cut_profile","at":[4,0,1],"through":[-1,1],"profile":[[-2,0],[2,0],[0,1],[2,2],[-2,2],[0,1]],"paint":"a"}),
        // Empty through (d0 == d1)
        json!({"op":"cut_profile","at":[4,0,1],"through":[1,1],"profile":[[-1,0],[1,0],[0,2]],"paint":"a"}),
        // Reversed through (d0 > d1)
        json!({"op":"cut_profile","at":[4,0,1],"through":[2,-1],"profile":[[-1,0],[1,0],[0,2]],"paint":"a"}),
        // Too long through (> 64 cells)
        json!({"op":"cut_profile","at":[4,0,1],"through":[-1,64],"profile":[[-1,0],[1,0],[0,2]],"paint":"a"}),
        // Unknown paint
        json!({"op":"cut_profile","at":[4,0,1],"through":[-1,1],"profile":[[-1,0],[1,0],[0,2]],"paint":"missing"}),
    ];
    for (idx, bad) in cases.into_iter().enumerate() {
        let p = example(json!([base_wall, bad]));
        let err = p.build().unwrap_err();
        assert!(
            err.starts_with("step 1:"),
            "case {idx}: expected step 1 error, got {err}"
        );
    }

    // Non-finite numbers in at, yaw, through, and profile.
    let make_nonfinite = |mutate: fn(&mut Step)| -> String {
        let mut p = example(json!([base_wall, valid]));
        mutate(&mut p.steps[1]);
        p.build().unwrap_err()
    };
    for err in [
        make_nonfinite(|s| {
            if let Step::CutProfile { at, .. } = s {
                at[0] = f64::NAN;
            }
        }),
        make_nonfinite(|s| {
            if let Step::CutProfile { yaw, .. } = s {
                *yaw = f32::INFINITY;
            }
        }),
        make_nonfinite(|s| {
            if let Step::CutProfile { through, .. } = s {
                through[1] = f64::NAN;
            }
        }),
        make_nonfinite(|s| {
            if let Step::CutProfile { profile, .. } = s {
                profile[0][1] = f64::NEG_INFINITY;
            }
        }),
    ] {
        assert!(err.starts_with("step 1:"), "expected step 1 error: {err}");
    }
}

#[test]
fn cut_profile_tweaks_set_at_yaw_and_through() -> Result<(), String> {
    use tweak::TweakFile;
    let plan: Plan = serde_json::from_value(json!({
        "version": 1,
        "unit": 0.5,
        "palette": {"lining": [0.7, 0.5, 0.3], "wall": [0.4, 0.4, 0.4]},
        "steps": [
            {"op": "add", "min": [0, 0, 8], "max": [20, 10, 12], "paint": "wall"},
            {
                "op": "cut_profile",
                "id": "u03-arch-n",
                "at": [10, 0, 10],
                "yaw": 0,
                "through": [-2, 2],
                "profile": round_arch_profile(),
                "paint": "lining"
            }
        ]
    }))
    .unwrap();
    let file = TweakFile::default();
    let file = tweak::set(
        &plan,
        &file,
        "u03-arch-n",
        [
            ("at".into(), json!([12, 0, 10])),
            ("yaw".into(), json!(15)),
            ("through".into(), json!([-3, 3])),
        ]
        .into(),
    )?;
    let (tweaked, statuses) = tweak::apply(&plan, &file);
    assert_eq!(statuses, vec![tweak::Status::Applied]);
    let level = tweaked.build()?;
    // Opening moved from x = 5.0 m (cell 10) to x = 6.0 m (cell 12).
    assert_eq!(count_boxes_containing(&level.solids, [6.0, 1.0, 5.0]), 0);
    // Invalid tweak (reversed through) is refused.
    assert!(
        tweak::set(
            &plan,
            &file,
            "u03-arch-n",
            [("through".into(), json!([3, -3]))].into()
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn lantern_defaults_fields_validation_roundtrip_and_glb_identity() -> Result<(), String> {
    let base = example(json!([
        {"op": "add", "min": [0, 0, 0], "max": [8, 1, 8], "paint": "a"},
        {"op": "mark", "kind": "spawn", "at": [4, 1, 4]}
    ]));
    assert!(base.lantern.is_none());
    let base_json = serde_json::to_string(&base).unwrap();
    assert!(!base_json.contains("\"lantern\""), "{base_json}");
    let base_glb = base.build()?.glb()?;

    // Empty object gives defaults.
    let mut with_defaults: serde_json::Value = serde_json::to_value(&base).unwrap();
    with_defaults["lantern"] = json!({});
    let p_default: Plan = serde_json::from_value(with_defaults).unwrap();
    assert_eq!(p_default.lantern, Some(Lantern::default()));
    let d = p_default.lantern.as_ref().unwrap();
    assert_eq!(d.colour, [1.0, 0.72, 0.42]);
    assert_eq!(d.reach, 8.0);
    assert_eq!(d.height, 1.4);
    assert_eq!(d.flicker, 0.05);
    assert!(d.shadow);
    assert_eq!(d.strength, 10.0);
    assert_eq!(p_default.build()?.glb()?, base_glb);

    // Every field explicitly set, serialized back as given, GLB unchanged.
    let given = json!({
        "colour": [0.9, 0.65, 0.3],
        "strength": 4.5,
        "reach": 12.0,
        "height": 1.6,
        "flicker": 0.15,
        "shadow": false
    });
    let mut with_full: serde_json::Value = serde_json::to_value(&base).unwrap();
    with_full["lantern"] = given.clone();
    let p_full: Plan = serde_json::from_value(with_full).unwrap();
    let l = p_full.lantern.as_ref().unwrap();
    assert_eq!(l.colour, [0.9, 0.65, 0.3]);
    assert_eq!(l.strength, 4.5);
    assert_eq!(l.reach, 12.0);
    assert_eq!(l.height, 1.6);
    assert_eq!(l.flicker, 0.15);
    assert!(!l.shadow);
    assert_eq!(p_full.build()?.glb()?, base_glb);
    let back: serde_json::Value = serde_json::to_value(&p_full).unwrap();
    let back_lantern: Lantern = serde_json::from_value(back["lantern"].clone()).unwrap();
    assert_eq!(&back_lantern, l);
    let back_obj = back["lantern"].as_object().unwrap();
    for key in ["colour", "strength", "reach", "height", "flicker", "shadow"] {
        assert!(back_obj.contains_key(key), "missing {key}: {back_obj:?}");
    }

    // Unknown field is refused.
    let mut unknown: serde_json::Value = serde_json::to_value(&base).unwrap();
    unknown["lantern"] = json!({"strength": 5.0, "extra": 1});
    assert!(serde_json::from_value::<Plan>(unknown).is_err());

    // Boundary valid values pass.
    let mut boundary = base.clone();
    boundary.lantern = Some(Lantern {
        colour: [0., 0., 0.],
        strength: 0.,
        reach: 50.,
        height: 0.5,
        flicker: 0.,
        shadow: true,
    });
    boundary.build()?;
    boundary.lantern.as_mut().unwrap().height = 2.5;
    boundary.lantern.as_mut().unwrap().flicker = 1.0;
    boundary.build()?;

    // Every validation error starts with "lantern:".
    let fails = |change: &dyn Fn(&mut Lantern)| {
        let mut q = base.clone();
        let mut l = Lantern::default();
        change(&mut l);
        q.lantern = Some(l);
        let err = q.build().unwrap_err();
        assert!(
            err.starts_with("lantern:"),
            "expected lantern: prefix, got {err}"
        );
        err
    };
    assert!(fails(&|l| l.colour = [-0.1, 0.5, 0.5]).contains("colour"));
    assert!(fails(&|l| l.colour = [f32::NAN, 0.5, 0.5]).contains("colour"));
    assert!(fails(&|l| l.colour = [0.5, f32::INFINITY, 0.5]).contains("colour"));
    assert!(fails(&|l| l.strength = -0.1).contains("strength"));
    assert!(fails(&|l| l.strength = f32::NAN).contains("strength"));
    assert!(fails(&|l| l.strength = f32::INFINITY).contains("strength"));
    assert!(fails(&|l| l.reach = 0.).contains("reach"));
    assert!(fails(&|l| l.reach = -2.).contains("reach"));
    assert!(fails(&|l| l.reach = 50.1).contains("reach"));
    assert!(fails(&|l| l.reach = f32::NAN).contains("reach"));
    assert!(fails(&|l| l.height = 0.49).contains("height"));
    assert!(fails(&|l| l.height = 2.51).contains("height"));
    assert!(fails(&|l| l.height = f32::NAN).contains("height"));
    assert!(fails(&|l| l.flicker = -0.01).contains("flicker"));
    assert!(fails(&|l| l.flicker = 1.01).contains("flicker"));
    assert!(fails(&|l| l.flicker = f32::NAN).contains("flicker"));
    Ok(())
}

#[test]
fn effects_parse_roundtrip_validate_light_link_and_glb_identity() -> Result<(), String> {
    let base: Plan = serde_json::from_value(json!({
        "version": 1,
        "unit": 0.5,
        "palette": {"stone": [0.4, 0.4, 0.4]},
        "models": {
            "sconce": {
                "path": "sconce.glb",
                "lights": [
                    {"at": [0, 0.4, 0.05], "colour": [1, 0.55, 0.2], "strength": 6, "reach": 9}
                ]
            }
        },
        "lights": {
            "wall_torch": {"colour": [1, 0.55, 0.2], "strength": 6, "reach": 9}
        },
        "steps": [
            {"op": "add", "min": [0, 0, 0], "max": [12, 1, 12], "paint": "stone"},
            {"op": "mark", "id": "m1", "kind": "model:sconce", "at": [2, 2, 2]},
            {"op": "mark", "id": "l1", "kind": "light:wall_torch", "at": [6, 2, 6]}
        ]
    }))
    .unwrap();
    let base_glb = base.build()?.glb()?;
    assert!(base.effects.is_empty());
    assert!(
        !serde_json::to_string(&base)
            .unwrap()
            .contains("\"effects\"")
    );

    // Add effects map and attach a flame effect to both a standalone light and a model light.
    let mut with_fx_val = serde_json::to_value(&base).unwrap();
    with_fx_val["effects"] = json!({
        "torch":  {"effect": "flame", "scale": 1.2, "embers": true},
        "smoke":  {"effect": "chimney", "scale": 0.6, "seed": 3},
        "drip":   {"effect": "drip", "to": [0.0, -2.4, 0.0]},
        "shaft":  {"effect": "shaft", "to": [0.4, -6.0, 0.2], "scale": 0.8},
        "spill": {"effect": "falls", "width": 1.4, "mist": 0.6, "throw": 1.2, "seed": 2, "to": [0, -4.5, 1.2]},
        "plain": {"effect": "falls"},
        "custom": {"effect": "fx/peat_mist.json"}
    });
    with_fx_val["lights"]["wall_torch"]["effect"] = json!("torch");
    with_fx_val["models"]["sconce"]["lights"][0]["effect"] = json!("torch");
    let with_fx: Plan = serde_json::from_value(with_fx_val).unwrap();
    assert_eq!(with_fx.effects.len(), 7);
    assert_eq!(
        with_fx.lights["wall_torch"].effect.as_deref(),
        Some("torch")
    );
    assert_eq!(
        with_fx.models["sconce"].lights[0].effect.as_deref(),
        Some("torch")
    );
    // Round-trip: keys parse and write back as given.
    let back_val = serde_json::to_value(&with_fx).unwrap();
    let round: Plan = serde_json::from_value(back_val.clone()).unwrap();
    assert_eq!(round, with_fx);
    assert_eq!(back_val["effects"]["torch"]["embers"], json!(true));
    assert_eq!(back_val["effects"]["smoke"]["seed"], json!(3));
    assert_eq!(back_val["effects"]["plain"], json!({"effect": "falls"}));
    let spill = &round.effects["spill"];
    assert_eq!(
        (spill.width, spill.mist, spill.throw),
        (Some(1.4), Some(0.6), Some(1.2))
    );
    assert_eq!(round.effects["drip"].to, Some([0.0, -2.4, 0.0]));
    assert_eq!(
        back_val["effects"]["custom"]["effect"],
        json!("fx/peat_mist.json")
    );
    // GLB is byte-identical with and without effects on the plan and lights.
    assert_eq!(with_fx.build()?.glb()?, base_glb);

    // Marker::effect returns the effect id for effect:ID marks and None otherwise.
    let mut with_marks = with_fx.clone();
    with_marks.steps.push(Step::Mark {
        width: None,
        motion: None,
        heat: None,
        rides: None,
        id: Some("u03-drip-1".into()),
        kind: "effect:drip".into(),
        at: [4.0, 6.0, 4.0],
        turn: 1,
        yaw: 15.0,
        snap: Snap::Ceiling,
    });
    let built = with_marks.build()?;
    let fx_marks: Vec<_> = built.markers.iter().filter_map(|m| m.effect()).collect();
    assert_eq!(fx_marks, ["drip"]);
    assert_eq!(built.markers[0].effect(), None);
    assert_eq!(built.markers[1].effect(), None);
    assert_eq!(Level::from_glb(&built.glb()?)?.markers, built.markers);

    // Unknown field on Effect is refused (`deny_unknown_fields`).
    let mut bad_field = serde_json::to_value(&with_fx).unwrap();
    bad_field["effects"]["torch"]["extra"] = json!(1);
    assert!(serde_json::from_value::<Plan>(bad_field).is_err());

    // Validation errors in build().
    let fails = |change: &dyn Fn(&mut Plan)| {
        let mut q = with_marks.clone();
        change(&mut q);
        q.build().unwrap_err()
    };
    let e = fails(&|q| {
        q.steps.push(Step::Mark {
            width: None,
            motion: None,
            heat: None,
            rides: None,
            id: None,
            kind: "effect:missing".into(),
            at: [2.0, 2.0, 2.0],
            turn: 0,
            yaw: 0.0,
            snap: Snap::Floor,
        });
    });
    assert!(e.contains("no effect \"missing\""), "{e}");

    let e = fails(&|q| {
        q.lights.get_mut("wall_torch").unwrap().effect = Some("nope".into());
    });
    assert!(e.contains("light wall_torch: no effect \"nope\""), "{e}");

    let e = fails(&|q| {
        q.models.get_mut("sconce").unwrap().lights[0].effect = Some("nope".into());
    });
    assert!(
        e.contains("model sconce: light 0: no effect \"nope\""),
        "{e}"
    );

    for (key, lo, hi) in [("width", 0.1, 20.), ("mist", 0., 1.), ("throw", 0., 10.)] {
        for (id, value, valid) in [
            ("plain", lo, true),
            ("plain", hi, true),
            ("plain", lo - 0.01, false),
            ("plain", hi + 0.01, false),
            ("drip", hi, false),
            ("custom", lo, false),
        ] {
            let mut plan = back_val.clone();
            plan["effects"][id][key] = json!(value);
            let plan: Plan = serde_json::from_value(plan).unwrap();
            if valid {
                assert_eq!(plan.build()?.glb()?, base_glb);
            } else {
                let err = plan.build().unwrap_err();
                assert!(err.contains(key), "{err}");
            }
        }
    }
    for (id, key, value, valid) in [
        ("spill", "run", json!([0, -0.1, 0]), true),
        ("spill", "run", json!([30, 0, 40]), true),
        ("spill", "run", json!([0, 0, 0.09]), false),
        ("spill", "run", json!([30, -1, 40]), false),
        ("shaft", "run", json!([0, -2, 1]), false),
        ("shaft", "strength", json!(0), true),
        ("shaft", "strength", json!(2), true),
        ("shaft", "strength", json!(-0.01), false),
        ("shaft", "strength", json!(2.01), false),
        ("spill", "strength", json!(1), false),
    ] {
        let mut data = back_val.clone();
        data["effects"][id][key] = value;
        let plan: Plan = serde_json::from_value(data).unwrap();
        if valid {
            let saved = serde_json::to_value(&plan).unwrap();
            assert!(saved["effects"][id].get(key).is_some());
            assert_eq!(serde_json::from_value::<Plan>(saved).unwrap(), plan);
            assert_eq!(plan.build()?.glb()?, base_glb);
        } else {
            let err = plan.build().unwrap_err();
            assert!(err.contains(key), "{err}");
        }
    }
    let e = fails(&|q| q.effects.get_mut("spill").unwrap().run = Some([0., -2., f32::NAN]));
    assert!(e.contains("run") && e.contains("finite"), "{e}");
    let e = fails(&|q| q.effects.get_mut("shaft").unwrap().strength = Some(f32::INFINITY));
    assert!(e.contains("strength"), "{e}");
    let e = fails(&|q| q.effects.get_mut("torch").unwrap().scale = 0.0);
    assert!(e.contains("scale"), "{e}");
    let e = fails(&|q| q.effects.get_mut("torch").unwrap().scale = -1.0);
    assert!(e.contains("scale"), "{e}");
    let e = fails(&|q| q.effects.get_mut("torch").unwrap().scale = f32::NAN);
    assert!(e.contains("scale"), "{e}");
    let e = fails(&|q| q.effects.get_mut("torch").unwrap().scale = f32::INFINITY);
    assert!(e.contains("scale"), "{e}");
    let e = fails(&|q| q.effects.get_mut("drip").unwrap().to = Some([0.0, f32::NAN, 0.0]));
    assert!(e.contains("to"), "{e}");
    let e = fails(&|q| q.effects.get_mut("drip").unwrap().to = Some([f32::INFINITY, 0.0, 0.0]));
    assert!(e.contains("to"), "{e}");
    let e = fails(&|q| q.effects.get_mut("smoke").unwrap().embers = true);
    assert!(e.contains("embers"), "{e}");
    let e = fails(&|q| q.effects.get_mut("smoke").unwrap().effect = "  ".into());
    assert!(e.contains("effect smoke"), "{e}");

    // Recipe paths must exist when checked via effect_files().
    let dir = std::env::temp_dir().join(format!("gw-fx-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("fx")).unwrap();
    let e = with_fx.effect_files(&dir).unwrap_err();
    assert!(e.contains("effect custom: no file at"), "{e}");
    std::fs::write(dir.join("fx/peat_mist.json"), "{}").unwrap();
    let found = with_fx.effect_files(&dir)?;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0, "custom");
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn route_marks_give_routes_in_waypoint_order_with_pauses() -> Result<(), String> {
    let plan: Plan = serde_json::from_value(json!({
        "version": 1,
        "unit": 0.5,
        "palette": {"stone": [0.4, 0.4, 0.4]},
        "parts": {"room": [
            {"op": "mark", "id": "gate.wp.2", "kind": "route:gate:pause=4", "at": [8, 1, 2]},
            {"op": "mark", "id": "gate.wp.0", "kind": "route:gate", "at": [2, 1, 2]},
            {"op": "mark", "id": "gate.wp.10", "kind": "route:gate", "at": [8, 1, 8]},
            {"op": "mark", "id": "gate.wp.1", "kind": "route:gate:pause=x", "at": [4, 1, 2]}
        ]},
        "steps": [
            {"op": "add", "min": [0, 0, 0], "max": [20, 1, 20], "paint": "stone"},
            {"op": "place", "id": "U03", "part": "room", "at": [0, 0, 0]},
            {"op": "mark", "id": "idle.wp.0", "kind": "route:idle", "at": [12, 1, 12]},
            {"op": "mark", "kind": "route:idle", "at": [14, 1, 12]},
            {"op": "mark", "id": "odd", "kind": "route:", "at": [16, 1, 12]}
        ]
    }))
    .unwrap();
    let level = plan.build()?;
    let routes = level.routes();
    let ids: Vec<&str> = routes.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["gate", "idle"], "an empty route id is no route");
    let gate: Vec<&str> = routes[0]
        .points
        .iter()
        .map(|&i| level.marker_sources[i].path.as_deref().unwrap())
        .collect();
    assert_eq!(
        gate,
        [
            "room/gate.wp.0",
            "room/gate.wp.1",
            "room/gate.wp.2",
            "room/gate.wp.10"
        ]
    );
    let pauses: Vec<Option<f32>> = routes[0]
        .points
        .iter()
        .map(|&i| level.markers[i].route().unwrap().1)
        .collect();
    assert_eq!(
        pauses,
        [None, None, Some(4.), None],
        "a pause that is not seconds is none"
    );
    // A waypoint without a numbered id follows the numbered ones.
    assert_eq!(routes[1].points.len(), 2);
    assert_eq!(level.markers[routes[1].points[1]].position[0], 7.);
    assert_eq!(waypoint_index("A/b.wp.7"), Some(7));
    assert_eq!(waypoint_index("b.wp"), None);
    Ok(())
}

#[test]
fn relief_height_parallax_and_model_surfaces_validate_roundtrip_and_keep_glb_identical()
-> Result<(), String> {
    let base: Plan = serde_json::from_value(json!({
        "version": 1,
        "unit": 0.5,
        "palette": {
            "basalt": [0.3, 0.3, 0.3],
            "water": [0.05, 0.1, 0.12]
        },
        "surfaces": {
            "basalt": {"albedo": "basalt.png", "normal": "basalt_n.png", "orm": "basalt_o.png", "size": 2.0},
            "water": {"albedo": "water.png", "size": 2.0, "water": {}}
        },
        "models": {
            "pier": {"path": "pier.glb"},
            "kiln": {"path": "kiln.glb"}
        },
        "steps": [
            {"op": "add", "min": [0, 0, 0], "max": [6, 4, 6], "paint": "basalt"},
            {"op": "mark", "id": "p1", "kind": "model:pier", "at": [2, 0, 2]},
            {"op": "mark", "id": "k1", "kind": "model:kiln", "at": [4, 0, 2]}
        ]
    }))
    .unwrap();
    // Absent keys stay absent on write-back and return defaults via helpers.
    let base_val = serde_json::to_value(&base).unwrap();
    assert!(base_val.get("parallax").is_none());
    assert!(base_val["surfaces"]["basalt"].get("height").is_none());
    assert!(base_val["surfaces"]["basalt"].get("depth").is_none());
    assert!(base_val["models"]["pier"].get("surface").is_none());
    assert!(base_val["models"]["pier"].get("relief").is_none());
    assert!(base_val["models"]["pier"].get("relief_strength").is_none());
    assert!(base.parallax());
    assert!((base.surfaces["basalt"].depth() - 0.03).abs() < 1e-6);
    assert!((base.models["kiln"].relief_strength() - 1.0).abs() < 1e-6);
    let base_glb = base.build()?.glb()?;

    // All new keys parse, write back as given (including explicit defaults) and
    // leave the compiled GLB byte-identical.
    let full: Plan = serde_json::from_value(json!({
        "version": 1,
        "unit": 0.5,
        "parallax": false,
        "palette": {
            "basalt": [0.3, 0.3, 0.3],
            "water": [0.05, 0.1, 0.12]
        },
        "surfaces": {
            "basalt": {
                "albedo": "basalt.png",
                "normal": "basalt_n.png",
                "orm": "basalt_o.png",
                "height": "basalt_h.png",
                "depth": 0.03,
                "size": 2.0
            },
            "water": {"albedo": "water.png", "size": 2.0, "water": {}}
        },
        "models": {
            "pier": {"path": "pier.glb", "surface": "basalt"},
            "kiln": {"path": "kiln.glb", "relief": "basalt", "relief_strength": 0.75}
        },
        "steps": [
            {"op": "add", "min": [0, 0, 0], "max": [6, 4, 6], "paint": "basalt"},
            {"op": "mark", "id": "p1", "kind": "model:pier", "at": [2, 0, 2]},
            {"op": "mark", "id": "k1", "kind": "model:kiln", "at": [4, 0, 2]}
        ]
    }))
    .unwrap();
    assert!(!full.parallax());
    assert_eq!(
        full.surfaces["basalt"].height.as_deref(),
        Some("basalt_h.png")
    );
    assert_eq!(full.surfaces["basalt"].depth, Some(0.03));
    assert_eq!(full.models["pier"].surface.as_deref(), Some("basalt"));
    assert_eq!(full.models["kiln"].relief.as_deref(), Some("basalt"));
    assert_eq!(full.models["kiln"].relief_strength, Some(0.75));
    let full_val = serde_json::to_value(&full).unwrap();
    assert_eq!(full_val["parallax"], json!(false));
    assert_eq!(
        full_val["surfaces"]["basalt"]["height"],
        json!("basalt_h.png")
    );
    assert!((full_val["surfaces"]["basalt"]["depth"].as_f64().unwrap() - 0.03).abs() < 1e-6);
    assert_eq!(full_val["models"]["pier"]["surface"], json!("basalt"));
    assert_eq!(full_val["models"]["kiln"]["relief"], json!("basalt"));
    assert_eq!(full_val["models"]["kiln"]["relief_strength"], json!(0.75));
    let round: Plan = serde_json::from_value(full_val).unwrap();
    assert_eq!(round, full);
    assert_eq!(full.build()?.glb()?, base_glb);

    // Tweak round-trip carries all new keys through unchanged.
    let tweaked_file = tweak::set(
        &full,
        &tweak::TweakFile::default(),
        "p1",
        std::collections::BTreeMap::from([("yaw".into(), json!(45.0))]),
    )?;
    let (tweaked_plan, statuses) = tweak::apply(&full, &tweaked_file);
    assert_eq!(statuses.len(), 1);
    assert_eq!(tweaked_plan.parallax, full.parallax);
    assert_eq!(tweaked_plan.surfaces, full.surfaces);
    assert_eq!(tweaked_plan.models, full.models);

    // surface_files checks missing height picture.
    let dir = std::env::temp_dir().join(format!("gw-relief-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for f in ["basalt.png", "basalt_n.png", "basalt_o.png", "water.png"] {
        std::fs::write(dir.join(f), b"png").unwrap();
    }
    let e = full.surface_files(&dir).unwrap_err();
    assert!(
        e.starts_with("surface basalt: no file at") && e.ends_with("basalt_h.png"),
        "{e}"
    );
    std::fs::write(dir.join("basalt_h.png"), b"png").unwrap();
    full.surface_files(&dir)?;
    let _ = std::fs::remove_dir_all(&dir);

    // Validation errors.
    let fails = |change: &dyn Fn(&mut Plan)| {
        let mut q = full.clone();
        change(&mut q);
        q.build().unwrap_err()
    };
    let e = fails(&|q| q.surfaces.get_mut("basalt").unwrap().depth = Some(-0.01));
    assert!(e.starts_with("surface \"basalt\": depth"), "{e}");
    let e = fails(&|q| q.surfaces.get_mut("basalt").unwrap().depth = Some(0.16));
    assert!(e.starts_with("surface \"basalt\": depth"), "{e}");
    let e = fails(&|q| q.surfaces.get_mut("basalt").unwrap().depth = Some(f32::NAN));
    assert!(e.starts_with("surface \"basalt\": depth"), "{e}");
    let e = fails(&|q| q.surfaces.get_mut("basalt").unwrap().height = Some("  ".into()));
    assert!(e.starts_with("surface \"basalt\": height"), "{e}");

    // Model surface naming a missing surface/palette entry.
    let e = fails(&|q| q.models.get_mut("pier").unwrap().surface = Some("missing".into()));
    assert!(e.contains("no surface \"missing\""), "{e}");
    // A model may be water, with a depth of its own or without.
    let mut q = full.clone();
    q.models.get_mut("pier").unwrap().surface = Some("water".into());
    q.build()?;
    q.surfaces.get_mut("water").unwrap().water.as_mut().unwrap().depth = Some(0.35);
    q.build()?;
    let e = fails(&|q| q.surfaces.get_mut("water").unwrap().water.as_mut().unwrap().depth = Some(-0.1));
    assert!(e.contains("water: depth"), "{e}");
    // Model with both surface and relief.
    let e = fails(&|q| q.models.get_mut("pier").unwrap().relief = Some("basalt".into()));
    assert!(e.contains("both surface and relief"), "{e}");
    // Model relief naming missing surface or water.
    let e = fails(&|q| q.models.get_mut("kiln").unwrap().relief = Some("missing".into()));
    assert!(e.contains("no surface \"missing\""), "{e}");
    let e = fails(&|q| q.models.get_mut("kiln").unwrap().relief = Some("water".into()));
    assert!(e.contains("water"), "{e}");
    // relief_strength out of range or without relief.
    let e = fails(&|q| q.models.get_mut("kiln").unwrap().relief_strength = Some(-0.1));
    assert!(e.contains("relief_strength"), "{e}");
    let e = fails(&|q| q.models.get_mut("kiln").unwrap().relief_strength = Some(1.1));
    assert!(e.contains("relief_strength"), "{e}");
    let e = fails(&|q| {
        let m = q.models.get_mut("kiln").unwrap();
        m.relief = None;
        m.relief_strength = Some(0.5);
    });
    assert!(e.contains("relief_strength"), "{e}");
    Ok(())
}

#[test]
fn crack_marks_and_view_only_layers() -> Result<(), String> {
    let mut plan = example(json!([
        {"op":"add","min":[0,0,0],"max":[5,1,5],"paint":"a"},
        {"op":"mark","kind":"crack:fork","id":"gap.p.10","at":[4,1,3]},
        {"op":"mark","kind":"crack:fork","id":"gap","at":[1,1,3],"width":0.5},
        {"op":"mark","kind":"crack:fork","id":"gap.p.2","at":[2,1,3]},
        {"op":"mark","kind":"crack:wide","id":"hole","at":[2,1,4],"turn":1}
    ]));
    let level = plan.build()?;
    let cracks = level.cracks();
    assert_eq!(cracks[0].points, [1, 2, 0]);
    assert_eq!(cracks[0].width, 0.5);
    assert_eq!(cracks[1].points, [3]);
    assert_eq!(cracks[1].width, 0.25);
    let written = serde_json::to_value(&plan).unwrap();
    assert!(written.get("cracks").is_none() && written.get("cracks_on").is_none());
    assert!(written["steps"][1].get("width").is_none());
    let rebuilt: Plan = serde_json::from_value(written.clone()).unwrap();
    assert_eq!(rebuilt.build()?.glb()?, level.glb()?);
    for (step, key, value) in [
        (2, "width", json!(0.019)),
        (2, "width", json!(2.1)),
        (3, "width", json!(1)),
        (1, "kind", json!("crack:wide")),
        (1, "kind", json!("crack:no")),
    ] {
        let mut bad = written.clone();
        bad["steps"][step][key] = value;
        assert!(
            serde_json::from_value::<Plan>(bad)
                .unwrap()
                .build()
                .is_err()
        );
    }
    plan.steps.truncate(1);
    let plain = plan.build()?.glb()?;
    plan.cracks_on = Some(false);
    plan.surfaces = serde_json::from_value(json!({"a":{"albedo":"x","layers":[
        {"foot":1,"damp":1},{"cracks":0.5,"styles":CRACK_STYLES},{"top":1,"damp":1}
    ]}}))
    .unwrap();
    assert_eq!(plan.build()?.glb()?, plain);
    let layer = &plan.surfaces["a"].layers[1];
    assert_eq!(
        serde_json::to_value(layer).unwrap(),
        json!({"cracks":0.5,"styles":CRACK_STYLES})
    );
    for key in ["foot", "top", "up", "noise", "damp", "surface", "tint"] {
        let e = serde_json::from_value::<Layer>(json!({"cracks":0,"styles":["wide"],key:0}))
            .unwrap_err();
        assert!(e.to_string().contains(key));
    }
    for bad in [
        json!({"cracks":-1}),
        json!({"cracks":5.01}),
        json!({"styles":[]}),
        json!({"styles":["oops"]}),
        json!({"plants":1.1}),
        json!({"width":[0.2,0.1]}),
        json!({"width":[0,2]}),
    ] {
        let mut spec = json!({"cracks":1,"styles":["wide"]});
        spec.as_object_mut()
            .unwrap()
            .extend(bad.as_object().unwrap().clone());
        plan.surfaces.get_mut("a").unwrap().layers[1] = serde_json::from_value(spec).unwrap();
        assert!(plan.build().is_err());
    }
    Ok(())
}

#[test]
fn crack_styles_validate_art_and_growth() -> Result<(), String> {
    let mut plan = example(json!([{"op":"add","min":[0,0,0],"max":[1,1,1],"paint":"a"}]));
    plan.models = serde_json::from_value(json!({"fern":{"path":"fern.glb"}})).unwrap();
    let style = json!({"like":"fork","tint":[1,0,1],"lip":0.4,
        "plants":{"models":["fern"],"every":1.2,"chance":0.6,"scale":[0.7,1.2]}});
    plan.cracks = serde_json::from_value(
        json!({"green":style,"mine":{"albedo":"a","height":"h","normal":"n","orm":"o"}}),
    )
    .unwrap();
    plan.build()?;
    let saved = serde_json::to_string(&plan).unwrap();
    assert_eq!(
        serde_json::from_str::<Plan>(&saved).unwrap().cracks,
        plan.cracks
    );
    assert!(
        plan.surface_files(std::path::Path::new("."))
            .unwrap_err()
            .contains("mine")
    );
    for (field, value, expected) in [
        ("/like", json!("unknown"), "like"),
        ("/albedo", json!("x"), "pictures"),
        ("/like", Value::Null, "pictures"),
        ("/tint", json!([-1, 1, 1]), "tint"),
        ("/lip", json!(1.1), "lip"),
        ("/plants/models", json!(["missing"]), "missing"),
        ("/plants/models", json!([]), "model"),
        ("/plants/every", json!(0), "every"),
        ("/plants/chance", json!(-0.1), "chance"),
        ("/plants/scale", json!([2, 1]), "scale"),
        ("/plants/scale", json!([0, 1]), "scale"),
    ] {
        let mut bad = style.clone();
        if field == "/albedo" {
            bad["albedo"] = value;
        } else {
            *bad.pointer_mut(field).unwrap() = value;
        }
        plan.cracks
            .insert("green".into(), serde_json::from_value(bad).unwrap());
        assert!(plan.build().unwrap_err().contains(expected));
    }
    Ok(())
}

#[test]
fn model_lod_versions_round_trip_and_are_checked() -> Result<(), String> {
    let plan = |lod: serde_json::Value| -> Plan {
        serde_json::from_value(json!({
            "version": 1, "unit": 0.5,
            "palette": {"a": [0.5, 0.5, 0.5]},
            "models": {"troll": {"path": "troll.glb", "clip": "idle", "solid": false, "lod": lod}},
            "steps": [
                {"op": "add", "min": [0, 0, 0], "max": [6, 4, 6], "paint": "a"},
                {"op": "mark", "id": "t1", "kind": "model:troll", "at": [2, 0, 2]}
            ]
        }))
        .unwrap()
    };
    let base = plan(json!([]));
    let mut custom = base.clone();
    assert!(
        serde_json::to_value(&base).unwrap()["models"]["troll"]
            .get("landmark")
            .is_none()
    );
    custom.models.get_mut("troll").unwrap().landmark = true;
    custom.models.get_mut("troll").unwrap().draw = Some(600.);
    assert!(custom.build().is_ok());
    let encoded = serde_json::to_value(&custom).unwrap();
    assert_eq!(encoded["models"]["troll"]["draw"], 600.);
    assert_eq!(serde_json::from_value::<Plan>(encoded).unwrap(), custom);
    for bad in [0., -1., f32::INFINITY, f32::NAN] {
        custom.models.get_mut("troll").unwrap().draw = Some(bad);
        assert!(custom.build().err().unwrap().contains("draw"));
    }
    let full =
        plan(json!([{"path": "troll_3k.glb", "from": 15}, {"path": "troll_1k.glb", "from": 35}]));
    assert_eq!(full.models["troll"].lod.len(), 2);
    assert_eq!(full.models["troll"].lod[0].from, 15.);
    let saved = serde_json::to_value(&full).unwrap();
    assert_eq!(
        saved["models"]["troll"]["lod"][1]["path"],
        json!("troll_1k.glb")
    );
    assert!(
        serde_json::to_value(&base).unwrap()["models"]["troll"]
            .get("lod")
            .is_none()
    );
    assert_eq!(serde_json::from_value::<Plan>(saved).unwrap(), full);
    // The compiled level does not depend on the versions.
    assert_eq!(full.build()?.glb()?, base.build()?.glb()?);
    for (lod, fault) in [
        (json!([{"path": "", "from": 15}]), "needs a path"),
        (json!([{"path": "a.glb", "from": 0}]), "above 0 and rise"),
        (
            json!([{"path": "a.glb", "from": 20}, {"path": "b.glb", "from": 15}]),
            "above 0 and rise",
        ),
        (
            json!([{"path": "a.glb", "from": 1}, {"path": "b.glb", "from": 2}, {"path": "c.glb", "from": 3},
                {"path": "d.glb", "from": 4}, {"path": "e.glb", "from": 5}]),
            "at most 4",
        ),
    ] {
        let err = plan(lod).build().err().expect("a fault");
        assert!(err.contains(fault), "{err}");
    }
    assert!(serde_json::from_value::<Plan>(json!({"version": 1, "unit": 0.5, "palette": {},
        "models": {"m": {"path": "m.glb", "lod": [{"path": "a.glb", "from": 9, "near": 1}]}}, "steps": []}))
        .is_err());
    Ok(())
}
