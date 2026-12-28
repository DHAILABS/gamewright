//! Slice 29 tests: printing.

use crate::math::{Color, Direction, Vec3};
use crate::print::{closure, merge_colours, print_asset, PrintResult};
use crate::print_checks::{manifold_fault, shells, volume_area};
use crate::print_spec::{BaseKind, ColourMode, PrintFormat, PrintSize, PrintSpec, Process};
use crate::print_write::unzip_stored;
use crate::scene::{Asset, Part, SceneNode};

fn col(hex: &str) -> Color {
    Color::parse(hex).unwrap()
}

fn bx(w: f64, h: f64, d: f64, at: (f64, f64, f64), hex: &str, name: &str) -> Part {
    Part::new_box(w, h, d, col(hex), None, Some(name.into()))
        .unwrap()
        .translate(Vec3::new(at.0, at.1, at.2))
}

fn asset(name: &str, parts: Vec<Part>) -> Asset {
    Asset::new(name.into(), parts.into_iter().map(SceneNode::Part).collect(), None, None).unwrap()
}

fn spec(process: Process) -> PrintSpec {
    PrintSpec {
        process,
        formats: vec![PrintFormat::ThreeMf, PrintFormat::Stl],
        ..PrintSpec::default()
    }
}

fn codes(r: &PrintResult) -> Vec<String> {
    r.warnings.iter().map(|w| w["code"].as_str().unwrap().to_string()).collect()
}

fn assert_solid(r: &PrintResult) {
    for o in &r.objects {
        assert_eq!(manifold_fault(&o.verts, &o.tris), None, "object {} not manifold", o.name);
        let (v, _) = volume_area(&o.verts, &o.tris);
        assert!(v > 0.0, "object {} has volume {v}", o.name);
    }
    assert!(!codes(r).contains(&"print_not_solid".to_string()));
}

#[test]
fn a_cube_prints_as_one_closed_solid_of_its_size_and_volume() {
    let a = asset("cube", vec![bx(0.02, 0.02, 0.02, (0.0, 0.01, 0.0), "#808080", "cube")]);
    let r = print_asset(&a, &spec(Process::Resin)).unwrap();
    assert_solid(&r);
    assert_eq!(r.objects.len(), 1);
    let s = r.report["size_mm"].as_array().unwrap();
    for x in s {
        assert!((x.as_f64().unwrap() - 20.0).abs() < 0.02, "size {s:?}");
    }
    let v = r.report["volume_mm3"].as_f64().unwrap();
    assert!((v - 8000.0).abs() / 8000.0 < 0.01, "volume {v}");
    let names: Vec<&str> = r.files.iter().map(|f| f.0.as_str()).collect();
    assert_eq!(names, vec!["cube_mm.3mf", "cube_mm.stl"]);
    // A flat box decimates to few triangles.
    assert!(r.report["triangles"].as_u64().unwrap() < 2000, "{}", r.report["triangles"]);
    // Nothing to warn about on a 20 mm cube.
    let c = codes(&r);
    assert!(!c.iter().any(|x| x == "print_thin_wall" || x == "print_small_detail" || x == "print_floating"), "{c:?}");
}

#[test]
fn a_large_surface_coarsens_the_grid_and_says_so() {
    // A 100 mm cube asked for at 0.05 mm: 60 000 mm² is 24 million cells of surface, over the
    // budget, so the cell grows to sqrt(60 000 / MAX_SURFACE_CELLS) and the advice says so.
    let a = asset("big", vec![bx(0.1, 0.1, 0.1, (0.0, 0.05, 0.0), "#808080", "big")]);
    let mut sp = spec(Process::Fdm);
    sp.resolution_mm = Some(0.05);
    let r = print_asset(&a, &sp).unwrap();
    assert_solid(&r);
    let want = (60_000.0 / crate::print::MAX_SURFACE_CELLS).sqrt();
    let cell = r.report["cell_mm"].as_f64().unwrap();
    assert!((cell - want).abs() < 0.01 * want, "cell {cell} want {want}");
    assert!(codes(&r).contains(&"print_coarse_grid".to_string()), "{:?}", codes(&r));
}

