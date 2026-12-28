//! Slice 23 tests: scattering copies over a surface (spacing, filters, alignment, sinking,
//! clusters, masks, paths, instancing, merging), the checks `scatter_floating`,
//! `scatter_overlap`, `scatter_empty`, and the budget that counts copies apart.

use serde_json::Value;

use crate::build_asset_with_options;
use crate::cover::{part_cover_ex_with_kind, CoverKind, CoverOutcome};
use crate::curves::CurvePath;
use crate::math::{Anchor, Color, Direction, Vec3};
use crate::render::RenderMode;
use crate::scatter::{scatter, Facing, MaskSource, Region, ScatterMask, ScatterOn, ScatterResult, ScatterSpec};
use crate::scene::{Asset, Group, Part, SceneNode};
use crate::style::StyleKind;
use crate::BuildOptions;

fn col(hex: &str) -> Color {
    Color::parse(hex).unwrap()
}

fn bottom() -> Anchor {
    Anchor::parse("bottom").unwrap()
}

/// A 1 m x 0.1 m x 1 m slab standing on the ground.
fn slab() -> Part {
    Part::new_box(1.0, 0.1, 1.0, col("#6b5a45"), None, Some("slab".into()))
        .unwrap()
        .place(bottom(), Vec3::ZERO)
}

/// A log: a cylinder of radius 0.15 m and length 1.2 m lying along X, resting on the ground.
fn log() -> Part {
    Part::new_cylinder(0.15, 1.2, 32, vec![col("#5a4632")], None, Some("log".into()))
        .unwrap()
        .turn(90.0, Direction::Front, None)
        .place(bottom(), Vec3::ZERO)
}

fn pebble() -> Part {
    Part::new_box(0.04, 0.02, 0.03, col("#8a8a80"), None, Some("pebble".into())).unwrap()
}

fn mushroom() -> Group {
    let stem = Part::new_cylinder(0.006, 0.03, 12, vec![col("#e8dcc0")], None, Some("stem".into()))
        .unwrap()
        .place(bottom(), Vec3::ZERO);
    let cap = Part::new_lathe(
        vec![(0.0, 0.0), (0.02, 0.0), (0.018, 0.008), (0.01, 0.014), (0.0, 0.016)],
        16,
        vec![col("#a0522d")],
        None,
        Some("cap".into()),
    )
    .unwrap()
    .place(bottom(), Vec3::new(0.0, 0.026, 0.0));
    Group::new("mushroom".into(), vec![SceneNode::Part(stem), SceneNode::Part(cap)]).unwrap()
}

fn group_of(r: ScatterResult) -> Group {
    match r {
        ScatterResult::Group(g) => g,
        ScatterResult::Part(_) => panic!("expected a group"),
    }
}

fn parts_of(g: &Group) -> Vec<Part> {
    let mut out = Vec::new();
    fn visit(n: &SceneNode, out: &mut Vec<Part>) {
        match n {
            SceneNode::Part(p) => out.push(p.clone()),
            SceneNode::Group(g) => g.children.iter().for_each(|c| visit(c, out)),
            _ => {}
        }
    }
    g.children.iter().for_each(|c| visit(c, &mut out));
    out
}

/// Base (bottom centre) of each copy's bounds and its up (the copy's turned +Y).
fn bases_and_ups(g: &Group) -> Vec<(Vec3, Vec3, f64)> {
    g.children
        .iter()
        .map(|c| {
            let rot = match c {
                SceneNode::Part(p) => p.transform.rot,
                SceneNode::Group(gg) => match &gg.children[0] {
                    SceneNode::Part(p) => p.transform.rot,
                    _ => panic!(),
                },
                _ => panic!(),
            };
            let b = c.bounds();
            let r = 0.5 * (b.max.x - b.min.x).max(b.max.z - b.min.z);
            (b.center(), rot.mul_vec(Vec3::new(0.0, 1.0, 0.0)), r)
        })
        .collect()
}

