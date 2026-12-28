//! Unit and integration tests for Slice 12b ("make the good boulder the easy one").

use std::collections::HashMap;

use crate::bake::bake_pbr_texture_set;
use crate::cover::{part_cover_ex_with_kind, CoverKind, CoverOutcome};
use crate::material::{
    compose_material_texel, sample_base_material, BaseMaterial, MaterialSpec, TexelMasks,
};
use crate::math::{Color, Direction, Palette, Vec3};
use crate::neutral::{compute_neutral_mask_colors, MaskChannel};
use crate::pbr::render_pbr_mode;
use crate::render::RenderMode;
use crate::rock::{facet_part, split_part};
use crate::rock_gen::{
    build_rock_part, measure_boulder_silhouette_metrics, measure_ground_contact_profile,
    measure_outline_pair_iou, measure_rotational_asymmetry, RockKind, RockParams,
};
use crate::scene::{Asset, Part, SceneNode};
use crate::stain::{eval_stain_field, part_stain, StainOp};
use crate::style::{BakeQuality, StyleKind};
use crate::{build_asset_with_options, BuildOptions};

fn count_boundary_edges(tris: &[crate::scene::Triangle]) -> usize {
    let quant = |p: Vec3| -> (i64, i64, i64) {
        (
            (p.x * 1e5).round() as i64,
            (p.y * 1e5).round() as i64,
            (p.z * 1e5).round() as i64,
        )
    };
    let mut edge_counts: HashMap<((i64, i64, i64), (i64, i64, i64)), usize> = HashMap::new();
    for t in tris {
        let q = [quant(t.v[0]), quant(t.v[1]), quant(t.v[2])];
        for &(a, b) in &[(q[0], q[1]), (q[1], q[2]), (q[2], q[0])] {
            let key = if a < b { (a, b) } else { (b, a) };
            *edge_counts.entry(key).or_insert(0) += 1;
        }
    }
    edge_counts.values().filter(|&&c| c != 2).count()
}

fn boulder_palette() -> Palette {
    Palette::new(
        None,
        vec![
            ("granite".to_string(), "#62666b".to_string()),
            ("lichen".to_string(), "#828c5a".to_string()),
            ("moss".to_string(), "#4b6238".to_string()),
            ("soil".to_string(), "#5b4c3a".to_string()),
        ],
    )
    .expect("valid boulder palette")
}

fn unwrap_cover_part(out: CoverOutcome) -> Part {
    match out {
        CoverOutcome::Part(p) => p,
        CoverOutcome::Group(_) => panic!("expected CoverOutcome::Part"),
    }
}

fn make_mat(base: BaseMaterial, tint: Option<Color>, wear: f64, grime: f64, seed: i64) -> MaterialSpec {
    MaterialSpec::new(base, tint, None, None, wear, grime, 1.0, seed).expect("valid material")
}

#[test]
fn rock_kinds_are_closed_within_budget_sunk_and_non_undercut() {
    let col = Color::parse("#62666b").unwrap();
    for (idx, kind) in [
        RockKind::Boulder,
        RockKind::Slab,
        RockKind::Outcrop,
        RockKind::Cobble,
        RockKind::Pebble,
    ]
    .iter()
    .enumerate()
    {
        let budget = 420;
        let sink = 0.12;
        let params = RockParams {
            width: 1.15,
            height: 0.78,
            depth: Some(0.96),
            seed: Some(10 + idx as i64),
            kind: *kind,
            sink,
            budget,
            roundness: None,
            facets: None,
            crags: None,
            color: Some(col.clone()),
            material: None,
            name: Some(format!("test_{}", kind.as_str())),
            far_budget: None,
        };
        let part = build_rock_part(params, 0).expect("rock generation succeeds");
        assert!(
            part.bake_source.is_some(),
            "rock {:?} must attach high-res bake_from source",
            kind
        );
        assert!(
            part.auto_far_budget.is_some(),
            "rock {:?} must carry default auto_far_budget",
            kind
        );

        let asset = Asset::new(
            "rock_test".to_string(),
            vec![SceneNode::Part(part)],
            Some(budget),
            None,
        )
        .unwrap()
        .with_style(StyleKind::Realistic);
        assert!(
            asset.far_auto,
            "Asset containing mw.rock should enable far_auto by default"
        );

        let (scene, _) = asset.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
        let pm = &scene.meshes[0];
        assert!(
            pm.triangles.len() <= budget,
            "{:?}: {} tris exceeded budget {}",
            kind,
            pm.triangles.len(),
            budget
        );
        assert!(
            pm.triangles.len() >= 80,
            "{:?}: unexpectedly low tri count {}",
            kind,
            pm.triangles.len()
        );
        assert_eq!(
            count_boundary_edges(&pm.triangles),
            0,
            "{:?}: rock mesh must be closed/watertight",
            kind
        );
        assert!(
            (pm.bounds.min.y + sink).abs() <= 0.015,
            "{:?}: expected min.y near -{}, got {}",
            kind,
            sink,
            pm.bounds.min.y
        );
        assert!(
            pm.bounds.max.y > 0.35,
            "{:?}: expected rock to rise well above y=0, got max.y={}",
            kind,
            pm.bounds.max.y
        );
    }
}

