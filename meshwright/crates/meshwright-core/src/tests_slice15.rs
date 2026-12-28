use std::collections::HashMap;
use std::time::Instant;

use crate::cloth::{ClothEdge, ClothPinSpec, ClothSpec, CutEdgeShape};
use crate::curves::CurvePath;
use crate::material::{BaseMaterial, MaterialSpec};
use crate::math::{Color, Direction, Vec3};
use crate::render::{RenderMode, TileKind};
use crate::scene::{Asset, Part, SceneNode};
use crate::settle::{CoilSpec, SoftKind};
use crate::stuffed::{mesh_signed_volume, StuffedInput, StuffedParams, StuffedSeam, StuffedTie};
use crate::style::{BakeQuality, StyleKind};
use crate::{build_asset, build_asset_with_options, BuildOptions};

fn col(hex: &str) -> Color {
    Color::parse(hex).unwrap()
}

/// Assert a triangle mesh is closed/watertight: every quantized directed edge has a matching opposite twin.
fn assert_mesh_watertight(tris: &[crate::scene::Triangle], label: &str) {
    assert!(!tris.is_empty(), "{label}: empty mesh");
    let q = |p: Vec3| -> (i64, i64, i64) {
        (
            (p.x * 10000.0).round() as i64,
            (p.y * 10000.0).round() as i64,
            (p.z * 10000.0).round() as i64,
        )
    };
    let mut directed: HashMap<((i64, i64, i64), (i64, i64, i64)), i32> = HashMap::new();
    for t in tris {
        for e in 0..3 {
            let a = q(t.v[e]);
            let b = q(t.v[(e + 1) % 3]);
            if a == b {
                continue;
            }
            *directed.entry((a, b)).or_insert(0) += 1;
        }
    }
    let mut open_edges = 0_usize;
    for (&(a, b), &cnt) in &directed {
        let twin = directed.get(&(b, a)).copied().unwrap_or(0);
        if cnt != twin {
            open_edges += 1;
        }
    }
    assert_eq!(
        open_edges, 0,
        "{label}: expected watertight closed shell (0 open edges), found {open_edges} unmatched half-edges"
    );
}

#[test]
fn slice15_fabric_material_bases_and_stiffness_presets() {
    for name in ["cloth", "silk", "linen", "wool", "canvas", "burlap", "leather"] {
        let base = BaseMaterial::parse(name).expect(name);
        assert_eq!(base.as_str(), name);
        let stiff = ClothSpec::parse_stiffness_preset(name).expect(name);
        assert!((0.0..=1.0).contains(&stiff));
    }
    // Silk is softer than linen, which is softer than canvas/burlap/leather
    assert!(ClothSpec::parse_stiffness_preset("silk").unwrap() < ClothSpec::parse_stiffness_preset("linen").unwrap());
    assert!(ClothSpec::parse_stiffness_preset("linen").unwrap() < ClothSpec::parse_stiffness_preset("canvas").unwrap());
    assert!(ClothSpec::parse_stiffness_preset("canvas").unwrap() < ClothSpec::parse_stiffness_preset("leather").unwrap());
    // Existing Slice 8 ALL length remains 16 for backwards compatibility
    assert_eq!(BaseMaterial::ALL.len(), 16);
}