fn parse_glb_json(glb: &[u8]) -> Value {
    let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&glb[20..20 + json_len]).expect("valid glTF JSON")
}

fn codes(arts: &crate::BuildArtifacts) -> Vec<String> {
    arts.check.warnings.iter().chain(arts.check.errors.iter()).map(|w| w.code.clone()).collect()
}

#[test]
fn spacing_keeps_footprints_apart_and_seeds_are_deterministic() {
    let mut spec = ScatterSpec::new(vec![SceneNode::Part(pebble())], ScatterOn::Surface(SceneNode::Part(slab())));
    spec.facing = Some(Facing::Dir(Vec3::new(0.0, 1.0, 0.0)));
    spec.within = 20.0;
    spec.density = Some(150.0);
    spec.spacing = 0.02;
    spec.seed = 7;
    spec.name = Some("pebbles".into());
    let g = group_of(scatter(spec.clone()).unwrap());
    let n = g.children.len();
    assert!(n > 60, "placed {n}");
    // The pebble's footprint radius is half its 0.04 m width: centres at least 0.04 + 0.02 apart.
    let ps: Vec<Vec3> = g.children.iter().map(|c| c.bounds().center()).collect();
    let mut nearest = f64::INFINITY;
    for i in 0..n {
        for j in (i + 1)..n {
            let d = Vec3::new(ps[i].x - ps[j].x, 0.0, ps[i].z - ps[j].z).length();
            nearest = nearest.min(d);
        }
    }
    assert!(nearest >= 0.06 - 1e-6, "nearest centres {nearest}");
    // Only the top face, and inside it.
    for p in &ps {
        assert!(p.y > 0.09 && p.y < 0.13, "{p:?}");
        assert!(p.x.abs() < 0.5 && p.z.abs() < 0.5);
    }
    // Same seed, same copies; another seed, other copies.
    let again = group_of(scatter(spec.clone()).unwrap());
    let ps2: Vec<Vec3> = again.children.iter().map(|c| c.bounds().center()).collect();
    assert_eq!(ps, ps2);
    let mut other = spec.clone();
    other.seed = 8;
    let g3 = group_of(scatter(other).unwrap());
    let ps3: Vec<Vec3> = g3.children.iter().map(|c| c.bounds().center()).collect();
    assert_ne!(ps, ps3);
    // Names are the scatter's, the kind's and the copy's number.
    match &g.children[0] {
        SceneNode::Part(p) => assert_eq!(p.name.as_deref(), Some("pebbles_pebble_1")),
        _ => panic!(),
    }
    // Density is copies per square metre of usable surface (1 m2 here, minus the rim).
    let mut few = spec.clone();
    few.density = Some(20.0);
    let g4 = group_of(scatter(few).unwrap());
    assert!((15..=22).contains(&g4.children.len()), "{}", g4.children.len());
}