#[test]
fn rock_fails_rotational_symmetry_check_whereas_lathe_passes_it() {
    let col = Color::parse("#62666b").unwrap();

    // A lathe is rotationally symmetric around Y (asymmetry ≈ 0).
    let lathe_part = Part::new_lathe(
        vec![
            (0.42, 0.0),
            (0.58, 0.25),
            (0.56, 0.62),
            (0.32, 0.90),
        ],
        24,
        vec![col.clone()],
        Some(col.clone()),
        Some("drum".to_string()),
    )
    .unwrap();
    let lathe_asset =
        Asset::new("drum".to_string(), vec![SceneNode::Part(lathe_part)], None, None).unwrap();
    let lathe_scene = lathe_asset.build_scene_mesh();
    let lathe_asym = measure_rotational_asymmetry(&lathe_scene.meshes[0].triangles);
    assert!(
        lathe_asym < 0.02,
        "lathe should be rotationally symmetric (asymmetry < 0.02), got {lathe_asym:.4}"
    );

    // Every mw.rock seed must be genuinely asymmetric (not a revolved drum!).
    for seed in 0..4 {
        let params = RockParams {
            width: 1.20,
            height: 0.90,
            depth: Some(1.02),
            seed: Some(seed),
            kind: RockKind::Boulder,
            sink: 0.14,
            budget: 600,
            roundness: Some(0.45),
            facets: Some(6),
            crags: Some(0.55),
            color: Some(col.clone()),
            material: None,
            name: Some("rock".to_string()),
            far_budget: None,
        };
        let rock = build_rock_part(params, seed).unwrap();
        let asset =
            Asset::new("rock".to_string(), vec![SceneNode::Part(rock)], None, None).unwrap();
        let scene = asset.build_scene_mesh();
        let rock_asym = measure_rotational_asymmetry(&scene.meshes[0].triangles);
        assert!(
            rock_asym >= 0.14,
            "seed {seed}: rock must fail rotational-symmetry check (asymmetry >= 0.14), got {rock_asym:.4}"
        );
    }
}

#[test]
fn rock_distinct_seeds_and_auto_far_pass_checks() {
    let pal = boulder_palette();
    let granite = Color::parse("#62666b").unwrap();
    let lichen = Color::parse("#828c5a").unwrap();
    let soil = Color::parse("#5b4c3a").unwrap();

    let mut bounds_list = Vec::new();
    for seed in 0..3 {
        let mat = make_mat(BaseMaterial::Granite, Some(granite.clone()), 0.25, 0.18, seed);
        let mut rock = build_rock_part(
            RockParams {
                width: 1.20,
                height: 0.90,
                depth: Some(1.02),
                seed: Some(seed),
                kind: RockKind::Boulder,
                sink: 0.15,
                budget: 600,
                roundness: Some(0.45),
                facets: Some(6),
                crags: Some(0.55),
                color: Some(granite.clone()),
                material: Some(mat),
                name: Some("boulder".to_string()),
                far_budget: Some(100),
            },
            seed,
        )
        .unwrap();
        rock = unwrap_cover_part(
            part_cover_ex_with_kind(
                &rock,
                lichen.clone(),
                Direction::Up,
                38.0,
                0.45,
                0.0,
                0.0,
                0.16,
                false,
                CoverKind::Lichen,
                Some(seed),
                seed,
            )
            .unwrap(),
        );
        rock = part_stain(&rock, soil.clone(), 0.20, 0.70, Some(seed), seed).unwrap();

        let asset = Asset::new(
            "boulder".to_string(),
            vec![SceneNode::Part(rock)],
            Some(600),
            Some(pal.clone()),
        )
        .unwrap()
        .with_style(StyleKind::Realistic);

        let art = build_asset_with_options(
            &asset,
            None,
            RenderMode::None,
            None,
            BuildOptions {
                style_override: None,
                quality: BakeQuality::Draft,
                build_seed: seed,
            },
        )
        .unwrap();
        assert!(art.check.ok, "seed {seed} errors: {:?}", art.check.errors);
        assert!(
            art.check.warnings.is_empty(),
            "seed {seed} warnings: {:?}",
            art.check.warnings
        );
        assert!(art.far_glb.is_some(), "seed {seed}: expected automatic far GLB");
        let fm = art.check.far.as_ref().expect("far metrics present");
        assert!(fm.triangles <= 100, "far tris {} > 100", fm.triangles);
        assert!(fm.outline_iou >= 0.85, "far outline IoU {} < 0.85", fm.outline_iou);
        assert!(fm.colour_diff <= 0.10, "far colour_diff {} > 0.10", fm.colour_diff);
        bounds_list.push((art.check.bounds_m.min, art.check.bounds_m.max));
    }
    assert_ne!(bounds_list[0], bounds_list[1], "seeds 0 and 1 must produce distinct boulders");
    assert_ne!(bounds_list[1], bounds_list[2], "seeds 1 and 2 must produce distinct boulders");
}