#[test]
fn slice15_cloth_pins_hold_and_byte_identical_determinism() {
    let build_once = || {
        let post = Part::new_cylinder(0.03, 1.4, 12, vec![col("#6b5239")], None, Some("rod".into()))
            .unwrap()
            .turn(90.0, Direction::Front, None)
            .place(crate::math::Anchor::parse("center").unwrap(), Vec3::new(0.0, 1.4, 0.0));
        let p_tris = post.extract_collider_tris("rod");
        let cloth = Part::new_cloth(0.70, 1.10, 0.004, 0.06, col("#9a4236"), 42, Some("drape".into()))
            .unwrap()
            .cloth_pin_to(ClothEdge::Top, Some(0.14), None, post.bounds(), "rod".into(), p_tris)
            .unwrap()
            .cloth_settle(1.0, 0.40, Vec3::new(0.0, 0.0, 0.25), None, Some(0.0))
            .unwrap();
        let asset = Asset::new(
            "hanging_drape".into(),
            vec![SceneNode::Part(post), SceneNode::Part(cloth)],
            None,
            None,
        )
        .unwrap();
        build_asset(&asset, RenderMode::None).unwrap()
    };

    let a = build_once();
    let b = build_once();
    assert!(a.check.ok);
    assert_eq!(a.glb.as_ref().unwrap(), b.glb.as_ref().unwrap(), "cloth GLB must be byte-identical");
    // Top pins stayed near y ~ 1.36 (just below rod radius 0.03 at y=1.4)
    let drape_rep = a.check.parts.iter().find(|p| p.name == "drape").unwrap();
    assert!(
        drape_rep.bounds_m.max[1] > 1.33 && drape_rep.bounds_m.max[1] < 1.42,
        "pins should hold drape near rod height, got {:?}",
        drape_rep.bounds_m
    );
    assert!(
        drape_rep.bounds_m.min[1] < 0.45,
        "bottom of drape should hang down cleanly, got {:?}",
        drape_rep.bounds_m
    );
}

#[test]
fn slice15_cloth_drapes_over_table_without_penetrating() {
    let table_top = Part::new_cylinder(0.45, 0.04, 20, vec![col("#7a5434")], None, Some("tabletop".into()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.72, 0.0));
    let leg = Part::new_cylinder(0.06, 0.72, 12, vec![col("#634227")], None, Some("pedestal".into()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::ZERO);

    let mut collider_tris = table_top.extract_collider_tris("tabletop");
    collider_tris.extend(leg.extract_collider_tris("pedestal"));

    let cloth = Part::new_cloth(1.30, 1.30, 0.005, 0.065, col("#dcd4c4"), 7, Some("tablecloth".into()))
        .unwrap()
        .turn(90.0, Direction::Left, None)
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.768, 0.0))
        .cloth_drape_over(collider_tris, vec!["tabletop".into(), "pedestal".into()])
        .unwrap()
        .cloth_settle(1.0, 0.40, Vec3::ZERO, None, Some(0.0))
        .unwrap();

    let asset = Asset::new(
        "draped_table".into(),
        vec![SceneNode::Part(leg), SceneNode::Part(table_top), SceneNode::Part(cloth)],
        None,
        None,
    )
    .unwrap();
    let scene = asset.build_scene_mesh();
    let cloth_mesh = scene.meshes.iter().find(|m| m.name == "tablecloth").unwrap();
    assert_mesh_watertight(&cloth_mesh.triangles, "tablecloth");

    // Cloth top rests on table (~0.76 m) and corners drape well below the tabletop edge (< 0.62 m)
    assert!(
        cloth_mesh.bounds.max.y >= 0.755 && cloth_mesh.bounds.max.y <= 0.80,
        "cloth top should sit cleanly on table (~0.76..0.79), got max_y={}",
        cloth_mesh.bounds.max.y
    );
    assert!(
        cloth_mesh.bounds.min.y < 0.62,
        "cloth corners should drape over tabletop edge, got min_y={}",
        cloth_mesh.bounds.min.y
    );

    let art = build_asset(&asset, RenderMode::Sheet).unwrap();
    assert!(art.check.ok);
    let through: Vec<_> = art.check.warnings.iter().filter(|w| w.code == "cloth_through").collect();
    assert!(through.is_empty(), "expected no cloth_through on draped table, got {:?}", through);
    // Pattern column should widen the base 1536x1024 sheet to 2048x1024
    let sheet_bytes = art.sheet_png.as_ref().unwrap();
    let w = u32::from_be_bytes(sheet_bytes[16..20].try_into().unwrap());
    let h = u32::from_be_bytes(sheet_bytes[20..24].try_into().unwrap());
    assert_eq!((w, h), (2048, 1024), "sheet with cloth must include 512px pattern column");
}