#[test]
fn facing_height_slope_and_avoid_filter_points() {
    // Facing up within 30 degrees on a log: every copy (aligned to the surface) points up.
    let mut spec = ScatterSpec::new(vec![SceneNode::Part(pebble())], ScatterOn::Surface(SceneNode::Part(log())));
    spec.facing = Some(Facing::Dir(Vec3::new(0.0, 1.0, 0.0)));
    spec.within = 30.0;
    spec.density = Some(400.0);
    spec.name = Some("top".into());
    let g = group_of(scatter(spec.clone()).unwrap());
    assert!(g.children.len() > 10);
    for (_, up, _) in bases_and_ups(&g) {
        assert!(up.y >= (30.0_f64).to_radians().cos() - 1e-3, "{up:?}");
    }
    // Sides of the log (normals near horizontal), below 0.2 m.
    let mut sides = spec.clone();
    sides.facing = Some(Facing::Sides);
    sides.within = 20.0;
    sides.height = Some((0.0, 0.2));
    sides.name = Some("sides".into());
    let gs = group_of(scatter(sides).unwrap());
    assert!(!gs.children.is_empty());
    for (_, up, _) in bases_and_ups(&gs) {
        assert!(up.y.abs() <= (20.0_f64).to_radians().sin() + 1e-3, "{up:?}");
    }
    for p in parts_of(&gs) {
        let b = p.bounds();
        assert!(b.min.y < 0.2 + 0.03);
    }
    // Slope: steep places only (60 to 90 degrees from flat).
    let mut steep = spec.clone();
    steep.facing = None;
    steep.slope = Some((60.0, 90.0));
    steep.name = Some("steep".into());
    for (_, up, _) in bases_and_ups(&group_of(scatter(steep).unwrap())) {
        let a = up.y.clamp(-1.0, 1.0).acos().to_degrees();
        assert!((59.0..=91.0).contains(&a), "{a}");
    }
    // Avoid: a block on top of the log keeps copies off its footprint.
    let block = Part::new_box(0.3, 0.2, 0.3, col("#333333"), None, Some("block".into()))
        .unwrap()
        .place(bottom(), Vec3::new(0.0, 0.28, 0.0));
    let mut av = spec.clone();
    av.avoid = vec![SceneNode::Part(block)];
    av.name = Some("avoided".into());
    let ga = group_of(scatter(av).unwrap());
    assert!(!ga.children.is_empty());
    for c in &ga.children {
        let p = c.bounds().center();
        assert!(p.x.abs() > 0.15 + 0.01, "copy under the block at {p:?}");
    }
}