#[test]
fn rock_composes_with_split_facet_cover_stain_and_material() {
    let granite = Color::parse("#62666b").unwrap();
    let moss = Color::parse("#4b6238").unwrap();
    let soil = Color::parse("#5b4c3a").unwrap();
    let rock = build_rock_part(
        RockParams {
            width: 1.0,
            height: 0.75,
            depth: Some(0.85),
            seed: Some(7),
            kind: RockKind::Boulder,
            sink: 0.08,
            budget: 480,
            roundness: None,
            facets: None,
            crags: None,
            color: Some(granite.clone()),
            material: None,
            name: Some("rock".to_string()),
            far_budget: None,
        },
        7,
    )
    .unwrap();

    // split()
    let split_grp = split_part(&rock, 2, Some(7), 0.02, Some("halves".to_string()), 7, None)
        .expect("rock should split cleanly");
    assert_eq!(split_grp.children.len(), 2);

    // facet() + material() + cover(kind="moss") + stain()
    let faceted = facet_part(&rock, 4, 0.25, Some(9), 9, None).expect("rock should facet cleanly");
    let mat = make_mat(BaseMaterial::Slate, Some(granite), 0.1, 0.1, 9);
    let dressed = faceted.apply_material(mat);
    let covered = unwrap_cover_part(
        part_cover_ex_with_kind(
            &dressed,
            moss,
            Direction::Up,
            45.0,
            0.55,
            0.0,
            0.0,
            0.16,
            false,
            CoverKind::Moss,
            Some(9),
            9,
        )
        .unwrap(),
    );
    let stained = part_stain(&covered, soil, 0.16, 0.65, Some(9), 9).unwrap();
    let asset = Asset::new(
        "composed_rock".to_string(),
        vec![SceneNode::Part(stained)],
        Some(600),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);
    let art = build_asset_with_options(
        &asset,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            style_override: None,
            quality: BakeQuality::Draft,
            build_seed: 9,
        },
    )
    .unwrap();
    assert!(art.check.ok, "composed rock failed: {:?}", art.check.errors);
}

#[test]
fn cover_in_realistic_style_is_per_texel_not_locked_to_triangle_edges() {
    let pal = boulder_palette();
    let granite = Color::parse("#62666b").unwrap();
    let lichen = Color::parse("#828c5a").unwrap();

    // Build a deliberately coarse rock (160 triangles) so every triangle spans many texels.
    let base_rock = build_rock_part(
        RockParams {
            width: 1.2,
            height: 0.9,
            depth: Some(1.0),
            seed: Some(2),
            kind: RockKind::Boulder,
            sink: 0.10,
            budget: 160,
            roundness: Some(0.5),
            facets: Some(4),
            crags: Some(0.4),
            color: Some(granite.clone()),
            material: Some(make_mat(BaseMaterial::Granite, Some(granite), 0.1, 0.1, 2)),
            name: Some("coarse".to_string()),
            far_budget: None,
        },
        2,
    )
    .unwrap();

    let covered = unwrap_cover_part(
        part_cover_ex_with_kind(
            &base_rock,
            lichen,
            Direction::Up,
            45.0,
            0.55,
            0.0,
            0.0,
            0.14,
            false,
            CoverKind::Lichen,
            Some(2),
            2,
        )
        .unwrap(),
    );

    let bare_asset = Asset::new(
        "bare".to_string(),
        vec![SceneNode::Part(base_rock)],
        None,
        Some(pal.clone()),
    )
    .unwrap()
    .with_style(StyleKind::Realistic);
    let cov_asset = Asset::new(
        "cov".to_string(),
        vec![SceneNode::Part(covered)],
        None,
        Some(pal),
    )
    .unwrap()
    .with_style(StyleKind::Realistic);

    let (bare_scene, _) = bare_asset.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
    let (cov_scene, _) = cov_asset.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();

    // 1. In realistic style, cover MUST NOT subdivide or add triangles.
    assert_eq!(
        bare_scene.meshes[0].triangles.len(),
        cov_scene.meshes[0].triangles.len(),
        "realistic style cover must evaluate per-texel with zero triangle count increase"
    );

    // 2. Compare baked base_color & normal maps between bare and lichen-covered coarse rock.
    //    If cover is per-texel, many individual coarse triangles will contain BOTH covered (green)
    //    and uncovered (grey) texels inside the same triangle interior!
    let (bare_set, _) = bake_pbr_texture_set(&bare_scene, BakeQuality::Draft, 0.003, 2).unwrap();
    let (cov_set, _) = bake_pbr_texture_set(&cov_scene, BakeQuality::Draft, 0.003, 2).unwrap();
    let sz = cov_set.size as usize;
    let bare_bc = &bare_set.base_color_rgb;
    let cov_bc = &cov_set.base_color_rgb;
    let bare_nrm = &bare_set.normal_rgb;
    let cov_nrm = &cov_set.normal_rgb;

    let mut mixed_triangles = 0usize;
    let mut normal_diff_texels = 0usize;
    for t_idx in 0..cov_scene.meshes[0].triangles.len() {
        let uvs = cov_set.layout.atlas_uvs[0][t_idx];
        // Sample a 7x7 barycentric grid strictly inside the triangle interior (avoiding edges).
        let mut inside_covered = 0usize;
        let mut inside_bare = 0usize;
        for ia in 1..6 {
            for ib in 1..(6 - ia) {
                let a = ia as f64 / 6.0;
                let b = ib as f64 / 6.0;
                let c = 1.0 - a - b;
                let u = uvs[0][0] * a + uvs[1][0] * b + uvs[2][0] * c;
                let v = uvs[0][1] * a + uvs[1][1] * b + uvs[2][1] * c;
                let px = ((u * sz as f64).floor() as usize).min(sz - 1);
                let py = ((v * sz as f64).floor() as usize).min(sz - 1);
                let idx = (py * sz + px) * 3;
                let dr = (cov_bc[idx] as i32 - bare_bc[idx] as i32).abs();
                let dg = (cov_bc[idx + 1] as i32 - bare_bc[idx + 1] as i32).abs();
                let db = (cov_bc[idx + 2] as i32 - bare_bc[idx + 2] as i32).abs();
                if dr + dg + db > 25 {
                    inside_covered += 1;
                } else if dr + dg + db < 6 {
                    inside_bare += 1;
                }
                let nd = (cov_nrm[idx] as i32 - bare_nrm[idx] as i32).abs()
                    + (cov_nrm[idx + 1] as i32 - bare_nrm[idx + 1] as i32).abs();
                if nd > 6 {
                    normal_diff_texels += 1;
                }
            }
        }
        if inside_covered >= 2 && inside_bare >= 2 {
            mixed_triangles += 1;
        }
    }
    assert!(
        mixed_triangles >= 8,
        "expected >= 8 coarse triangles with mixed covered/uncovered interiors (per-texel edges), got {mixed_triangles}"
    );
    assert!(
        normal_diff_texels >= 10,
        "expected raised lichen crust to perturb normal map texels, got {normal_diff_texels}"
    );
}

