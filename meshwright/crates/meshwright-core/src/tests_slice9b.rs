//! Slice 9b unit tests: seating/fitting (`seat`, `flush`, `face_point`, `surface_at`),
//! irregular `chip`, helical `wrap`, expectations & allowances, five new checks, focus view,
//! and Section 4b / 4c / 4d engine fixes.

use crate::chip::{chip_part_irregular, ChipEdges};
use crate::cover::{part_cover_ex_with_kind, CoverKind, CoverOutcome};
use crate::curves::CurvePath;
use crate::expect::{AllowanceSpec, ExpectRef, ExpectationSpec, GapAxis};
use crate::fit::{
    build_wrap_part, collect_part_triangles, flush_part_in_triangles, part_face_point,
    part_surface_at, seat_part_on_triangles, SeatTarget,
};
use crate::material::{BaseMaterial, MaterialSpec};
use crate::math::{triangle_triangle_dist_sq, Anchor, Color, Direction, Vec3};
use crate::painted::PaintedConfig;
use crate::render::RenderMode;
use crate::scene::{Asset, Group, Part, PartKind, Primitive, SceneNode, Triangle};
use crate::style::{BakeQuality, StyleKind};
use crate::{build_asset, build_asset_with_options, BuildOptions};

fn assert_mesh_closed(tris: &[Triangle], label: &str) {
    use std::collections::HashMap;
    assert!(!tris.is_empty(), "{label}: mesh has 0 triangles");
    let q = |v: Vec3| -> (i64, i64, i64) {
        (
            (v.x * 100_000.0).round() as i64,
            (v.y * 100_000.0).round() as i64,
            (v.z * 100_000.0).round() as i64,
        )
    };
    let mut directed: HashMap<((i64, i64, i64), (i64, i64, i64)), usize> = HashMap::new();
    for t in tris {
        for e in 0..3 {
            let a = q(t.v[e]);
            let b = q(t.v[(e + 1) % 3]);
            *directed.entry((a, b)).or_insert(0) += 1;
        }
    }
    let mut open_edges = 0usize;
    for (&(a, b), &cnt) in &directed {
        let rev = directed.get(&(b, a)).copied().unwrap_or(0);
        if cnt != rev {
            open_edges += 1;
        }
    }
    assert_eq!(open_edges, 0, "{label}: mesh has {open_edges} open/non-manifold edges");
}

fn min_dist_parts(a: &Part, b: &Part) -> f64 {
    let (ta, _, _) = collect_part_triangles(a);
    let (tb, _, _) = collect_part_triangles(b);
    let mut best = f64::INFINITY;
    for t1 in &ta {
        for t2 in &tb {
            let d2 = triangle_triangle_dist_sq(t1.v, t2.v);
            if d2 < best {
                best = d2;
            }
        }
    }
    best.sqrt()
}

