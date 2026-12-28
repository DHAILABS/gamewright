use std::collections::HashMap;
use std::f64::consts::PI;

use crate::atlas::build_atlas_layout;
use crate::bake::{bake_pbr_texture_set, bake_pbr_texture_set_with_timings};
use crate::blocks::{build_blocks_group, BlockTextureOption, BondKind, CourseSpec};
use crate::build_asset_with_options;
use crate::checks::run_checks;
use crate::cover::{part_cover_ex, CoverOutcome};
use crate::deposits::{DepositSpec, DepositTarget};
use crate::material::{BaseMaterial, CoatingKind, MaterialSpec};
use crate::math::{Anchor, Color, Direction, Vec3};
use crate::pbr::render_pbr_labeled_lineup_with_view;
use crate::render::{compute_far_metrics_with_atlas, LineupView, RenderMode};
use crate::rock::{
    is_mesh_convex, is_mesh_watertight, mesh_signed_volume, quantize_pos, DetailTag, DisplaceKind,
};
use crate::scene::{Asset, Part, SceneNode};
use crate::style::{BakeQuality, StyleKind};
use crate::texture::TextureKind;
use crate::tiling::check_tile_seam;
use crate::unwrap::{unwrap_part_mesh, SHARP_SEAM_DEG};
use crate::BuildOptions;