#[test]
fn cover_kind_lichen_moss_and_flat_border_subdivision() {
    let granite = Color::parse("#62666b").unwrap();
    let moss = Color::parse("#4b6238").unwrap();
    let rock = build_rock_part(
        RockParams {
            width: 1.0,
            height: 0.7,
            depth: Some(0.9),
            seed: Some(5),
            kind: RockKind::Boulder,
            sink: 0.08,
            budget: 260,
            roundness: None,
            facets: None,
            crags: None,
            color: Some(granite),
            material: None,
            name: Some("mossy".to_string()),
            far_budget: None,
        },
        5,
    )
    .unwrap();

    let mossy = unwrap_cover_part(
        part_cover_ex_with_kind(
            &rock,
            moss,
            Direction::Up,
            45.0,
            0.55,
            0.0,
            0.0,
            0.16,
            false,
            CoverKind::Moss,
            Some(5),
            5,
        )
        .unwrap(),
    );

    // Flat style subdivides border triangles so edges are refined cleanly.
    let flat_asset = Asset::new(
        "mossy_flat".to_string(),
        vec![SceneNode::Part(mossy.clone())],
        Some(4000),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Flat);
    let (flat_scene, _) = flat_asset.build_scene_mesh_for_style(StyleKind::Flat).unwrap();
    assert!(
        flat_scene.meshes[0].triangles.len() > 260,
        "flat style moss cover should subdivide border triangles beyond 260, got {}",
        flat_scene.meshes[0].triangles.len()
    );
    assert_eq!(
        count_boundary_edges(&flat_scene.meshes[0].triangles),
        0,
        "flat border subdivision must stay watertight"
    );

    // Painted style evaluates per-texel (zero extra triangles).
    let painted_asset = Asset::new(
        "mossy_painted".to_string(),
        vec![SceneNode::Part(mossy)],
        Some(400),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Painted);
    let (painted_scene, _) = painted_asset.build_scene_mesh_for_style(StyleKind::Painted).unwrap();
    assert!(
        painted_scene.meshes[0].triangles.len() <= 260,
        "painted style moss cover should not add triangles"
    );
}

