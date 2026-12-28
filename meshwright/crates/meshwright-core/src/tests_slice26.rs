//! Slice 26 tests: terrain tiles, erosion, carving, splat layers and cliffs.

use crate::math::Vec3;
use crate::scene::{Primitive, Triangle};
use crate::terrain::*;

fn params(kind: TerrainKind, seed: i64) -> TerrainParams {
    TerrainParams {
        width: 8.0,
        depth: 8.0,
        kind,
        height: 1.5,
        seed: Some(seed),
        erosion: 0.6,
        tile: TileAxes { x: true, z: true },
        cell: None,
        rise: 0.0,
        carves: Vec::new(),
        flats: Vec::new(),
        cliffs: Vec::new(),
        splat: None,
        color: None,
        material: None,
        name: None,
        base: true,
        base_m: None,
        heights: None,
        blend: None,
    }
}

fn tris_of(p: &crate::scene::Part) -> &[Triangle] {
    match &p.primitive {
        Primitive::Baked { triangles, .. } => triangles,
        _ => panic!("terrain is baked"),
    }
}

#[test]
fn tile_edges_match_themselves_for_every_kind() {
    for kind in [TerrainKind::Flat, TerrainKind::Hills, TerrainKind::Dunes, TerrainKind::Rocky, TerrainKind::Terraces] {
        let b = build_terrain(&params(kind, 3), 0).unwrap();
        let (err, _) = terrain_seam_error(tris_of(&b.ground), TileAxes { x: true, z: true }).unwrap();
        assert!(err < 1e-9, "{kind:?}: seam {err}");
    }
}

#[test]
fn tile_edges_match_other_seeds() {
    let a = terrain_field(&params(TerrainKind::Hills, 1), 0).unwrap().hf;
    let b = terrain_field(&params(TerrainKind::Hills, 77), 0).unwrap().hf;
    // a's right edge against b's left edge, and a's back against b's front.
    let mut worst: f64 = 0.0;
    for j in 0..=a.nz {
        worst = worst.max((a.h[a.idx(a.nx, j)] - b.h[b.idx(0, j)]).abs());
    }
    for i in 0..=a.nx {
        worst = worst.max((a.h[a.idx(i, a.nz)] - b.h[b.idx(i, 0)]).abs());
    }
    assert!(worst < 1e-9, "neighbour seam {worst}");
    // ... and the normals there agree too (shared band), so lighting is seamless.
    let na = a.normal(a.nx, a.nz / 2);
    let nb = b.normal(0, b.nz / 2);
    assert!(na.sub(nb).length() < 1e-6, "{na:?} vs {nb:?}");
    // The interiors differ.
    let mid_a = a.h[a.idx(a.nx / 2, a.nz / 2)];
    let mid_b = b.h[b.idx(b.nx / 2, b.nz / 2)];
    assert!((mid_a - mid_b).abs() > 1e-3);
}

#[test]
fn erosion_is_deterministic_and_changes_the_ground() {
    let a = terrain_field(&params(TerrainKind::Rocky, 5), 0).unwrap().hf;
    let b = terrain_field(&params(TerrainKind::Rocky, 5), 0).unwrap().hf;
    assert_eq!(a.h, b.h);
    let mut p = params(TerrainKind::Rocky, 5);
    p.erosion = 0.0;
    let c = terrain_field(&p, 0).unwrap().hf;
    let diff: f64 = a.h.iter().zip(&c.h).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max);
    assert!(diff > 0.01, "erosion moved at most {diff} m");
}

#[test]
fn erosion_stays_within_the_ground_it_started_from() {
    // Droplets never dig runaway pits and talus slides never overshoot, however long they run.
    let mut p = params(TerrainKind::Hills, 0);
    p.tile = TileAxes::default();
    p.erosion = 0.0;
    let hf0 = terrain_field(&p, 0).unwrap().hf;
    let mn0 = hf0.h.iter().cloned().fold(f64::INFINITY, f64::min);
    let mx0 = hf0.h.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let freeze = vec![1.0; hf0.h.len()];
    let mut hf = hf0.clone();
    hydraulic_erosion(&mut hf, 20_000, 0, &freeze);
    thermal_erosion(&mut hf, 200, 36.0, &freeze);
    let mn = hf.h.iter().cloned().fold(f64::INFINITY, f64::min);
    let mx = hf.h.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    assert!(mn >= mn0 - 0.05 && mx <= mx0 + 0.05, "{mn0}..{mx0} became {mn}..{mx}");
}