fn make_sphere_part(radius: f64, rings: usize, sides: usize, name: &str) -> Part {
    let mut profile = Vec::with_capacity(rings + 1);
    for i in 0..=rings {
        let theta = -0.5 * PI + PI * (i as f64) / (rings as f64);
        let r = if i == 0 || i == rings {
            0.0
        } else {
            radius * theta.cos().max(0.0)
        };
        let y = radius * (1.0 + theta.sin());
        profile.push((r, y));
    }
    let col = Color::parse("#8a8d92").unwrap();
    Part::new_lathe(profile, sides, vec![col], None, Some(name.into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
}

fn mat_stone(base: BaseMaterial) -> MaterialSpec {
    MaterialSpec::new(base, None, None, None, 0.25, 0.2, 1.0, 0).unwrap()
}

/// 1. Unwrapper test: no overlapping packed charts, stretch < 1.5 on a faceted sphere and a split
///    box, and seams placed along sharp edges.
#[test]
fn unwrapper_no_overlap_low_stretch_and_sharp_seams() {
    // (a) Faceted sphere
    let sphere = make_sphere_part(0.55, 10, 20, "faceted_sphere")
        .facet(10, 0.16, Some(42), 0, None)
        .unwrap()
        .apply_material(mat_stone(BaseMaterial::Granite))
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);

    let asset_s = Asset::new(
        "unwrap_sphere".into(),
        vec![SceneNode::Part(sphere)],
        Some(4000),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);
    let scene_s = asset_s.build_scene_mesh();
    let pm_s = &scene_s.meshes[0];
    assert!(pm_s.needs_general_unwrap);

    let uw_s = unwrap_part_mesh(pm_s);
    assert!(
        uw_s.charts.len() >= 4,
        "faceted sphere should split into multiple charts, got {}",
        uw_s.charts.len()
    );
    assert!(
        uw_s.max_stretch < 1.5,
        "faceted sphere unwrap stretch {:.3} must be < 1.5",
        uw_s.max_stretch
    );

    // Verify sharp edges (> SHARP_SEAM_DEG) are always chart seams.
    let mut edge_tris: HashMap<((i64, i64, i64), (i64, i64, i64)), Vec<usize>> = HashMap::new();
    for (ti, tri) in pm_s.triangles.iter().enumerate() {
        for e in 0..3 {
            let a = quantize_pos(tri.v[e]);
            let b = quantize_pos(tri.v[(e + 1) % 3]);
            let k = if a <= b { (a, b) } else { (b, a) };
            edge_tris.entry(k).or_default().push(ti);
        }
    }
    let mut sharp_edges = 0_usize;
    for list in edge_tris.values() {
        if list.len() == 2 {
            let a = list[0];
            let b = list[1];
            let deg = pm_s.triangles[a]
                .normal
                .dot(pm_s.triangles[b].normal)
                .clamp(-1.0, 1.0)
                .acos()
                .to_degrees();
            if deg > SHARP_SEAM_DEG + 5.0 {
                sharp_edges += 1;
                assert_ne!(
                    uw_s.tri_chart[a], uw_s.tri_chart[b],
                    "sharp edge ({deg:.1} deg) should be a chart seam"
                );
            }
        }
    }
    assert!(sharp_edges > 0, "faceted sphere must have sharp facet edges");

    // Verify packed atlas has zero overlapping chart boxes and passes uv_stretch (< 1.5).
    let layout_s = build_atlas_layout(&scene_s, 1024, 6).unwrap();
    for i in 0..layout_s.charts.len() {
        let a = layout_s.charts[i];
        for b in &layout_s.charts[(i + 1)..] {
            let overlap_x = a.px_x < b.px_x + b.px_w && a.px_x + a.px_w > b.px_x;
            let overlap_y = a.px_y < b.px_y + b.px_h && a.px_y + a.px_h > b.px_y;
            assert!(
                !(overlap_x && overlap_y),
                "charts {} and {} overlap in atlas",
                a.chart_id,
                b.chart_id
            );
        }
    }
    assert!(
        layout_s.part_metrics[0].max_stretch < 1.5,
        "packed faceted sphere stretch {:.3} must be < 1.5",
        layout_s.part_metrics[0].max_stretch
    );

    // (b) Split box
    let block = Part::new_box(
        0.8,
        0.6,
        0.5,
        Color::parse("#908b82").unwrap(),
        None,
        Some("slab".into()),
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let pieces = block
        .split(4, Some(19), 0.0, Some("slab_chunks".into()), 0, None)
        .unwrap()
        .apply_material(mat_stone(BaseMaterial::Sandstone));
    let asset_b = Asset::new(
        "unwrap_split_box".into(),
        vec![SceneNode::Group(pieces)],
        Some(4000),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);
    let scene_b = asset_b.build_scene_mesh();
    let layout_b = build_atlas_layout(&scene_b, 1024, 6).unwrap();
    for i in 0..layout_b.charts.len() {
        let a = layout_b.charts[i];
        for b in &layout_b.charts[(i + 1)..] {
            let overlap_x = a.px_x < b.px_x + b.px_w && a.px_x + a.px_w > b.px_x;
            let overlap_y = a.px_y < b.px_y + b.px_h && a.px_y + a.px_h > b.px_y;
            assert!(!(overlap_x && overlap_y), "split box charts overlap");
        }
    }
    for pm in &layout_b.part_metrics {
        assert!(
            pm.max_stretch < 1.5,
            "split box part '{}' stretch {:.3} must be < 1.5",
            pm.part_name,
            pm.max_stretch
        );
    }
}

/// 2. `facet` test: closed/watertight, deterministic & seed-sensitive, responds to `count`.
#[test]
fn facet_closed_seeded_and_count() {
    let base = make_sphere_part(0.5, 8, 16, "ball");
    let orig_vol = mesh_signed_volume(&base.build_mesh("ball".into(), String::new()).triangles);

    let f3_a = base.facet(3, 0.16, Some(7), 0, None).unwrap();
    let f3_b = base.facet(3, 0.16, Some(7), 0, None).unwrap();
    let f3_c = base.facet(3, 0.16, Some(99), 0, None).unwrap();
    let f12 = base.facet(12, 0.18, Some(7), 0, None).unwrap();

    let m3_a = f3_a.build_mesh("f3a".into(), String::new());
    let m3_b = f3_b.build_mesh("f3b".into(), String::new());
    let m3_c = f3_c.build_mesh("f3c".into(), String::new());
    let m12 = f12.build_mesh("f12".into(), String::new());

    assert!(is_mesh_watertight(&m3_a.triangles), "f3 must be closed");
    assert!(is_mesh_watertight(&m3_c.triangles), "f3_c must be closed");
    assert!(is_mesh_watertight(&m12.triangles), "f12 must be closed");

    assert_eq!(
        m3_a.triangles, m3_b.triangles,
        "facet must be deterministic for same seed"
    );
    assert_ne!(
        m3_a.triangles, m3_c.triangles,
        "facet must vary with seed"
    );

    let v3 = mesh_signed_volume(&m3_a.triangles);
    let v12 = mesh_signed_volume(&m12.triangles);
    assert!(v3 < orig_vol, "facet(3) must remove material");
    assert!(
        v12 < v3,
        "facet(12) volume ({v12:.4}) should be smaller than facet(3) ({v3:.4})"
    );
}

/// 3. Each displace kind (`smooth`, `ridged`, `cellular`, `layered`): closed, seeded, distinct.
#[test]
fn displace_all_kinds_closed_and_seeded() {
    let base = make_sphere_part(0.5, 10, 20, "orb");
    let legacy_smooth = base.displace(0.05, 0.4, Some(11), 0, None).unwrap();

    let kinds = [
        DisplaceKind::Smooth,
        DisplaceKind::Ridged,
        DisplaceKind::Cellular,
        DisplaceKind::Layered,
    ];
    let mut meshes = Vec::new();
    for kind in kinds {
        let a = base
            .displace_with_kind(0.05, 0.4, Some(11), 0, None, kind, None)
            .unwrap();
        let b = base
            .displace_with_kind(0.05, 0.4, Some(11), 0, None, kind, None)
            .unwrap();
        let c = base
            .displace_with_kind(0.05, 0.4, Some(77), 0, None, kind, None)
            .unwrap();

        let ma = a.build_mesh("a".into(), String::new());
        let mb = b.build_mesh("b".into(), String::new());
        let mc = c.build_mesh("c".into(), String::new());

        assert!(
            is_mesh_watertight(&ma.triangles),
            "displace kind {:?} must stay watertight",
            kind
        );
        assert_eq!(
            ma.triangles, mb.triangles,
            "displace kind {:?} must be deterministic",
            kind
        );
        assert_ne!(
            ma.triangles, mc.triangles,
            "displace kind {:?} must depend on seed",
            kind
        );
        if kind == DisplaceKind::Smooth {
            let ml = legacy_smooth.build_mesh("l".into(), String::new());
            assert_eq!(
                ma.triangles, ml.triangles,
                "smooth kind must stay byte-identical to legacy displace"
            );
        }
        meshes.push(ma.triangles);
    }

    // All four kinds must produce distinct displacements.
    for i in 0..meshes.len() {
        for j in (i + 1)..meshes.len() {
            assert_ne!(
                meshes[i], meshes[j],
                "displace kinds {i} and {j} must differ"
            );
        }
    }
}

/// 4. `split` test: chunks convex, volumes sum to original within 1%, closed.
#[test]
fn split_convex_closed_and_volume_conserving() {
    let block = Part::new_box(
        0.9,
        0.6,
        0.5,
        Color::parse("#8c8780").unwrap(),
        None,
        Some("block".into()),
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let orig_vol = mesh_signed_volume(&block.build_mesh("block".into(), String::new()).triangles);

    let grp = block.split(5, Some(23), 0.0, None, 0, None).unwrap();
    let chunks = grp.parts();
    assert_eq!(chunks.len(), 5, "expected 5 chunks");

    let mut vol_sum = 0.0_f64;
    for chunk in &chunks {
        let pm = chunk.build_mesh(chunk.name.clone().unwrap_or_default(), String::new());
        assert!(
            is_mesh_watertight(&pm.triangles),
            "chunk '{}' must be closed",
            pm.name
        );
        assert!(
            is_mesh_convex(&pm.triangles, 1e-4),
            "chunk '{}' from a convex box must be convex",
            pm.name
        );
        vol_sum += mesh_signed_volume(&pm.triangles);
    }
    let rel_err = (vol_sum - orig_vol).abs() / orig_vol;
    assert!(
        rel_err < 0.01,
        "chunk volume sum ({vol_sum:.6}) differs from original ({orig_vol:.6}) by {:.3}% (limit 1%)",
        rel_err * 100.0
    );
}

/// 5. Broken stone in kits: splitting/faceting one interior block of a tiled `blocks()` course
///    preserves texture, UVs, chips, and tiles with zero `tile_seam` warnings.
#[test]
fn kit_course_split_and_facet_one_block_tiles_cleanly() {
    let stone_col = Color::parse("#8a857c").unwrap();
    let tex_opt = BlockTextureOption::from_kind(TextureKind::RoughStone);
    let courses = vec![
        CourseSpec::new(0.40, 0.02, None, None, None).unwrap(),
        CourseSpec::new(0.40, 0.0, None, None, None).unwrap(),
        CourseSpec::new(0.40, 0.0, None, None, None).unwrap(),
    ];
    let wall = build_blocks_group(
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        1.20,
        courses,
        0.30,
        stone_col,
        None,
        (0.55, 0.72),
        0.012,
        BondKind::Running,
        0.0,
        0.012,
        &[],
        Some(tex_opt),
        7,
        0,
        "masonry".into(),
    )
    .unwrap();

    // Split interior block 1 of course 2 with a 6 mm crack, and facet interior block 1 of course 3.
    let c2 = wall.part("masonry_c2").unwrap();
    let c2_cracked = c2
        .split(2, Some(13), 0.006, Some("masonry_c2".into()), 0, Some(1))
        .unwrap();
    let c3 = wall.part("masonry_c3").unwrap();
    let c3_worn = c3.facet(2, 0.14, Some(21), 0, Some(1)).unwrap();

    let worn_wall = wall
        .replace("masonry_c2", SceneNode::Group(c2_cracked))
        .unwrap()
        .replace("masonry_c3", SceneNode::Part(c3_worn))
        .unwrap();

    let asset = Asset::new(
        "worn_kit_wall".into(),
        vec![SceneNode::Group(worn_wall)],
        Some(4000),
        None,
    )
    .unwrap()
    .with_tile(Some(2.0), Vec::new())
    .unwrap();
    let scene = asset.build_scene_mesh();
    let seam_warnings = check_tile_seam(&scene, 2.0, &[]);
    assert!(
        seam_warnings.is_empty(),
        "course with one split block and one faceted block must still tile cleanly: {:?}",
        seam_warnings
    );
    let check = run_checks(&asset, &scene, None);
    assert!(
        check.warnings.is_empty(),
        "expected zero warnings on worn tiled wall: {:?}",
        check.warnings
    );
}

/// 6. `reduce` test: closed, target met, silhouette IoU > 0.95 on a sphere and a box, refuses tiny target.
#[test]
fn reduce_closed_target_met_and_high_silhouette_iou() {
    // Refuses below sensible minimum (< 4).
    let simple_box = Part::new_box(
        0.8,
        0.8,
        0.8,
        Color::parse("#7c7c80").unwrap(),
        None,
        Some("cube".into()),
    )
    .unwrap();
    assert!(
        simple_box.reduce(2).is_err(),
        "reduce below 4 triangles must fail"
    );

    // (a) Sphere: 640-tri sphere reduced to 160 tris.
    let hi_sphere = make_sphere_part(0.5, 16, 24, "sphere");
    let lo_sphere = hi_sphere.reduce(160).unwrap();
    let _m_hi_s = hi_sphere.build_mesh("hi_s".into(), String::new());
    let m_lo_s = lo_sphere.build_mesh("lo_s".into(), String::new());
    assert!(
        m_lo_s.triangles.len() <= 160,
        "sphere reduced to {} > 160",
        m_lo_s.triangles.len()
    );
    assert!(
        is_mesh_watertight(&m_lo_s.triangles),
        "reduced sphere must stay closed"
    );

    let a_hi_s = Asset::new("hi_s".into(), vec![SceneNode::Part(hi_sphere)], None, None).unwrap();
    let a_lo_s = Asset::new("lo_s".into(), vec![SceneNode::Part(lo_sphere)], None, None).unwrap();
    let fm_s = compute_far_metrics_with_atlas(
        &a_hi_s.build_scene_mesh(),
        &a_lo_s.build_scene_mesh(),
        None,
    );
    assert!(
        fm_s.front_iou > 0.95 && fm_s.left_iou > 0.95,
        "reduced sphere silhouette IoU too low: front={:.4}, left={:.4}",
        fm_s.front_iou,
        fm_s.left_iou
    );

    // (b) Rounded/beveled box (~100+ tris) reduced to 24 tris.
    let hi_box = Part::new_box_ex(
        0.8,
        0.6,
        0.5,
        Color::parse("#8a7e70").unwrap(),
        None,
        Some(0.03),
        true,
        None,
        None,
        Some("box_hi".into()),
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let lo_box = hi_box.reduce(24).unwrap();
    let m_lo_b = lo_box.build_mesh("lo_b".into(), String::new());
    assert!(
        m_lo_b.triangles.len() <= 24,
        "box reduced to {} > 24",
        m_lo_b.triangles.len()
    );
    assert!(
        is_mesh_watertight(&m_lo_b.triangles),
        "reduced box must stay closed"
    );
    let a_hi_b = Asset::new("hi_b".into(), vec![SceneNode::Part(hi_box)], None, None).unwrap();
    let a_lo_b = Asset::new("lo_b".into(), vec![SceneNode::Part(lo_box)], None, None).unwrap();
    let fm_b = compute_far_metrics_with_atlas(
        &a_hi_b.build_scene_mesh(),
        &a_lo_b.build_scene_mesh(),
        None,
    );
    assert!(
        fm_b.front_iou > 0.95 && fm_b.left_iou > 0.95,
        "reduced box silhouette IoU too low: front={:.4}, left={:.4}",
        fm_b.front_iou,
        fm_b.left_iou
    );
}

/// 7. `bake_from` test: a bumped high sphere baked onto a low sphere produces perturbed normals
///    matching `high` with zero misses, and a shifted high sphere triggers `bake_miss`.
#[test]
fn bake_from_bumped_sphere_gives_expected_normals_and_no_misses() {
    let high = make_sphere_part(0.5, 18, 32, "bumped_high")
        .displace_with_kind(0.04, 0.22, Some(5), 0, None, DisplaceKind::Ridged, None)
        .unwrap()
        .smooth(60.0)
        .unwrap();
    let low_plain = make_sphere_part(0.5, 8, 14, "low_sphere")
        .smooth(60.0)
        .unwrap()
        .apply_material(mat_stone(BaseMaterial::Plaster));
    let low_baked = low_plain.bake_from(high.clone());

    let asset_plain = Asset::new(
        "plain_s".into(),
        vec![SceneNode::Part(low_plain.clone())],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);
    let asset_baked = Asset::new(
        "baked_s".into(),
        vec![SceneNode::Part(low_baked)],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);

    let out_plain = build_asset_with_options(
        &asset_plain,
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
    let out_baked = build_asset_with_options(
        &asset_baked,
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

    assert!(
        !out_baked.check.warnings.iter().any(|w| w.code == "bake_miss"),
        "aligned bumped sphere bake must have zero misses: {:?}",
        out_baked.check.warnings
    );

    // Compare baked normal maps directly: high-detail bake must carry strong tangential normal variation.
    let (pbr_plain, _) = bake_pbr_texture_set(
        &asset_plain.build_scene_mesh(),
        BakeQuality::Draft,
        0.003,
        0,
    )
    .unwrap();
    let (pbr_baked, _) = bake_pbr_texture_set(
        &asset_baked.build_scene_mesh(),
        BakeQuality::Draft,
        0.003,
        0,
    )
    .unwrap();
    assert_eq!(pbr_baked.bake_misses.len(), 1);
    assert_eq!(pbr_baked.bake_misses[0].1, 0, "expected 0 missed texels");

    let mut diff_sum = 0.0_f64;
    let mut covered = 0_usize;
    for (i, &cid) in pbr_baked.mask_chart_id.iter().enumerate() {
        if cid >= 0 {
            covered += 1;
            let a = &pbr_plain.normal_rgb[(i * 3)..(i * 3 + 3)];
            let b = &pbr_baked.normal_rgb[(i * 3)..(i * 3 + 3)];
            diff_sum += ((a[0] as f64 - b[0] as f64).abs()
                + (a[1] as f64 - b[1] as f64).abs()
                + (a[2] as f64 - b[2] as f64).abs())
                / 3.0;
        }
    }
    let mean_diff = diff_sum / (covered.max(1) as f64);
    assert!(
        mean_diff > 4.0,
        "baked high-res normal map should differ clearly from plain sphere (mean diff = {mean_diff:.2})"
    );
    let _ = out_plain;

    // Bad case: high sphere shifted far away must trigger `bake_miss` naming the part.
    let far_high = high.translate(Vec3::new(3.0, 0.0, 0.0));
    let low_bad = low_plain.bake_from(far_high);
    let asset_bad = Asset::new("bad_bake".into(), vec![SceneNode::Part(low_bad)], None, None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let out_bad = build_asset_with_options(
        &asset_bad,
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
    let miss_w = out_bad
        .check
        .warnings
        .iter()
        .find(|w| w.code == "bake_miss")
        .expect("shifted high mesh must trigger bake_miss");
    assert_eq!(miss_w.part.as_deref(), Some("low_sphere"));
}

/// 8. `far="auto"` test: leaves out `fine`/`mid` parts, meets `far_budget`, passes `far_outline` & `far_colour`, exports `far_glb`.
#[test]
fn auto_far_form_drops_fine_mid_meets_budget_and_passes_checks() {
    let main_body = make_sphere_part(0.55, 14, 24, "dome_main")
        .facet(8, 0.14, Some(3), 0, None)
        .unwrap()
        .apply_material(mat_stone(BaseMaterial::Granite))
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let fine_rivet = Part::new_cylinder(
        0.025,
        0.03,
        12,
        vec![Color::parse("#686b70").unwrap()],
        None,
        Some("fine_cap".into()),
    )
    .unwrap()
    .with_detail_tag(DetailTag::Fine)
    .place(Anchor::parse("bottom").unwrap(), main_body.at(Anchor::parse("top").unwrap()));
    let mid_collar = Part::new_cylinder(
        0.12,
        0.04,
        16,
        vec![Color::parse("#686b70").unwrap()],
        None,
        Some("mid_collar".into()),
    )
    .unwrap()
    .with_detail_tag(DetailTag::Mid)
    .place(Anchor::parse("bottom").unwrap(), main_body.at(Anchor::parse("top").unwrap()).add(Vec3::new(0.0, -0.02, 0.0)));

    let asset = Asset::new(
        "auto_far_test".into(),
        vec![
            SceneNode::Part(main_body),
            SceneNode::Part(mid_collar),
            SceneNode::Part(fine_rivet),
        ],
        Some(3000),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic)
    .with_far_auto(true, Some(120))
    .unwrap();

    let out = build_asset_with_options(
        &asset,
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

    assert!(out.check.ok, "auto far build failed: {:?}", out.check.errors);
    assert!(out.far_glb.is_some(), "expected far_glb to be exported");
    let far = out.check.far.as_ref().expect("expected report.far");
    assert!(
        far.triangles <= 120,
        "auto far triangles {} exceeded budget 120",
        far.triangles
    );
    assert!(
        far.outline_iou >= 0.80,
        "auto far outline IoU {:.3} below 0.80",
        far.outline_iou
    );
    assert!(
        !out.check.warnings.iter().any(|w| w.code == "far_outline" || w.code == "far_colour"),
        "unexpected far warning: {:?}",
        out.check.warnings
    );
}

/// 9. New checks (`sunk_too_deep` and `split_tiny`) fire on bad cases and stay silent on good cases.
#[test]
fn new_checks_sunk_too_deep_and_split_tiny() {
    // Slightly sunk (15% of 1.0 m height -> -0.15 m): fine, zero warnings!
    let slightly_sunk = Part::new_box(
        0.8,
        1.0,
        0.8,
        Color::parse("#7d8084").unwrap(),
        None,
        Some("seated_pillar".into()),
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, -0.15, 0.0));
    let a_ok = Asset::new("sunk_ok".into(), vec![SceneNode::Part(slightly_sunk)], None, None).unwrap();
    let c_ok = run_checks(&a_ok, &a_ok.build_scene_mesh(), None);
    assert!(
        c_ok.warnings.is_empty(),
        "slightly sunk part should have zero warnings: {:?}",
        c_ok.warnings
    );

    // Sunk too deep (45% of 1.0 m height -> -0.45 m): triggers `sunk_too_deep` naming the part!
    let deep = Part::new_box(
        0.8,
        1.0,
        0.8,
        Color::parse("#7d8084").unwrap(),
        None,
        Some("buried_pillar".into()),
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, -0.45, 0.0));
    let a_deep = Asset::new("sunk_bad".into(), vec![SceneNode::Part(deep)], None, None).unwrap();
    let c_deep = run_checks(&a_deep, &a_deep.build_scene_mesh(), None);
    let sd = c_deep
        .warnings
        .iter()
        .find(|w| w.code == "sunk_too_deep")
        .expect("expected sunk_too_deep warning");
    assert_eq!(sd.part.as_deref(), Some("buried_pillar"));

    // `split_tiny`: splitting a box into 60 pieces guarantees fragments under 2% of original volume.
    let slab = Part::new_box(
        1.0,
        0.4,
        1.0,
        Color::parse("#8a8680").unwrap(),
        None,
        Some("shattered".into()),
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let tiny_grp = slab.split(60, Some(3), 0.0, None, 0, None).unwrap();
    let a_tiny = Asset::new("tiny_split".into(), vec![SceneNode::Group(tiny_grp)], None, None).unwrap();
    let c_tiny = run_checks(&a_tiny, &a_tiny.build_scene_mesh(), None);
    assert!(
        c_tiny.warnings.iter().any(|w| w.code == "split_tiny"),
        "expected split_tiny warning on 60-piece split: {:?}",
        c_tiny.warnings
    );
}

/// 10. Round 2: `subdivide(edge)` keeps the shape closed, splits all edges down to <= edge,
///     preserves UVs and colours, and `displace(..., detail=...)` creates real relief on flat faces.
#[test]
fn subdivide_and_displace_detail_refine_flat_faces() {
    let cube = Part::new_box(
        0.8,
        0.8,
        0.8,
        Color::parse("#8a857e").unwrap(),
        None,
        Some("flat_block".into()),
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let m0 = cube.build_mesh("cube0".into(), String::new());
    let vol0 = mesh_signed_volume(&m0.triangles);

    let sub = cube.subdivide(0.25).unwrap();
    let ms = sub.build_mesh("cube_sub".into(), String::new());
    assert!(
        is_mesh_watertight(&ms.triangles),
        "subdivided box must stay closed"
    );
    assert!(
        ms.triangles.len() > m0.triangles.len() * 4,
        "subdivide(0.25) on 0.8m box should refine faces substantially, got {} tris",
        ms.triangles.len()
    );
    let max_edge = ms
        .triangles
        .iter()
        .flat_map(|t| {
            [
                t.v[0].sub(t.v[1]).length(),
                t.v[1].sub(t.v[2]).length(),
                t.v[2].sub(t.v[0]).length(),
            ]
        })
        .fold(0.0_f64, f64::max);
    assert!(
        max_edge <= 0.25 + 1e-6,
        "max edge after subdivide(0.25) was {max_edge:.4} > 0.25"
    );
    let vols = mesh_signed_volume(&ms.triangles);
    assert!(
        (vols - vol0).abs() / vol0 < 1e-5,
        "subdivide must preserve volume ({vols:.6} vs {vol0:.6})"
    );
    assert_eq!(ms.colors, m0.colors, "subdivide must preserve colours");
    // UVs should remain finite and within the box's original UV range.
    let mut min_u0 = f64::INFINITY;
    let mut max_u0 = f64::NEG_INFINITY;
    let mut min_v0 = f64::INFINITY;
    let mut max_v0 = f64::NEG_INFINITY;
    for tri in &m0.triangles {
        for uv in &tri.uv {
            min_u0 = min_u0.min(uv[0]);
            max_u0 = max_u0.max(uv[0]);
            min_v0 = min_v0.min(uv[1]);
            max_v0 = max_v0.max(uv[1]);
        }
    }
    for tri in &ms.triangles {
        for uv in &tri.uv {
            assert!(uv[0].is_finite() && uv[1].is_finite());
            assert!(
                uv[0] >= min_u0 - 1e-6 && uv[0] <= max_u0 + 1e-6,
                "u={} outside [{min_u0}, {max_u0}]",
                uv[0]
            );
            assert!(
                uv[1] >= min_v0 - 1e-6 && uv[1] <= max_v0 + 1e-6,
                "v={} outside [{min_v0}, {max_v0}]",
                uv[1]
            );
        }
    }

    // Displace with detail=0.14 on a flat box must refine interior faces and create varied normals.
    let bumpy = cube
        .displace_with_kind(0.03, 0.25, Some(17), 0, None, DisplaceKind::Ridged, Some(0.14))
        .unwrap();
    let mb = bumpy.build_mesh("bumpy".into(), String::new());
    assert!(is_mesh_watertight(&mb.triangles), "displaced detail box must stay closed");
    assert!(
        mb.triangles.len() > 200,
        "displace(detail=0.14) should subdivide before displacing, got {} tris",
        mb.triangles.len()
    );
    // Check that triangles on the top face (y near 0.8) have tilted normals, not just pure (0,1,0).
    let mut tilted_top = 0_usize;
    for tri in &mb.triangles {
        if tri.normal.y > 0.4 && tri.normal.y < 0.995 {
            tilted_top += 1;
        }
    }
    assert!(
        tilted_top > 20,
        "displace(detail=0.14) on flat box should create interior relief across faces, got only {tilted_top} tilted top tris"
    );
}

/// 11. Round 2: Baking a flat high mesh onto the same flat low mesh must give a uniform
///     neutral normal map with zero edge lines or streaks.
#[test]
fn bake_from_flat_on_flat_gives_uniform_normal_map_no_lines() {
    // Case A: Faceted flat polyhedron baked onto itself (tests sharp facet seams + general unwrap).
    let flat_poly = make_sphere_part(0.55, 8, 16, "flat_poly")
        .facet(8, 0.16, Some(31), 0, None)
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let baked_poly = flat_poly.clone().bake_from(flat_poly.clone());

    let asset_poly = Asset::new(
        "flat_on_flat_poly".into(),
        vec![SceneNode::Part(baked_poly)],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);

    let (pbr_poly, _) = bake_pbr_texture_set(
        &asset_poly.build_scene_mesh(),
        BakeQuality::Draft,
        0.003,
        0,
    )
    .unwrap();
    assert_eq!(pbr_poly.bake_misses.len(), 1);
    assert_eq!(pbr_poly.bake_misses[0].1, 0, "flat-on-flat poly must have 0 misses");

    let mut covered = 0_usize;
    let mut outliers = 0_usize;
    let mut max_dev = 0_i32;
    for (i, &cid) in pbr_poly.mask_chart_id.iter().enumerate() {
        if cid >= 0 {
            covered += 1;
            let n = &pbr_poly.normal_rgb[(i * 3)..(i * 3 + 3)];
            let dx = (n[0] as i32 - 128).abs();
            let dy = (n[1] as i32 - 128).abs();
            let dz = (n[2] as i32 - 255).abs();
            let d = dx.max(dy).max(dz);
            if d > max_dev {
                max_dev = d;
            }
            if d > 2 {
                outliers += 1;
            }
        }
    }
    assert!(covered > 1000, "expected >1000 covered texels, got {covered}");
    assert_eq!(
        outliers, 0,
        "flat-on-flat faceted bake must have uniform normal map (0 outliers), got {outliers}/{covered} (max_dev={max_dev})"
    );

    // Case B: Subdivided flat box baked onto coarse flat box (tests multi-tri diagonal edges).
    let low_box = Part::new_box(
        0.8,
        0.6,
        0.7,
        Color::parse("#888888").unwrap(),
        None,
        Some("flat_box".into()),
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let high_box = low_box.subdivide(0.15).unwrap();
    let baked_box = low_box.bake_from(high_box);
    let asset_box = Asset::new(
        "flat_on_flat_box".into(),
        vec![SceneNode::Part(baked_box)],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);

    let (pbr_box, _) = bake_pbr_texture_set(
        &asset_box.build_scene_mesh(),
        BakeQuality::Draft,
        0.003,
        0,
    )
    .unwrap();
    assert_eq!(pbr_box.bake_misses[0].1, 0, "flat-on-flat box must have 0 misses");

    let mut box_outliers = 0_usize;
    let mut box_max_dev = 0_i32;
    let mut box_covered = 0_usize;
    for (i, &cid) in pbr_box.mask_chart_id.iter().enumerate() {
        if cid >= 0 {
            box_covered += 1;
            let n = &pbr_box.normal_rgb[(i * 3)..(i * 3 + 3)];
            let d = (n[0] as i32 - 128)
                .abs()
                .max((n[1] as i32 - 128).abs())
                .max((n[2] as i32 - 255).abs());
            if d > box_max_dev {
                box_max_dev = d;
            }
            if d > 2 {
                box_outliers += 1;
            }
        }
    }
    assert!(box_covered > 1000);
    assert_eq!(
        box_outliers, 0,
        "subdivided flat box baked onto flat box must have uniform normal map, got {box_outliers}/{box_covered} (max_dev={box_max_dev})"
    );
}

/// 12. Merge intersection: Slice 12 (facet, displace detail, reduce, bake_from, far="auto")
///     together with Slice 7b (soft cover, cover shell, PBR lineup views) and Slice 11 (glass + liquid).
#[test]
fn merge_slice12_with_slice7b_cover_lineup_and_slice11_optics() {
    // (a) Sculpted granite plinth with soft moss cover AND a snow cover shell on top + far="auto"
    let base_mass = make_sphere_part(0.50, 8, 16, "stone_plinth")
        .facet(6, 0.14, Some(5), 0, None)
        .unwrap();
    let high = base_mass
        .displace_with_kind(0.025, 0.30, Some(9), 0, None, DisplaceKind::Ridged, Some(0.14))
        .unwrap()
        .smooth(55.0)
        .unwrap();
    let low = high
        .reduce(280)
        .unwrap()
        .smooth(55.0)
        .unwrap()
        .bake_from(high)
        .apply_material(mat_stone(BaseMaterial::Granite))
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, -0.06, 0.0));

    let moss = Color::parse_named("moss".into(), "#5a7244").unwrap();
    let snow = Color::parse_named("snow".into(), "#d8dde2").unwrap();
    let soft_covered = match part_cover_ex(
        &low,
        moss,
        Direction::Up,
        55.0,
        0.55,
        0.35,
        0.0,
        0.35,
        true,
        Some(12),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Part(p) => p,
        CoverOutcome::Group(_) => panic!("soft-only cover should return Part"),
    };
    let shelled_node = match part_cover_ex(
        &soft_covered,
        snow,
        Direction::Up,
        42.0,
        0.60,
        0.20,
        0.022,
        0.25,
        true,
        Some(14),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Group(g) => SceneNode::Group(g),
        CoverOutcome::Part(p) => SceneNode::Part(p),
    };

    let asset = Asset::new("covered_stone".into(), vec![shelled_node], Some(2500), None)
        .unwrap()
        .with_style(StyleKind::Realistic)
        .with_far_auto(true, Some(120))
        .unwrap();

    let out = build_asset_with_options(
        &asset,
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
    assert!(out.check.ok, "covered sculpted stone build failed: {:?}", out.check.errors);
    assert!(
        !out.check.warnings.iter().any(|w| w.code == "bake_miss"),
        "soft cover + cover shell on bake_from stone must not cause bake_miss: {:?}",
        out.check.warnings
    );
    assert!(
        out.check.cover_shells.as_ref().is_some_and(|v| !v.is_empty()),
        "expected cover_shells report entry on covered sculpted stone"
    );
    assert!(out.far_glb.is_some(), "expected automatic far_glb");

    // Verify PBR lineup view renders deterministically for the sculpted covered stone.
    let scene = asset.build_scene_mesh();
    let items = vec![("seed 0".to_string(), &scene, 0_i64)];
    let lu1 = render_pbr_labeled_lineup_with_view(
        &items,
        None,
        LineupView::FrontLeft,
        BakeQuality::Draft,
        0.003,
    )
    .unwrap();
    let lu2 = render_pbr_labeled_lineup_with_view(
        &items,
        None,
        LineupView::FrontLeft,
        BakeQuality::Draft,
        0.003,
    )
    .unwrap();
    assert_eq!(lu1.rgb, lu2.rgb, "PBR lineup of sculpted covered stone must be deterministic");

    // (b) Sculpted granite base alongside clear glass vessel + ruby liquid: liquids stay liquid.
    let plinth = Part::new_box(
        0.50,
        0.16,
        0.50,
        Color::parse("#62666b").unwrap(),
        None,
        Some("stone_pad".into()),
    )
    .unwrap()
    .facet(3, 0.12, Some(7), 0, None)
    .unwrap()
    .apply_material(mat_stone(BaseMaterial::Granite))
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let top_y = plinth.bounds().max.y;

    let glass_mat = MaterialSpec::new_ex(
        BaseMaterial::Glass,
        None,
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
        Some(0.92),
        None,
    )
    .unwrap();
    let liquid_mat = MaterialSpec::new_ex(
        BaseMaterial::Liquid,
        Some(Color::parse("#b82838").unwrap()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
        Some(0.70),
        None,
    )
    .unwrap();

    let vessel = Part::new_cylinder(
        0.09,
        0.22,
        24,
        vec![Color::parse("#d0e4ee").unwrap()],
        None,
        Some("glass_jar".into()),
    )
    .unwrap()
    .apply_material(glass_mat)
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, top_y - 0.004, 0.0));
    let elixir = Part::new_cylinder(
        0.078,
        0.15,
        24,
        vec![Color::parse("#b82838").unwrap()],
        None,
        Some("elixir".into()),
    )
    .unwrap()
    .apply_material(liquid_mat)
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, top_y + 0.004, 0.0));

    let mixed_asset = Asset::new(
        "stone_and_vessel".into(),
        vec![
            SceneNode::Part(plinth),
            SceneNode::Part(vessel),
            SceneNode::Part(elixir),
        ],
        Some(3000),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic)
    .with_far_auto(true, Some(150))
    .unwrap();
    let mixed_scene = mixed_asset.build_scene_mesh();
    let liquid_mesh = mixed_scene
        .meshes
        .iter()
        .find(|m| m.name == "elixir")
        .expect("elixir mesh missing");
    assert_eq!(liquid_mesh.materials[0].base, BaseMaterial::Liquid);
    let mixed_out = build_asset_with_options(
        &mixed_asset,
        None,
        RenderMode::View,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Realistic),
            quality: BakeQuality::Draft,
            build_seed: 0,
        },
    )
    .unwrap();
    assert!(mixed_out.check.ok, "stone + glass/liquid build failed: {:?}", mixed_out.check.errors);
    assert!(mixed_out.png.is_some());
    assert!(mixed_out.far_glb.is_some());
}

/// 13. Merge intersection with Slice 8b:
///     - `bake_from` runs inside 8b's faster bake, reports `bake_stages` (`bake_from_bvh` + stages),
///       and keys the bake cache on the `high` shape (changing `high` with identical `low` invalidates cache).
///     - `split` and `facet` blocks work with `brick(mortar=False)` and `mw.near` localized soot deposits.
#[test]
fn merge_slice12_with_slice8b_fast_bake_cache_mortarless_brick_and_near_deposits() {
    // (a) `bake_from` stage timings + cache keying on `high`
    let base = make_sphere_part(0.50, 8, 16, "sculpt_low")
        .facet(6, 0.14, Some(4), 0, None)
        .unwrap();
    let high_a = base
        .displace_with_kind(0.03, 0.25, Some(11), 0, None, DisplaceKind::Ridged, Some(0.16))
        .unwrap()
        .smooth(55.0)
        .unwrap();
    let high_b = base
        .displace_with_kind(0.03, 0.25, Some(77), 0, None, DisplaceKind::Cellular, Some(0.16))
        .unwrap()
        .smooth(55.0)
        .unwrap();
    let low_base = base
        .smooth(55.0)
        .unwrap()
        .apply_material(mat_stone(BaseMaterial::Granite));

    let asset_a = Asset::new(
        "cache_hi_a".into(),
        vec![SceneNode::Part(low_base.clone().bake_from(high_a))],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);
    let asset_b = Asset::new(
        "cache_hi_b".into(),
        vec![SceneNode::Part(low_base.bake_from(high_b))],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);

    let scene_a = asset_a.build_scene_mesh();
    let scene_b = asset_b.build_scene_mesh();
    let (pbr_a, _, stages_a) =
        bake_pbr_texture_set_with_timings(&scene_a, BakeQuality::Draft, 0.003, 0).unwrap();
    let stage_names_a: Vec<&str> = stages_a.iter().map(|(k, _)| k.as_str()).collect();
    assert!(
        stage_names_a.contains(&"bake_from_bvh")
            && stage_names_a.contains(&"atlas")
            && stage_names_a.contains(&"masks")
            && stage_names_a.contains(&"encode"),
        "expected bake_from_bvh + 8b stage timings, got {:?}",
        stage_names_a
    );
    // Re-baking identical scene hits the bake cache.
    let (_, _, stages_hit) =
        bake_pbr_texture_set_with_timings(&scene_a, BakeQuality::Draft, 0.003, 0).unwrap();
    assert_eq!(stages_hit.len(), 1);
    assert_eq!(stages_hit[0].0, "cache_hit");

    // Same `low`, different `high` MUST miss cache and yield a different normal map.
    let (pbr_b, _, stages_b) =
        bake_pbr_texture_set_with_timings(&scene_b, BakeQuality::Draft, 0.003, 0).unwrap();
    assert!(
        stages_b.iter().any(|(k, _)| k == "bake_from_bvh"),
        "different high mesh must invalidate bake cache, got {:?}",
        stages_b
    );
    assert_ne!(
        pbr_a.normal_rgb, pbr_b.normal_rgb,
        "different high meshes must produce different baked normal maps"
    );

    // (b) `split` & `facet` on `blocks()` course with `brick(mortar=False)` and `mw.near` soot deposit
    let firebox = Part::new_box(
        0.24,
        0.24,
        0.24,
        Color::parse("#5c6066").unwrap(),
        None,
        Some("firebox".into()),
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.35, 0.10, 0.12));
    let soot_dep = DepositSpec::new(
        DepositTarget::from_part(&firebox),
        CoatingKind::Soot,
        0.40,
        0.90,
        0.30,
    )
    .unwrap();
    let mut brick_mat = MaterialSpec::new(
        BaseMaterial::Brick,
        None,
        None,
        None,
        0.20,
        0.10,
        1.0,
        0,
    )
    .unwrap();
    brick_mat.mortar = false;
    brick_mat.deposits = vec![soot_dep];

    let brick_col = Color::parse("#9b4c38").unwrap();
    let courses = vec![
        CourseSpec::new(0.32, 0.0, None, None, None).unwrap(),
        CourseSpec::new(0.32, 0.0, None, None, None).unwrap(),
    ];
    let wall = build_blocks_group(
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        0.64,
        courses,
        0.24,
        brick_col,
        None,
        (0.45, 0.55),
        0.008,
        BondKind::Running,
        0.0,
        0.0,
        &[],
        None,
        5,
        0,
        "hearth_wall".into(),
    )
    .unwrap()
    .apply_material(brick_mat);

    let c1 = wall
        .part("hearth_wall_c1")
        .unwrap()
        .split(2, Some(13), 0.005, Some("hearth_wall_c1".into()), 0, Some(1))
        .unwrap();
    let c2 = wall
        .part("hearth_wall_c2")
        .unwrap()
        .facet(2, 0.14, Some(17), 0, Some(1))
        .unwrap();
    let worn_wall = wall
        .replace("hearth_wall_c1", SceneNode::Group(c1))
        .unwrap()
        .replace("hearth_wall_c2", SceneNode::Part(c2))
        .unwrap();

    let wall_asset = Asset::new(
        "broken_brick_hearth".into(),
        vec![SceneNode::Group(worn_wall), SceneNode::Part(firebox)],
        Some(4000),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);
    let wall_scene = wall_asset.build_scene_mesh();
    // Confirm mortar=False and deposits survived both `split()` and `facet()`.
    let split_part = wall_scene
        .meshes
        .iter()
        .find(|m| m.name.starts_with("hearth_wall_c1_"))
        .expect("split brick block missing");
    assert!(!split_part.materials[0].mortar, "mortar=False must survive split()");
    assert_eq!(split_part.materials[0].deposits.len(), 1, "deposits must survive split()");
    let faceted_part = wall_scene
        .meshes
        .iter()
        .find(|m| m.name == "hearth_wall_c2")
        .expect("faceted brick course missing");
    assert!(!faceted_part.materials[0].mortar, "mortar=False must survive facet()");
    assert_eq!(faceted_part.materials[0].deposits.len(), 1, "deposits must survive facet()");

    let wall_out = build_asset_with_options(
        &wall_asset,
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
    assert!(
        wall_out.check.ok,
        "broken mortarless brick wall with near soot failed: {:?}",
        wall_out.check.errors
    );
}

/// 14. Merge intersection: Slice 12 (facet, layered/ridged displace, split, detail tags, far="auto")
///     together with Slice 10 (toon cel shading, watertight outlines, fine omission, toon far forms).
#[test]
fn merge_slice12_with_slice10_toon_outlines_split_and_auto_far() {
    use crate::outline::{build_outline_scene, is_closed_outline_hull};
    use crate::toon::{DetailTag as ToonDetailTag, ToonConfig};

    // Confirm DetailTag is unified into a single type shared by rock and toon.
    let unified: ToonDetailTag = DetailTag::Fine;
    assert_eq!(unified, ToonDetailTag::Fine);

    // 1. Faceted + displaced slab: convex-envelope outline follows facets without noise crawling.
    let slab = make_sphere_part(0.55, 7, 16, "sculpted_slab")
        .facet(6, 0.14, Some(4), 0, None)
        .unwrap()
        .displace_with_kind(0.035, 0.22, Some(11), 0, None, DisplaceKind::Layered, None)
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.30, -0.05, 0.0));

    // 2. Split chunks: each piece gets its own watertight outline hull.
    let split_chunks = Part::new_box(
        0.55,
        0.40,
        0.45,
        Color::parse("#9aa2aa").unwrap(),
        None,
        Some("split_block".into()),
    )
    .unwrap()
    .facet(4, 0.12, Some(7), 0, None)
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.45, 0.0, 0.0))
    .split(2, Some(9), 0.03, Some("chunk".into()), 0, None)
    .unwrap();

    // 3. Fine detail chip omitted in toon style AND dropped by auto-far.
    let fine_chip = Part::new_box(
        0.10,
        0.08,
        0.10,
        Color::parse("#7d838a").unwrap(),
        None,
        Some("fine_chip".into()),
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.0, 0.55))
    .with_detail_tag(DetailTag::Fine);

    let asset = Asset::new(
        "toon_sculpt_merge".into(),
        vec![
            SceneNode::Part(slab),
            SceneNode::Group(split_chunks),
            SceneNode::Part(fine_chip),
        ],
        Some(4000),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Toon)
    .with_far_auto(true, Some(140))
    .unwrap();

    let (toon_scene, omitted) = asset.build_scene_mesh_for_style(StyleKind::Toon).unwrap();
    assert_eq!(omitted.len(), 1);
    assert_eq!(omitted[0].name, "fine_chip");
    assert_eq!(omitted[0].detail, "fine");

    // Verify each visible part (displaced slab + both split chunks) has a closed outline hull.
    let toon_cfg = ToonConfig::default();
    let outlines = build_outline_scene(&toon_scene, &toon_cfg);
    assert_eq!(outlines.len(), 3, "expected slab + 2 split chunks each outlined");
    for h in &outlines {
        assert!(
            is_closed_outline_hull(h),
            "outline hull for '{}' must be closed/watertight",
            h.part_name
        );
    }

    let built = build_asset_with_options(
        &asset,
        None,
        RenderMode::Sheet,
        None,
        BuildOptions::default(),
    )
    .unwrap();
    assert!(built.check.ok, "toon sculpt build failed: {:?}", built.check.errors);
    assert!(
        !built
            .check
            .warnings
            .iter()
            .any(|w| matches!(w.code.as_str(), "outline_gap" | "faceted_curve")),
        "unexpected toon warnings on faceted/displaced stone: {:?}",
        built.check.warnings
    );
    assert!(built.glb.is_some());
    assert!(built.far_glb.is_some(), "far='auto' must export far_glb in toon style");
    let far_rep = built.check.far.as_ref().expect("far report missing in toon style");
    assert!(far_rep.triangles <= 140);
    assert!(
        far_rep.outline_iou >= 0.85,
        "toon auto-far IoU too low: {}",
        far_rep.outline_iou
    );
    let sheet_png = built.sheet_png.as_ref().expect("toon sheet missing");
    // Sheet with far column must be 4 columns (2048x1024).
    let w = u32::from_be_bytes([sheet_png[16], sheet_png[17], sheet_png[18], sheet_png[19]]);
    let h = u32::from_be_bytes([sheet_png[20], sheet_png[21], sheet_png[22], sheet_png[23]]);
    assert_eq!((w, h), (2048, 1024), "toon sheet with far='auto' must include far column");
}