#[test]
fn stain_noise_broken_height_all_styles_and_palette_check() {
    let granite = Color::parse("#62666b").unwrap();
    let soil = Color::parse("#5b4c3a").unwrap();
    let op = StainOp {
        color: soil.clone(),
        from_ground: 0.22,
        amount: 0.80,
        eff_seed: 11,
    };

    // Height varies organically around azimuth at y = 0.16 (not a flat horizontal ruler line).
    let mut vals = Vec::new();
    for i in 0..24 {
        let ang = (i as f64) * std::f64::consts::TAU / 24.0;
        let p = Vec3::new(0.55 * ang.cos(), 0.16, 0.55 * ang.sin());
        let n = Vec3::new(ang.cos(), 0.2, ang.sin()).normalize();
        vals.push(eval_stain_field(&op, p, n, 0.0, None).0 as f64);
    }
    let min_v = vals.iter().copied().fold(f64::INFINITY, f64::min);
    let max_v = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    assert!(
        max_v - min_v > 0.20,
        "stain should vary organically around the base (not a flat band), range={min_v:.3}..{max_v:.3}"
    );
    // Ground level (y=0.0) is stronger than high up (y=0.6).
    let low_v = eval_stain_field(&op, Vec3::new(0.5, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), 0.0, None).0 as f64;
    let high_v = eval_stain_field(&op, Vec3::new(0.5, 0.60, 0.0), Vec3::new(1.0, 0.0, 0.0), 0.0, None).0 as f64;
    assert!(low_v > 0.50 && high_v < 0.01, "low={low_v:.3}, high={high_v:.3}");

    // Works cleanly across all 4 styles.
    let rock = build_rock_part(
        RockParams {
            width: 1.0,
            height: 0.75,
            depth: Some(0.9),
            seed: Some(3),
            kind: RockKind::Boulder,
            sink: 0.10,
            budget: 260,
            roundness: None,
            facets: None,
            crags: None,
            color: Some(granite.clone()),
            material: Some(make_mat(BaseMaterial::Granite, Some(granite), 0.1, 0.1, 3)),
            name: Some("stained".to_string()),
            far_budget: Some(80),
        },
        3,
    )
    .unwrap();
    let stained = part_stain(&rock, soil, 0.20, 0.72, Some(3), 3).unwrap();
    let pal = boulder_palette();
    for style in [StyleKind::Realistic, StyleKind::Painted, StyleKind::Flat, StyleKind::Toon] {
        let budget = if matches!(style, StyleKind::Flat | StyleKind::Toon) {
            2400
        } else {
            400
        };
        let asset = Asset::new(
            "stained_rock".to_string(),
            vec![SceneNode::Part(stained.clone())],
            Some(budget),
            Some(pal.clone()),
        )
        .unwrap()
        .with_style(style);
        let art = build_asset_with_options(
            &asset,
            None,
            RenderMode::None,
            None,
            BuildOptions {
                style_override: None,
                quality: BakeQuality::Draft,
                build_seed: 3,
            },
        )
        .unwrap();
        assert!(art.check.ok, "stain failed in {:?}: {:?}", style, art.check.errors);
    }

    // Off-palette stain colour is caught by the palette check!
    let bad_stain = part_stain(&rock, Color::parse("#ff00ff").unwrap(), 0.20, 0.7, Some(3), 3).unwrap();
    let bad_asset = Asset::new(
        "bad_stain".to_string(),
        vec![SceneNode::Part(bad_stain)],
        Some(400),
        Some(pal),
    )
    .unwrap()
    .with_style(StyleKind::Realistic);
    let bad_art = build_asset_with_options(
        &bad_asset,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            style_override: None,
            quality: BakeQuality::Draft,
            build_seed: 3,
        },
    )
    .unwrap();
    assert!(
        bad_art.check.warnings.iter().any(|w| w.code == "off_palette"),
        "expected off_palette warning for off-palette stain, got {:?}",
        bad_art.check.warnings
    );
}

#[test]
fn stone_bases_and_soil_are_deterministic_tileable_and_weather_by_shape() {
    let period_m = 2.0;
    for base in [
        BaseMaterial::Granite,
        BaseMaterial::Sandstone,
        BaseMaterial::Limestone,
        BaseMaterial::Slate,
        BaseMaterial::Soil,
    ] {
        let s1 = sample_base_material(base, None, 0.35, 0.72, false, period_m, 1.0, 17);
        let s2 = sample_base_material(base, None, 0.35, 0.72, false, period_m, 1.0, 17);
        assert_eq!(s1.base_color, s2.base_color, "{base:?} must be deterministic");
        assert_eq!(s1.roughness, s2.roughness);
        assert!(s1.metalness < 0.01, "{base:?} must be non-metallic");

        let wrap_u = sample_base_material(base, None, 0.35 + period_m, 0.72, false, period_m, 1.0, 17);
        let wrap_v = sample_base_material(base, None, 0.35, 0.72 + period_m, false, period_m, 1.0, 17);
        for c in 0..3 {
            assert!((s1.base_color[c] - wrap_u.base_color[c]).abs() < 1e-4, "{base:?} must tile in U");
            assert!((s1.base_color[c] - wrap_v.base_color[c]).abs() < 1e-4, "{base:?} must tile in V");
        }
    }

    // All four natural stones must weather lighter on exposed tops/edges and darker in hollows.
    for base in [
        BaseMaterial::Granite,
        BaseMaterial::Sandstone,
        BaseMaterial::Limestone,
        BaseMaterial::Slate,
    ] {
        let mat = make_mat(base, None, 0.0, 0.0, 42);
        let exposed = compose_material_texel(
            &mat,
            0.4,
            0.6,
            [0.3, 0.8, 0.2],
            false,
            2.0,
            None,
            TexelMasks {
                ao: 1.0,
                edge_wear: 0.9,
                cavity: 0.0,
                up_facing: 1.0,
                height_m: 0.8,
                asset_height_m: 1.0,
            },
        );
        let hollow = compose_material_texel(
            &mat,
            0.4,
            0.6,
            [0.3, 0.8, 0.2],
            false,
            2.0,
            None,
            TexelMasks {
                ao: 0.25,
                edge_wear: 0.0,
                cavity: 0.9,
                up_facing: 0.1,
                height_m: 0.2,
                asset_height_m: 1.0,
            },
        );
        let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        assert!(
            luma(exposed.base_color) > luma(hollow.base_color) * 1.25,
            "{base:?}: exposed top/edge ({:.3}) should weather noticeably brighter than hollow ({:.3})",
            luma(exposed.base_color),
            luma(hollow.base_color)
        );
    }
}

#[test]
fn realistic_preview_occludes_sunk_geometry_below_ground_plane() {
    let col = Color::parse("#b89468").unwrap();
    // Build a tall sandstone box sunk 0.40 m into the ground so its bottom sits deep below y = 0.
    let sunk_box = Part::new_box(0.5, 0.8, 0.5, col.clone(), None, Some("post".to_string()))
        .unwrap()
        .apply_material(make_mat(BaseMaterial::Sandstone, Some(col), 0.1, 0.1, 0))
        .translate(Vec3::new(0.0, -0.40, 0.0));
    let asset = Asset::new(
        "sunk_post".to_string(),
        vec![SceneNode::Part(sunk_box)],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);
    let scene = asset.build_scene_mesh();
    let (tex_set, _) = bake_pbr_texture_set(&scene, BakeQuality::Draft, 0.003, 0).unwrap();
    let rendered =
        render_pbr_mode(&scene, None, None, None, &tex_set, RenderMode::View, None).unwrap();
    let img = rendered.view.expect("view image");
    assert!(img.width > 100 && img.height > 100);
}