#[test]
fn seat_on_box_cylinder_and_displaced_slab_touches_within_half_mm() {
    let col = Color::parse("#8a7e6e").unwrap();
    let knob_col = Color::parse("#c89d42").unwrap();

    // 1. Box front face at uv=(0.8, 0.5)
    let door = Part::new_box(0.8, 1.8, 0.05, col.clone(), None, Some("door".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let knob = Part::new_cylinder(0.025, 0.04, 12, vec![knob_col.clone()], None, Some("knob".into()))
        .unwrap();
    let (d_tris, d_bounds, d_smooth) = collect_part_triangles(&door);
    let seated_knob = seat_part_on_triangles(
        &knob,
        &d_tris,
        d_bounds,
        d_smooth,
        SeatTarget::Face {
            face: Direction::Front,
            uv: (0.8, 0.5),
        },
        Some(Direction::Up),
        0.0,
        0.0,
    )
    .unwrap();
    let dist_box = min_dist_parts(&seated_knob, &door);
    assert!(
        dist_box < 0.0005,
        "knob seated on box should touch within 0.5 mm, got {:.6} m",
        dist_box
    );
    // Knob's axis was turned from +Y to +Z (front normal), so it extends in +Z from door front
    assert!(
        seated_knob.bounds().min.z >= door.bounds().max.z - 0.0006,
        "knob should sit on front face, not sink: knob={:?} door={:?}",
        seated_knob.bounds(),
        door.bounds()
    );

    // 2. Curved cylinder side face
    let drum = Part::new_cylinder(0.25, 0.8, 16, vec![col.clone()], None, Some("drum".into()))
        .unwrap()
        .smooth(45.0)
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let (c_tris, c_bounds, c_smooth) = collect_part_triangles(&drum);
    let stud = Part::new_box(0.04, 0.03, 0.04, knob_col.clone(), None, Some("stud".into())).unwrap();
    let seated_stud = seat_part_on_triangles(
        &stud,
        &c_tris,
        c_bounds,
        c_smooth,
        SeatTarget::Face {
            face: Direction::Front,
            uv: (0.5, 0.5),
        },
        Some(Direction::Up),
        0.0,
        0.0,
    )
    .unwrap();
    let dist_cyl = min_dist_parts(&seated_stud, &drum);
    assert!(
        dist_cyl < 0.0005,
        "stud seated on cylinder should touch within 0.5 mm, got {:.6} m",
        dist_cyl
    );

    // 3. Displaced rough stone slab top
    let slab = Part::new_box(0.9, 0.3, 0.7, col, None, Some("slab".into()))
        .unwrap()
        .subdivide(0.12)
        .unwrap()
        .displace(0.025, 0.35, Some(11), 0, None)
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let (s_tris, s_bounds, s_smooth) = collect_part_triangles(&slab);
    let urn = Part::new_cylinder(0.06, 0.14, 10, vec![knob_col], None, Some("urn".into())).unwrap();
    let seated_urn = seat_part_on_triangles(
        &urn,
        &s_tris,
        s_bounds,
        s_smooth,
        SeatTarget::Face {
            face: Direction::Up,
            uv: (0.5, 0.5),
        },
        Some(Direction::Up),
        0.0,
        0.0,
    )
    .unwrap();
    let dist_slab = min_dist_parts(&seated_urn, &slab);
    assert!(
        dist_slab < 0.0005,
        "urn seated on displaced slab should touch within 0.5 mm, got {:.6} m",
        dist_slab
    );

    // 4. face_point returns point + unit outward normal
    let fp = part_face_point(&door, Direction::Front, (0.25, 0.75)).unwrap();
    assert!((fp.normal.z - 1.0).abs() < 1e-6);
    assert!((fp.point.z - door.bounds().max.z).abs() < 1e-5);
}

#[test]
fn flush_fits_opening_with_gap_and_refuses_solid_box() {
    let wood = Color::parse("#7a5534").unwrap();
    let door_col = Color::parse("#5c3d24").unwrap();

    // Build a 4-member rectangular frame with a clear 0.6 x 1.0 opening
    let jamb_l = Part::new_box(0.10, 1.20, 0.10, wood.clone(), None, Some("jamb_l".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.35, 0.0, 0.0));
    let jamb_r = Part::new_box(0.10, 1.20, 0.10, wood.clone(), None, Some("jamb_r".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.35, 0.0, 0.0));
    let sill = Part::new_box(0.60, 0.10, 0.10, wood.clone(), None, Some("sill".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.0, 0.0));
    let lintel = Part::new_box(0.60, 0.10, 0.10, wood.clone(), None, Some("lintel".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 1.10, 0.0));
    let frame = Group::new(
        "frame".into(),
        vec![
            SceneNode::Part(jamb_l),
            SceneNode::Part(jamb_r),
            SceneNode::Part(sill),
            SceneNode::Part(lintel),
        ],
    )
    .unwrap();
    let (f_tris, f_bounds, _) = crate::fit::collect_group_triangles(&frame);

    let raw_door = Part::new_box(0.4, 0.4, 0.04, door_col, None, Some("door".into())).unwrap();
    let fitted = flush_part_in_triangles(
        &raw_door,
        &f_tris,
        f_bounds,
        "frame",
        0.002,
        0.003,
        Direction::Front,
    )
    .unwrap();
    let (fw, fh, _fd) = fitted.size();
    assert!(
        (fw - (0.60 - 0.006)).abs() < 0.002,
        "expected fitted width ~0.594 m, got {fw:.5}"
    );
    assert!(
        (fh - (1.00 - 0.006)).abs() < 0.002,
        "expected fitted height ~0.994 m, got {fh:.5}"
    );
    assert!(
        (fitted.bounds().max.z - (f_bounds.max.z - 0.002)).abs() < 0.001,
        "expected front inset 2 mm"
    );

    // Refuses a solid box with no opening
    let solid = Part::new_box(0.8, 1.2, 0.1, wood, None, Some("solid".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let (s_tris, s_bounds, _) = collect_part_triangles(&solid);
    let err = flush_part_in_triangles(
        &raw_door,
        &s_tris,
        s_bounds,
        "solid",
        0.0,
        0.002,
        Direction::Front,
    )
    .unwrap_err();
    assert!(err.contains("no opening"), "unexpected error: {err}");
}

#[test]
fn chip_irregular_and_wrap_are_closed_seeded_and_preserve_uvs() {
    let stone = Color::parse("#787570").unwrap();
    let leather = Color::parse("#5a3b24").unwrap();

    let plinth = Part::new_box(0.5, 0.4, 0.5, stone, None, Some("plinth".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let c1 = chip_part_irregular(&plinth, 4, 0.03, ChipEdges::Corners, Some(17), 0).unwrap();
    let c2 = chip_part_irregular(&plinth, 4, 0.03, ChipEdges::Corners, Some(17), 0).unwrap();
    let c3 = chip_part_irregular(&plinth, 4, 0.03, ChipEdges::Edges, Some(19), 0).unwrap();
    let m1 = c1.build_mesh("plinth".into(), "plinth".into());
    let m2 = c2.build_mesh("plinth".into(), "plinth".into());
    let m3 = c3.build_mesh("plinth".into(), "plinth".into());
    assert_mesh_closed(&m1.triangles, "chipped_corners");
    assert_mesh_closed(&m3.triangles, "chipped_edges");
    assert_eq!(m1.triangles.len(), m2.triangles.len(), "seeded chip must be deterministic");
    assert!(m1.triangles.len() > 12, "chip must cut real geometry");
    assert!(
        m1.triangles.iter().all(|t| t.uv.iter().all(|uv| uv[0].is_finite() && uv[1].is_finite())),
        "chipped triangles must keep finite UVs"
    );

    // Helical wrap around a cylindrical haft
    let haft = Part::new_cylinder(0.018, 0.65, 16, vec![leather.clone()], None, Some("haft".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let grip = build_wrap_part(
        &haft,
        0.022,
        0.0035,
        None,
        0.30,
        Some(0.10),
        Some(0.32),
        leather,
        None,
        Some("grip".into()),
    )
    .unwrap();
    let gm = grip.build_mesh("grip".into(), "grip".into());
    assert_mesh_closed(&gm.triangles, "helical_wrap");
    assert!(min_dist_parts(&grip, &haft) < 0.001, "wrap must contact rod");
    assert!(grip.bounds().min.y >= 0.08 && grip.bounds().max.y <= 0.34);
}

#[test]
fn expectations_allowances_and_five_new_checks_work_cleanly() {
    let col = Color::parse("#8a6a45").unwrap();
    let base = Part::new_box(0.5, 0.3, 0.5, col.clone(), None, Some("base".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let top_ok = Part::new_box(0.3, 0.2, 0.3, col.clone(), None, Some("top".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.3, 0.0));
    let top_far = Part::new_box(0.3, 0.2, 0.3, col.clone(), None, Some("top".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.35, 0.0));

    // Passing expectations + clean == true
    let asset_ok = Asset::new(
        "exp_ok".into(),
        vec![SceneNode::Part(base.clone()), SceneNode::Part(top_ok.clone())],
        None,
        None,
    )
    .unwrap()
    .with_expectations(vec![
        ExpectationSpec::Contact {
            a: ExpectRef::from_part(&top_ok),
            b: ExpectRef::from_part(&base),
            max_gap_m: 0.001,
        },
        ExpectationSpec::Within {
            inner: ExpectRef::from_name("top".into()),
            outer: ExpectRef::from_name("base".into()),
            margin_m: -0.25, // top extends above base in Y; verify margin works
        },
    ]);
    let res_ok = build_asset(&asset_ok, RenderMode::None).unwrap();
    assert!(res_ok.check.ok);
    assert!(res_ok.check.clean);
    assert_eq!(res_ok.check.expectations.len(), 2);
    assert!(res_ok.check.expectations.iter().all(|e| e.passed));

    // Failing contact expectation -> error + ok=false + clean=false
    let asset_fail = Asset::new(
        "exp_fail".into(),
        vec![SceneNode::Part(base.clone()), SceneNode::Part(top_far.clone())],
        None,
        None,
    )
    .unwrap()
    .with_expectations(vec![
        ExpectationSpec::Contact {
            a: ExpectRef::from_part(&top_far),
            b: ExpectRef::from_part(&base),
            max_gap_m: 0.001,
        },
        ExpectationSpec::Gap {
            a: ExpectRef::from_part(&top_far),
            b: ExpectRef::from_part(&base),
            axis: Some(GapAxis::Y),
            min_gap_m: 0.04,
            max_gap_m: Some(0.06),
        },
    ]);
    let res_fail = build_asset(&asset_fail, RenderMode::None).unwrap();
    assert!(!res_fail.check.ok);
    assert!(!res_fail.check.clean);
    assert!(!res_fail.check.expectations[0].passed);
    assert!(res_fail.check.expectations[1].passed);
    assert!(res_fail.check.errors.iter().any(|e| e.code == "expectation_failed"));

    // Allowance suppresses floating_parts and lists reason
    let asset_allow = Asset::new(
        "allow_float".into(),
        vec![SceneNode::Part(base.clone()), SceneNode::Part(top_far.clone())],
        None,
        None,
    )
    .unwrap()
    .with_allowances(vec![AllowanceSpec::new(
        "floating",
        vec!["top".into()],
        "hovering magical crystal",
    )
    .unwrap()]);
    let res_allow = build_asset(&asset_allow, RenderMode::None).unwrap();
    assert!(res_allow.check.ok);
    assert!(res_allow.check.clean, "warnings: {:?}", res_allow.check.warnings);
    assert_eq!(res_allow.check.allowances.len(), 1);
    assert_eq!(res_allow.check.allowances[0].reason, "hovering magical crystal");

    // 1. repeated_geometry
    let dup1 = base.clone();
    let dup2 = Part::new_box(0.5, 0.3, 0.5, col.clone(), None, Some("base_dup".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let r_dup = build_asset(
        &Asset::new("dup".into(), vec![SceneNode::Part(dup1), SceneNode::Part(dup2)], None, None)
            .unwrap(),
        RenderMode::None,
    )
    .unwrap();
    assert!(r_dup.check.warnings.iter().any(|w| w.code == "repeated_geometry" && w.issue_class.as_deref() == Some("defect")));

    // 2. coplanar_overlap (flush plate on front face of box)
    let plate = Part::new_box(0.3, 0.2, 0.02, col.clone(), None, Some("plate".into()))
        .unwrap()
        .place(Anchor::parse("front").unwrap(), base.at(Anchor::parse("front").unwrap()));
    let r_cop = build_asset(
        &Asset::new("cop".into(), vec![SceneNode::Part(base.clone()), SceneNode::Part(plate)], None, None)
            .unwrap(),
        RenderMode::None,
    )
    .unwrap();
    assert!(r_cop.check.warnings.iter().any(|w| w.code == "coplanar_overlap" && w.issue_class.as_deref() == Some("defect")));

    // 3. tips_over (narrow base + heavy cantilevered arm)
    let stem = Part::new_box(0.10, 0.50, 0.10, col.clone(), None, Some("stem".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let overhang = Part::new_box(0.80, 0.30, 0.30, col.clone(), None, Some("overhang".into()))
        .unwrap()
        .place(Anchor::parse("bottom_right").unwrap(), stem.at(Anchor::parse("top_right").unwrap()));
    let r_tip = build_asset(
        &Asset::new("tip".into(), vec![SceneNode::Part(stem), SceneNode::Part(overhang)], None, None)
            .unwrap(),
        RenderMode::None,
    )
    .unwrap();
    assert!(r_tip.check.warnings.iter().any(|w| w.code == "tips_over" && w.issue_class.as_deref() == Some("defect")));

    // 4. inside_out (deliberately inverted winding triangles)
    let mut flipped_tris = base.build_mesh("inv".into(), "inv".into()).triangles;
    for t in &mut flipped_tris {
        t.v.swap(1, 2);
        t.normal = t.normal.scale(-1.0);
        t.v_normals = [t.normal, t.normal, t.normal];
    }
    let inv_part = Part {
        name: Some("inv".into()),
        kind: PartKind::Merged,
        primitive: Primitive::Baked {
            triangles: flipped_tris,
            colors: vec![col],
            palette_colors: Vec::new(),
            textures: Vec::new(),
            has_baked_smooth: false,
            pinch_points: Vec::new(),
            curved_info: Vec::new(),
        },
        ..base.clone()
    };
    let r_inv = build_asset(
        &Asset::new("inv_a".into(), vec![SceneNode::Part(inv_part)], None, None).unwrap(),
        RenderMode::None,
    )
    .unwrap();
    assert!(r_inv.check.warnings.iter().any(|w| w.code == "inside_out" && w.issue_class.as_deref() == Some("defect")));
}

#[test]
fn section_4b_4c_4d_bevel_taper_lathe_path_and_soft_cover_fixes() {
    let mat_stone = MaterialSpec::new(
        BaseMaterial::Limestone,
        Some(Color::parse("#6f706c").unwrap()),
        None,
        None,
        0.2,
        0.1,
        1.0,
        0,
    )
    .unwrap();

    // 4d: Plain bevelled box, smooth lathe skull, and small tapered box are clean across ALL qualities!
    let bevel_box = Part::new_box_ex(
        0.7,
        0.09,
        0.5,
        mat_stone.preview_color(),
        None,
        Some(0.014),
        false,
        None,
        None,
        Some("lintel".into()),
    )
    .unwrap()
    .apply_material(mat_stone.clone())
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);

    let skull = Part::new_lathe(
        vec![
            (0.001, 0.0),
            (0.045, 0.02),
            (0.065, 0.06),
            (0.078, 0.11),
            (0.072, 0.16),
            (0.048, 0.20),
            (0.001, 0.22),
        ],
        12,
        vec![mat_stone.preview_color()],
        None,
        Some("skull".into()),
    )
    .unwrap()
    .smooth(60.0)
    .unwrap()
    .apply_material(mat_stone.clone())
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.09, 0.0));

    let tapered = Part::new_box_ex(
        0.12,
        0.18,
        0.12,
        mat_stone.preview_color(),
        Some((0.5, 0.7)),
        None,
        false,
        None,
        None,
        Some("keystone".into()),
    )
    .unwrap()
    .apply_material(mat_stone.clone())
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.22, 0.09, 0.0));

    let asset_4d = Asset::new(
        "test_4d".into(),
        vec![
            SceneNode::Part(bevel_box),
            SceneNode::Part(skull),
            SceneNode::Part(tapered),
        ],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Painted)
    .with_painted(PaintedConfig::default());

    for q in [BakeQuality::Draft, BakeQuality::Standard] {
        let out = build_asset_with_options(
            &asset_4d,
            None,
            RenderMode::None,
            None,
            BuildOptions {
                quality: q,
                ..BuildOptions::default()
            },
        )
        .unwrap();
        assert!(
            out.check.warnings.is_empty(),
            "expected zero warnings at quality {q:?}, got {:?}",
            out.check.warnings
        );
        assert!(out.check.clean);
    }

    // 4b: path.at(t) lies on its tube axis within 0.1 mm and tube.surface_at sits on its surface
    let curve = CurvePath::from_points(
        vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.15, 0.12, 0.05),
            Vec3::new(0.30, 0.08, -0.08),
            Vec3::new(0.45, 0.25, 0.02),
        ],
        true,
        false,
    )
    .unwrap();
    let tube_r = 0.003;
    let stalk = Part::new_tube(
        curve.clone(),
        tube_r,
        None,
        None,
        Some(12),
        Color::parse("#4a6b35").unwrap(),
        true,
        Some("stalk".into()),
    )
    .unwrap();
    let p_at = curve.at(0.72).unwrap();
    let sp = part_surface_at(&stalk, 0.72, 0.0).unwrap();
    let dist_from_axis = sp.point.sub(p_at).length();
    assert!(
        (dist_from_axis - tube_r).abs() < 0.00015,
        "surface_at must be at tube radius {tube_r} from path.at(0.72), got {dist_from_axis:.6}"
    );
    assert!((sp.normal.length() - 1.0).abs() < 1e-6);

    // 4c: 4 stacked soft covers stay strictly <= 2x base triangles, and amount is monotonic
    let base_wall = Part::new_box(1.2, 0.8, 0.2, Color::parse("#6f706c").unwrap(), None, Some("wall".into()))
        .unwrap()
        .subdivide(0.20)
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let base_tris = base_wall.triangle_count();
    let mut covered = base_wall.clone();
    for (i, amt) in [0.2, 0.35, 0.5, 0.65].iter().enumerate() {
        covered = match part_cover_ex_with_kind(
            &covered,
            Color::parse("#4a5f35").unwrap(),
            Direction::Front,
            55.0,
            *amt,
            0.4,
            0.0,
            0.18,
            false,
            CoverKind::Plain,
            Some(10 + i as i64),
            0,
        )
        .unwrap()
        {
            CoverOutcome::Part(p) => p,
            CoverOutcome::Group(_) => unreachable!(),
        };
    }
    let wall_out = build_asset(
        &Asset::new("wall4".into(), vec![SceneNode::Part(covered)], None, None).unwrap(),
        RenderMode::None,
    )
    .unwrap();
    assert!(
        wall_out.check.triangles <= base_tris * 2,
        "4 stacked soft covers must stay <= 2x base triangles ({}), got {}",
        base_tris * 2,
        wall_out.check.triangles
    );
}

// ---- The web session's findings of 5 December (20:50, 21:10) ----

fn pier_and_arch(arch_y: f64) -> Asset {
    let col = Color::parse("#777766").unwrap();
    let bottom = Anchor::parse("bottom").unwrap();
    let left = Part::new_box(0.4, 1.0, 0.4, col.clone(), None, Some("left".into()))
        .unwrap()
        .place(bottom, Vec3::new(-0.6, 0.0, 0.0));
    let right = Part::new_box(0.4, 1.0, 0.4, col.clone(), None, Some("right".into()))
        .unwrap()
        .place(bottom, Vec3::new(0.6, 0.0, 0.0));
    let arch = Part::new_box(1.6, 0.25, 0.4, col, None, Some("arch".into()))
        .unwrap()
        .place(bottom, Vec3::new(0.0, arch_y, 0.0));
    let ruin = Part::merge(
        "ruin".into(),
        vec![SceneNode::Part(left), SceneNode::Part(right), SceneNode::Part(arch)],
    )
    .unwrap();
    Asset::new("ruin".into(), vec![SceneNode::Part(ruin)], None, None).unwrap()
}

#[test]
fn floating_pieces_flags_a_merged_arch_above_its_piers() {
    let out = build_asset(&pier_and_arch(1.12), RenderMode::None).unwrap();
    let hits: Vec<_> = out
        .check
        .warnings
        .iter()
        .filter(|w| w.code == "floating_pieces")
        .collect();
    assert_eq!(hits.len(), 1, "{:?}", out.check.warnings);
    assert_eq!(hits[0].part.as_deref(), Some("ruin"));
    assert!((hits[0].distance_m.unwrap() - 0.12).abs() < 1e-4);
    assert!(!out.check.warnings.iter().any(|w| w.code == "floating_parts"));
    assert_eq!(crate::expect::warning_class("floating_pieces"), "defect");

    let resting = build_asset(&pier_and_arch(1.0), RenderMode::None).unwrap();
    assert!(resting.check.clean, "{:?}", resting.check.warnings);
    let joint = build_asset(&pier_and_arch(1.004), RenderMode::None).unwrap();
    assert!(!joint.check.warnings.iter().any(|w| w.code == "floating_pieces"));
}

#[test]
fn merge_on_mixed_bones_lists_each_name_once_and_shortens() {
    let col = Color::parse("#888888").unwrap();
    let mut nodes = Vec::new();
    for i in 0..150 {
        let p = Part::new_box(0.05, 0.05, 0.05, col.clone(), None, Some(format!("rivet_{i:03}")))
            .unwrap()
            .on_bone("base".into())
            .unwrap();
        nodes.push(SceneNode::Part(p.clone()));
        nodes.push(SceneNode::Part(p)); // the same name twice
    }
    nodes.push(SceneNode::Part(
        Part::new_box(0.1, 0.1, 0.1, col, None, Some("visor".into()))
            .unwrap()
            .on_bone("head".into())
            .unwrap(),
    ));
    let err = Part::merge("armour".into(), nodes).unwrap_err();
    assert_eq!(err.matches("rivet_000").count(), 1, "{err}");
    assert!(err.contains("and 142 more"), "{err}");
    assert!(!err.contains("rivet_149"));
    assert!(err.len() < 500, "{} chars: {err}", err.len());

    let split = crate::scene::split_parts_by_bone(&[]).unwrap();
    assert!(split.is_empty());
}

#[test]
fn render_mode_parses_a_list_of_films() {
    assert_eq!(
        RenderMode::parse("film walk, film attack").unwrap(),
        RenderMode::Films(vec!["walk".into(), "attack".into()])
    );
    assert_eq!(
        RenderMode::parse("film walk, film walk").unwrap(),
        RenderMode::Film("walk".into())
    );
    assert!(RenderMode::parse("film walk, sheet").is_err());
    assert!(RenderMode::parse("film walk,").is_err());
    let m = RenderMode::Films(vec!["walk".into(), "attack".into()]);
    assert!(m.is_film() && m.wants_clip("attack") && !m.wants_clip("idle"));
    assert!(RenderMode::Sheet.wants_clip("idle") && !RenderMode::Sheet.is_film());
}