/// 15. Merge intersection: Slice 12 (facet, displace detail, reduce, bake_from, split, far="auto")
///     together with Slice 9 (unified StyleKind::Painted / StyleProfile, painted masks driven by
///     bake_from normals/occlusion/crevices, painted cover & near deposits, painted far column).
#[test]
fn merge_slice12_with_slice9_painted_bake_from_cover_deposits_and_auto_far() {
    use crate::painted::bake_painted_texture_set_with_timings;

    // Confirm unified StyleKind::Painted profile fields.
    let prof = StyleKind::Painted.profile();
    assert!(prof.unlit_painted && !prof.use_cel_ramp && !prof.use_outline);

    // 1. Sculpted high/low pair with `bake_from(high)` vs plain `low` (without bake_from).
    let base_mass = make_sphere_part(0.55, 8, 16, "granite_mass")
        .facet(6, 0.14, Some(4), 0, None)
        .unwrap();
    let high = base_mass
        .displace_with_kind(0.055, 0.45, Some(11), 0, None, DisplaceKind::Smooth, Some(0.16))
        .unwrap()
        .displace_with_kind(0.024, 0.24, Some(23), 0, None, DisplaceKind::Ridged, Some(0.10))
        .unwrap()
        .smooth(55.0)
        .unwrap();
    let low_plain = high
        .reduce(220)
        .unwrap()
        .smooth(55.0)
        .unwrap()
        .apply_material(mat_stone(BaseMaterial::Granite))
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, -0.06, 0.0));
    let low_baked = high
        .reduce(220)
        .unwrap()
        .smooth(55.0)
        .unwrap()
        .bake_from(high.clone())
        .apply_material(mat_stone(BaseMaterial::Granite))
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, -0.06, 0.0));

    let a_plain = Asset::new(
        "painted_stone_plain".into(),
        vec![SceneNode::Part(low_plain)],
        Some(1200),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Painted);
    let a_baked = Asset::new(
        "painted_stone_baked".into(),
        vec![SceneNode::Part(low_baked.clone())],
        Some(1200),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Painted);

    let (p_plain, _, _) =
        bake_painted_texture_set_with_timings(&a_plain.build_scene_mesh(), BakeQuality::Draft, 0.003, 0)
            .unwrap();
    let (p_baked, _, baked_stages) =
        bake_painted_texture_set_with_timings(&a_baked.build_scene_mesh(), BakeQuality::Draft, 0.003, 0)
            .unwrap();
    assert!(
        baked_stages.iter().any(|(k, _)| k == "bake_from_bvh"),
        "painted bake_from must report bake_from_bvh stage: {baked_stages:?}"
    );
    assert_eq!(p_baked.bake_misses[0].1, 0, "painted bake_from should have 0 misses");

    // Verify `bake_from(high)` visibly modulates painted lighting & crevices vs plain low mesh.
    let mut sum_sq = 0.0_f64;
    let mut cnt = 0_usize;
    for (i, &cid) in p_baked.mask_chart_id.iter().enumerate() {
        if cid >= 0 {
            cnt += 1;
            for c in 0..3 {
                let d = (p_baked.base_color_rgb[i * 3 + c] as f64
                    - p_plain.base_color_rgb[i * 3 + c] as f64)
                    / 255.0;
                sum_sq += d * d;
            }
        }
    }
    let rms = (sum_sq / ((cnt.max(1) * 3) as f64)).sqrt();
    assert!(
        rms > 0.015,
        "bake_from(high) must drive painted facet light & crevice lines (rms diff={rms:.4})"
    );

    // 2. Full painted asset: baked stone + soft moss cover + near soot deposit beside brazier + far="auto"
    let brazier_mat = MaterialSpec::new(
        BaseMaterial::CastIron,
        None,
        Some(CoatingKind::Blacking),
        None,
        0.30,
        0.10,
        1.0,
        0,
    )
    .unwrap();
    let brazier = Part::new_cylinder(
        0.16,
        0.30,
        16,
        vec![Color::parse("#505458").unwrap()],
        None,
        Some("brazier".into()),
    )
    .unwrap()
    .apply_material(brazier_mat)
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.48, 0.0, 0.36));
    let soot_dep = DepositSpec::new(
        DepositTarget::from_part(&brazier),
        CoatingKind::Soot,
        0.55,
        0.85,
        0.05,
    )
    .unwrap();
    let mut stone_mat = mat_stone(BaseMaterial::Granite);
    stone_mat.deposits.push(soot_dep);
    let moss = Color::parse_named("moss".into(), "#5d7d47").unwrap();
    let stone_with_cover = match part_cover_ex(
        &low_baked.apply_material(stone_mat),
        moss,
        Direction::Up,
        48.0,
        0.55,
        0.35,
        0.0,
        0.35,
        true,
        Some(9),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Part(p) => p,
        CoverOutcome::Group(_) => unreachable!(),
    };

    let full_asset = Asset::new(
        "painted_sculpt_cover_near".into(),
        vec![SceneNode::Part(stone_with_cover), SceneNode::Part(brazier)],
        Some(1800),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Painted)
    .with_far_auto(true, Some(120))
    .unwrap();

    let built = build_asset_with_options(
        &full_asset,
        None,
        RenderMode::Sheet,
        None,
        BuildOptions {
            style_override: None,
            quality: BakeQuality::Draft,
            build_seed: 0,
        },
    )
    .unwrap();
    assert!(built.check.ok, "painted sculpt merge failed: {:?}", built.check.errors);
    assert!(
        !built
            .check
            .warnings
            .iter()
            .any(|w| matches!(w.code.as_str(), "bake_miss" | "atlas_seam")),
        "unexpected painted warnings on sculpted stone: {:?}",
        built.check.warnings
    );
    assert!(built.glb.is_some());
    assert!(built.far_glb.is_some(), "far='auto' must export far_glb in painted style");
    let far_rep = built.check.far.as_ref().expect("far report missing in painted style");
    assert!(far_rep.triangles <= 120);
    assert!(
        far_rep.outline_iou >= 0.85,
        "painted auto-far IoU too low: {}",
        far_rep.outline_iou
    );
    let sheet_png = built.sheet_png.as_ref().expect("painted sheet missing");
    // Painted sheet with maps/atlas + far column = 5 columns (2560x1024).
    let w = u32::from_be_bytes([sheet_png[16], sheet_png[17], sheet_png[18], sheet_png[19]]);
    let h = u32::from_be_bytes([sheet_png[20], sheet_png[21], sheet_png[22], sheet_png[23]]);
    assert_eq!(
        (w, h),
        (2560, 1024),
        "painted sheet with far='auto' must include maps/atlas and far columns"
    );
}