#[test]
fn slice15_cloth_thickness_tears_frays_tails_watertight_and_metre_uvs() {
    let cloth = Part::new_cloth(0.75, 1.50, 0.005, 0.06, col("#8f3530"), 11, Some("curtain".into()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.2, 0.0))
        .cloth_add_pins(vec![ClothPinSpec::Edge {
            edge: ClothEdge::Top,
            target: None,
        }])
        .unwrap()
        .cloth_settle(1.0, 0.45, Vec3::ZERO, None, Some(0.0))
        .unwrap()
        .cloth_tear([0.60, 0.32], 0.10, 12)
        .unwrap()
        .cloth_tear([0.30, 0.55], 0.08, 13)
        .unwrap()
        .cloth_cut_edge(ClothEdge::Bottom, CutEdgeShape::Tails, 2, None)
        .unwrap()
        .cloth_fray(ClothEdge::Bottom, 0.05, 14)
        .unwrap();

    let pm = cloth.build_mesh("curtain".into(), "test/curtain".into());
    assert_mesh_watertight(&pm.triangles, "torn_frayed_tailed_curtain");

    // Verify flat-pattern UVs stay strictly within [0, width] x [0, height] in metres
    let mut u_max = 0.0_f64;
    let mut v_max = 0.0_f64;
    for t in &pm.triangles {
        for uv in t.uv {
            assert!(uv[0] >= -1e-6 && uv[0] <= 0.75 + 1e-6, "u out of metre bounds: {}", uv[0]);
            assert!(uv[1] >= -1e-6 && uv[1] <= 1.50 + 1e-6, "v out of metre bounds: {}", uv[1]);
            u_max = u_max.max(uv[0]);
            v_max = v_max.max(uv[1]);
        }
    }
    assert!(u_max > 0.70 && v_max > 1.35, "UVs must span cloth metre dimensions");
    let pat = pm.soft_meta.as_ref().unwrap().pattern.as_ref().unwrap();
    assert_eq!(pat.tears.len(), 2);
    assert!(!pat.pins.is_empty());
}

#[test]
fn slice15_stuffed_volume_rises_with_fill_and_pile_of_three_rests_cleanly() {
    let make_pillow = |fill: f64| {
        let rect = crate::curves::rect_outline(0.50, 0.35, 0.0).unwrap();
        let params = StuffedParams {
            input: StuffedInput::Outline2D {
                points: rect,
                thickness: 0.12,
            },
            fill,
            tie: None,
            open: false,
            seam: StuffedSeam::Perimeter,
            slump: 0.4,
            settle_on_ground: true,
            colliders: Vec::new(),
            collider_names: Vec::new(),
            steps: None,
            seed: 5,
        };
        Part::new_stuffed(&params, col("#c8baa0"), Some("pillow".into())).unwrap()
    };

    let p_low = make_pillow(0.5).build_mesh("p_low".into(), "p_low".into());
    let p_mid = make_pillow(0.85).build_mesh("p_mid".into(), "p_mid".into());
    let p_high = make_pillow(1.15).build_mesh("p_high".into(), "p_high".into());

    assert_mesh_watertight(&p_low.triangles, "pillow_low");
    assert_mesh_watertight(&p_high.triangles, "pillow_high");

    let vol = |pm: &crate::scene::PartMesh| -> f64 {
        let mut s = 0.0;
        for t in &pm.triangles {
            s += t.v[0].dot(t.v[1].cross(t.v[2]));
        }
        (s / 6.0).abs()
    };
    let vl = vol(&p_low);
    let vm = vol(&p_mid);
    let vh = vol(&p_high);
    assert!(vl < vm && vm < vh, "stuffed volume must rise with fill: {vl:.5} < {vm:.5} < {vh:.5}");
    assert!(p_mid.bounds.min.y.abs() <= 0.003, "pillow should rest flush on ground, got {}", p_mid.bounds.min.y);

    // Pile of three stuffed bolsters/bundles settled in order
    let b1 = Part::new_box(0.42, 0.52, 0.34, col("#b89e78"), None, None)
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::new(-0.22, 0.0, 0.0));
    let s1 = Part::new_stuffed(
        &StuffedParams {
            input: StuffedInput::Box3D { bounds: b1.bounds() },
            fill: 0.85,
            tie: Some(StuffedTie::Top),
            open: false,
            seam: StuffedSeam::Side,
            slump: 0.5,
            settle_on_ground: true,
            colliders: Vec::new(),
            collider_names: Vec::new(),
            steps: None,
            seed: 1,
        },
        col("#b89e78"),
        Some("bundle_1".into()),
    )
    .unwrap();

    let c1 = s1.extract_collider_tris("bundle_1");
    let b2 = Part::new_box(0.42, 0.52, 0.34, col("#ae946e"), None, None)
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::new(0.24, 0.0, 0.0));
    let s2 = Part::new_stuffed(
        &StuffedParams {
            input: StuffedInput::Box3D { bounds: b2.bounds() },
            fill: 0.80,
            tie: None,
            open: true,
            seam: StuffedSeam::Side,
            slump: 0.5,
            settle_on_ground: true,
            colliders: c1.clone(),
            collider_names: vec!["bundle_1".into()],
            steps: None,
            seed: 2,
        },
        col("#ae946e"),
        Some("bundle_2".into()),
    )
    .unwrap();

    let mut c12 = c1;
    c12.extend(s2.extract_collider_tris("bundle_2"));
    let b3 = Part::new_box(0.44, 0.28, 0.34, col("#c4ab84"), None, None)
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::new(0.01, 0.50, 0.0));
    let s3 = Part::new_stuffed(
        &StuffedParams {
            input: StuffedInput::Box3D { bounds: b3.bounds() },
            fill: 0.78,
            tie: Some(StuffedTie::Left),
            open: false,
            seam: StuffedSeam::Side,
            slump: 0.5,
            settle_on_ground: true,
            colliders: c12,
            collider_names: vec!["bundle_1".into(), "bundle_2".into()],
            steps: None,
            seed: 3,
        },
        col("#c4ab84"),
        Some("bundle_3".into()),
    )
    .unwrap();

    let asset = Asset::new(
        "stuffed_pile".into(),
        vec![SceneNode::Part(s1), SceneNode::Part(s2), SceneNode::Part(s3)],
        None,
        None,
    )
    .unwrap();
    let art = build_asset(&asset, RenderMode::None).unwrap();
    assert!(art.check.ok);
    let through: Vec<_> = art.check.warnings.iter().filter(|w| w.code == "cloth_through").collect();
    assert!(through.is_empty(), "pile of three stuffed shapes should not pass through each other: {:?}", through);
    let floating: Vec<_> = art.check.warnings.iter().filter(|w| w.code == "cloth_floating").collect();
    assert!(floating.is_empty(), "pile of three stuffed shapes should all rest cleanly: {:?}", floating);
    let _ = mesh_signed_volume;
}