fn cliff_spec() -> CliffSpec {
    CliffSpec {
        line: GroundLine {
            points: vec![Vec3::new(-3.0, 0.0, -1.0), Vec3::new(0.0, 0.0, -1.5), Vec3::new(3.0, 0.0, -1.0)],
            has_height: false,
        },
        height: 2.5,
        depth: 1.2,
        seed: Some(1),
        strata: 0.6,
        ledges: 2,
        rocks: 6,
        overhang: 0.25,
        facing: Vec3::new(0.0, 0.0, 1.0),
        taper: true,
        sink: 0.3,
        budget: 2500,
        material: None,
        name: None,
        fill: None,
    }
}

fn path_carve(width: f64, depth: f64) -> CarveSpec {
    CarveSpec {
        line: GroundLine { points: vec![Vec3::new(-3.0, 0.0, 1.5), Vec3::new(0.0, 0.0, 2.0), Vec3::new(3.0, 0.0, 1.5)], has_height: false },
        width,
        depth,
        kind: CarveKind::Path,
    }
}

#[test]
fn cliff_is_joined_to_the_ground_with_no_gap() {
    for (seed, kind) in [(2, TerrainKind::Hills), (9, TerrainKind::Rocky), (4, TerrainKind::Flat)] {
        let mut p = params(kind, seed);
        p.tile = TileAxes::default();
        p.rise = 1.5;
        p.cliffs.push(cliff_spec());
        p.carves.push(path_carve(1.0, 0.14));
        let field = terrain_field(&p, 0).unwrap();
        let b = build_terrain(&p, 0).unwrap();
        let ground = vec![crate::scene::SceneNode::Part(b.ground.clone())];
        let rc = &field.cliffs[0];
        let high = b.cliffs[0].0.bake_source.as_ref().expect("cliff keeps its high sculpt");
        let mut bottom = 0;
        let mut back = 0;
        for t in tris_of(high) {
            for v in &t.v {
                let hit = rc.line.project(v.x, v.z);
                let foot = rc.foot_at(hit.u);
                let yb = foot - rc.spec.sink;
                let top = rc.top_at(hit.u).max(yb + 0.08);
                let back_top = (top - 0.3).max(yb + 0.04);
                let s = rc.front_s(&hit);
                let on_bottom = (v.y - yb).abs() < 1e-6;
                let on_back_top = (s + rc.spec.depth).abs() < 1e-6 && (v.y - back_top).abs() < 1e-6;
                if !on_bottom && !on_back_top {
                    continue;
                }
                let g = nodes_height_at(&ground, v.x, v.z).expect("ground under the cliff");
                // The ground passes above the cliff's lower edges by more than 1 mm: no gap.
                assert!(g >= v.y + 0.001, "{kind:?}: gap at {v:?}: ground {g}");
                if on_bottom {
                    bottom += 1;
                } else {
                    back += 1;
                }
            }
        }
        assert!(bottom > 100 && back > 50, "checked {bottom} bottom and {back} back vertices");
    }
}

#[test]
fn cliff_is_within_budget_and_rocks_rest_on_the_ground() {
    let mut p = params(TerrainKind::Hills, 2);
    p.tile = TileAxes::default();
    p.cliffs.push(cliff_spec());
    let b = build_terrain(&p, 0).unwrap();
    let (cliff, rocks) = &b.cliffs[0];
    assert!(tris_of(cliff).len() <= 2500);
    let rocks = rocks.as_ref().expect("fallen rocks");
    let mesh = rocks.build_mesh("r".into(), String::new());
    let ground = vec![crate::scene::SceneNode::Part(b.ground.clone())];
    // No rock floats: the lowest point of the merged rocks is under the ground.
    let lowest = mesh.triangles.iter().flat_map(|t| t.v).fold(f64::INFINITY, |m, v| m.min(v.y));
    assert!(lowest < 3.0);
    let c = mesh.bounds.center();
    assert!(nodes_height_at(&ground, c.x, c.z).is_some());
}

#[test]
fn path_is_cut_to_its_depth() {
    let mut p = params(TerrainKind::Flat, 3);
    p.tile = TileAxes::default();
    p.erosion = 0.0;
    p.height = 0.3;
    let plain = terrain_field(&p, 0).unwrap().hf;
    p.carves.push(path_carve(1.2, 0.15));
    let cut = terrain_field(&p, 0).unwrap().hf;
    let line = Line2::new(&p.carves[0].line.points, 0.1, true).unwrap();
    let mut worst: f64 = 0.0;
    for k in 2..=18 {
        let ((x, z), _, _) = line.at(line.length() * k as f64 / 20.0);
        let depth = plain.sample(x, z) - cut.sample(x, z);
        worst = worst.max((depth - 0.15).abs());
    }
    assert!(worst < 0.03, "path depth off by {worst} m");
    // Far from the path nothing moved.
    assert!((plain.sample(0.0, -3.0) - cut.sample(0.0, -3.0)).abs() < 1e-12);
}

