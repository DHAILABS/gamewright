//! Slice 23c tests: terrain findings (height_at grid, heights=, cliffs clipped to the tile, the stream
//! winning where a path crosses it, fords).

use crate::math::Vec3;
use crate::scene::{Primitive, SceneNode, Triangle};
use crate::terrain::*;
use crate::terrain_shape::HeightGrid;

fn params(kind: TerrainKind) -> TerrainParams {
    TerrainParams {
        width: 8.0,
        depth: 8.0,
        kind,
        height: 1.5,
        seed: Some(4),
        erosion: 0.3,
        tile: TileAxes { x: false, z: false },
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

fn line(pts: &[(f64, f64)]) -> GroundLine {
    GroundLine { points: pts.iter().map(|&(x, z)| Vec3::new(x, 0.0, z)).collect(), has_height: false }
}

fn carve(pts: &[(f64, f64)], width: f64, depth: f64, kind: CarveKind) -> CarveSpec {
    CarveSpec { line: line(pts), width, depth, kind }
}

fn cliff(pts: &[(f64, f64)], fill: Option<f64>) -> CliffSpec {
    CliffSpec {
        line: line(pts),
        height: 2.5,
        depth: 1.2,
        seed: Some(1),
        strata: 0.6,
        ledges: 2,
        rocks: 0,
        overhang: 0.25,
        facing: Vec3::new(0.0, 0.0, 1.0),
        taper: false,
        sink: 0.3,
        budget: 2500,
        material: None,
        name: None,
        fill,
    }
}

#[test]
fn height_at_grid_matches_every_triangle() {
    let mut p = params(TerrainKind::Rocky);
    p.carves.push(carve(&[(-4.0, -0.5), (4.0, 0.5)], 1.3, 0.22, CarveKind::Stream));
    p.carves.push(carve(&[(0.3, 4.0), (-0.4, -4.0)], 0.8, 0.06, CarveKind::Path));
    let b = build_terrain(&p, 0).unwrap();
    let mesh = b.ground.build_mesh(String::new(), String::new());
    let nodes = vec![SceneNode::Part(b.ground.clone())];
    let mut worst: f64 = 0.0;
    for j in 0..40 {
        for i in 0..40 {
            let (x, z) = (-3.97 + i as f64 * 0.2037, -3.95 + j as f64 * 0.2029);
            let brute = mesh.triangles.iter().filter_map(|t| tri_height_at(&t.v, x, z)).fold(None, |b: Option<f64>, y| {
                Some(b.map_or(y, |b| b.max(y)))
            });
            let fast = nodes_height_at(&nodes, x, z);
            assert_eq!(brute.is_some(), fast.is_some(), "({x}, {z})");
            if let (Some(a), Some(b)) = (brute, fast) {
                worst = worst.max((a - b).abs());
            }
        }
    }
    assert!(worst < 1e-12, "worst {worst}");
    // Off the tile there is no ground.
    assert_eq!(nodes_height_at(&nodes, 9.0, 0.0), None);
}

#[test]
fn heights_grid_sets_the_ground() {
    let mut p = params(TerrainKind::Hills);
    p.erosion = 0.0;
    // A ramp from 0 at the left (-x) to 2 m at the right, the same on every row.
    p.heights = Some(HeightGrid::new(2, 2, vec![0.0, 2.0, 0.0, 2.0]).unwrap());
    let f = terrain_field(&p, 0).unwrap().hf;
    let mut worst: f64 = 0.0;
    for j in 0..=f.nz {
        for i in 0..=f.nx {
            let (x, _) = f.pos(i, j);
            worst = worst.max((f.h[f.idx(i, j)] - (x / 8.0 + 0.5) * 2.0).abs());
        }
    }
    assert!(worst < 1e-9, "worst {worst}");
    assert!(HeightGrid::new(1, 3, vec![0.0; 3]).is_err());
    assert!(HeightGrid::new(2, 2, vec![0.0, f64::NAN, 0.0, 0.0]).is_err());
}

#[test]
fn flatten_blend_reaches_as_far_as_asked() {
    let reach = |blend: Option<f64>| {
        let mut p = params(TerrainKind::Flat);
        p.erosion = 0.0;
        p.height = 0.0;
        p.blend = blend;
        p.flats.push(FlatSpec::Circle { x: 0.0, z: 0.0, radius: 0.5, y: Some(1.0) });
        let f = terrain_field(&p, 0).unwrap().hf;
        // Farthest vertex the flatten still lifts.
        let mut far: f64 = 0.0;
        for j in 0..=f.nz {
            for i in 0..=f.nx {
                let (x, z) = f.pos(i, j);
                if f.h[f.idx(i, j)] > 1e-6 {
                    far = far.max((x * x + z * z).sqrt());
                }
            }
        }
        far
    };
    let (default, wide) = (reach(None), reach(Some(2.0)));
    assert!(default < 0.5 + 0.6 + 0.01, "default {default}");
    assert!(wide > 2.2 && wide < 0.5 + 2.0 + 0.01, "wide {wide}");
}

#[test]
fn a_cliff_past_the_tile_is_clipped_flush_with_its_walls() {
    let mut p = params(TerrainKind::Hills);
    p.cliffs.push(cliff(&[(-5.5, -1.0), (0.0, -1.5), (5.5, -1.0)], None));
    let b = build_terrain(&p, 0).unwrap();
    let (c, _) = &b.cliffs[0];
    let mut max_x: f64 = 0.0;
    let mut at_wall = 0;
    for t in tris_of(c) {
        for v in t.v {
            max_x = max_x.max(v.x.abs());
            if v.x.abs() > 4.0 - 0.002 {
                at_wall += 1;
            }
        }
    }
    assert!(max_x <= 4.0, "cliff reaches x = {max_x}");
    assert!(at_wall > 10, "the cut stands at the wall ({at_wall} corners there)");
    let bad = same_way_edges(tris_of(c));
    assert!(bad.is_empty(), "{} edges run the same way in two faces, e.g. {:?}", bad.len(), &bad[..bad.len().min(4)]);
}

/// Edges two faces run the same way (a fold or a flipped face), as quantised end points.
fn same_way_edges(tris: &[Triangle]) -> Vec<([i64; 3], [i64; 3])> {
    use std::collections::HashMap;
    let q = |v: Vec3| [(v.x * 1e5).round() as i64, (v.y * 1e5).round() as i64, (v.z * 1e5).round() as i64];
    let mut seen: HashMap<([i64; 3], [i64; 3]), usize> = HashMap::new();
    for t in tris {
        for i in 0..3 {
            let (a, b) = (q(t.v[i]), q(t.v[(i + 1) % 3]));
            if a != b {
                *seen.entry((a, b)).or_default() += 1;
            }
        }
    }
    seen.into_iter().filter(|(_, n)| *n > 1).map(|(e, _)| e).collect()
}

#[test]
fn a_cliff_cut_by_two_walls_keeps_one_winding() {
    let mut p = params(TerrainKind::Hills);
    p.width = 9.0;
    p.depth = 9.0;
    p.rise = 2.6;
    let mut c = cliff(&[(-5.5, -0.8), (-4.5, -0.9), (-3.4, -1.0), (-1.7, -2.0), (-0.5, -3.4), (-0.4, -4.5), (-0.35, -5.5)], None);
    c.height = 2.4;
    c.depth = 1.3;
    c.taper = true;
    c.rocks = 5;
    c.overhang = 0.2;
    c.strata = 0.7;
    c.budget = 2000;
    p.cliffs.push(c);
    let b = build_terrain(&p, 0).unwrap();
    let (c, _) = &b.cliffs[0];
    let bad = same_way_edges(tris_of(c));
    assert!(bad.is_empty(), "{} edges run the same way in two faces, e.g. {:?}", bad.len(), &bad[..bad.len().min(6)]);
    let high = c.bake_source.as_ref().map(|h| volume(tris_of(h))).unwrap_or(0.0);
    let mut whole = p.clone();
    whole.width = 30.0;
    whole.depth = 30.0;
    let uncut = volume(tris_of(&build_terrain(&whole, 0).unwrap().cliffs[0].0));
    assert!(high > 0.0 && uncut > 0.0);
    assert!(volume(tris_of(c)) > 0.0, "the cut cliff faces outward");
}

/// Signed volume of a closed soup (positive when its faces point outward).
fn volume(tris: &[Triangle]) -> f64 {
    tris.iter().map(|t| t.v[0].dot(t.v[1].cross(t.v[2])) / 6.0).sum()
}

#[test]
fn the_ground_behind_a_cliff_stays_at_its_top_across_the_tile() {
    let mut p = params(TerrainKind::Flat);
    p.erosion = 0.0;
    p.height = 0.0;
    p.cliffs.push(cliff(&[(-4.0, 0.0), (4.0, 0.0)], None));
    let full = terrain_field(&p, 0).unwrap().hf;
    p.cliffs[0].fill = Some(0.5);
    let short = terrain_field(&p, 0).unwrap().hf;
    // The back corner of the tile, far behind the cliff.
    let k = full.idx(0, 0);
    assert!(full.h[k] > 2.0, "full fill {}", full.h[k]);
    assert!(short.h[k] < full.h[k] - 0.25, "fill=0.5 falls away ({} vs {})", short.h[k], full.h[k]);
}

#[test]
fn the_stream_wins_where_a_path_crosses_it_and_a_ford_paves_it() {
    let stream = carve(&[(-4.0, 0.0), (4.0, 0.0)], 1.4, 0.3, CarveKind::Stream);
    let path = |kind| carve(&[(0.0, 4.0), (0.0, -4.0)], 0.9, 0.06, kind);
    let mut p = params(TerrainKind::Flat);
    p.erosion = 0.0;
    p.height = 0.0;
    p.carves = vec![stream.clone()];
    let alone = terrain_field(&p, 0).unwrap().hf;
    p.carves = vec![stream.clone(), path(CarveKind::Path)];
    let crossed = terrain_field(&p, 0).unwrap().hf;
    let (i, j) = (alone.nx / 2, alone.nz / 2);
    let k = alone.idx(i, j);
    assert!((crossed.h[k] - alone.h[k]).abs() < 1e-3, "bed {} vs {}", crossed.h[k], alone.h[k]);
    // A ford stays a crossing: it is no deeper than the stream and makes a shallower bed.
    p.carves = vec![stream, path(CarveKind::Ford)];
    let ford = terrain_field(&p, 0).unwrap().hf;
    assert!(ford.h[k] > alone.h[k] + 0.05, "ford {} vs bed {}", ford.h[k], alone.h[k]);
}

#[test]
fn a_cliff_inside_the_tile_has_no_folds() {
    for (pts, budget) in [(vec![(-3.5, -0.8), (-1.7, -2.0), (-0.5, -3.4)], 2000usize), (vec![(-3.0, -1.0), (0.0, -1.5), (3.0, -1.0)], 2500)] {
        let mut p = params(TerrainKind::Hills);
        p.width = 9.0;
        p.depth = 9.0;
        let mut c = cliff(&pts, None);
        c.taper = true;
        c.budget = budget;
        p.cliffs.push(c);
        let b = build_terrain(&p, 0).unwrap();
        assert!(same_way_edges(tris_of(&b.cliffs[0].0)).is_empty());
    }
}

#[test]
fn a_cut_cliff_has_no_inside_out_piece() {
    let half = 4.5;
    let stream = [(1.6, -half), (1.6, -3.2), (0.7, -1.4), (0.3, 0.4), (0.0, 1.8), (-1.1, 3.3), (-1.1, half)];
    let a = (0.3 + 1.25 * 0.98, 0.4 + 1.25 * 0.2);
    let bb = (0.3 - 1.25 * 0.98, 0.4 - 1.25 * 0.2);
    let path = [(half, 2.4), (3.2, 1.5), a, bb, (-2.4, -0.1), (-3.5, 0.3), (-half, 0.6)];
    for seed in 0..3i64 {
        let mut p = params(TerrainKind::Hills);
        p.width = 9.0;
        p.depth = 9.0;
        p.height = 0.5;
        p.erosion = 0.5;
        p.cell = Some(0.19);
        p.rise = 2.6;
        p.seed = Some(seed);
        p.base_m = Some(0.05);
        p.carves = vec![carve(&stream, 1.7, 0.36, CarveKind::Stream), carve(&path, 0.95, 0.07, CarveKind::Path)];
        let mut c = cliff(&[(-5.5, -0.8), (-4.5, -0.9), (-3.4, -1.0), (-1.7, -2.0), (-0.5, -3.4), (-0.4, -4.5), (-0.35, -5.5)], None);
        c.height = 2.4;
        c.depth = 1.3;
        c.taper = true;
        c.rocks = 5;
        c.overhang = 0.2;
        c.strata = 0.7;
        c.budget = 2000;
        c.seed = Some(seed);
        p.cliffs.push(c);
        let b = build_terrain(&p, 0).unwrap();
        let c = &b.cliffs[0].0;
        let ps = pieces(tris_of(c));
        assert!(ps.iter().all(|p| p.1 > 0.0), "seed {seed}: {ps:?}");
    }
}

/// (triangles, volume about own centre) of each edge-connected piece.
fn pieces(tris: &[Triangle]) -> Vec<(usize, f64)> {
    use std::collections::HashMap;
    let q = |v: Vec3| [(v.x * 1e5).round() as i64, (v.y * 1e5).round() as i64, (v.z * 1e5).round() as i64];
    let mut by_edge: HashMap<([i64; 3], [i64; 3]), Vec<usize>> = HashMap::new();
    for (i, t) in tris.iter().enumerate() {
        for e in 0..3 {
            let (a, b) = (q(t.v[e]), q(t.v[(e + 1) % 3]));
            let k = if a < b { (a, b) } else { (b, a) };
            by_edge.entry(k).or_default().push(i);
        }
    }
    let mut seen = vec![false; tris.len()];
    let mut out = Vec::new();
    for s in 0..tris.len() {
        if seen[s] { continue; }
        seen[s] = true;
        let mut st = vec![s];
        let mut comp = vec![];
        while let Some(u) = st.pop() {
            comp.push(u);
            let t = &tris[u];
            for e in 0..3 {
                let (a, b) = (q(t.v[e]), q(t.v[(e + 1) % 3]));
                let k = if a < b { (a, b) } else { (b, a) };
                for &v in &by_edge[&k] { if !seen[v] { seen[v] = true; st.push(v); } }
            }
        }
        let c = comp.iter().fold(Vec3::ZERO, |s, &i| s.add(tris[i].v[0])).scale(1.0 / comp.len() as f64);
        let vol: f64 = comp.iter().map(|&i| { let t = &tris[i]; t.v[0].sub(c).dot(t.v[1].sub(c).cross(t.v[2].sub(c))) / 6.0 }).sum();
        out.push((comp.len(), vol));
    }
    out
}
