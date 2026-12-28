//! Slice 23b: findings from deformers, scatter and the day's pictures (scattered copies seen as
//! copies, a scatter that falls short, recessed lathe profiles, toon outlines on small parts,
//! clear liquid tint, the cliff's plan).

use crate::math::{Color, Vec3};
use crate::pbr::StudioIbl;
use crate::scene::{Asset, Part, PartKind, SceneNode};
use crate::terrain::*;
use crate::transparent::{shade_transparent_linear, OpticalMaterialProps};

fn grey() -> Color {
    Color::parse("#888888").unwrap()
}

fn lathe(profile: Vec<(f64, f64)>, wall: Option<f64>) -> Result<Part, String> {
    Part::new_lathe_ex(profile, Some(24), false, None, wall, vec![grey()], None, Some("l".into()), PartKind::Lathe)
}

/// A drum with its lid set 12 mm below the rim: up the outside, over the rim, down the inside,
/// in across the recessed lid.
fn recessed_drum() -> Vec<(f64, f64)> {
    vec![(0.0, 0.0), (0.29, 0.0), (0.29, 0.88), (0.282, 0.88), (0.282, 0.868), (0.0, 0.868)]
}

#[test]
fn a_lathe_profile_may_turn_back_down_with_right_normals() {
    let part = lathe(recessed_drum(), None).expect("a recessed lid builds");
    let mesh = part.build_mesh("drum".into(), String::new());
    let c = mesh.bounds.center();
    let (mut inner_wall, mut lid, mut rim) = (0, 0, 0);
    for t in &mesh.triangles {
        let m = t.v[0].add(t.v[1]).add(t.v[2]).scale(1.0 / 3.0);
        let r = (m.x * m.x + m.z * m.z).sqrt();
        let y = m.y - c.y + 0.44; // height in the profile
        if (y - 0.874).abs() < 0.005 && r > 0.270 && r < 0.2815 + 0.003 && t.normal.y.abs() < 0.2 {
            // The rim's inner wall faces the axis.
            let radial = Vec3::new(m.x, 0.0, m.z).normalize();
            assert!(t.normal.dot(radial) < -0.9, "inner wall faces the axis: {:?}", t.normal);
            inner_wall += 1;
        } else if (y - 0.868).abs() < 1e-6 && r < 0.27 {
            assert!(t.normal.y > 0.99, "the recessed lid faces up: {:?}", t.normal);
            lid += 1;
        } else if (y - 0.88).abs() < 1e-6 {
            assert!(t.normal.y > 0.99, "the rim top faces up");
            rim += 1;
        }
        // Its UVs follow the profile's arc length (finite, no fold-over to NaN).
        for uv in &t.uv {
            assert!(uv[0].is_finite() && uv[1].is_finite());
        }
    }
    assert!(inner_wall >= 24 && lid >= 22 && rim >= 24, "inner {inner_wall} lid {lid} rim {rim}");
    // A closed, consistently wound solid: its signed volume is the drum's minus the recess.
    let vol: f64 = mesh
        .triangles
        .iter()
        .map(|t| t.v[0].dot(t.v[1].cross(t.v[2])) / 6.0)
        .sum();
    assert!(vol > 0.0, "outward winding, volume {vol}");
}

#[test]
fn a_crossing_profile_is_refused_with_its_points_named() {
    // The inner wall comes back out past the outside: it crosses the outer wall.
    let err = lathe(vec![(0.0, 0.0), (0.2, 0.0), (0.2, 0.5), (0.1, 0.5), (0.3, 0.3), (0.0, 0.3)], None).unwrap_err();
    assert!(err.contains("crosses itself"), "{err}");
    assert!(err.contains("profile[1]-profile[2]") && err.contains("profile[3]-profile[4]"), "{err}");
    assert!(err.contains("(0.2, 0.4)"), "names the crossing point: {err}");
}