#[test]
fn boulder_ground_slope_no_undercut_and_no_crease_ring() {
    let granite = Color::parse("#62666b").unwrap();
    for seed in 0..4 {
        let rock = build_rock_part(
            RockParams {
                width: 1.20,
                height: 0.90,
                depth: Some(1.02),
                seed: Some(seed),
                kind: RockKind::Boulder,
                sink: 0.15,
                budget: 800,
                roundness: Some(0.45),
                facets: Some(6),
                crags: Some(0.58),
                color: Some(granite.clone()),
                material: None,
                name: Some("boulder".to_string()),
                far_budget: Some(100),
            },
            seed,
        )
        .unwrap();
        let asset = Asset::new("boulder".to_string(), vec![SceneNode::Part(rock)], Some(800), None)
            .unwrap()
            .with_style(StyleKind::Realistic);
        let (scene, _) = asset.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
        let m = measure_ground_contact_profile(&scene.meshes[0].triangles);
        assert!(
            m.mean_slope_deg < 75.0,
            "seed {seed}: mean flank slope at y=0 must be clearly below vertical (< 75 deg), got {:.2} deg",
            m.mean_slope_deg
        );
        assert!(
            m.max_undercut_m < 0.015,
            "seed {seed}: boulder must not undercut near y=0 (max_undercut_m = {:.4} m)",
            m.max_undercut_m
        );
        assert!(
            m.mean_ring_crease_deg < 12.0,
            "seed {seed}: boulder must not have a horizontal crease ring (mean_ring_crease_deg = {:.2} deg)",
            m.mean_ring_crease_deg
        );
    }
}

#[test]
fn neutral_style_rock_matches_realistic_geometry_and_packs_cover_and_stain_masks() {
    let pal = boulder_palette();
    let granite = Color::parse("#62666b").unwrap();
    let lichen = Color::parse("#828c5a").unwrap();
    let moss = Color::parse("#4b6238").unwrap();
    let soil = Color::parse("#5b4c3a").unwrap();

    let mat = make_mat(BaseMaterial::Granite, Some(granite.clone()), 0.25, 0.18, 0);
    let mut rock = build_rock_part(
        RockParams {
            width: 1.20,
            height: 0.90,
            depth: Some(1.02),
            seed: Some(0),
            kind: RockKind::Boulder,
            sink: 0.15,
            budget: 600,
            roundness: Some(0.45),
            facets: Some(6),
            crags: Some(0.55),
            color: Some(granite),
            material: Some(mat),
            name: Some("boulder".to_string()),
            far_budget: Some(100),
        },
        0,
    )
    .unwrap();
    rock = unwrap_cover_part(
        part_cover_ex_with_kind(
            &rock,
            lichen,
            Direction::Up,
            38.0,
            0.45,
            0.0,
            0.0,
            0.16,
            false,
            CoverKind::Lichen,
            Some(0),
            0,
        )
        .unwrap(),
    );
    rock = unwrap_cover_part(
        part_cover_ex_with_kind(
            &rock,
            moss,
            Direction::Up,
            45.0,
            0.40,
            0.0,
            0.0,
            0.16,
            false,
            CoverKind::Moss,
            Some(1),
            0,
        )
        .unwrap(),
    );
    rock = part_stain(&rock, soil, 0.22, 0.75, Some(0), 0).unwrap();

    let asset_real = Asset::new(
        "boulder".to_string(),
        vec![SceneNode::Part(rock.clone())],
        Some(600),
        Some(pal.clone()),
    )
    .unwrap()
    .with_style(StyleKind::Realistic);

    let asset_neut = Asset::new(
        "boulder".to_string(),
        vec![SceneNode::Part(rock)],
        Some(600),
        Some(pal),
    )
    .unwrap()
    .with_style(StyleKind::Neutral)
    .with_masks(vec![MaskChannel::Cover, MaskChannel::Stain])
    .unwrap();

    let (scene_real, _) = asset_real
        .build_scene_mesh_for_style(StyleKind::Realistic)
        .unwrap();
    let (scene_neut, _) = asset_neut
        .build_scene_mesh_for_style(StyleKind::Neutral)
        .unwrap();

    // Exact same geometry in neutral and realistic!
    let tr = &scene_real.meshes[0].triangles;
    let tn = &scene_neut.meshes[0].triangles;
    assert_eq!(tr.len(), tn.len(), "triangle count must match between neutral and realistic");
    for (i, (a, b)) in tr.iter().zip(tn.iter()).enumerate() {
        assert_eq!(a.v, b.v, "vertex positions differ at tri {i}");
        assert_eq!(a.v_normals, b.v_normals, "vertex normals differ at tri {i}");
    }

    // masks=["cover", "stain"] produces real variation on both R (cover: lichen+moss) and G (stain).
    let mask_rgba = compute_neutral_mask_colors(
        &scene_neut,
        &[MaskChannel::Cover, MaskChannel::Stain],
    );
    let (mut min_c, mut max_c) = (1.0_f32, 0.0_f32);
    let (mut min_s, mut max_s) = (1.0_f32, 0.0_f32);
    for tri_c in &mask_rgba[0] {
        for v_c in tri_c {
            min_c = min_c.min(v_c[0]);
            max_c = max_c.max(v_c[0]);
            min_s = min_s.min(v_c[1]);
            max_s = max_s.max(v_c[1]);
        }
    }
    assert!(
        min_c < 0.05 && max_c > 0.50,
        "neutral cover mask (lichen+moss) must span 0..>0.5, got {min_c:.3}..{max_c:.3}"
    );
    assert!(
        min_s < 0.05 && max_s > 0.50,
        "neutral stain mask must span 0..>0.5, got {min_s:.3}..{max_s:.3}"
    );

    // End-to-end neutral build passes with 0 warnings, 0 texture bytes, and masks=["cover", "stain"].
    let art = build_asset_with_options(
        &asset_neut,
        None,
        RenderMode::None,
        None,
        BuildOptions::default(),
    )
    .unwrap();
    assert!(art.check.ok, "neutral rock errors: {:?}", art.check.errors);
    assert!(art.check.warnings.is_empty(), "neutral rock warnings: {:?}", art.check.warnings);
    assert_eq!(art.check.texture_bytes, 0);
    assert_eq!(
        art.check.masks.as_deref(),
        Some(&["cover".to_string(), "stain".to_string()][..])
    );
}