#[test]
fn slice15_coil_lies_flat_and_settled_rope_drapes_over_rail() {
    // 1. Flat coil lying on ground with touching turns
    let coil_path = CurvePath::new_coil(CoilSpec {
        turns: 4.5,
        outer_radius: 0.20,
        rise: 0.0,
        base_y: 0.0,
        center_xz: [0.0, 0.0],
        rope_radius_hint: 0.012,
        hung_on: None,
        hang_axis: [0.0, 0.0, 1.0],
        seed: 9,
    })
    .unwrap();
    let coiled = Part::new_rope(
        &coil_path,
        0.012,
        3.0,
        false,
        0.0,
        1.0,
        None,
        true,
        true,
        Some(0.0),
        Vec::new(),
        Vec::new(),
        false,
        Some(10),
        true,
        col("#a68c64"),
        9,
        Some("coiled_cord".into()),
    )
    .unwrap();

    let coil_asset = Asset::new("coiled_cord_asset".into(), vec![SceneNode::Part(coiled)], None, None).unwrap();
    let std_art = build_asset_with_options(
        &coil_asset,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Realistic),
            quality: BakeQuality::Draft,
            build_seed: 0,
        },
    )
    .unwrap();
    assert!(std_art.check.ok);
    assert!(
        std_art.check.warnings.iter().all(|w| w.code != "rope_floating"),
        "flat coil should not warn rope_floating: {:?}",
        std_art.check.warnings
    );

    // Final quality upgrades twisted rope to modelled strands (more triangles than smooth draft tube)
    let final_art = build_asset_with_options(
        &coil_asset,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Flat),
            quality: BakeQuality::Final,
            build_seed: 0,
        },
    )
    .unwrap();
    assert!(
        final_art.check.triangles > std_art.check.triangles,
        "final quality twisted rope should model strands ({} > {})",
        final_art.check.triangles,
        std_art.check.triangles
    );

    // 2. Settled cord draped over an elevated rail (auto scene collision)
    let post_l = Part::new_box(0.06, 0.65, 0.06, col("#6b5239"), None, Some("post_l".into()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::new(-0.35, 0.0, 0.0));
    let post_r = Part::new_box(0.06, 0.65, 0.06, col("#6b5239"), None, Some("post_r".into()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::new(0.35, 0.0, 0.0));
    let rail = Part::new_box(0.76, 0.05, 0.05, col("#6b5239"), None, Some("rail".into()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.60, 0.0));
    let line_path = CurvePath::from_points(
        vec![
            Vec3::new(0.0, 0.15, -0.35),
            Vec3::new(0.0, 0.72, 0.0),
            Vec3::new(0.0, 0.15, 0.35),
        ],
        false,
        false,
    )
    .unwrap();
    let cord = Part::new_rope(
        &line_path,
        0.010,
        2.0,
        true,
        0.10,
        1.0,
        None,
        false,
        false,
        Some(0.0),
        Vec::new(),
        Vec::new(),
        true,
        Some(10),
        true,
        col("#b0966c"),
        4,
        Some("draped_cord".into()),
    )
    .unwrap();
    let rail_asset = Asset::new(
        "rail_cord".into(),
        vec![
            SceneNode::Part(post_l),
            SceneNode::Part(post_r),
            SceneNode::Part(rail),
            SceneNode::Part(cord),
        ],
        None,
        None,
    )
    .unwrap();
    let scene = rail_asset.build_scene_mesh();
    let cord_mesh = scene.meshes.iter().find(|m| m.name == "draped_cord").unwrap();
    let meta = cord_mesh.soft_meta.as_ref().unwrap();
    assert_eq!(meta.kind, SoftKind::Rope);
    let mid_y = meta.rope_centerline[meta.rope_centerline.len() / 2].y;
    assert!(
        mid_y >= 0.64,
        "settled cord middle should rest on top of rail (y >= 0.64), got {mid_y:.4}"
    );
}

#[test]
fn slice15_all_five_checks_fire_on_bad_cases_and_1000v_cloth_is_fast() {
    // 1. cloth_stretched (>10% stretch when pins pulled far apart)
    let stretched = Part::new_cloth(0.60, 0.60, 0.004, 0.10, col("#b44438"), 1, Some("stretched".into()))
        .unwrap()
        .cloth_add_pins(vec![
            ClothPinSpec::PointUv {
                u: 0.0,
                v: 0.0,
                target: Some(Vec3::new(-0.55, 0.8, 0.0)),
                is_ring: false,
            },
            ClothPinSpec::PointUv {
                u: 1.0,
                v: 0.0,
                target: Some(Vec3::new(0.55, 0.8, 0.0)),
                is_ring: false,
            },
        ])
        .unwrap()
        .cloth_settle(1.0, 0.5, Vec3::ZERO, None, Some(0.0))
        .unwrap();
    let a1 = Asset::new("bad_stretch".into(), vec![SceneNode::Part(stretched)], None, None).unwrap();
    let r1 = build_asset(&a1, RenderMode::None).unwrap();
    assert!(
        r1.check.warnings.iter().any(|w| w.code == "cloth_stretched"),
        "expected cloth_stretched warning, got {:?}",
        r1.check.warnings
    );

    // 2. cloth_floating (stuffed shape lifted into empty mid-air)
    let floated_pillow = Part::new_stuffed(
        &StuffedParams {
            input: StuffedInput::Outline2D {
                points: crate::curves::rect_outline(0.4, 0.3, 0.0).unwrap(),
                thickness: 0.10,
            },
            fill: 0.85,
            tie: None,
            open: false,
            seam: StuffedSeam::Perimeter,
            slump: 0.3,
            settle_on_ground: true,
            colliders: Vec::new(),
            collider_names: Vec::new(),
            steps: None,
            seed: 2,
        },
        col("#d4cab8"),
        Some("floating_pillow".into()),
    )
    .unwrap()
    .move_by(0.8, 0.0, 0.0, 0.0, 0.0, 0.0);
    let a2 = Asset::new("bad_float".into(), vec![SceneNode::Part(floated_pillow)], None, None).unwrap();
    let r2 = build_asset(&a2, RenderMode::None).unwrap();
    assert!(
        r2.check.warnings.iter().any(|w| w.code == "cloth_floating"),
        "expected cloth_floating warning, got {:?}",
        r2.check.warnings
    );

    // 3. cloth_through (cloth placed squarely through a solid block without drape_over)
    let block = Part::new_box(0.50, 0.50, 0.50, col("#7a7e82"), None, Some("block".into()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let piercing = Part::new_cloth(0.70, 0.70, 0.004, 0.09, col("#b44438"), 3, Some("piercing".into()))
        .unwrap()
        .place(crate::math::Anchor::parse("center").unwrap(), Vec3::new(0.0, 0.25, 0.0));
    let a3 = Asset::new("bad_through".into(), vec![SceneNode::Part(block), SceneNode::Part(piercing)], None, None).unwrap();
    let r3 = build_asset(&a3, RenderMode::None).unwrap();
    assert!(
        r3.check.warnings.iter().any(|w| w.code == "cloth_through"),
        "expected cloth_through warning, got {:?}",
        r3.check.warnings
    );

    // 4. rope_floating (coiled cord lifted in mid-air)
    let float_coil = CurvePath::new_coil(CoilSpec {
        turns: 3.0,
        outer_radius: 0.16,
        rise: 0.0,
        base_y: 0.50,
        center_xz: [0.0, 0.0],
        rope_radius_hint: 0.01,
        hung_on: None,
        hang_axis: [0.0, 0.0, 1.0],
        seed: 1,
    })
    .unwrap();
    let float_rope = Part::new_rope(
        &float_coil,
        0.010,
        0.0,
        false,
        0.0,
        1.0,
        None,
        true,
        true,
        Some(0.0),
        Vec::new(),
        Vec::new(),
        false,
        Some(8),
        true,
        col("#a68c64"),
        1,
        Some("air_cord".into()),
    )
    .unwrap();
    let a4 = Asset::new("bad_rope".into(), vec![SceneNode::Part(float_rope)], None, None).unwrap();
    let r4 = build_asset(&a4, RenderMode::None).unwrap();
    assert!(
        r4.check.warnings.iter().any(|w| w.code == "rope_floating"),
        "expected rope_floating warning, got {:?}",
        r4.check.warnings
    );

    // 5. settle_incomplete (explicitly too few steps = 2 while falling under gravity)
    let unsettled = Part::new_cloth(0.60, 0.80, 0.004, 0.10, col("#8899aa"), 4, Some("unsettled".into()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.60, 0.0))
        .cloth_settle(1.0, 0.5, Vec3::ZERO, Some(2), Some(0.0))
        .unwrap();
    let a5 = Asset::new("bad_steps".into(), vec![SceneNode::Part(unsettled)], None, None).unwrap();
    let r5 = build_asset(&a5, RenderMode::Tile(TileKind::Pattern)).unwrap();
    assert!(
        r5.check.warnings.iter().any(|w| w.code == "settle_incomplete"),
        "expected settle_incomplete warning, got {:?}",
        r5.check.warnings
    );
    assert!(r5.png.is_some(), "pattern single tile should render PNG");

    // 6. Performance check: ~1,000-vertex cloth settles quickly (31x31 = 1024 verts)
    let t0 = Instant::now();
    let big_cloth = Part::new_cloth(1.20, 1.20, 0.004, 0.039, col("#d2c8b6"), 99, Some("perf_cloth".into()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.1, 0.0))
        .cloth_add_pins(vec![ClothPinSpec::Edge {
            edge: ClothEdge::Top,
            target: None,
        }])
        .unwrap()
        .cloth_settle(1.0, 0.45, Vec3::new(0.0, 0.0, 0.2), None, Some(0.0))
        .unwrap();
    let settle_s = t0.elapsed().as_secs_f64();
    let _ = big_cloth.build_mesh("perf_cloth".into(), "perf_cloth".into());
    // In debug test mode allow generous margin; release mode check is enforced in Python tests (< 0.5 s).
    assert!(
        settle_s < 5.0,
        "1024-vertex cloth settle took too long: {settle_s:.3}s"
    );
    let _ = MaterialSpec::new(BaseMaterial::Canvas, None, None, None, 0.0, 0.0, 1.0, 0).unwrap();
}