#[test]
fn wall_hollows_a_profile_that_turns_back_down() {
    // A bottle with a punt (its base pushed up into the body), open at the top.
    let bottle = vec![(0.0, 0.03), (0.02, 0.0), (0.05, 0.0), (0.05, 0.2), (0.02, 0.26), (0.02, 0.3)];
    let p = lathe(bottle.clone(), Some(0.004)).expect("wall= works on a recessed profile");
    let m = p.build_mesh("b".into(), String::new());
    assert!(m.triangles.len() > 100);
    let vol: f64 = m.triangles.iter().map(|t| t.v[0].dot(t.v[1].cross(t.v[2])) / 6.0).sum();
    let solid = lathe(bottle, None).unwrap().build_mesh("s".into(), String::new());
    let vol_solid: f64 = solid.triangles.iter().map(|t| t.v[0].dot(t.v[1].cross(t.v[2])) / 6.0).sum();
    assert!(vol > 0.0 && vol < 0.4 * vol_solid, "a thin shell: {vol} of {vol_solid}");
    // Too thick a wall for the punt is refused, not built inside out.
    let err = lathe(vec![(0.0, 0.03), (0.02, 0.0), (0.05, 0.0), (0.05, 0.2), (0.02, 0.3)], Some(0.03)).unwrap_err();
    assert!(err.contains("wall"), "{err}");
}

#[test]
fn profiles_that_only_rise_are_not_checked_for_crossings() {
    // A profile that only rises never takes the new paths; even one whose rim folds back flat
    // at one height (allowed before) still builds.
    for prof in [
        vec![(0.3, 0.0), (0.3, 1.0)],
        vec![(0.0, 0.0), (0.2, 0.0), (0.25, 0.4), (0.1, 0.4), (0.0, 0.6)],
        vec![(0.0, 0.0), (0.3, 0.0), (0.3, 0.5), (0.1, 0.5), (0.2, 0.5), (0.0, 0.7)],
    ] {
        assert!(!crate::lathe_profile::heights_decrease(&prof));
        lathe(prof, None).expect("builds as before");
    }
}

// ---------------------------------------------------------------------------------------------
// Toon outlines on small parts
// ---------------------------------------------------------------------------------------------

#[test]
fn small_parts_get_thinner_toon_outlines_and_tiny_ones_none() {
    let big = Part::new_box(2.0, 1.0, 1.0, grey(), None, Some("slab".into())).unwrap();
    let pebble = Part::new_box(0.05, 0.03, 0.04, grey(), None, Some("pebble".into()))
        .unwrap()
        .translate(Vec3::new(0.0, 0.6, 0.0));
    let speck = Part::new_box(0.012, 0.012, 0.012, grey(), None, Some("speck".into()))
        .unwrap()
        .translate(Vec3::new(0.3, 0.6, 0.0));
    let mut fixed = Part::new_box(0.05, 0.03, 0.04, grey(), None, Some("fixed".into()))
        .unwrap()
        .translate(Vec3::new(-0.3, 0.6, 0.0));
    fixed.outline = crate::outline::OutlineOverride::Width(0.02);
    let asset = Asset::new(
        "outlines".into(),
        vec![SceneNode::Part(big), SceneNode::Part(pebble), SceneNode::Part(speck), SceneNode::Part(fixed)],
        None,
        None,
    )
    .unwrap();
    let scene = asset.build_scene_mesh();
    let cfg = crate::toon::ToonConfig::default();
    let w = cfg.effective_outline_m(&scene);
    let outlines = crate::outline::build_outline_scene(&scene, &cfg);
    let width_of = |name: &str| outlines.iter().find(|o| o.part_name == name).map(|o| o.width_m);
    assert_eq!(width_of("slab"), Some(w), "a big part keeps the full width");
    let pw = width_of("pebble").expect("a pebble keeps a thin outline");
    assert!(pw < 0.6 * w && pw >= crate::outline_small::MIN_SHARE * w - 1e-12, "pebble {pw} of {w}");
    assert_eq!(width_of("speck"), None, "a speck smaller than the outline has none");
    assert_eq!(width_of("fixed"), Some(0.02), "a part's own outline width is never changed");
}

