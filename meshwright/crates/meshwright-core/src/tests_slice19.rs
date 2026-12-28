use serde_json::Value;

use crate::anim::Clip;
use crate::build_asset_with_options;
use crate::collision::{ColliderSpec, CollisionMode, PartCollisionKind};
use crate::lod::LodConfig;
use crate::math::{Anchor, Color, Direction, Vec3};
use crate::render::{RenderMode, TileKind};
use crate::scene::{Asset, Group, Part, SceneNode};
use crate::style::StyleKind;
use crate::toon::DetailTag;
use crate::BuildOptions;

fn parse_glb_json(glb: &[u8]) -> Value {
    assert!(glb.len() >= 20, "glb too short");
    assert_eq!(&glb[0..4], b"glTF");
    let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    assert_eq!(&glb[16..20], b"JSON");
    serde_json::from_slice(&glb[20..20 + json_len]).expect("valid glTF JSON")
}

#[test]
fn collision_auto_manual_overrides_and_checks() {
    let oak = Color::parse("#7a5533").unwrap();
    let iron = Color::parse("#353940").unwrap();
    let base = Part::new_box(1.2, 0.8, 0.7, oak.clone(), None, Some("counter".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let post = Part::new_cylinder(0.06, 1.8, 12, vec![oak.clone()], None, Some("post".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.5, 0.0, 0.0));
    let fine_knob = Part::new_box(0.05, 0.05, 0.05, iron.clone(), None, Some("knob".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), base.bounds().at(Anchor::parse("top").unwrap()))
        .with_detail_tag(DetailTag::Fine);
    let manual_box = Part::new_box(0.4, 0.3, 0.4, iron, None, Some("extra_box".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), base.bounds().at(Anchor::parse("top").unwrap()));
    let manual_col = ColliderSpec::new(manual_box.clone(), Some("counter_col".into()), Some(PartCollisionKind::Box)).unwrap();

    let asset = Asset::new(
        "col_test".into(),
        vec![
            SceneNode::Part(base),
            SceneNode::Part(post),
            SceneNode::Part(fine_knob),
            SceneNode::Part(manual_box.collide(PartCollisionKind::None)),
            SceneNode::Collider(manual_col),
        ],
        Some(5000),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Neutral)
    .with_collision(CollisionMode::Auto { max_shapes: 8 });

    let arts = build_asset_with_options(&asset, None, RenderMode::Tile(TileKind::Collision), None, BuildOptions::default()).unwrap();
    assert!(arts.check.ok, "{:?}", arts.check.errors);
    let col_rep = arts.check.collision.as_ref().expect("collision report");
    assert_eq!(col_rep.mode, "auto");
    assert!(col_rep.shapes.len() >= 2 && col_rep.shapes.len() <= 8);
    assert!(!col_rep.shapes.iter().any(|s| s.parts.contains(&"knob".to_string())));
    assert!(col_rep.shapes.iter().any(|s| s.name == "counter_col"));
    assert!(col_rep.shapes.iter().any(|s| s.kind == "capsule"));
    let j = parse_glb_json(arts.glb.as_ref().unwrap());
    let exts = j["extensionsUsed"].as_array().unwrap();
    assert!(exts.iter().any(|v| v == "OMI_physics_body"));
    assert!(exts.iter().any(|v| v == "OMI_physics_shape"));
    let shapes = j["extensions"]["OMI_physics_shape"]["shapes"].as_array().unwrap();
    assert_eq!(shapes.len(), col_rep.shapes.len());
    assert!(arts.png.is_some());
}

#[test]
fn collision_missing_and_loose_checks_trigger() {
    let oak = Color::parse("#7a5533").unwrap();
    let platform = Part::new_box(1.4, 0.2, 1.4, oak.clone(), None, Some("platform".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .collide(PartCollisionKind::None);
    let tiny = Part::new_box(0.2, 0.2, 0.2, oak.clone(), None, Some("pillar".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), platform.bounds().at(Anchor::parse("top").unwrap()));
    let asset_missing = Asset::new(
        "col_missing".into(),
        vec![SceneNode::Part(platform), SceneNode::Part(tiny)],
        Some(500),
        None,
    )
    .unwrap()
    .with_collision(CollisionMode::Auto { max_shapes: 8 });
    let out_m = build_asset_with_options(&asset_missing, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    assert!(
        out_m.check.warnings.iter().any(|w| w.code == "collision_missing"),
        "expected collision_missing warning, got {:?}",
        out_m.check.warnings
    );

    let small = Part::new_box(0.3, 0.3, 0.3, oak.clone(), None, Some("crate".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .collide(PartCollisionKind::None);
    let giant = Part::new_box(2.0, 2.0, 2.0, oak, None, Some("giant".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let loose_col = ColliderSpec::new(giant, Some("giant_col".into()), Some(PartCollisionKind::Box)).unwrap();
    let asset_loose = Asset::new(
        "col_loose".into(),
        vec![SceneNode::Part(small), SceneNode::Collider(loose_col)],
        Some(500),
        None,
    )
    .unwrap();
    let out_l = build_asset_with_options(&asset_loose, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    assert!(
        out_l.check.warnings.iter().any(|w| w.code == "collision_loose"),
        "expected collision_loose warning, got {:?}",
        out_l.check.warnings
    );
}

#[test]
fn lod_chain_exports_four_levels_with_decreasing_triangles() {
    let stone = Color::parse("#78736a").unwrap();
    let profile = vec![
        (0.0, 0.0),
        (0.35, 0.0),
        (0.48, 0.3),
        (0.45, 0.7),
        (0.32, 1.0),
        (0.0, 1.0),
    ];
    let vase = Part::new_lathe(profile, 24, vec![stone], None, Some("urn".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let lod = LodConfig::new(vec![1.0, 0.5, 0.25, 0.1], None).unwrap();
    let asset = Asset::new("urn_lod".into(), vec![SceneNode::Part(vase)], Some(2000), None)
        .unwrap()
        .with_style(StyleKind::Neutral)
        .with_lod(Some(lod));

    let arts = build_asset_with_options(&asset, None, RenderMode::Tile(TileKind::Lod), None, BuildOptions::default()).unwrap();
    assert!(arts.check.ok, "{:?}", arts.check.errors);
    let lod_rep = arts.check.lod.as_ref().expect("lod report");
    assert_eq!(lod_rep.len(), 4);
    assert!(lod_rep[0].triangles > lod_rep[1].triangles);
    assert!(lod_rep[1].triangles >= lod_rep[2].triangles);
    assert!(lod_rep[2].triangles >= lod_rep[3].triangles);
    assert_eq!(arts.lod_glbs.len(), 2);
    assert!(arts.far_glb.is_some());
    assert!(arts.png.is_some());

    let j = parse_glb_json(arts.glb.as_ref().unwrap());
    let lod_meta = j["asset"]["extras"]["meshwright"]["lod"].as_array().unwrap();
    assert_eq!(lod_meta.len(), 4);
    assert_eq!(lod_meta[3]["file"], "urn_lod_far.glb");
}

#[test]
fn morph_targets_bend_scale_and_clip_export() {
    let canvas = Color::parse("#b54034").unwrap();
    let base = Part::new_box(1.0, 0.08, 0.6, canvas, None, Some("flap".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let bent = base.bend(35.0, Direction::Front, Direction::Up, None).unwrap();
    let morphed = base
        .morph_with_part("open".into(), bent)
        .unwrap()
        .morph_with_scale("squash".into(), [1.1, 0.8, 1.1], Anchor::parse("bottom").unwrap())
        .unwrap();

    let mut morph_tracks = std::collections::BTreeMap::new();
    morph_tracks.insert("open".to_string(), vec![(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)]);
    let clip = Clip::new_with_morphs("wave".into(), 1.0, Vec::new(), morph_tracks, true).unwrap();

    let asset = Asset::new("flap_morph".into(), vec![SceneNode::Part(morphed)], Some(2000), None)
        .unwrap()
        .with_style(StyleKind::Neutral)
        .with_clips(vec![clip])
        .unwrap();

    let arts = build_asset_with_options(&asset, None, RenderMode::Tile(TileKind::Morphs), None, BuildOptions::default()).unwrap();
    assert!(arts.check.ok, "{:?}", arts.check.errors);
    let morph_rep = arts.check.morphs.as_ref().expect("morphs report");
    assert_eq!(morph_rep.len(), 2);
    assert!(morph_rep[0].max_displacement_m > 0.01);
    assert!(morph_rep[1].max_displacement_m > 0.01);
    assert!(arts.png.is_some());

    let j = parse_glb_json(arts.glb.as_ref().unwrap());
    let mesh0 = &j["meshes"][0];
    let target_names = mesh0["extras"]["targetNames"].as_array().unwrap();
    assert_eq!(target_names.len(), 2);
    assert_eq!(target_names[0], "open");
    assert_eq!(target_names[1], "squash");
    assert_eq!(mesh0["weights"].as_array().unwrap().len(), 2);
    assert_eq!(mesh0["primitives"][0]["targets"].as_array().unwrap().len(), 2);
    let anim0 = &j["animations"][0];
    assert_eq!(anim0["name"], "wave");
    assert_eq!(anim0["channels"][0]["target"]["path"], "weights");
}

#[test]
fn lightmap_uv_and_instancing_in_glb_and_determinism() {
    let wood = Color::parse("#8a6540").unwrap();
    let crate_proto = Part::new_box(0.4, 0.3, 0.3, wood, None, Some("crate".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let row = crate_proto.repeat(5, Direction::Right, 0.42, Some("crates".into())).unwrap();

    let asset = Asset::new("crate_row".into(), vec![SceneNode::Group(row)], Some(2000), None)
        .unwrap()
        .with_style(StyleKind::Neutral)
        .with_lightmap_uv(true);

    let a1 = build_asset_with_options(&asset, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    let a2 = build_asset_with_options(&asset, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    assert!(a1.check.ok, "{:?}", a1.check.errors);
    assert_eq!(a1.glb, a2.glb, "GLB must be byte-for-byte deterministic");

    let lm = a1.check.lightmap_uv.as_ref().expect("lightmap_uv report");
    assert_eq!(lm.overlaps, 0);
    assert!(lm.charts >= 6);
    assert!(lm.packing_efficiency > 0.1);

    let inst = a1.check.instancing.as_ref().expect("instancing report");
    assert_eq!(inst.total_nodes, 5);
    assert_eq!(inst.unique_meshes, 1);
    assert_eq!(inst.meshes_saved, 4);

    let j = parse_glb_json(a1.glb.as_ref().unwrap());
    assert_eq!(j["meshes"].as_array().unwrap().len(), 1);
    assert!(j["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_1"].is_number());
    let mesh_nodes: Vec<&Value> = j["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n.get("mesh").is_some())
        .collect();
    assert_eq!(mesh_nodes.len(), 5);
    assert!(mesh_nodes.iter().all(|n| n["mesh"] == 0));
}

#[test]
fn group_library_tag_instances_identical_calls() {
    let wood = Color::parse("#8a6540").unwrap();
    let make_crate = |idx: usize, x: f64| -> Group {
        let a = Part::new_box(0.4, 0.2, 0.3, wood.clone(), None, Some(format!("base_{idx}"))).unwrap();
        let b = Part::new_box(0.4, 0.05, 0.04, wood.clone(), None, Some(format!("slat_{idx}")))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), a.bounds().at(Anchor::parse("top").unwrap()));
        Group::new(format!("crate_{idx}"), vec![SceneNode::Part(a), SceneNode::Part(b)])
            .unwrap()
            .with_library_tag(0xDEAD_BEEF_1234_5678)
            .place(Anchor::parse("bottom").unwrap(), Vec3::new(x, 0.0, 0.0))
    };

    let asset = Asset::new(
        "lib_inst".into(),
        vec![SceneNode::Group(make_crate(1, 0.0)), SceneNode::Group(make_crate(2, 0.5))],
        Some(1000),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Neutral);

    let arts = build_asset_with_options(&asset, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    let inst = arts.check.instancing.as_ref().expect("instancing report");
    assert_eq!(inst.total_nodes, 4);
    assert_eq!(inst.unique_meshes, 2);
    assert_eq!(inst.meshes_saved, 2);
}
