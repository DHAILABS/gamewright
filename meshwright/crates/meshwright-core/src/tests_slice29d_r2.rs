//! Slice 29d, round 2 tests: separate print objects, where a warning is on the model and whose
//! fault it is, and sizes by name.

use crate::math::{Color, Vec3};
use crate::print::{print_asset, PrintResult};
use crate::print_checks::{manifold_fault, volume_area};
use crate::print_spec::{PrintFormat, PrintSpec, Process};
use crate::scene::{Asset, Group, Part, SceneNode};

const MM: f64 = 0.001;

fn col(hex: &str) -> Color {
    Color::parse(hex).unwrap()
}

/// A box `w × h × d` mm standing on y = `y0` mm.
fn bx(w: f64, h: f64, d: f64, y0: f64, name: &str) -> Part {
    Part::new_box(w * MM, h * MM, d * MM, col("#808080"), None, Some(name.into())).unwrap().translate(Vec3::new(0.0, (y0 + h / 2.0) * MM, 0.0))
}

fn asset(name: &str, nodes: Vec<SceneNode>) -> Asset {
    Asset::new(name.into(), nodes, None, None).unwrap()
}

fn spec(process: Process) -> PrintSpec {
    PrintSpec { process, formats: vec![PrintFormat::ThreeMf, PrintFormat::Stl], ..PrintSpec::default() }
}

fn solid(r: &PrintResult) {
    for o in &r.objects {
        assert_eq!(manifold_fault(&o.verts, &o.tris), None, "object {} not manifold", o.name);
        assert!(volume_area(&o.verts, &o.tris).0 > 0.0);
    }
}

fn warning<'a>(r: &'a PrintResult, code: &str) -> Option<&'a serde_json::Value> {
    r.warnings.iter().find(|w| w["code"] == code)
}

/// A base, a body standing on it and a lid on the body: assembled, each touches the next.
fn stack() -> Vec<SceneNode> {
    vec![
        SceneNode::Part(bx(40.0, 5.0, 40.0, 0.0, "base")),
        SceneNode::Part(bx(30.0, 30.0, 30.0, 5.0, "body")),
        SceneNode::Part(bx(34.0, 4.0, 34.0, 35.0, "lid")),
    ]
}