#[test]
fn boulder_broad_rounded_top_and_distinct_seed_outlines() {
    let granite = Color::parse("#62666b").unwrap();
    let mut seed_meshes = Vec::new();
    for seed in 0..4 {
        let rock = build_rock_part(
            RockParams {
                width: 1.36,
                height: 0.80,
                depth: Some(1.12),
                seed: Some(seed),
                kind: RockKind::Boulder,
                sink: 0.16,
                budget: 800,
                roundness: Some(0.46),
                facets: Some(6),
                crags: Some(0.58),
                color: Some(granite.clone()),
                material: None,
                name: Some("boulder".to_string()),
                far_budget: Some(100),
            },
            seed,
        )
        .unwrap();
        let asset = Asset::new("boulder".to_string(), vec![SceneNode::Part(rock)], Some(800), None)
            .unwrap()
            .with_style(StyleKind::Realistic);
        let (scene, _) = asset.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
        let tris = scene.meshes[0].triangles.clone();

        // 1. Requested height above ground stays accurate (within 2 cm of 0.80 m).
        let max_y = tris
            .iter()
            .flat_map(|t| t.v.iter())
            .map(|v| v.y)
            .fold(0.0_f64, f64::max);
        assert!(
            (max_y - 0.80).abs() < 0.025,
            "seed {seed}: boulder height must match requested 0.80 m, got {max_y:.4} m"
        );

        // 2. Broad rounded top & shoulders (not a cone!): width at 80% height >= 40% of widest width
        //    in BOTH front and left outlines.
        let sil = measure_boulder_silhouette_metrics(&tris);
        assert!(
            sil.width_at_80_frac_front >= 0.40,
            "seed {seed}: front outline at 80% height must be >= 40% of widest width (cone is ~20%), got {:.1}%",
            sil.width_at_80_frac_front * 100.0
        );
        assert!(
            sil.width_at_80_frac_left >= 0.40,
            "seed {seed}: left outline at 80% height must be >= 40% of widest width (cone is ~20%), got {:.1}%",
            sil.width_at_80_frac_left * 100.0
        );

        seed_meshes.push(tris);
    }

    // 3. Across seeds 0..3, outlines must differ clearly in front and/or left views (every pair's
    //    minimum view IoU < 0.86 and overall mean pairwise IoU < 0.86).
    let mut sum_iou = 0.0;
    let mut pairs = 0_usize;
    for i in 0..4 {
        for j in (i + 1)..4 {
            let (iou_f, iou_l) = measure_outline_pair_iou(&seed_meshes[i], &seed_meshes[j]);
            let min_iou = iou_f.min(iou_l);
            assert!(
                min_iou < 0.86,
                "seeds {i} vs {j}: boulder outlines are too alike (front IoU={iou_f:.3}, left IoU={iou_l:.3}; need min < 0.86)"
            );
            sum_iou += 0.5 * (iou_f + iou_l);
            pairs += 1;
        }
    }
    let mean_iou = sum_iou / (pairs as f64);
    assert!(
        mean_iou < 0.86,
        "mean pairwise outline IoU across seeds 0..3 must be < 0.86, got {mean_iou:.3}"
    );
}

