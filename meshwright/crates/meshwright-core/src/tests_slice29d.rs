//! Slice 29d tests: thickness numbers that agree, the exact path, deviation and threads.

use crate::math::{Color, Vec3};
use crate::print::{print_asset, PrintResult};
use crate::print_checks::{manifold_fault, volume_area};
use crate::print_spec::{PrintFormat, PrintSpec, Process};
use crate::scene::{Asset, Part, SceneNode};

fn col(hex: &str) -> Color {
    Color::parse(hex).unwrap()
}

fn bx(w: f64, h: f64, d: f64, at: (f64, f64, f64), name: &str) -> Part {
    Part::new_box(w, h, d, col("#808080"), None, Some(name.into())).unwrap().translate(Vec3::new(at.0, at.1, at.2))
}

fn asset(name: &str, parts: Vec<Part>) -> Asset {
    Asset::new(name.into(), parts.into_iter().map(SceneNode::Part).collect(), None, None).unwrap()
}

fn spec(process: Process) -> PrintSpec {
    PrintSpec { process, formats: vec![PrintFormat::ThreeMf, PrintFormat::Stl], ..PrintSpec::default() }
}

fn codes(r: &PrintResult) -> Vec<String> {
    r.warnings.iter().map(|w| w["code"].as_str().unwrap().to_string()).collect()
}

fn solid(r: &PrintResult) {
    for o in &r.objects {
        assert_eq!(manifold_fault(&o.verts, &o.tris), None, "object {} not manifold", o.name);
        assert!(volume_area(&o.verts, &o.tris).0 > 0.0);
    }
    assert!(!codes(r).contains(&"print_not_solid".to_string()));
}

/// A 20 mm block with a 0.5 mm tab 1 mm long on one side, all one closed extrusion 20 mm deep:
/// the tab is under 2% of the part's area, as in a user's finding.
fn tabbed_block() -> Asset {
    let mm = 0.001;
    let outline: Vec<(f64, f64)> = [(-10.0, 0.0), (10.0, 0.0), (10.0, 9.75), (11.0, 9.75), (11.0, 10.25), (10.0, 10.25), (10.0, 20.0), (-10.0, 20.0)]
        .iter()
        .map(|(x, y)| (x * mm, y * mm))
        .collect();
    let p = Part::new_extrude(&outline, 20.0 * mm, col("#808080"), Some("block".into())).unwrap();
    asset("tabbed", vec![p])
}

#[test]
fn the_true_thinnest_reading_agrees_with_the_thin_areas() {
    for exact in [true, false] {
        let mut sp = spec(Process::Resin);
        sp.exact = exact;
        let r = print_asset(&tabbed_block(), &sp).unwrap();
        solid(&r);
        assert_eq!(r.report["method"], if exact { "exact" } else { "grid" });
        let part = &r.report["parts"][0];
        let thin_area = part["below_min_wall_mm2"].as_f64().unwrap() + part["below_min_detail_mm2"].as_f64().unwrap();
        let p2 = part["thinnest_mm"].as_f64().unwrap();
        let min = part["min_mm"].as_f64().unwrap();
        // The 2% reading stays as it was (above the wall), the true reading finds the tab.
        assert!(thin_area > 0.64, "exact={exact}: thin area {thin_area}");
        assert!(p2 > 0.8, "exact={exact}: thinnest_mm {p2}");
        assert!((min - 0.5).abs() < 0.12, "exact={exact}: min_mm {min}");
        assert!(min < 0.8);
        // The whole print says the same, with the part and a point on the tab (x about 10.5 mm).
        assert_eq!(r.report["min_mm"], part["min_mm"]);
        assert_eq!(r.report["min_part"], "block");
        let at = r.report["min_point_mm"].as_array().unwrap();
        assert!(at[0].as_f64().unwrap() > 9.5, "point {at:?}");
        // The warning gives the area, the limit and the true reading in one sentence.
        let w = r.warnings.iter().find(|w| w["code"] == "print_thin_wall").expect("thin wall");
        let msg = w["message"].as_str().unwrap();
        assert!(msg.contains("0.8 mm minimum wall") && msg.contains("the thinnest patch is") && msg.contains("on 'block'"), "{msg}");
        assert_eq!(w["min_mm"], r.report["min_mm"]);
        assert_eq!(msg.matches(". ").count(), 0, "one sentence: {msg}");
    }
}