#[test]
fn merged_pebbles_are_outlined_by_the_size_of_one_pebble() {
    use crate::scatter::{scatter, Region, ScatterOn, ScatterResult, ScatterSpec};
    let big = Part::new_box(1.6, 0.4, 0.4, grey(), None, Some("log".into()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let pebble = Part::new_box(0.04, 0.025, 0.035, grey(), None, Some("pebble".into())).unwrap();
    let mut spec = ScatterSpec::new(vec![SceneNode::Part(pebble)], ScatterOn::Ground(Region::Disc { center: Vec3::ZERO, radius: 0.8 }));
    spec.count = Some(20);
    spec.spacing = 0.02;
    spec.merge = true;
    spec.seed = 9;
    spec.name = Some("pebbles_23b".into());
    let merged = match scatter(spec).unwrap() {
        ScatterResult::Part(p) => p,
        ScatterResult::Group(_) => panic!("merge=True gives one part"),
    };
    let asset = Asset::new("merged_23b".into(), vec![SceneNode::Part(big), SceneNode::Part(merged)], None, None).unwrap();
    let scene = asset.build_scene_mesh();
    let cfg = crate::toon::ToonConfig::default();
    let w = cfg.effective_outline_m(&scene);
    let outlines = crate::outline::build_outline_scene(&scene, &cfg);
    let pw = outlines.iter().find(|o| o.part_name == "pebbles_23b").map(|o| o.width_m).expect("outlined");
    // The merged part spans the whole disc; its pebbles are ~3.5 cm, a few widths across.
    assert!(pw < 0.6 * w, "merged pebbles {pw} of {w}");
}

// ---------------------------------------------------------------------------------------------
// Parts legend
// ---------------------------------------------------------------------------------------------

#[test]
fn legend_lines_keep_a_scatters_count_when_cut() {
    let l = crate::copy_groups::LegendLine { label: "mushrooms_on_the_log (32 copies)".into(), slot: 3, mesh: 3 };
    assert_eq!(l.fitted(40), "mushrooms_on_the_log (32 copies)");
    assert_eq!(l.fitted(18), "mushrooms_on_. x32");
    let p = crate::copy_groups::LegendLine { label: "fungi_fungus_small_stem_9".into(), slot: 0, mesh: 0 };
    assert_eq!(p.fitted(18), "fungi_fungus_smal.");
}

#[test]
fn the_parts_legend_has_one_line_per_scatter() {
    use crate::scatter::{scatter, ScatterOn, ScatterResult, ScatterSpec};
    let floor = Part::new_box(1.0, 0.1, 1.0, grey(), None, Some("floor".into()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let stem = Part::new_box(0.01, 0.03, 0.01, grey(), None, Some("stem".into())).unwrap();
    let cap = Part::new_box(0.03, 0.01, 0.03, grey(), None, Some("cap".into()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.03, 0.0));
    let shroom = crate::scene::Group::new("shroom".into(), vec![SceneNode::Part(stem), SceneNode::Part(cap)]).unwrap();
    let mut spec = ScatterSpec::new(vec![SceneNode::Group(shroom)], ScatterOn::Surface(SceneNode::Part(floor.clone())));
    spec.count = Some(12);
    spec.seed = 4;
    spec.name = Some("shrooms_23b".into());
    let g = match scatter(spec).unwrap() {
        ScatterResult::Group(g) => g,
        ScatterResult::Part(_) => panic!("expected a group"),
    };
    let asset = Asset::new("legend_23b".into(), vec![SceneNode::Part(floor), SceneNode::Group(g)], None, None).unwrap();
    let scene = asset.build_scene_mesh();
    assert_eq!(scene.meshes.len(), 1 + 2 * 12, "every copy's parts stay in the scene");
    let (slots, lines) = crate::copy_groups::legend(&scene);
    let labels: Vec<&str> = lines.iter().map(|l| l.label.as_str()).collect();
    assert_eq!(labels, vec!["floor", "shrooms_23b (12 copies)"]);
    // Every copy's parts share the scatter's colour.
    assert_eq!(slots.len(), scene.meshes.len());
    assert!(slots[1..].iter().all(|s| *s == slots[1]) && slots[0] != slots[1]);
}

// ---------------------------------------------------------------------------------------------
// The cliff's plan, the ground round it and its fallen rocks
// ---------------------------------------------------------------------------------------------

fn cliff_params(seed: i64) -> TerrainParams {
    TerrainParams {
        width: 8.0,
        depth: 8.0,
        kind: TerrainKind::Hills,
        height: 0.6,
        seed: Some(seed),
        erosion: 0.5,
        tile: TileAxes::default(),
        cell: None,
        rise: 3.4,
        carves: Vec::new(),
        flats: Vec::new(),
        cliffs: vec![CliffSpec {
            line: GroundLine {
                points: vec![Vec3::new(-3.3, 0.0, 1.3), Vec3::new(-0.4, 0.0, -0.4), Vec3::new(2.9, 0.0, -2.6)],
                has_height: false,
            },
            height: 2.1,
            depth: 1.3,
            seed: Some(seed),
            strata: 0.7,
            ledges: 2,
            rocks: 8,
            overhang: 0.25,
            facing: Vec3::new(0.0, 0.0, 1.0),
            taper: true,
            sink: 0.3,
            budget: 2500,
            material: None,
            name: None,
            fill: None,
        }],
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

#[test]
fn the_cliff_wanders_in_plan_with_buttresses_and_gullies() {
    for seed in [0, 1, 2, 3] {
        let p = cliff_params(seed);
        let field = terrain_field(&p, 0).unwrap();
        let rc = &field.cliffs[0];
        let drawn = Line2::new(&p.cliffs[0].line.points, 0.1, true).unwrap();
        // Lateral distance of the resolved line from the drawn one, along the middle 80%.
        let len = rc.line.length();
        let mut offs = Vec::new();
        for k in 0..=80 {
            let u = len * (0.1 + 0.8 * k as f64 / 80.0);
            let ((x, z), _, _) = rc.line.at(u);
            let hit = drawn.project(x, z);
            offs.push(hit.s * rc.side);
        }
        let out = offs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let back = offs.iter().cloned().fold(f64::INFINITY, f64::min);
        // Buttresses stand out and gullies cut back, by a good share of the height.
        assert!(out > 0.12 && back < -0.12, "seed {seed}: out {out:.3} back {back:.3}");
        assert!(out - back < 2.0 * crate::cliff_plan::plan_amplitude(2.1) + 0.2, "bounded: {out} {back}");
        // Seeded: the same seed gives the same plan, another seed another.
        let again = terrain_field(&p, 0).unwrap();
        assert_eq!(again.cliffs[0].line.pts, rc.line.pts);
    }
    let a = terrain_field(&cliff_params(0), 0).unwrap();
    let b = terrain_field(&cliff_params(1), 0).unwrap();
    assert_ne!(a.cliffs[0].line.pts, b.cliffs[0].line.pts);
}

#[test]
fn the_wandering_cliff_stays_joined_to_the_ground() {
    for seed in 0..6 {
        let p = cliff_params(seed);
        let field = terrain_field(&p, 0).unwrap();
        let b = build_terrain(&p, 0).unwrap();
        let ground = vec![SceneNode::Part(b.ground.clone())];
        let rc = &field.cliffs[0];
        let high = b.cliffs[0].0.bake_source.as_ref().expect("high sculpt");
        let tris = match &high.primitive {
            crate::scene::Primitive::Baked { triangles, .. } => triangles.clone(),
            _ => unreachable!(),
        };
        let mut checked = 0;
        for t in &tris {
            for v in &t.v {
                let hit = rc.line.project(v.x, v.z);
                let yb = rc.foot_at(hit.u) - rc.spec.sink;
                if (v.y - yb).abs() > 1e-6 || hit.beyond > 0.0 {
                    continue;
                }
                let g = nodes_height_at(&ground, v.x, v.z).expect("ground under the cliff");
                assert!(g >= v.y + 0.001, "seed {seed}: gap at {v:?}: ground {g}");
                checked += 1;
            }
        }
        assert!(checked > 100, "seed {seed}: {checked}");
    }
}

#[test]
fn fallen_rocks_read_at_tile_scale() {
    let mut rng = crate::math::DetRng::new(7);
    let sizes: Vec<f64> = (0..400).map(|_| crate::cliff_plan::fallen_rock_size(&mut rng, 2.1)).collect();
    let lo = sizes.iter().cloned().fold(f64::INFINITY, f64::min);
    let hi = sizes.iter().cloned().fold(0.0, f64::max);
    assert!(lo >= 0.2 && hi <= 0.72 && hi > 0.6, "{lo} .. {hi}");
    // In the built tile the largest rock stands at least a tenth of the cliff high: it reads
    // on an 8 m tile (slice 26's lay mostly buried in the scree).
    let b = build_terrain(&cliff_params(0), 0).unwrap();
    let rocks = b.cliffs[0].1.as_ref().expect("rocks");
    let mesh = rocks.build_mesh("r".into(), String::new());
    let (sx, sy, sz) = mesh.bounds.size();
    assert!(sx > 1.0 && sz > 1.0 && sy > 0.2, "rocks spread {sx:.2} x {sz:.2}, {sy:.2} high");
}

fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

fn liquid(clarity: f32, tint: [f32; 3]) -> OpticalMaterialProps {
    OpticalMaterialProps {
        is_transparent: true,
        is_frosted: false,
        is_liquid: true,
        is_cutout: false,
        ior: 1.47,
        clarity,
        thickness_m: 0.05,
        fallback_alpha: 0.5,
        transmission_factor: clarity,
        attenuation_distance: 0.05 * (0.35 + 2.6 * clarity),
        attenuation_color: tint,
        clearcoat_factor: 0.0,
        clearcoat_roughness: 0.0,
    }
}

fn hsv_sat(c: [f32; 3]) -> f32 {
    let mx = c[0].max(c[1]).max(c[2]);
    let mn = c[0].min(c[1]).min(c[2]);
    if mx <= 1e-6 {
        0.0
    } else {
        (mx - mn) / mx
    }
}

#[test]
fn clear_oil_reads_amber_through_grey_and_deeper_in_the_middle() {
    let ibl = StudioIbl::global();
    // The cold lamps' oil, #c8902e, in linear.
    let oil = [0.578_f32, 0.279, 0.027];
    let v = [0.0_f32, 0.0, 1.0];
    let grey = [0.22_f32, 0.22, 0.23];
    let shade = |clarity: f32, n: [f32; 3], bg: [f32; 3], back: bool| {
        shade_transparent_linear(oil, 0.06, liquid(clarity, oil), n, v, bg, [1.0; 3], back, ibl)
    };
    let face_on = [0.0_f32, 0.0, 1.0];
    let s = (1.0_f32 - 0.25 * 0.25).sqrt();
    let rim = [s, 0.0, 0.25];
    let middle = shade(0.85, face_on, grey, false);
    let edge = shade(0.85, rim, grey, false);
    // Through a grey background the oil keeps its hue: red well above green, green above blue,
    // and clearly saturated (the tint is what one sees through the middle).
    assert!(middle[0] > 1.6 * middle[1] && middle[1] > 3.0 * middle[2], "amber: {middle:?}");
    assert!(hsv_sat(middle) > 0.8, "saturated amber, not grey: {middle:?} sat {}", hsv_sat(middle));
    // Deeper in the middle (longer path) than at the silhouette (blue held back more there).
    assert!(middle[2] / middle[0] < edge[2] / edge[0], "deeper in the middle: {middle:?} vs {edge:?}");
    // Still transparent: what is behind shows through, and in front of black it stays dark.
    let black = shade(0.85, face_on, [0.0; 3], false);
    let white = shade(0.85, face_on, [1.0; 3], false);
    assert!(luma(black) < 0.05, "clear oil in front of black is dark: {black:?}");
    assert!(luma(white) - luma(black) > 0.25, "shows the background: {white:?} vs {black:?}");
    // A cloudy liquid keeps the earlier model (no change below clarity 0.45).
    assert_eq!(crate::liquid_tint::clear_weight(0.4), 0.0);
    assert_eq!(crate::liquid_tint::clear_liquid_body(oil, 0.4, [1.0; 3], false), [0.0; 3]);
    eprintln!("oil middle {middle:?} edge {edge:?} black {black:?} (luma {})", luma(black));
}