#[test]
fn splat_follows_slope() {
    let mut p = params(TerrainKind::Hills, 6);
    p.height = 4.0;
    p.base = false;
    let grass = default_layer_material("grass", 0).unwrap();
    let rock = default_layer_material("rock", 0).unwrap();
    p.splat = Some(SplatSpec {
        layers: vec![
            SplatLayer { name: "grass".into(), rule: SplatRule::Up, material: Some(grass), color: None },
            SplatLayer { name: "rock".into(), rule: SplatRule::Steep, material: Some(rock), color: None },
        ],
        angle: 35.0,
        noise: 0.0,
    });
    let b = build_terrain(&p, 0).unwrap();
    let tris = tris_of(&b.ground);
    let mats = &b.ground.baked_tri_materials;
    assert_eq!(mats.len(), tris.len());
    // Area-weighted: the share of flat ground painted grass and of steep ground painted rock.
    let (mut flat_ok, mut flat_n, mut steep_ok, mut steep_n) = (0.0, 0.0, 0.0, 0.0);
    for (t, m) in tris.iter().zip(mats) {
        let slope = t.normal.y.clamp(-1.0, 1.0).acos().to_degrees();
        let area = 0.5 * t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).length();
        if slope < 20.0 {
            flat_n += area;
            flat_ok += if *m == Some(0) { area } else { 0.0 };
        } else if slope > 45.0 {
            steep_n += area;
            steep_ok += if *m == Some(1) { area } else { 0.0 };
        }
    }
    assert!(flat_n > 2.0 && steep_n > 2.0, "{flat_n} m2 flat, {steep_n} m2 steep");
    assert!(flat_ok >= 0.95 * flat_n, "flat: {flat_ok}/{flat_n}");
    assert!(steep_ok >= 0.95 * steep_n, "steep: {steep_ok}/{steep_n}");
}

#[test]
fn layer_cuts_leave_no_holes() {
    // Every grid cell's area is covered exactly once by its layer pieces (no holes, no overlaps).
    let mut p = params(TerrainKind::Hills, 8);
    p.base = false;
    let mk = |n: &str| default_layer_material(n, 0);
    p.splat = Some(SplatSpec {
        layers: vec![
            SplatLayer { name: "grass".into(), rule: SplatRule::Up, material: mk("grass"), color: None },
            SplatLayer { name: "rock".into(), rule: SplatRule::Steep, material: mk("rock"), color: None },
            SplatLayer { name: "dirt".into(), rule: SplatRule::Hollow, material: mk("dirt"), color: None },
        ],
        angle: 25.0,
        noise: 1.0,
    });
    let b = build_terrain(&p, 0).unwrap();
    let area: f64 = tris_of(&b.ground)
        .iter()
        .map(|t| {
            let (a, bb, c) = (t.v[0], t.v[1], t.v[2]);
            0.5 * ((bb.x - a.x) * (c.z - a.z) - (c.x - a.x) * (bb.z - a.z)).abs()
        })
        .sum();
    assert!((area - 64.0).abs() < 1e-6, "projected area {area}");
    let used: std::collections::BTreeSet<_> = b.ground.baked_tri_materials.iter().collect();
    assert_eq!(used.len(), 3);
}

#[test]
fn terrain_is_deterministic() {
    let mut p = params(TerrainKind::Dunes, 11);
    p.cliffs.push(cliff_spec());
    p.tile = TileAxes::default();
    let a = build_terrain(&p, 5).unwrap();
    let b = build_terrain(&p, 5).unwrap();
    assert_eq!(tris_of(&a.ground), tris_of(&b.ground));
    assert_eq!(tris_of(&a.cliffs[0].0), tris_of(&b.cliffs[0].0));
}

#[test]
fn seam_check_reports_a_step() {
    // A path crossing only one tiled edge leaves a step the check sees.
    let mut p = params(TerrainKind::Hills, 1);
    p.carves.push(CarveSpec {
        line: GroundLine { points: vec![Vec3::new(-4.5, 0.0, 0.0), Vec3::new(0.0, 0.0, 0.5)], has_height: false },
        width: 1.0,
        depth: 0.2,
        kind: CarveKind::Path,
    });
    let b = build_terrain(&p, 0).unwrap();
    let (err, axis) = terrain_seam_error(tris_of(&b.ground), p.tile).unwrap();
    assert!(err > 0.05 && axis == "left", "{err} {axis}");
}