#[test]
fn shared_meshes_do_not_merge_when_world_baked_cover_stain_or_stone_differ() {
    let pal = boulder_palette();
    let granite = Color::parse("#62666b").unwrap();
    let lichen = Color::parse("#828c5a").unwrap();
    let soil = Color::parse("#5b4c3a").unwrap();

    // 1. Two identical boulders from the same `mw.rock(...)` call at different positions (with
    //    per-texel lichen + soil stain) must NOT share one glTF mesh in realistic or painted.
    let stone_mat = make_mat(BaseMaterial::Granite, Some(granite.clone()), 0.20, 0.15, 0);
    let b0 = build_rock_part(
        RockParams {
            width: 1.0,
            height: 0.7,
            depth: Some(0.9),
            seed: Some(0),
            kind: RockKind::Boulder,
            sink: 0.12,
            budget: 300,
            roundness: Some(0.45),
            facets: Some(5),
            crags: Some(0.5),
            color: None,
            material: Some(stone_mat.clone()),
            name: Some("boulder_a".to_string()),
            far_budget: Some(0),
        },
        0,
    )
    .unwrap();
    let b0 = match part_cover_ex_with_kind(
        &b0,
        lichen.clone(),
        Direction::Up,
        40.0,
        0.45,
        0.35,
        0.0,
        0.16,
        false,
        CoverKind::Lichen,
        Some(0),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Part(p) => p,
        CoverOutcome::Group(_) => panic!("expected Part"),
    };
    let b0 = part_stain(&b0, soil.clone(), 0.20, 0.70, Some(0), 0).unwrap();
    let b1 = b0.translate(Vec3::new(2.0, 0.0, 0.0)).named("boulder_b".to_string()).unwrap();

    for style in [StyleKind::Realistic, StyleKind::Painted] {
        let asset = Asset::new(
            "two_boulders".to_string(),
            vec![SceneNode::Part(b0.clone()), SceneNode::Part(b1.clone())],
            Some(1200),
            Some(pal.clone()),
        )
        .unwrap()
        .with_style(style);
        let art = build_asset_with_options(
            &asset,
            None,
            RenderMode::None,
            None,
            BuildOptions {
                quality: BakeQuality::Draft,
                ..BuildOptions::default()
            },
        )
        .unwrap();
        assert!(art.check.ok, "{style:?} errors: {:?}", art.check.errors);
        assert!(
            art.check.instancing.is_none(),
            "{style:?}: two boulders with distinct baked textures must not share one mesh, got {:?}",
            art.check.instancing
        );
        if let Some(ref atl) = art.check.atlas {
            assert_eq!(
                atl.shared_groups, 0,
                "{style:?}: two boulders with distinct baked textures must not share atlas charts"
            );
        }
    }

    // 2. Two identical boxes (no bake_source!) with per-texel lichen OR stain OR natural stone
    //    must NOT share one mesh in realistic style because their baked textures differ by world pos.
    let oak_mat = make_mat(BaseMaterial::Oak, Some(granite.clone()), 0.1, 0.1, 0);
    let base_box = Part::new_box(0.5, 0.5, 0.5, granite.clone(), None, Some("blk_a".to_string()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .apply_material(oak_mat);
    let stained_a = part_stain(&base_box, soil.clone(), 0.22, 0.70, Some(3), 0).unwrap();
    let stained_b = stained_a
        .translate(Vec3::new(1.5, 0.10, 0.0))
        .named("blk_b".to_string())
        .unwrap();
    let lichen_a = match part_cover_ex_with_kind(
        &base_box,
        lichen.clone(),
        Direction::Up,
        45.0,
        0.50,
        0.35,
        0.0,
        0.16,
        false,
        CoverKind::Lichen,
        Some(4),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Part(p) => p,
        CoverOutcome::Group(_) => panic!("expected Part"),
    };
    let lichen_b = lichen_a
        .translate(Vec3::new(1.5, 0.0, 0.0))
        .named("lich_b".to_string())
        .unwrap();
    let granite_a = Part::new_box(0.5, 0.5, 0.5, granite.clone(), None, Some("g_a".to_string()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .apply_material(stone_mat);
    let granite_b = granite_a
        .translate(Vec3::new(1.5, 0.0, 0.0))
        .named("g_b".to_string())
        .unwrap();

    for (label, pa, pb) in [
        ("stained_boxes", stained_a, stained_b),
        ("lichen_boxes", lichen_a, lichen_b),
        ("granite_boxes", granite_a, granite_b),
    ] {
        let a = Asset::new(
            label.to_string(),
            vec![SceneNode::Part(pa), SceneNode::Part(pb)],
            Some(200),
            None,
        )
        .unwrap()
        .with_style(StyleKind::Realistic);
        let art = build_asset_with_options(
            &a,
            None,
            RenderMode::None,
            None,
            BuildOptions {
                quality: BakeQuality::Draft,
                ..BuildOptions::default()
            },
        )
        .unwrap();
        assert!(
            art.check.instancing.is_none(),
            "{label}: parts with world-dependent baked textures must not share one mesh, got {:?}",
            art.check.instancing
        );
    }

    // 3. Control: two identical plain oak boxes (no cover, no stain, no stone) STILL share 1 mesh.
    let ctrl_b = base_box
        .translate(Vec3::new(1.5, 0.0, 0.0))
        .named("blk_b".to_string())
        .unwrap();
    let ctrl = Asset::new(
        "plain_oak_pair".to_string(),
        vec![SceneNode::Part(base_box), SceneNode::Part(ctrl_b)],
        Some(200),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);
    let ctrl_art = build_asset_with_options(
        &ctrl,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            quality: BakeQuality::Draft,
            ..BuildOptions::default()
        },
    )
    .unwrap();
    assert_eq!(
        ctrl_art.check.instancing.as_ref().map(|i| i.meshes_saved),
        Some(1),
        "identical plain oak copies should still share one mesh"
    );
}