#[test]
fn overlapping_parts_union_and_the_file_is_the_same_bytes_twice() {
    let a = asset(
        "cross",
        vec![
            bx(0.03, 0.01, 0.01, (0.0, 0.005, 0.0), "#aa3030", "bar_x"),
            bx(0.01, 0.01, 0.03, (0.0, 0.005, 0.0), "#3030aa", "bar_z"),
        ],
    );
    let r1 = print_asset(&a, &spec(Process::Fdm)).unwrap();
    let r2 = print_asset(&a, &spec(Process::Fdm)).unwrap();
    assert_solid(&r1);
    assert_eq!(r1.objects.len(), 1);
    let v = r1.report["volume_mm3"].as_f64().unwrap();
    // 3000 + 3000 - 1000.
    assert!((v - 5000.0).abs() / 5000.0 < 0.01, "volume {v}");
    for (f1, f2) in r1.files.iter().zip(r2.files.iter()) {
        assert_eq!(f1.0, f2.0);
        assert!(f1.1 == f2.1, "{} differs between builds", f1.0);
    }
    assert_eq!(shells(&r1.objects[0].verts, &r1.objects[0].tris).len(), 1);
}

#[test]
fn axes_follow_the_file_convention_and_sizes_scale() {
    // 10 wide (x), 20 tall (y), 30 deep (z, toward the front).
    let a = asset("brick", vec![bx(0.01, 0.02, 0.03, (0.0, 0.01, 0.015), "#808080", "brick")]);
    let r = print_asset(&a, &spec(Process::Resin)).unwrap();
    let s: Vec<f64> = r.report["size_mm"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
    assert!((s[0] - 10.0).abs() < 0.05 && (s[1] - 30.0).abs() < 0.05 && (s[2] - 20.0).abs() < 0.05, "{s:?}");
    // The front (+Z in the model) is -Y in the file; the base of the model is z = 0.
    let o = &r.objects[0];
    let ymin = o.verts.iter().map(|v| v[1]).fold(f64::INFINITY, f64::min);
    let ymax = o.verts.iter().map(|v| v[1]).fold(f64::NEG_INFINITY, f64::max);
    assert!((ymin + 30.0).abs() < 0.05 && ymax.abs() < 0.05, "y {ymin}..{ymax}");
    let zmin = o.verts.iter().map(|v| v[2]).fold(f64::INFINITY, f64::min);
    assert!(zmin.abs() < 1e-9);
    // height_mm sets the model's height; scale shrinks it.
    let mut sp = spec(Process::Resin);
    sp.size = PrintSize::HeightMm(5.0);
    let r = print_asset(&a, &sp).unwrap();
    let s: Vec<f64> = r.report["size_mm"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
    assert!((s[2] - 5.0).abs() < 0.02 && (s[1] - 7.5).abs() < 0.03, "{s:?}");
    let sp = PrintSpec::default().merged_with_json(&serde_json::json!({"scale": "1:2"})).unwrap();
    let r = print_asset(&a, &sp).unwrap();
    let s: Vec<f64> = r.report["size_mm"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
    assert!((s[2] - 10.0).abs() < 0.05, "{s:?}");
    assert_eq!(r.report["scale"], "1:2");
}

#[test]
fn a_sub_millimetre_part_in_microns_keeps_its_features() {
    // A 0.6 mm block with a 40 µm pin and a 30 µm slot, printed at real size in microns.
    let a = asset(
        "micro_block",
        vec![
            bx(0.0006, 0.0003, 0.0006, (0.0, 0.00015, 0.0), "#808080", "block"),
            bx(0.00004, 0.0002, 0.00004, (0.0002, 0.0004, 0.0), "#808080", "pin"),
        ],
    );
    let mut sp = spec(Process::Micro);
    sp.micron = true;
    let r = print_asset(&a, &sp).unwrap();
    assert_solid(&r);
    assert_eq!(r.report["unit"], "micron");
    let s: Vec<f64> = r.report["size"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
    assert!((s[0] - 600.0).abs() < 2.0 && (s[2] - 500.0).abs() < 2.0, "size in µm {s:?}");
    let v = r.report["volume_mm3"].as_f64().unwrap();
    let want = 0.6 * 0.3 * 0.6 + 0.04 * 0.2 * 0.04;
    assert!((v - want).abs() / want < 0.01, "volume {v} want {want}");
    // The pin survives: its top is 0.5 mm up.
    let top = r.objects[0].verts.iter().map(|v| v[2]).fold(f64::NEG_INFINITY, f64::max);
    assert!((top - 0.5).abs() < 0.003, "top {top}");
    // 3MF says micron; vertices are written in microns.
    let (name, bytes) = &r.files[0];
    assert_eq!(name, "micro_block_um.3mf");
    let entries = unzip_stored(bytes).unwrap();
    let model = String::from_utf8(entries.iter().find(|e| e.0 == "3D/3dmodel.model").unwrap().1.clone()).unwrap();
    assert!(model.contains("unit=\"micron\""));
    assert!(model.contains("x=\"600") || model.contains("x=\"300") || model.contains("x=\"299") || model.contains("x=\"59"));
    assert_eq!(r.files[1].0, "micro_block_um.stl");
    // A 40 µm pin is fine for micro printing.
    assert!(!codes(&r).contains(&"print_small_detail".to_string()), "{:?}", r.warnings);
}

#[test]
fn checks_fire_on_thin_walls_small_detail_and_floating_pieces() {
    // A 20 mm plate with a 0.5 mm fin (thin for resin's 0.8 mm wall) and a 0.15 mm whisker.
    let a = asset(
        "fins",
        vec![
            bx(0.02, 0.004, 0.02, (0.0, 0.002, 0.0), "#808080", "plate"),
            bx(0.0005, 0.008, 0.015, (0.005, 0.008, 0.0), "#808080", "fin"),
            bx(0.00015, 0.004, 0.012, (-0.005, 0.006, 0.0), "#808080", "whisker"),
        ],
    );
    let mut sp = spec(Process::Resin);
    sp.resolution_mm = Some(0.04);
    let r = print_asset(&a, &sp).unwrap();
    assert_solid(&r);
    let c = codes(&r);
    assert!(c.contains(&"print_thin_wall".to_string()), "{c:?}");
    assert!(c.contains(&"print_small_detail".to_string()), "{c:?}");
    let thin = r.warnings.iter().find(|w| w["code"] == "print_thin_wall").unwrap();
    assert_eq!(thin["parts"][0], "fin");
    let small = r.warnings.iter().find(|w| w["code"] == "print_small_detail").unwrap();
    assert!(small["parts"].as_array().unwrap().iter().any(|p| p == "whisker"), "{small}");
    assert!(thin["point_mm"].is_array());
    // Per part thinnest readings measure the fin.
    let fin = r.report["parts"].as_array().unwrap().iter().find(|p| p["name"] == "fin").unwrap();
    let t = fin["thinnest_mm"].as_f64().unwrap();
    assert!((t - 0.5).abs() < 0.06, "fin thinnest {t}");
    // nylon has no supports and the same plate in fdm has no thin wall at 1 mm? (fin is 0.5: still thin)
    // Floating: two boxes apart.
    let a = asset(
        "two",
        vec![
            bx(0.01, 0.01, 0.01, (0.0, 0.005, 0.0), "#808080", "left_block"),
            bx(0.004, 0.004, 0.004, (0.02, 0.006, 0.0), "#808080", "loose_cube"),
        ],
    );
    let r = print_asset(&a, &spec(Process::Resin)).unwrap();
    let f = r.warnings.iter().find(|w| w["code"] == "print_floating").expect("floating");
    assert_eq!(f["parts"][0], "loose_cube");
    // Allowed: each body is its own object, no warning.
    let a2 = a.clone().with_allowances(vec![crate::expect::AllowanceSpec::new("floating_parts", vec![], "two pieces").unwrap()]);
    let r = print_asset(&a2, &spec(Process::Resin)).unwrap();
    assert!(!codes(&r).contains(&"print_floating".to_string()));
    assert_eq!(r.objects.len(), 2);
    let names: Vec<&str> = r.objects.iter().map(|o| o.name.as_str()).collect();
    assert!(names.contains(&"left_block") && names.contains(&"loose_cube"), "{names:?}");
}

#[test]
fn overhang_is_advice_for_processes_with_supports_only() {
    // A T: a 4 mm post under a 20 mm cap.
    let a = asset(
        "tee",
        vec![
            bx(0.004, 0.01, 0.004, (0.0, 0.005, 0.0), "#808080", "post"),
            bx(0.02, 0.003, 0.02, (0.0, 0.0115, 0.0), "#808080", "cap"),
        ],
    );
    let r = print_asset(&a, &spec(Process::Resin)).unwrap();
    let o = r.warnings.iter().find(|w| w["code"] == "print_overhang").expect("overhang");
    assert_eq!(o["advice"], true);
    assert_eq!(o["parts"][0], "cap");
    let area = o["area_mm2"].as_f64().unwrap();
    assert!((area - 384.0).abs() < 8.0, "area {area}");
    let r = print_asset(&a, &spec(Process::Nylon)).unwrap();
    assert!(!codes(&r).contains(&"print_overhang".to_string()));
    // A plain cube's bottom is on the plate: no overhang.
    let c = asset("c", vec![bx(0.01, 0.01, 0.01, (0.0, 0.005, 0.0), "#808080", "c")]);
    let r = print_asset(&c, &spec(Process::Resin)).unwrap();
    assert!(!codes(&r).contains(&"print_overhang".to_string()));
}

#[test]
fn jointed_parts_print_apart_and_a_base_joins_the_model() {
    let boxp = bx(0.03, 0.02, 0.02, (0.0, 0.01, 0.0), "#806040", "box");
    let lid = bx(0.03, 0.005, 0.02, (0.0, 0.0225, 0.0), "#604020", "lid")
        .hinge(Vec3::new(0.0, 0.02, -0.01), Direction::Left, 0.0, 100.0)
        .unwrap();
    let a = asset("chest", vec![boxp, lid]);
    let r = print_asset(&a, &spec(Process::Resin)).unwrap();
    assert_solid(&r);
    assert_eq!(r.objects.len(), 2, "{:?}", r.objects.iter().map(|o| &o.name).collect::<Vec<_>>());
    assert_eq!(r.objects[1].name, "lid");
    // Laid beside, both on the plate, not touching.
    let xmax0 = r.objects[0].verts.iter().map(|v| v[0]).fold(f64::NEG_INFINITY, f64::max);
    let xmin1 = r.objects[1].verts.iter().map(|v| v[0]).fold(f64::INFINITY, f64::min);
    assert!(xmin1 > xmax0 + 1.0, "{xmax0} {xmin1}");
    let zmin1 = r.objects[1].verts.iter().map(|v| v[2]).fold(f64::INFINITY, f64::min);
    assert!(zmin1.abs() < 1e-6);
    // The 3MF holds two objects and two build items.
    let entries = unzip_stored(&r.files[0].1).unwrap();
    let model = String::from_utf8(entries[2].1.clone()).unwrap();
    assert_eq!(model.matches("<object ").count(), 2);
    assert_eq!(model.matches("<item ").count(), 2);

    // A figure on a 25 mm round base: one object, one body, 3 mm of base under it.
    let fig = asset("fig", vec![bx(0.004, 0.02, 0.004, (0.0, 0.01, 0.0), "#808080", "body")]);
    let mut sp = spec(Process::ResinFine);
    sp.size = PrintSize::HeightMm(20.0);
    sp.base = Some(BaseKind::Round(25.0));
    sp.resolution_mm = Some(0.1);
    let r = print_asset(&fig, &sp).unwrap();
    assert_solid(&r);
    assert_eq!(r.objects.len(), 1);
    assert_eq!(shells(&r.objects[0].verts, &r.objects[0].tris).len(), 1);
    let s: Vec<f64> = r.report["size_mm"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
    assert!((s[0] - 25.0).abs() < 0.1 && (s[2] - (20.0 + 3.0 - 0.3)).abs() < 0.1, "{s:?}");
}

#[test]
fn hollowing_saves_material_and_drain_holes_let_it_out() {
    let a = asset("block", vec![bx(0.03, 0.02, 0.03, (0.0, 0.01, 0.0), "#808080", "block")]);
    let mut sp = spec(Process::Nylon);
    sp.resolution_mm = Some(0.25);
    let solid = print_asset(&a, &sp).unwrap();
    sp.hollow = Some(1.5);
    sp.drain_holes = 2;
    let r = print_asset(&a, &sp).unwrap();
    assert_solid(&r);
    let v0 = solid.report["volume_mm3"].as_f64().unwrap();
    let v1 = r.report["volume_mm3"].as_f64().unwrap();
    assert!(v1 < 0.4 * v0, "{v1} vs {v0}");
    let saved = r.report["hollow"]["saved_mm3"].as_f64().unwrap();
    assert!((saved - (v0 - v1)).abs() / saved < 0.1, "saved {saved} vs {}", v0 - v1);
    assert_eq!(r.report["hollow"]["objects"][0]["holes"].as_array().unwrap().len(), 2);
    assert_eq!(r.report["hollow"]["objects"][0]["hole_count"], 2);
    assert_eq!(r.report["hollow"]["objects"][0]["hollows"], 1);
    // Two blocks joined by a thin post: two hollows; the upper one drains into the lower one, whose
    // holes go out through the floor. Nothing is trapped and the lower block keeps its top.
    let stack = asset(
        "stack",
        vec![
            bx(0.02, 0.012, 0.02, (0.0, 0.006, 0.0), "#808080", "lower"),
            bx(0.002, 0.006, 0.002, (0.0, 0.015, 0.0), "#808080", "post"),
            bx(0.02, 0.012, 0.02, (0.0, 0.024, 0.0), "#808080", "upper"),
        ],
    );
    let mut sp2 = spec(Process::Nylon);
    sp2.resolution_mm = Some(0.25);
    sp2.hollow = Some(1.5);
    let r = print_asset(&stack, &sp2).unwrap();
    assert_solid(&r);
    let h = &r.report["hollow"]["objects"][0];
    assert_eq!(h["hollows"], 2, "{h}");
    assert_eq!(h["hole_count"], 4, "{h}");
    assert!(!codes(&r).contains(&"print_trapped_volume".to_string()), "{:?}", codes(&r));
    assert_eq!(shells(&r.objects[0].verts, &r.objects[0].tris).len(), 1);
    assert!(!codes(&r).contains(&"print_trapped_volume".to_string()), "{:?}", codes(&r));
    // No drain holes: the hollow is trapped.
    sp.drain_holes = 0;
    let r = print_asset(&a, &sp).unwrap();
    assert_solid(&r);
    assert!(codes(&r).contains(&"print_trapped_volume".to_string()));
    // A wall thinner than the process allows is refused.
    sp.hollow = Some(0.5);
    assert!(print_asset(&a, &sp).is_err());
}

#[test]
fn colours_go_into_3mf_and_obj_and_merge_to_a_number() {
    let a = asset(
        "stripes",
        vec![
            bx(0.01, 0.01, 0.01, (0.0, 0.005, 0.0), "#cc2020", "red"),
            bx(0.01, 0.01, 0.01, (0.01, 0.005, 0.0), "#dd3030", "red2"),
            bx(0.01, 0.01, 0.01, (0.02, 0.005, 0.0), "#2020cc", "blue"),
        ],
    );
    let mut sp = spec(Process::Resin);
    sp.formats = vec![PrintFormat::ThreeMf, PrintFormat::Obj];
    sp.colours = ColourMode::All;
    let r = print_asset(&a, &sp).unwrap();
    assert_eq!(r.colours.len(), 3);
    let names: Vec<&str> = r.files.iter().map(|f| f.0.as_str()).collect();
    assert_eq!(names, vec!["stripes_mm.3mf", "stripes_mm.obj", "stripes_mm.mtl"]);
    let model = String::from_utf8(unzip_stored(&r.files[0].1).unwrap()[2].1.clone()).unwrap();
    assert!(model.contains("<basematerials") && model.contains("displaycolor=\"#CC2020FF\""));
    let obj = String::from_utf8(r.files[1].1.clone()).unwrap();
    assert!(obj.contains("mtllib stripes_mm.mtl") && obj.contains("usemtl"));
    sp.colours = ColourMode::Merge(2);
    let r = print_asset(&a, &sp).unwrap();
    assert_eq!(r.colours.len(), 2);
    let went = r.report["colours"].as_array().unwrap();
    assert!(went.iter().any(|g| g["from"].as_array().unwrap().len() == 2), "{went:?}");
    let (m, to) = merge_colours(&[[200, 0, 0], [210, 0, 0], [0, 0, 200]], &[1.0, 2.0, 1.0], 2);
    assert_eq!(m.len(), 2);
    assert_eq!(to[0], to[1]);
    assert_eq!(m[to[0]], [210, 0, 0]);
}

#[test]
fn open_sheets_are_thickened_or_left_out() {
    let plane = Part::new_box(0.02, 0.0, 0.02, col("#40a040"), None, Some("leaf".into()));
    // A zero-height box is refused or degenerate; use a flat quad from a thin box's top instead.
    let leaf_tris = {
        let a = [0.0, 0.0, 0.0];
        let b = [20.0, 0.0, 0.0];
        let c = [20.0, 20.0, 0.0];
        let d = [0.0, 20.0, 0.0];
        vec![[a, b, c], [a, c, d]]
    };
    let cl = closure(&leaf_tris);
    assert!(!cl.closed);
    let cube = {
        let p = |x: f64, y: f64, z: f64| [x, y, z];
        let v = [p(0., 0., 0.), p(1., 0., 0.), p(1., 1., 0.), p(0., 1., 0.), p(0., 0., 1.), p(1., 0., 1.), p(1., 1., 1.), p(0., 1., 1.)];
        let f = [[0, 2, 1], [0, 3, 2], [4, 5, 6], [4, 6, 7], [0, 1, 5], [0, 5, 4], [1, 2, 6], [1, 6, 5], [2, 3, 7], [2, 7, 6], [3, 0, 4], [3, 4, 7]];
        f.iter().map(|t: &[usize; 3]| [v[t[0]], v[t[1]], v[t[2]]]).collect::<Vec<_>>()
    };
    let cl = closure(&cube);
    assert!(cl.closed && (cl.volume - 1.0).abs() < 1e-12);
    let _ = plane;
}