#[test]
fn one_stray_reading_does_not_set_the_minimum() {
    use crate::print_thin::{patch_minima, smallest, Reading};
    // A 10 x 10 grid of 0.1 mm² triangles 2 mm thick, one of them reading 0.05 mm.
    let mut rs = Vec::new();
    for i in 0..10 {
        for j in 0..10 {
            let thick = if i == 4 && j == 4 { 0.05 } else { 2.0 };
            rs.push(Reading { centre: [i as f64 * 0.3, j as f64 * 0.3, 0.0], thick, area: 0.1, group: 0 });
        }
    }
    let p = patch_minima(&rs, 0.5, 0.25);
    assert_eq!(smallest(&rs, &p).unwrap().0, 2.0);
    // Three thin ones together make a patch of 0.3 mm².
    rs[45].thick = 0.05;
    rs[34].thick = 0.05;
    let p = patch_minima(&rs, 0.5, 0.25);
    assert_eq!(smallest(&rs, &p).unwrap().0, 0.05);
}

#[test]
fn sub_triangle_centres_cover_the_triangle_evenly() {
    let t = [[0.0, 0.0, 0.0], [3.0, 0.0, 0.0], [0.0, 3.0, 0.0]];
    for k in 1..=8 {
        let c = crate::print_thin::sub_centres(&t, k);
        assert_eq!(c.len(), k * k);
        let mean = c.iter().fold([0.0; 2], |m, p| [m[0] + p[0] / c.len() as f64, m[1] + p[1] / c.len() as f64]);
        assert!((mean[0] - 1.0).abs() < 1e-9 && (mean[1] - 1.0).abs() < 1e-9, "k {k}: {mean:?}");
        assert!(c.iter().all(|p| p[0] > 0.0 && p[1] > 0.0 && p[0] + p[1] < 3.0));
    }
}

#[test]
fn a_closed_part_prints_exactly() {
    let a = asset("cube", vec![bx(0.02, 0.02, 0.02, (0.0, 0.01, 0.0), "cube")]);
    let r = print_asset(&a, &spec(Process::Resin)).unwrap();
    solid(&r);
    assert_eq!(r.report["method"], "exact");
    assert!(r.report["grid_reason"].is_null());
    assert_eq!(r.report["triangles"], 12);
    assert_eq!(r.report["volume_mm3"].as_f64().unwrap(), 8000.0);
    assert_eq!(r.report["cell_mm"].as_f64().unwrap(), 0.0);
    // Cylinders weld their seams and poles; still exact and closed.
    let c = Part::new_cylinder(0.01, 0.02, 32, vec![col("#808080")], None, Some("can".into())).unwrap();
    let r = print_asset(&asset("can", vec![c]), &spec(Process::Resin)).unwrap();
    solid(&r);
    assert_eq!(r.report["method"], "exact", "{}", r.report["grid_reason"]);
    // exact=False forces the grid.
    let mut sp = spec(Process::Resin);
    sp.exact = false;
    let r = print_asset(&a, &sp).unwrap();
    assert_eq!(r.report["method"], "grid");
    assert!(r.report["grid_reason"].as_str().unwrap().contains("exact=False"));
    // The same bytes twice.
    let r1 = print_asset(&a, &spec(Process::Resin)).unwrap();
    let r2 = print_asset(&a, &spec(Process::Resin)).unwrap();
    assert!(r1.files.iter().zip(r2.files.iter()).all(|(x, y)| x.1 == y.1));
}

#[test]
fn parts_that_overlap_touch_or_nest_take_the_grid_and_apart_ones_stay_exact() {
    let sp = spec(Process::Fdm);
    let over = asset("over", vec![bx(0.03, 0.01, 0.01, (0.0, 0.005, 0.0), "bar_x"), bx(0.01, 0.01, 0.03, (0.0, 0.005, 0.0), "bar_z")]);
    let r = print_asset(&over, &sp).unwrap();
    assert_eq!(r.report["method"], "grid");
    let why = r.report["grid_reason"].as_str().unwrap();
    assert!(why.contains("bar_x") && why.contains("bar_z") && why.contains("overlap"), "{why}");
    let touch = asset("touch", vec![bx(0.01, 0.01, 0.01, (0.0, 0.005, 0.0), "a"), bx(0.01, 0.01, 0.01, (0.01, 0.005, 0.0), "b")]);
    assert_eq!(print_asset(&touch, &sp).unwrap().report["method"], "grid");
    let nest = asset("nest", vec![bx(0.02, 0.02, 0.02, (0.0, 0.01, 0.0), "outer"), bx(0.004, 0.004, 0.004, (0.0, 0.01, 0.0), "inner")]);
    let r = print_asset(&nest, &sp).unwrap();
    assert_eq!(r.report["method"], "grid");
    assert!(r.report["grid_reason"].as_str().unwrap().contains("inside"), "{}", r.report["grid_reason"]);
    // Two apart: exact, and the floating check still runs on the result.
    let apart = asset("apart", vec![bx(0.01, 0.01, 0.01, (0.0, 0.005, 0.0), "left_block"), bx(0.004, 0.004, 0.004, (0.02, 0.002, 0.0), "loose_cube")]);
    let r = print_asset(&apart, &sp).unwrap();
    assert_eq!(r.report["method"], "exact");
    assert!(codes(&r).contains(&"print_floating".to_string()), "{:?}", codes(&r));
    // A base needs the grid.
    let mut sb = spec(Process::Resin);
    sb.base = Some(crate::print_spec::BaseKind::Round(25.0));
    let r = print_asset(&asset("c", vec![bx(0.01, 0.01, 0.01, (0.0, 0.005, 0.0), "c")]), &sb).unwrap();
    assert_eq!(r.report["method"], "grid");
}