#[test]
fn separate_prints_each_top_level_part_as_its_own_exact_object_with_its_own_stl() {
    let a = asset("stack", stack());
    // Without separate: the touching parts fuse into one object on the grid, as before.
    let fused = print_asset(&a, &spec(Process::Fdm)).unwrap();
    assert_eq!(fused.objects.len(), 1);
    assert_eq!(fused.report["method"], "grid");
    assert_eq!(fused.files.len(), 2);
    assert!(fused.report["objects"][0]["file"].is_null());

    let mut sp = spec(Process::Fdm);
    sp.separate = true;
    let r = print_asset(&a, &sp).unwrap();
    solid(&r);
    assert_eq!(r.report["options"]["separate"], true);
    let names: Vec<&str> = r.report["objects"].as_array().unwrap().iter().map(|o| o["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["base", "body", "lid"]);
    assert_eq!(r.report["method"], "exact", "{}", r.report["grid_reason"]);
    let files: Vec<&str> = r.files.iter().map(|f| f.0.as_str()).collect();
    assert_eq!(files, ["stack_mm.3mf", "stack_mm.stl", "stack_base_mm.stl", "stack_body_mm.stl", "stack_lid_mm.stl"]);
    for (o, want) in r.report["objects"].as_array().unwrap().iter().zip([[40.0, 40.0, 5.0], [30.0, 30.0, 30.0], [34.0, 34.0, 4.0]]) {
        assert_eq!(o["method"], "exact");
        assert_eq!(o["file"], format!("stack_{}_mm.stl", o["name"].as_str().unwrap()));
        assert_eq!(o["triangles"], 12);
        for (k, key) in ["width", "depth", "height"].iter().enumerate() {
            assert!((o["dims_mm"][key].as_f64().unwrap() - want[k]).abs() < 1e-6, "{o}");
            assert!((o["size"][k].as_f64().unwrap() - want[k]).abs() < 1e-6, "{o}");
        }
    }
    // Each object's STL holds that object alone (84-byte header and count, 50 bytes a triangle).
    for f in &r.files[2..] {
        assert_eq!(f.1.len(), 84 + 12 * 50, "{}", f.0);
    }
    // Laid out apart on the plate, every object grounded.
    let mut spans: Vec<(f64, f64)> = Vec::new();
    for o in &r.objects {
        let lo = o.verts.iter().map(|v| v[0]).fold(f64::INFINITY, f64::min);
        let hi = o.verts.iter().map(|v| v[0]).fold(f64::NEG_INFINITY, f64::max);
        let zmin = o.verts.iter().map(|v| v[2]).fold(f64::INFINITY, f64::min);
        assert!(zmin.abs() < 1e-9, "{} floats at {zmin}", o.name);
        spans.push((lo, hi));
    }
    spans.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    for w in spans.windows(2) {
        assert!(w[1].0 - w[0].1 >= 3.0 - 1e-9, "objects closer than the gap: {spans:?}");
    }
    // The print's size by name agrees with its [x, y, z].
    for (k, key) in ["width", "depth", "height"].iter().enumerate() {
        assert!((r.report["dims_mm"][key].as_f64().unwrap() - r.report["size_mm"][k].as_f64().unwrap()).abs() < 1e-9);
    }
}

#[test]
fn a_group_stays_one_object_and_each_object_takes_the_exact_path_on_its_own() {
    // The body is a group of two overlapping boxes (grid); the base alone is closed (exact).
    let body = Group::new("body".into(), vec![SceneNode::Part(bx(30.0, 30.0, 30.0, 5.0, "shell")), SceneNode::Part(bx(10.0, 10.0, 40.0, 15.0, "boss"))]).unwrap();
    let a = asset("mixed", vec![SceneNode::Part(bx(40.0, 5.0, 40.0, 0.0, "base")), SceneNode::Group(body)]);
    let mut sp = spec(Process::Fdm);
    sp.separate = true;
    let r = print_asset(&a, &sp).unwrap();
    solid(&r);
    assert_eq!(r.report["method"], "mixed");
    let objs = r.report["objects"].as_array().unwrap();
    assert_eq!(objs.len(), 2);
    assert_eq!((objs[0]["name"].as_str().unwrap(), objs[0]["method"].as_str().unwrap()), ("base", "exact"));
    assert_eq!((objs[1]["name"].as_str().unwrap(), objs[1]["method"].as_str().unwrap()), ("body", "grid"));
    let why = r.report["grid_reason"].as_str().unwrap();
    assert!(why.starts_with("body: "), "{why}");
    assert_eq!(objs[0]["cell_mm"], 0.0);
    assert!(objs[1]["cell_mm"].as_f64().unwrap() > 0.0);
}

/// A plate `th` mm thick, 30 mm square, tilted 17 degrees about the left axis, lying on the plate.
fn tilted_plate(th: f64) -> Asset {
    let p = Part::new_box(30.0 * MM, th * MM, 30.0 * MM, col("#808080"), None, Some("plate".into()))
        .unwrap()
        .rotate_around(Vec3::new(1.0, 0.0, 0.0), 17.0, Vec3::new(0.0, 0.0, 0.0));
    asset("plate", vec![SceneNode::Part(p)])
}

#[test]
fn a_wall_the_grid_thinned_is_the_print_steps_and_a_thin_model_wall_is_the_models() {
    // 1.1 mm (over fdm's 1 mm wall) on a coarse 0.6 mm grid: the grid thins it.
    let mut sp = spec(Process::Fdm);
    sp.resolution_mm = Some(0.6);
    let r = print_asset(&tilted_plate(1.1), &sp).unwrap();
    let w = warning(&r, "print_thin_wall").expect("the coarse grid thins the plate");
    assert_eq!(w["source"], "print_step", "{w}");
    assert_eq!(w["part"], "plate");
    let msg = w["message"].as_str().unwrap();
    assert!(msg.contains("print step made this") && msg.contains("1.1 mm thick there in the model") && msg.contains("resolution_mm="), "{msg}");
    // point_m is in the asset's own metres: inside the plate's bounds (tilted, about 30 mm wide).
    let pm: Vec<f64> = w["point_m"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
    assert!(pm[0].abs() <= 0.0151 && pm[1].abs() <= 0.0151 && pm[2].abs() <= 0.0151, "{pm:?}");

    // 0.7 mm in the model: the model's own fault, on the grid and on the exact path alike.
    for exact in [false, true] {
        let mut sp = spec(Process::Fdm);
        sp.exact = exact;
        let r = print_asset(&tilted_plate(0.7), &sp).unwrap();
        let w = warning(&r, "print_thin_wall").expect("a 0.7 mm plate is thin on fdm");
        assert_eq!(w["source"], "model", "exact={exact}: {w}");
        assert!(!w["message"].as_str().unwrap().contains("print step made this"));
        assert!(w["point_m"].is_array());
    }
}

#[test]
fn point_m_undoes_the_layout_of_a_separate_object() {
    // A thin fin on the lid, grouped as "top" and printed separately: the group lies beside the others, yet point_m is
    // where the fin is in the script, on top of the stack.
    let mut nodes = stack();
    nodes.push(SceneNode::Part(bx(0.6, 6.0, 20.0, 39.0, "fin").translate(Vec3::new(12.0 * MM, 0.0, 0.0))));
    let lid = Group::new("top".into(), vec![nodes.remove(2), nodes.remove(2)]).unwrap();
    nodes.push(SceneNode::Group(lid));
    let mut sp = spec(Process::Fdm);
    sp.separate = true;
    let r = print_asset(&asset("finned", nodes), &sp).unwrap();
    let w = warning(&r, "print_small_detail").or_else(|| warning(&r, "print_thin_wall")).expect("the 0.6 mm fin is too thin");
    assert_eq!(w["part"], "fin");
    assert_eq!(w["source"], "model");
    let pm: Vec<f64> = w["point_m"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
    assert!((pm[0] - 0.012).abs() < 0.0011, "{pm:?}");
    assert!(pm[1] > 0.039 - 1e-4 && pm[1] < 0.045 + 1e-4, "{pm:?}");
    assert!(pm[2].abs() <= 0.0101, "{pm:?}");
}