#[test]
fn align_turns_copies_to_the_surface_and_sink_keeps_them_touching() {
    let mut spec = ScatterSpec::new(vec![SceneNode::Part(pebble())], ScatterOn::Surface(SceneNode::Part(log())));
    spec.density = Some(150.0);
    spec.facing = Some(Facing::Dir(Vec3::new(0.0, 0.0, 1.0)));
    spec.within = 70.0;
    spec.align = 1.0;
    spec.name = Some("aligned".into());
    let g = group_of(scatter(spec.clone()).unwrap());
    for (c, up, _) in bases_and_ups(&g) {
        // The surface normal at a point of the log is radial in the YZ plane.
        let radial = Vec3::new(0.0, c.y - 0.15, c.z).normalize();
        assert!(up.dot(radial) > 0.97, "up {up:?} radial {radial:?}");
    }
    let mut upright = spec.clone();
    upright.align = 0.0;
    upright.name = Some("upright".into());
    upright.facing = Some(Facing::Dir(Vec3::new(0.0, 1.0, 0.0)));
    upright.within = 50.0;
    let gu = group_of(scatter(upright.clone()).unwrap());
    for (_, up, _) in bases_and_ups(&gu) {
        assert!(up.y > 0.999, "{up:?}");
    }
    // Upright copies on a curved log sink until their base meets it: none float.
    let asset = Asset::new(
        "log_with_pebbles".into(),
        vec![SceneNode::Part(log()), SceneNode::Group(gu.clone()), SceneNode::Group(g.clone())],
        Some(200_000),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Flat);
    let arts = build_asset_with_options(&asset, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    let c = codes(&arts);
    assert!(!c.iter().any(|x| x == "scatter_floating"), "{:?}", arts.check.warnings);
    assert!(!c.iter().any(|x| x == "floating_parts"), "{:?}", arts.check.warnings);
    assert!(!c.iter().any(|x| x == "sunk_too_deep"), "{:?}", arts.check.warnings);
    // Turn and tilt: tilt leans copies by up to that many degrees.
    let mut leaning = upright.clone();
    leaning.tilt = 20.0;
    leaning.name = Some("leaning".into());
    let gl = group_of(scatter(leaning).unwrap());
    let mut most: f64 = 0.0;
    for (_, up, _) in bases_and_ups(&gl) {
        let a = up.y.clamp(-1.0, 1.0).acos().to_degrees();
        assert!(a <= 20.0 + 1e-6);
        most = most.max(a);
    }
    assert!(most > 5.0);
}

#[test]
fn copies_share_meshes_and_the_budget_counts_each_mesh_once() {
    let mut spec = ScatterSpec::new(
        vec![SceneNode::Group(mushroom()), SceneNode::Part(pebble())],
        ScatterOn::Ground(Region::Rect { center: Vec3::ZERO, width: 1.0, depth: 0.8 }),
    );
    spec.count = Some(60);
    spec.scale = (0.8, 1.2);
    spec.weights = vec![2.0, 1.0];
    spec.name = Some("floor".into());
    spec.seed = 3;
    let g = group_of(scatter(spec).unwrap());
    assert_eq!(g.children.len(), 60);
    let total: usize = parts_of(&g).iter().map(|p| p.triangle_count()).sum();
    // Unique meshes: 3 parts (stem, cap, pebble) x 4 sizes at most.
    let budget = 2000;
    assert!(total > budget, "total {total}");
    let asset = Asset::new("floor_scatter".into(), vec![SceneNode::Group(g.clone())], Some(budget), None)
        .unwrap()
        .with_style(StyleKind::Flat);
    let arts = build_asset_with_options(&asset, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    assert!(arts.check.ok, "{:?}", arts.check.errors);
    assert!(!codes(&arts).iter().any(|c| c == "over_budget"));
    let rep = arts.check.scatter.as_ref().expect("scatter report");
    assert_eq!(rep.copies, 60);
    assert_eq!(rep.copy_triangles, total);
    assert!(rep.unique_triangles < budget && rep.unique_triangles * 5 < total);
    let entry = &rep.scatters[0];
    assert_eq!(entry.name, "floor");
    assert_eq!(entry.on, "ground");
    assert_eq!(entry.kinds.values().sum::<usize>(), 60);
    assert!(entry.meshes <= 12, "{}", entry.meshes);
    assert_eq!(arts.check.triangles, total);
    // slice 19's instancing: one glTF mesh per kind and size, a node per copy part.
    let inst = arts.check.instancing.as_ref().expect("instancing");
    assert!(inst.unique_meshes <= 12, "{inst:?}");
    // Copy parts (two per mushroom, one per pebble) drawn from at most 12 meshes.
    let copy_parts = parts_of(&g).len();
    assert!(copy_parts > 60);
    assert!(inst.meshes_saved + 12 >= copy_parts, "{copy_parts} parts, {inst:?}");
    let json = parse_glb_json(arts.glb.as_ref().unwrap());
    assert!(json["meshes"].as_array().unwrap().len() <= 12);
    // Over budget once a budget is below the unique triangles: the message says how it counts.
    let tight = Asset::new("tight".into(), vec![SceneNode::Group(g)], Some(rep.unique_triangles - 1), None)
        .unwrap()
        .with_style(StyleKind::Flat);
    let arts2 = build_asset_with_options(&tight, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    let ob = arts2.check.errors.iter().find(|e| e.code == "over_budget").expect("over_budget");
    assert!(ob.message.contains("each scattered copy's mesh once"), "{}", ob.message);
}

#[test]
fn merge_joins_copies_into_one_part() {
    let mut spec = ScatterSpec::new(vec![SceneNode::Part(pebble())], ScatterOn::Surface(SceneNode::Part(slab())));
    spec.facing = Some(Facing::Dir(Vec3::new(0.0, 1.0, 0.0)));
    spec.count = Some(25);
    spec.merge = true;
    spec.name = Some("gravel".into());
    let part = match scatter(spec).unwrap() {
        ScatterResult::Part(p) => p,
        ScatterResult::Group(_) => panic!("expected one part"),
    };
    assert_eq!(part.name.as_deref(), Some("gravel"));
    assert_eq!(part.triangle_count(), 25 * 12);
    let asset = Asset::new("gravel_slab".into(), vec![SceneNode::Part(slab()), SceneNode::Part(part)], Some(400), None)
        .unwrap()
        .with_style(StyleKind::Flat);
    let arts = build_asset_with_options(&asset, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    assert!(arts.check.ok, "{:?}", arts.check.errors);
    let rep = arts.check.scatter.as_ref().unwrap();
    assert!(rep.scatters[0].merged);
    assert_eq!(rep.scatters[0].copies, 25);
    assert_eq!(rep.scatters[0].meshes, 1);
    assert!(!codes(&arts).iter().any(|c| c.starts_with("scatter_")), "{:?}", arts.check.warnings);
}

#[test]
fn checks_find_floating_overlapping_and_empty_scatters() {
    let mut spec = ScatterSpec::new(vec![SceneNode::Part(pebble())], ScatterOn::Surface(SceneNode::Part(slab())));
    spec.facing = Some(Facing::Dir(Vec3::new(0.0, 1.0, 0.0)));
    spec.count = Some(20);
    spec.name = Some("lifted".into());
    let g = group_of(scatter(spec.clone()).unwrap());
    // Lifted 5 cm after scattering: every copy floats off the slab.
    let lifted = g.translate(Vec3::new(0.0, 0.05, 0.0));
    let asset = Asset::new("lifted_asset".into(), vec![SceneNode::Part(slab()), SceneNode::Group(lifted)], None, None)
        .unwrap()
        .with_style(StyleKind::Flat);
    let arts = build_asset_with_options(&asset, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    let fl = arts.check.warnings.iter().find(|w| w.code == "scatter_floating").expect("scatter_floating");
    assert!(fl.message.contains("20 of 20 copies"), "{}", fl.message);
    assert_eq!(fl.issue_class.as_deref(), Some("defect"));
    assert_eq!(fl.node.as_deref(), Some("lifted"));

    // Negative spacing lets footprints overlap: copies pass through each other.
    let mut crowd = spec.clone();
    crowd.spacing = -0.03;
    crowd.count = Some(120);
    crowd.name = Some("crowd".into());
    let gc = group_of(scatter(crowd).unwrap());
    let asset = Asset::new("crowd_asset".into(), vec![SceneNode::Part(slab()), SceneNode::Group(gc)], None, None)
        .unwrap()
        .with_style(StyleKind::Flat);
    let arts = build_asset_with_options(&asset, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    let ov = arts.check.warnings.iter().find(|w| w.code == "scatter_overlap").expect("scatter_overlap");
    assert_eq!(ov.issue_class.as_deref(), Some("defect"));
    assert!(ov.parts.as_ref().map_or(0, |p| p.len()) >= 2);

    // Nothing above 5 m: an empty group and a scatter_empty defect that says why.
    let mut none = spec.clone();
    none.height = Some((5.0, 6.0));
    none.name = Some("nowhere".into());
    let ge = group_of(scatter(none).unwrap());
    assert!(ge.children.is_empty());
    let asset = Asset::new("empty_asset".into(), vec![SceneNode::Part(slab()), SceneNode::Group(ge)], None, None)
        .unwrap()
        .with_style(StyleKind::Flat);
    let arts = build_asset_with_options(&asset, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    assert!(arts.check.ok);
    let em = arts.check.warnings.iter().find(|w| w.code == "scatter_empty").expect("scatter_empty");
    assert!(em.message.contains("placed 0 of 20"), "{}", em.message);
    assert!(em.message.contains("outside height="), "{}", em.message);
    assert_eq!(em.issue_class.as_deref(), Some("defect"));

    // Far fewer than asked (spacing too wide): advice that names the crowding.
    let mut thin = spec.clone();
    thin.count = Some(100);
    thin.spacing = 0.3;
    thin.name = Some("thin".into());
    let gt = group_of(scatter(thin).unwrap());
    assert!(gt.children.len() < 50);
    let asset = Asset::new("thin_asset".into(), vec![SceneNode::Part(slab()), SceneNode::Group(gt)], None, None)
        .unwrap()
        .with_style(StyleKind::Flat);
    let arts = build_asset_with_options(&asset, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    let em = arts.check.warnings.iter().find(|w| w.code == "scatter_empty").expect("thin scatter_empty");
    assert_eq!(em.issue_class.as_deref(), Some("advice"));
    assert!(em.message.contains("too near another copy"), "{}", em.message);
}

#[test]
fn along_a_path_packs_copies_in_order_without_overlap() {
    let book = Part::new_box(0.03, 0.22, 0.16, col("#7a2e2e"), None, Some("book".into())).unwrap();
    let thin = Part::new_box(0.018, 0.2, 0.15, col("#2e4a7a"), None, Some("slim".into())).unwrap();
    let shelf = Part::new_box(0.9, 0.02, 0.25, col("#6b4a2b"), None, Some("shelf".into()))
        .unwrap()
        .place(bottom(), Vec3::new(0.0, 0.3, 0.0));
    let path = CurvePath::from_points(vec![Vec3::new(-0.42, 0.32, 0.0), Vec3::new(0.42, 0.32, 0.0)], false, false).unwrap();
    let mut spec = ScatterSpec::new(
        vec![SceneNode::Part(book), SceneNode::Part(thin)],
        ScatterOn::Path(vec![path.clone()], Some(SceneNode::Part(shelf.clone()))),
    );
    spec.spacing = 0.002;
    spec.turn = 0.0;
    spec.sink = 0.0;
    spec.scale = (0.9, 1.1);
    spec.name = Some("books".into());
    let g = group_of(scatter(spec.clone()).unwrap());
    let n = g.children.len();
    assert!(n >= 25, "{n}");
    let boxes: Vec<crate::math::Aabb> = g.children.iter().map(|c| c.bounds()).collect();
    for w in boxes.windows(2) {
        assert!(w[1].min.x >= w[0].max.x + 0.002 - 1e-6, "{:?} then {:?}", w[0], w[1]);
    }
    assert!(boxes[0].min.x >= -0.42 - 1e-6 && boxes[n - 1].max.x <= 0.42 + 1e-6);
    for b in &boxes {
        assert!((b.min.y - 0.32).abs() < 1e-6, "books stand on the shelf: {b:?}");
    }
    let asset = Asset::new("shelf_books".into(), vec![SceneNode::Part(shelf.clone()), SceneNode::Group(g)], None, None)
        .unwrap()
        .with_style(StyleKind::Flat);
    let arts = build_asset_with_options(&asset, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    assert!(!codes(&arts).iter().any(|c| c.starts_with("scatter_")), "{:?}", arts.check.warnings);
    // A count picks that many places along the path.
    let mut some = spec.clone();
    some.count = Some(8);
    some.name = Some("some_books".into());
    let gs = group_of(scatter(some).unwrap());
    assert_eq!(gs.children.len(), 8);
    let xs: Vec<f64> = gs.children.iter().map(|c| c.bounds().center().x).collect();
    assert!(xs.windows(2).all(|w| w[0] < w[1]), "left to right: {xs:?}");

    // Several paths in one call (a shelf each): copies along both, one set of meshes for all.
    let upper = Part::new_box(0.9, 0.02, 0.25, col("#6b4a2b"), None, Some("upper".into()))
        .unwrap()
        .place(bottom(), Vec3::new(0.0, 0.7, 0.0));
    let upper_path =
        CurvePath::from_points(vec![Vec3::new(-0.42, 0.72, 0.0), Vec3::new(0.42, 0.72, 0.0)], false, false).unwrap();
    let both = Group::new("both".into(), vec![SceneNode::Part(shelf.clone()), SceneNode::Part(upper.clone())]).unwrap();
    let mut two = spec.clone();
    two.on = ScatterOn::Path(vec![path.clone(), upper_path], Some(SceneNode::Group(both)));
    two.name = Some("two_rows".into());
    let g2 = group_of(scatter(two).unwrap());
    let low = g2.children.iter().filter(|c| (c.bounds().min.y - 0.32).abs() < 1e-6).count();
    let high = g2.children.iter().filter(|c| (c.bounds().min.y - 0.72).abs() < 1e-6).count();
    assert!(low >= 25 && high >= 25 && low + high == g2.children.len(), "{low} + {high}");
    let ids: std::collections::HashSet<u64> = parts_of(&g2).iter().map(|p| p.game.source_id).collect();
    assert!(ids.len() <= 2 * crate::scatter::SCALE_STEPS, "{} meshes", ids.len());
    let asset = Asset::new(
        "two_shelves".into(),
        vec![SceneNode::Part(shelf), SceneNode::Part(upper), SceneNode::Group(g2)],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Flat);
    let arts = build_asset_with_options(&asset, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    assert!(!codes(&arts).iter().any(|c| c.starts_with("scatter_")), "{:?}", arts.check.warnings);
}

#[test]
fn copies_on_the_ground_are_held_by_it_but_loose_parts_still_float() {
    let mut spec = ScatterSpec::new(
        vec![SceneNode::Part(pebble())],
        ScatterOn::Ground(Region::Disc { center: Vec3::ZERO, radius: 0.6 }),
    );
    spec.count = Some(15);
    spec.spacing = 0.05;
    spec.name = Some("gravel".into());
    let g = group_of(scatter(spec).unwrap());
    let asset = Asset::new(
        "gravel_and_slab".into(),
        vec![SceneNode::Part(slab().place(bottom(), Vec3::new(2.0, 0.0, 0.0))), SceneNode::Group(g)],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Flat);
    let arts = build_asset_with_options(&asset, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    let c = codes(&arts);
    assert!(!c.iter().any(|x| x == "floating_parts" || x == "scatter_floating"), "{:?}", arts.check.warnings);
    // Without a ground scatter, two loose parts on the ground are two pieces, as before.
    let loose = Asset::new(
        "two_slabs".into(),
        vec![
            SceneNode::Part(slab()),
            SceneNode::Part(
                Part::new_box(0.3, 0.1, 0.3, col("#6b5a45"), None, Some("other".into()))
                    .unwrap()
                    .place(bottom(), Vec3::new(2.0, 0.0, 0.0)),
            ),
        ],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Flat);
    let arts = build_asset_with_options(&loose, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    assert!(codes(&arts).iter().any(|x| x == "floating_parts"), "{:?}", arts.check.warnings);
}

#[test]
fn clusters_and_cover_masks_choose_where_copies_go() {
    // Clusters: every copy within the cluster radius of a centre (3 centres, 0.08 m).
    let mut spec = ScatterSpec::new(vec![SceneNode::Part(pebble())], ScatterOn::Surface(SceneNode::Part(slab())));
    spec.facing = Some(Facing::Dir(Vec3::new(0.0, 1.0, 0.0)));
    spec.within = 10.0;
    spec.density = Some(600.0);
    spec.spacing = 0.003;
    spec.clusters = Some((3, 0.08));
    spec.name = Some("clumps".into());
    let g = group_of(scatter(spec.clone()).unwrap());
    let ps: Vec<Vec3> = g.children.iter().map(|c| c.bounds().center()).collect();
    assert!(ps.len() >= 6, "{}", ps.len());
    // Group the copies by nearness: at most three clumps, each under 0.17 m across.
    let mut clumps: Vec<Vec<Vec3>> = Vec::new();
    for p in &ps {
        match clumps.iter_mut().find(|c| c.iter().any(|q| q.sub(*p).length() < 0.17)) {
            Some(c) => c.push(*p),
            None => clumps.push(vec![*p]),
        }
    }
    assert!(clumps.len() <= 3, "{} clumps", clumps.len());

    // Masks: a soft moss cover on the slab's top; copies go on it, or off it.
    let mossy = match part_cover_ex_with_kind(
        &slab(),
        col("#4f6b2a"),
        Direction::Up,
        30.0,
        0.5,
        0.4,
        0.0,
        0.15,
        false,
        CoverKind::Moss,
        Some(11),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Part(p) => p,
        CoverOutcome::Group(_) => panic!(),
    };
    let weight = |p: Vec3| {
        crate::cover::eval_soft_covers_mask_at(&mossy.soft_covers, &[], p, Vec3::new(0.0, 1.0, 0.0), 0.0, 1.0, None, None)
    };
    let mut on = ScatterSpec::new(vec![SceneNode::Part(pebble())], ScatterOn::Surface(SceneNode::Part(mossy.clone())));
    on.facing = Some(Facing::Dir(Vec3::new(0.0, 1.0, 0.0)));
    on.within = 10.0;
    on.density = Some(200.0);
    on.masks = vec![ScatterMask { source: MaskSource::Cover, invert: false }];
    on.name = Some("on_moss".into());
    let off_spec = {
        let mut s = on.clone();
        s.masks = vec![ScatterMask { source: MaskSource::Cover, invert: true }];
        s.name = Some("off_moss".into());
        s
    };
    let g_on = group_of(scatter(on.clone()).unwrap());
    let g_off = group_of(scatter(off_spec).unwrap());
    assert!(!g_on.children.is_empty() && !g_off.children.is_empty());
    let mean = |g: &Group| {
        let ws: Vec<f64> = g
            .children
            .iter()
            .map(|c| {
                let b = c.bounds();
                weight(Vec3::new(b.center().x, 0.1, b.center().z)) as f64
            })
            .collect();
        ws.iter().sum::<f64>() / ws.len() as f64
    };
    let (m_on, m_off) = (mean(&g_on), mean(&g_off));
    assert!(m_on > 0.5 && m_off < 0.25, "on {m_on}, off {m_off}");
    // A cover mask on a part without one says so.
    let mut bad = on.clone();
    bad.on = ScatterOn::Surface(SceneNode::Part(slab()));
    let err = scatter(bad).unwrap_err();
    assert!(err.contains("needs a soft cover"), "{err}");
}

#[test]
fn invalid_arguments_say_what_to_give() {
    let base = ScatterSpec::new(vec![SceneNode::Part(pebble())], ScatterOn::Surface(SceneNode::Part(slab())));
    let mut s = base.clone();
    s.align = 1.5;
    assert!(scatter(s).unwrap_err().contains("align"));
    let mut s = base.clone();
    s.scale = (1.2, 0.8);
    assert!(scatter(s).unwrap_err().contains("scale"));
    let mut s = base.clone();
    s.weights = vec![1.0, 2.0];
    assert!(scatter(s).unwrap_err().contains("weights"));
    let mut s = base.clone();
    s.sink = 0.5;
    assert!(scatter(s).unwrap_err().contains("sink"));
    let mut s = base.clone();
    s.on = ScatterOn::Path(
        vec![CurvePath::from_points(vec![Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0)], false, false).unwrap()],
        None,
    );
    s.facing = Some(Facing::Sides);
    assert!(scatter(s).unwrap_err().contains("along="));
    let mut s = base;
    s.kinds = vec![];
    s.weights = vec![];
    assert!(scatter(s).unwrap_err().contains("at least one"));
}

#[test]
fn earlier_assets_report_no_scatter_and_count_budget_as_before() {
    let a = Asset::new("plain".into(), vec![SceneNode::Part(slab())], Some(10), None)
        .unwrap()
        .with_style(StyleKind::Flat);
    let arts = build_asset_with_options(&a, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    assert!(arts.check.scatter.is_none());
    let ob = arts.check.errors.iter().find(|e| e.code == "over_budget").unwrap();
    assert_eq!(ob.message, "Asset 'plain' has 12 triangles, exceeding budget of 10 by 2 triangles.");
    let json = serde_json::to_value(&arts.check).unwrap();
    assert!(json.get("scatter").is_none());
}