#[test]
fn deviation_is_zero_when_exact_and_within_a_cell_on_the_grid() {
    let a = asset("cube", vec![bx(0.02, 0.02, 0.02, (0.0, 0.01, 0.0), "cube")]);
    let r = print_asset(&a, &spec(Process::Resin)).unwrap();
    let d = &r.report["deviation_mm"];
    assert!(d["max"].as_f64().unwrap() < 1e-4, "{d}");
    let mut sp = spec(Process::Resin);
    sp.exact = false;
    let r = print_asset(&a, &sp).unwrap();
    let d = &r.report["deviation_mm"];
    let cell = r.report["cell_mm"].as_f64().unwrap();
    let max = d["max"].as_f64().unwrap();
    assert!(max > 0.0 && max <= cell, "max {max} cell {cell}");
    assert!(d["p95"].as_f64().unwrap() <= max);
    // Overlapping bars: the buried faces are not counted.
    let over = asset("over", vec![bx(0.03, 0.01, 0.01, (0.0, 0.005, 0.0), "bar_x"), bx(0.01, 0.01, 0.03, (0.0, 0.005, 0.0), "bar_z")]);
    let r = print_asset(&over, &spec(Process::Fdm)).unwrap();
    let cell = r.report["cell_mm"].as_f64().unwrap();
    assert!(r.report["deviation_mm"]["max"].as_f64().unwrap() <= cell, "{}", r.report["deviation_mm"]);
}

#[test]
fn a_capped_grid_names_its_cell_deviation_and_cost() {
    // 300 mm long at fdm's 0.2 mm cell is over 720 cells: capped.
    let a = asset("rail", vec![bx(0.3, 0.01, 0.01, (0.0, 0.005, 0.0), "rail"), bx(0.01, 0.02, 0.01, (0.0, 0.01, 0.0), "post")]);
    let r = print_asset(&a, &spec(Process::Fdm)).unwrap();
    let w = r.warnings.iter().find(|w| w["code"] == "print_coarse_grid").expect("coarse");
    let msg = w["message"].as_str().unwrap();
    assert!(msg.contains("resolution_mm=0.2") && msg.contains("lies up to") && msg.contains(" s "), "{msg}");
    assert!(w["estimated_seconds"].as_f64().unwrap() > 0.0);
    assert_eq!(w["deviation_mm"], r.report["deviation_mm"]);
    // Asked for, resolution_mm goes past the cap along a side.
    let mut sp = spec(Process::Fdm);
    sp.resolution_mm = Some(0.2);
    let r = print_asset(&a, &sp).unwrap();
    assert!((r.report["cell_mm"].as_f64().unwrap() - 0.2).abs() < 1e-9, "{}", r.report["cell_mm"]);
    assert!(!codes(&r).contains(&"print_coarse_grid".to_string()));
}

#[test]
fn the_number_of_threads_never_changes_the_files() {
    let a = asset("rail", vec![bx(0.08, 0.01, 0.01, (0.0, 0.005, 0.0), "rail"), bx(0.01, 0.02, 0.01, (0.0, 0.01, 0.0), "post")]);
    assert_eq!(crate::print_threads::jobs(5, |i| i * i), vec![0, 1, 4, 9, 16]);
    let r1 = print_asset(&a, &spec(Process::Resin)).unwrap();
    // SAFETY: every print gives the same files whatever MW_PRINT_THREADS says, so other tests
    // running meanwhile are not affected.
    unsafe { std::env::set_var("MW_PRINT_THREADS", "1") };
    assert_eq!(crate::print_threads::threads(8), 1);
    let r2 = print_asset(&a, &spec(Process::Resin)).unwrap();
    unsafe { std::env::remove_var("MW_PRINT_THREADS") };
    assert!(r1.files.iter().zip(r2.files.iter()).all(|(x, y)| x.1 == y.1));
}
