//! Unit and integration tests for Slice 12c ("what the boulder rerun found in `mw.rock`").

use crate::bake::bake_pbr_texture_set;
use crate::cover::{part_cover_ex_full, CoverKind, CoverOutcome, ORGANIC_COVER_EDGE_DEG};
use crate::material::{BaseMaterial, MaterialSpec};
use crate::math::{srgb_to_linear, Color, Direction, Palette, Vec3};
use crate::pbr::render_pbr_mode;
use crate::render::RenderMode;
use crate::rock_gen::{
    build_rock_part, measure_boulder_silhouette_metrics, measure_ground_contact_profile, RockKind,
    RockParams,
};
use crate::scene::{Asset, Part, SceneNode};
use crate::stain::{eval_stains_exclusion, part_stain};
use crate::style::{BakeQuality, StyleKind};

fn unwrap_cover_part(out: CoverOutcome) -> Part {
    match out {
        CoverOutcome::Part(p) => p,
        CoverOutcome::Group(_) => panic!("expected CoverOutcome::Part"),
    }
}

fn make_mat(base: BaseMaterial, tint: Option<Color>, wear: f64, grime: f64, seed: i64) -> MaterialSpec {
    MaterialSpec::new(base, tint, None, None, wear, grime, 1.0, seed).expect("valid material")
}

fn boulder_palette() -> Palette {
    Palette::new(
        None,
        vec![
            ("granite".to_string(), "#62666b".to_string()),
            ("lichen".to_string(), "#9aa46a".to_string()),
            ("moss".to_string(), "#4b6238".to_string()),
            ("soil".to_string(), "#5b4c3a".to_string()),
        ],
    )
    .expect("valid boulder palette")
}

#[test]
fn lichen_and_moss_strictly_obey_within_facing_and_stain_exclusion() {
    let pal = boulder_palette();
    let granite = Color::parse("#62666b").unwrap();
    let lichen = Color::parse("#9aa46a").unwrap();
    let moss = Color::parse("#4b6238").unwrap();
    let soil = Color::parse("#5b4c3a").unwrap();

    for (kind, cov_col, within_deg) in [
        (CoverKind::Lichen, lichen.clone(), 28.0_f64),
        (CoverKind::Moss, moss.clone(), 28.0_f64),
    ] {
        let base_rock = build_rock_part(
            RockParams {
                width: 1.20,
                height: 0.90,
                depth: Some(1.02),
                seed: Some(0),
                kind: RockKind::Boulder,
                sink: 0.12,
                budget: 600,
                roundness: Some(0.45),
                facets: Some(5),
                crags: Some(0.55),
                color: Some(granite.clone()),
                material: Some(make_mat(BaseMaterial::Granite, Some(granite.clone()), 0.25, 0.18, 0)),
                name: Some("boulder".to_string()),
                far_budget: Some(100),
            },
            0,
        )
        .unwrap();
        let stained_only = part_stain(&base_rock, soil.clone(), 0.24, 0.85, Some(0), 0).unwrap();
        let covered_and_stained = unwrap_cover_part(
            part_cover_ex_full(
                &stained_only,
                cov_col.clone(),
                Direction::Up,
                within_deg,
                0.55,
                0.0,
                0.0,
                0.16,
                false,
                kind,
                false,
                Some(0),
                0,
            )
            .unwrap(),
        );

        let a_ref = Asset::new(
            "ref".to_string(),
            vec![SceneNode::Part(stained_only)],
            Some(600),
            Some(pal.clone()),
        )
        .unwrap()
        .with_style(StyleKind::Realistic);
        let a_cov = Asset::new(
            "cov".to_string(),
            vec![SceneNode::Part(covered_and_stained)],
            Some(600),
            Some(pal.clone()),
        )
        .unwrap()
        .with_style(StyleKind::Realistic);

        let (s_ref, _) = a_ref.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
        let (s_cov, _) = a_cov.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
        let (t_ref, _) = bake_pbr_texture_set(&s_ref, BakeQuality::Draft, 0.003, 0).unwrap();
        let (t_cov, _) = bake_pbr_texture_set(&s_cov, BakeQuality::Draft, 0.003, 0).unwrap();

        let sz = t_cov.size as usize;
        let pm = &s_cov.meshes[0];
        let stains = &pm.stains;
        let mut top_covered = 0usize;
        let mut steep_violations = 0usize;
        let mut stain_violations = 0usize;
        let max_allowed_deg = within_deg + ORGANIC_COVER_EDGE_DEG + 0.5;

        for (ti, tri) in pm.triangles.iter().enumerate() {
            let uvs = t_cov.layout.atlas_uvs[0][ti];
            for &(a, b, c) in &[(0.34_f64, 0.33, 0.33), (0.60, 0.20, 0.20), (0.20, 0.60, 0.20), (0.20, 0.20, 0.60)] {
                let pos = tri.v[0].scale(a).add(tri.v[1].scale(b)).add(tri.v[2].scale(c));
                let n_geom = tri.v_normals[0]
                    .scale(a)
                    .add(tri.v_normals[1].scale(b))
                    .add(tri.v_normals[2].scale(c))
                    .normalize();
                let u = uvs[0][0] * a + uvs[1][0] * b + uvs[2][0] * c;
                let v = uvs[0][1] * a + uvs[1][1] * b + uvs[2][1] * c;
                let px = ((u * sz as f64).floor() as usize).min(sz - 1);
                let py = ((v * sz as f64).floor() as usize).min(sz - 1);
                let idx = (py * sz + px) * 3;
                let diff = (t_cov.base_color_rgb[idx] as i32 - t_ref.base_color_rgb[idx] as i32).abs()
                    + (t_cov.base_color_rgb[idx + 1] as i32 - t_ref.base_color_rgb[idx + 1] as i32).abs()
                    + (t_cov.base_color_rgb[idx + 2] as i32 - t_ref.base_color_rgb[idx + 2] as i32).abs();

                let angle_deg = n_geom.y.clamp(-1.0, 1.0).acos().to_degrees();
                let excl = eval_stains_exclusion(stains, pos, n_geom, 0.0, None);
                if diff > 12 {
                    if angle_deg <= within_deg {
                        top_covered += 1;
                    }
                    if angle_deg > max_allowed_deg {
                        steep_violations += 1;
                    }
                    if excl > 0.98 {
                        stain_violations += 1;
                    }
                }
            }
        }
        assert!(
            top_covered >= 15,
            "{kind:?}: expected visible cover on top within {within_deg} deg, got {top_covered} samples"
        );
        assert_eq!(
            steep_violations, 0,
            "{kind:?}: found {steep_violations} cover texels steeper than {max_allowed_deg:.1} deg!"
        );
        assert_eq!(
            stain_violations, 0,
            "{kind:?}: found {stain_violations} cover texels inside the soil stain zone!"
        );
    }

    // Verify `over_stain=True` opt-out allows cover inside the stain zone when the script asks.
    let low_slab = Part::new_box(0.8, 0.08, 0.8, granite.clone(), None, Some("slab".to_string()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .apply_material(make_mat(BaseMaterial::Granite, Some(granite), 0.0, 0.0, 0));
    let stained_slab = part_stain(&low_slab, soil, 0.30, 0.65, Some(1), 1).unwrap();
    let default_cov = unwrap_cover_part(
        part_cover_ex_full(
            &stained_slab,
            lichen.clone(),
            Direction::Up,
            45.0,
            0.90,
            0.0,
            0.0,
            0.14,
            false,
            CoverKind::Lichen,
            false,
            Some(1),
            1,
        )
        .unwrap(),
    );
    let opt_in_cov = unwrap_cover_part(
        part_cover_ex_full(
            &stained_slab,
            lichen,
            Direction::Up,
            45.0,
            0.90,
            0.0,
            0.0,
            0.14,
            false,
            CoverKind::Lichen,
            true,
            Some(1),
            1,
        )
        .unwrap(),
    );
    let a0 = Asset::new("s0".to_string(), vec![SceneNode::Part(stained_slab)], None, None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let a1 = Asset::new("s1".to_string(), vec![SceneNode::Part(default_cov)], None, None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let a2 = Asset::new("s2".to_string(), vec![SceneNode::Part(opt_in_cov)], None, None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let (m0, _) = a0.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
    let (m1, _) = a1.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
    let (m2, _) = a2.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
    let (t0, _) = bake_pbr_texture_set(&m0, BakeQuality::Draft, 0.003, 1).unwrap();
    let (t1, _) = bake_pbr_texture_set(&m1, BakeQuality::Draft, 0.003, 1).unwrap();
    let (t2, _) = bake_pbr_texture_set(&m2, BakeQuality::Draft, 0.003, 1).unwrap();
    let diff_default: usize = t0
        .base_color_rgb
        .chunks_exact(3)
        .zip(t1.base_color_rgb.chunks_exact(3))
        .filter(|(a, b)| {
            (a[0] as i32 - b[0] as i32).abs()
                + (a[1] as i32 - b[1] as i32).abs()
                + (a[2] as i32 - b[2] as i32).abs()
                > 15
        })
        .count();
    let diff_over: usize = t0
        .base_color_rgb
        .chunks_exact(3)
        .zip(t2.base_color_rgb.chunks_exact(3))
        .filter(|(a, b)| {
            (a[0] as i32 - b[0] as i32).abs()
                + (a[1] as i32 - b[1] as i32).abs()
                + (a[2] as i32 - b[2] as i32).abs()
                > 15
        })
        .count();
    assert_eq!(
        diff_default, 0,
        "default cover must stay completely out of a 0.30 m stain zone on a 0.08 m slab"
    );
    assert!(
        diff_over > 50,
        "over_stain=true must allow cover inside the stain zone (got {diff_over} differing texels)"
    );
}

#[test]
fn lichen_colonies_tone_roughness_and_raised_relief() {
    let pal = boulder_palette();
    let granite = Color::parse("#62666b").unwrap();
    let lichen = Color::parse("#9aa46a").unwrap();

    // Flat top granite slab so we get a clean sample of pure lichen colonies vs bare stone.
    let base_slab = Part::new_box(1.0, 0.20, 1.0, granite.clone(), None, Some("slab".to_string()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .apply_material(make_mat(BaseMaterial::Granite, Some(granite), 0.15, 0.10, 3));
    let lichen_slab = unwrap_cover_part(
        part_cover_ex_full(
            &base_slab,
            lichen.clone(),
            Direction::Up,
            35.0,
            0.50,
            0.0,
            0.0,
            0.16,
            false,
            CoverKind::Lichen,
            false,
            Some(3),
            3,
        )
        .unwrap(),
    );

    let a_bare = Asset::new("bare".to_string(), vec![SceneNode::Part(base_slab)], None, Some(pal.clone()))
        .unwrap()
        .with_style(StyleKind::Realistic);
    let a_lich = Asset::new("lich".to_string(), vec![SceneNode::Part(lichen_slab)], None, Some(pal))
        .unwrap()
        .with_style(StyleKind::Realistic);
    let (s_bare, _) = a_bare.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
    let (s_lich, _) = a_lich.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
    let (t_bare, _) = bake_pbr_texture_set(&s_bare, BakeQuality::Draft, 0.003, 3).unwrap();
    let (t_lich, _) = bake_pbr_texture_set(&s_lich, BakeQuality::Draft, 0.003, 3).unwrap();

    let tint_lin = lichen.to_linear_rgb();
    let tint_luma = 0.2126 * tint_lin[0] + 0.7152 * tint_lin[1] + 0.0722 * tint_lin[2];
    let sat_of = |c: [f32; 3]| -> f32 {
        let mx = c[0].max(c[1]).max(c[2]);
        let mn = c[0].min(c[1]).min(c[2]);
        if mx > 1e-6 { (mx - mn) / mx } else { 0.0 }
    };
    let tint_sat = sat_of(tint_lin);

    let mut luma_vals = Vec::new();
    let mut sat_sum = 0.0_f64;
    let mut rough_lich_sum = 0.0_f64;
    let mut rough_bare_sum = 0.0_f64;
    let mut normal_diff_cnt = 0_usize;

    for i in 0..(t_lich.size as usize * t_lich.size as usize) {
        if t_lich.mask_chart_id[i] < 0 {
            continue;
        }
        let p = i * 3;
        let dr = (t_lich.base_color_rgb[p] as i32 - t_bare.base_color_rgb[p] as i32).abs();
        let dg = (t_lich.base_color_rgb[p + 1] as i32 - t_bare.base_color_rgb[p + 1] as i32).abs();
        let db = (t_lich.base_color_rgb[p + 2] as i32 - t_bare.base_color_rgb[p + 2] as i32).abs();
        if dr + dg + db > 28 {
            let lin = [
                srgb_to_linear(t_lich.base_color_rgb[p] as f32 / 255.0),
                srgb_to_linear(t_lich.base_color_rgb[p + 1] as f32 / 255.0),
                srgb_to_linear(t_lich.base_color_rgb[p + 2] as f32 / 255.0),
            ];
            let luma = 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2];
            luma_vals.push(luma as f64);
            sat_sum += sat_of(lin) as f64;
            rough_lich_sum += t_lich.orm_rgb[p + 1] as f64 / 255.0;
            rough_bare_sum += t_bare.orm_rgb[p + 1] as f64 / 255.0;
            let nd = (t_lich.normal_rgb[p] as i32 - t_bare.normal_rgb[p] as i32).abs()
                + (t_lich.normal_rgb[p + 1] as i32 - t_bare.normal_rgb[p + 1] as i32).abs();
            if nd > 8 {
                normal_diff_cnt += 1;
            }
        }
    }

    assert!(
        luma_vals.len() >= 200,
        "expected >= 200 lichen texels on top of 1 m slab, got {}",
        luma_vals.len()
    );
    let n = luma_vals.len() as f64;
    let mean_luma = luma_vals.iter().sum::<f64>() / n;
    let var_luma = luma_vals.iter().map(|&v| (v - mean_luma).powi(2)).sum::<f64>() / n;
    let std_luma = var_luma.sqrt();
    let mean_sat = sat_sum / n;
    let mean_rough_lich = rough_lich_sum / n;
    let mean_rough_bare = rough_bare_sum / n;

    assert!(
        mean_luma <= tint_luma as f64 + 0.01,
        "lichen mean linear luma ({mean_luma:.4}) must not exceed tint luma ({tint_luma:.4})"
    );
    assert!(
        mean_sat <= tint_sat as f64 + 0.01,
        "lichen mean saturation ({mean_sat:.4}) must not exceed tint saturation ({tint_sat:.4})"
    );
    assert!(
        std_luma >= 0.015,
        "lichen colonies should have multi-tone variation (std_luma={std_luma:.4})"
    );
    assert!(
        mean_rough_lich > mean_rough_bare + 0.05,
        "lichen ({mean_rough_lich:.3}) must be rougher than bare stone ({mean_rough_bare:.3})"
    );
    assert!(
        normal_diff_cnt >= 100,
        "lichen colonies must show raised normal relief against stone (got {normal_diff_cnt} perturbed texels)"
    );
}

#[test]
fn boulder_broad_rounded_top_across_proportions_and_views() {
    let granite = Color::parse("#62666b").unwrap();
    // Test every height/width proportion from 0.5 to 1.0 across seeds 0..4 in BOTH front and left views.
    for &hw_ratio in &[0.50_f64, 0.65, 0.75, 0.90, 1.00] {
        let width = 1.20;
        let height = width * hw_ratio;
        let depth = 1.02;
        for seed in 0..4 {
            let rock = build_rock_part(
                RockParams {
                    width,
                    height,
                    depth: Some(depth),
                    seed: Some(seed),
                    kind: RockKind::Boulder,
                    sink: 0.12,
                    budget: 800,
                    roundness: Some(0.46),
                    facets: Some(5),
                    crags: Some(0.55),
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
            let tris = &scene.meshes[0].triangles;

            let sil = measure_boulder_silhouette_metrics(tris);
            assert!(
                sil.width_at_80_frac_front >= 0.50,
                "h/w={hw_ratio:.2} seed={seed}: front width at 80% height must be >= 50%, got {:.1}%",
                sil.width_at_80_frac_front * 100.0
            );
            assert!(
                sil.width_at_80_frac_left >= 0.50,
                "h/w={hw_ratio:.2} seed={seed}: left width at 80% height must be >= 50%, got {:.1}%",
                sil.width_at_80_frac_left * 100.0
            );

            let gc = measure_ground_contact_profile(tris);
            assert!(
                gc.mean_slope_deg < 76.0,
                "h/w={hw_ratio:.2} seed={seed}: ground contact must flare outward (< 76 deg), got {:.2} deg",
                gc.mean_slope_deg
            );
            assert!(
                gc.max_undercut_m < 0.015,
                "h/w={hw_ratio:.2} seed={seed}: ground contact must not pinch/undercut, got {:.4} m",
                gc.max_undercut_m
            );
        }
    }

    // Sunk cobble (like Opus's rerun script) must also flare outward with zero pinch/undercut.
    let cobble = build_rock_part(
        RockParams {
            width: 1.20,
            height: 0.90,
            depth: Some(1.05),
            seed: Some(7),
            kind: RockKind::Cobble,
            sink: 0.08,
            budget: 800,
            roundness: Some(0.30),
            facets: Some(6),
            crags: Some(0.85),
            color: Some(granite),
            material: None,
            name: Some("cobble".to_string()),
            far_budget: Some(100),
        },
        7,
    )
    .unwrap();
    let asset = Asset::new("cobble".to_string(), vec![SceneNode::Part(cobble)], Some(800), None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let (scene, _) = asset.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
    let gc = measure_ground_contact_profile(&scene.meshes[0].triangles);
    assert!(
        gc.max_undercut_m < 0.015,
        "sunk cobble must not pinch/undercut near y=0, got {:.4} m",
        gc.max_undercut_m
    );
}

#[test]
fn boulder_broken_faces_bounded_curved_and_soft_ground_contact_ao() {
    let granite = Color::parse("#62666b").unwrap();
    let soil = Color::parse("#5b4c3a").unwrap();

    // Verify no single flat sawn plane dominates >= 1/3 of above-ground surface area, and that
    // changing `facets=` adds more broken faces rather than enlarging a single face.
    let mut area_at_facets = Vec::new();
    for &f_count in &[0_usize, 3, 6] {
        let rock = build_rock_part(
            RockParams {
                width: 1.20,
                height: 0.90,
                depth: Some(1.02),
                seed: Some(2),
                kind: RockKind::Boulder,
                sink: 0.12,
                budget: 800,
                roundness: Some(0.42),
                facets: Some(f_count),
                crags: Some(0.55),
                color: Some(granite.clone()),
                material: Some(make_mat(BaseMaterial::Granite, Some(granite.clone()), 0.25, 0.18, 2)),
                name: Some("boulder".to_string()),
                far_budget: Some(100),
            },
            2,
        )
        .unwrap();
        let asset = Asset::new("boulder".to_string(), vec![SceneNode::Part(rock)], Some(800), None)
            .unwrap()
            .with_style(StyleKind::Realistic);
        let (scene, _) = asset.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
        let tris = &scene.meshes[0].triangles;

        // Collect above-ground triangle areas & normals.
        let mut above: Vec<(Vec3, f64)> = Vec::new();
        let mut total_above = 0.0_f64;
        for t in tris {
            let cy = (t.v[0].y + t.v[1].y + t.v[2].y) / 3.0;
            if cy > 0.0 {
                let area = 0.5 * t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).length();
                above.push((t.normal, area));
                total_above += area;
            }
        }
        // Largest near-planar cluster (within 8 degrees of any triangle normal) must stay well under 1/3!
        let cos8 = 8.0_f64.to_radians().cos();
        let mut max_planar_frac = 0.0_f64;
        for &(ref_n, _) in &above {
            let cluster: f64 = above
                .iter()
                .filter(|&&(n, _)| n.dot(ref_n) >= cos8)
                .map(|&(_, a)| a)
                .sum();
            let frac = cluster / total_above.max(1e-6);
            if frac > max_planar_frac {
                max_planar_frac = frac;
            }
        }
        assert!(
            max_planar_frac < 0.25,
            "facets={f_count}: single flat plane covers {:.1}% of above-ground surface (must be well under 33%)",
            max_planar_frac * 100.0
        );
        area_at_facets.push(total_above);
    }
    assert!(
        (area_at_facets[0] - area_at_facets[1]).abs() > 1e-4
            && (area_at_facets[1] - area_at_facets[2]).abs() > 1e-4,
        "facets=0, 3, 6 must produce distinct meshes"
    );

    // Check soft ground-contact AO on a sunk boulder (no pitch-black AO band near y = 0).
    let rock = build_rock_part(
        RockParams {
            width: 1.20,
            height: 0.90,
            depth: Some(1.02),
            seed: Some(0),
            kind: RockKind::Boulder,
            sink: 0.12,
            budget: 600,
            roundness: Some(0.45),
            facets: Some(5),
            crags: Some(0.55),
            color: Some(granite.clone()),
            material: Some(make_mat(BaseMaterial::Granite, Some(granite), 0.25, 0.18, 0)),
            name: Some("boulder".to_string()),
            far_budget: Some(100),
        },
        0,
    )
    .unwrap();
    let rock = part_stain(&rock, soil, 0.18, 0.70, Some(0), 0).unwrap();
    let asset = Asset::new("boulder".to_string(), vec![SceneNode::Part(rock)], Some(600), None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let (scene, _) = asset.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
    let (tex_set, _) = bake_pbr_texture_set(&scene, BakeQuality::Draft, 0.003, 0).unwrap();
    let sz = tex_set.size as usize;
    let pm = &scene.meshes[0];
    let mut low_ao_sum = 0.0_f64;
    let mut low_ao_cnt = 0_usize;
    for (ti, tri) in pm.triangles.iter().enumerate() {
        let cy = (tri.v[0].y + tri.v[1].y + tri.v[2].y) / 3.0;
        if (0.01..=0.10).contains(&cy) {
            let uvs = tex_set.layout.atlas_uvs[0][ti];
            let u = (uvs[0][0] + uvs[1][0] + uvs[2][0]) / 3.0;
            let v = (uvs[0][1] + uvs[1][1] + uvs[2][1]) / 3.0;
            let px = ((u * sz as f64).floor() as usize).min(sz - 1);
            let py = ((v * sz as f64).floor() as usize).min(sz - 1);
            let ao = tex_set.orm_rgb[(py * sz + px) * 3] as f64 / 255.0;
            low_ao_sum += ao;
            low_ao_cnt += 1;
        }
    }
    assert!(low_ao_cnt >= 10);
    let mean_low_ao = low_ao_sum / (low_ao_cnt as f64);
    assert!(
        mean_low_ao >= 0.45,
        "lowest visible band (y in 1..10 cm) must have soft contact AO (>= 0.45), not a black band (got {mean_low_ao:.3})"
    );
    // Smoke-render realistic view to verify ground contact shadow path runs cleanly.
    let rendered = render_pbr_mode(&scene, None, None, None, &tex_set, RenderMode::View, None).unwrap();
    assert!(rendered.view.is_some());
}

#[test]
fn far_form_keeps_lichen_and_soil_colors_at_60m() {
    use crate::pbr::{render_pbr_view, PbrCameraKind, PbrChannel};
    use crate::reduce::generate_auto_far_asset;
    use crate::render::{render_view_with_mask, Backdrop, Camera, SceneFrame, ShadeMode};

    let pal = boulder_palette();
    let granite = Color::parse("#62666b").unwrap();
    let lichen = Color::parse("#9aa46a").unwrap();
    let soil = Color::parse("#5b4c3a").unwrap();

    let rock = build_rock_part(
        RockParams {
            width: 1.36,
            height: 0.80,
            depth: Some(1.12),
            seed: Some(0),
            kind: RockKind::Boulder,
            sink: 0.16,
            budget: 800,
            roundness: Some(0.46),
            facets: Some(6),
            crags: Some(0.58),
            color: Some(granite.clone()),
            material: Some(make_mat(BaseMaterial::Granite, Some(granite), 0.25, 0.18, 0)),
            name: Some("boulder".to_string()),
            far_budget: Some(100),
        },
        0,
    )
    .unwrap();
    let rock = unwrap_cover_part(
        part_cover_ex_full(
            &rock,
            lichen,
            Direction::Up,
            38.0,
            0.55,
            0.0,
            0.0,
            0.16,
            false,
            CoverKind::Lichen,
            false,
            Some(0),
            0,
        )
        .unwrap(),
    );
    let rock = part_stain(&rock, soil, 0.22, 0.78, Some(0), 0).unwrap();

    let mut asset = Asset::new(
        "boulder".to_string(),
        vec![SceneNode::Part(rock)],
        Some(800),
        Some(pal),
    )
    .unwrap()
    .with_style(StyleKind::Realistic);
    asset.far_auto = true;
    asset.far_budget = Some(100);

    let (mut near_scene, _) = asset.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
    near_scene.style = StyleKind::Realistic;
    let far_asset = generate_auto_far_asset(&asset, &near_scene, 100).unwrap();
    let (mut far_scene, _) = far_asset
        .build_scene_mesh_for_style(StyleKind::Realistic)
        .unwrap();
    far_scene.style = StyleKind::Realistic;

    assert!(far_scene.total_triangles() <= 100);
    assert!(
        far_scene.meshes.iter().all(|m| m.is_smooth),
        "far form of smooth boulder must preserve smooth shading"
    );
    assert!(
        far_scene.meshes.iter().any(|m| !m.soft_covers.is_empty()),
        "far form in realistic style must preserve organic soft covers"
    );
    assert!(
        far_scene.meshes.iter().any(|m| !m.stains.is_empty()),
        "far form in realistic style must preserve ground stains"
    );

    // 1. Measure 60 m colour difference on the sheet's `far` software camera (top & base separately).
    let frame = SceneFrame::from_scenes(&near_scene, Some(&far_scene), 30.0, 1.12);
    let low_res = (19.3 * 2.0 * frame.ortho_half_extent)
        .round()
        .clamp(24.0, 96.0) as u32;
    let cam_34 = Camera::perspective(frame, 35.0, 30.0, 1.0);
    let mut n_mask = Vec::new();
    let n_img = render_view_with_mask(
        &near_scene,
        None,
        frame,
        &cam_34,
        low_res,
        low_res,
        1,
        Backdrop::PerspectiveGround,
        ShadeMode::Material,
        None,
        None,
        Some(&mut n_mask),
    );
    let mut f_mask = Vec::new();
    let f_img = render_view_with_mask(
        &far_scene,
        None,
        frame,
        &cam_34,
        low_res,
        low_res,
        1,
        Backdrop::PerspectiveGround,
        ShadeMode::Material,
        None,
        None,
        Some(&mut f_mask),
    );

    let zone_mean = |img: &crate::render::RenderedImage, mask: &[bool], y_lo_frac: f64, y_hi_frac: f64| -> ([f64; 3], usize) {
        let w = img.width as usize;
        let h = img.height as usize;
        let mut min_y = h;
        let mut max_y = 0_usize;
        for y in 0..h {
            for x in 0..w {
                if mask[y * w + x] {
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        let span = (max_y.saturating_sub(min_y)).max(1) as f64;
        let mut sum = [0.0_f64; 3];
        let mut cnt = 0_usize;
        for y in min_y..=max_y {
            let fy = (y - min_y) as f64 / span;
            if fy < y_lo_frac || fy > y_hi_frac {
                continue;
            }
            for x in 0..w {
                let idx = y * w + x;
                if mask[idx] {
                    sum[0] += img.rgb[idx * 3] as f64;
                    sum[1] += img.rgb[idx * 3 + 1] as f64;
                    sum[2] += img.rgb[idx * 3 + 2] as f64;
                    cnt += 1;
                }
            }
        }
        if cnt == 0 {
            ([0.0; 3], 0)
        } else {
            ([sum[0] / cnt as f64, sum[1] / cnt as f64, sum[2] / cnt as f64], cnt)
        }
    };

    let (n_top, n_top_c) = zone_mean(&n_img, &n_mask, 0.0, 0.35);
    let (f_top, f_top_c) = zone_mean(&f_img, &f_mask, 0.0, 0.35);
    let (n_base, n_base_c) = zone_mean(&n_img, &n_mask, 0.72, 1.0);
    let (f_base, f_base_c) = zone_mean(&f_img, &f_mask, 0.72, 1.0);
    assert!(n_top_c >= 8 && f_top_c >= 8 && n_base_c >= 8 && f_base_c >= 8);

    let top_diff = ((n_top[0] - f_top[0]).powi(2)
        + (n_top[1] - f_top[1]).powi(2)
        + (n_top[2] - f_top[2]).powi(2))
    .sqrt();
    let base_diff = ((n_base[0] - f_base[0]).powi(2)
        + (n_base[1] - f_base[1]).powi(2)
        + (n_base[2] - f_base[2]).powi(2))
    .sqrt();
    assert!(
        top_diff < 18.0,
        "60m far top colour drifted too far from near: near={n_top:?} far={f_top:?} diff={top_diff:.2}"
    );
    assert!(
        base_diff < 18.0,
        "60m far base colour drifted too far from near: near={n_base:?} far={f_base:?} diff={base_diff:.2}"
    );
    assert!(
        f_top[1] > f_top[2] + 5.0,
        "60m far top must keep lichen yellow-green tint (G > B + 5), got {f_top:?}"
    );
    assert!(
        f_base[0] > f_base[2] + 5.0 && f_base[1] < f_top[1] - 12.0,
        "60m far base must keep dark warm soil tint, got base={f_base:?} top={f_top:?}"
    );

    // 2. Also check PBR-baked far_scene (as exported to `_far.glb`): top & base must stay close to near PBR.
    let (near_pbr, _) = bake_pbr_texture_set(&near_scene, BakeQuality::Draft, 0.003, 0).unwrap();
    let (far_pbr, _) = bake_pbr_texture_set(&far_scene, BakeQuality::Draft, 0.003, 0).unwrap();
    let cam_pbr = PbrCameraKind::Perspective {
        azimuth_deg: 35.0,
        elevation_deg: 30.0,
    };
    let n_pbr_img = render_pbr_view(
        &near_scene,
        &near_pbr,
        frame,
        cam_pbr,
        64,
        64,
        1,
        PbrChannel::BaseColor,
        None,
        &[0.0],
        false,
        None,
    );
    let f_pbr_img = render_pbr_view(
        &far_scene,
        &far_pbr,
        frame,
        cam_pbr,
        64,
        64,
        1,
        PbrChannel::BaseColor,
        None,
        &[0.0],
        false,
        None,
    );
    let mut n_pbr_mask = Vec::new();
    let _ = render_view_with_mask(
        &near_scene,
        None,
        frame,
        &cam_34,
        64,
        64,
        1,
        Backdrop::FlatLight,
        ShadeMode::Material,
        None,
        None,
        Some(&mut n_pbr_mask),
    );
    let mut f_pbr_mask = Vec::new();
    let _ = render_view_with_mask(
        &far_scene,
        None,
        frame,
        &cam_34,
        64,
        64,
        1,
        Backdrop::FlatLight,
        ShadeMode::Material,
        None,
        None,
        Some(&mut f_pbr_mask),
    );
    let (np_top, _) = zone_mean(&n_pbr_img, &n_pbr_mask, 0.05, 0.35);
    let (fp_top, _) = zone_mean(&f_pbr_img, &f_pbr_mask, 0.05, 0.35);
    let (np_base, _) = zone_mean(&n_pbr_img, &n_pbr_mask, 0.72, 0.96);
    let (fp_base, _) = zone_mean(&f_pbr_img, &f_pbr_mask, 0.72, 0.96);
    let pbr_top_diff = ((np_top[0] - fp_top[0]).powi(2)
        + (np_top[1] - fp_top[1]).powi(2)
        + (np_top[2] - fp_top[2]).powi(2))
    .sqrt();
    let pbr_base_diff = ((np_base[0] - fp_base[0]).powi(2)
        + (np_base[1] - fp_base[1]).powi(2)
        + (np_base[2] - fp_base[2]).powi(2))
    .sqrt();
    assert!(
        pbr_top_diff < 22.0,
        "PBR far top colour must match near PBR top: near={np_top:?} far={fp_top:?} diff={pbr_top_diff:.2}"
    );
    assert!(
        pbr_base_diff < 22.0,
        "PBR far base colour must match near PBR base: near={np_base:?} far={fp_base:?} diff={pbr_base_diff:.2}"
    );
    assert!(
        fp_top[1] > fp_top[2] + 5.0 && fp_base[0] > fp_base[2] + 4.0,
        "PBR far GLB must retain both lichen top ({fp_top:?}) and soil base ({fp_base:?})"
    );
}

#[test]
fn buried_below_ground_uses_minimal_atlas_space() {
    use crate::atlas::build_atlas_layout;
    use crate::unwrap::is_triangle_buried;

    let pal = boulder_palette();
    let granite = Color::parse("#62666b").unwrap();
    let rock = build_rock_part(
        RockParams {
            width: 1.36,
            height: 0.80,
            depth: Some(1.12),
            seed: Some(0),
            kind: RockKind::Boulder,
            sink: 0.18,
            budget: 800,
            roundness: Some(0.46),
            facets: Some(6),
            crags: Some(0.58),
            color: Some(granite.clone()),
            material: Some(make_mat(BaseMaterial::Granite, Some(granite), 0.25, 0.18, 0)),
            name: Some("boulder".to_string()),
            far_budget: None,
        },
        0,
    )
    .unwrap();
    let asset = Asset::new(
        "boulder".to_string(),
        vec![SceneNode::Part(rock)],
        Some(800),
        Some(pal),
    )
    .unwrap()
    .with_style(StyleKind::Realistic);

    let (scene, _) = asset.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
    let pm = &scene.meshes[0];
    let buried_world_area: f64 = pm
        .triangles
        .iter()
        .filter(|t| is_triangle_buried(t))
        .map(|t| 0.5 * t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).length())
        .sum();
    let total_world_area: f64 = pm
        .triangles
        .iter()
        .map(|t| 0.5 * t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).length())
        .sum();
    assert!(
        buried_world_area / total_world_area > 0.10,
        "sunk boulder must have substantial buried geometry (>10% area), got {:.1}%",
        100.0 * buried_world_area / total_world_area
    );

    let layout = build_atlas_layout(&scene, 1024, 6).unwrap();
    let buried_px: u64 = layout
        .charts
        .iter()
        .filter(|c| c.is_buried)
        .map(|c| (c.px_w as u64) * (c.px_h as u64))
        .sum();
    let total_chart_px: u64 = layout
        .charts
        .iter()
        .map(|c| (c.px_w as u64) * (c.px_h as u64))
        .sum();
    assert!(buried_px > 0, "expected at least one buried chart");
    let buried_share = (buried_px as f64) / (total_chart_px as f64);
    assert!(
        buried_share < 0.025,
        "buried underground charts must use < 2.5% of packed atlas area (got {:.2}% = {buried_px}/{total_chart_px} px)",
        buried_share * 100.0
    );

    // Full build must report zero uv_stretch or low_texel_density warnings.
    let art = crate::build_asset_with_options(
        &asset,
        None,
        RenderMode::None,
        None,
        crate::BuildOptions {
            quality: BakeQuality::Draft,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(art.check.ok, "build failed: {:?}", art.check.errors);
    for w in &art.check.warnings {
        assert!(
            w.code != "uv_stretch" && w.code != "low_texel_density",
            "buried chart downscaling must not trigger UV warnings: {w:?}"
        );
    }
}

#[test]
fn normal_map_dilates_past_gutter_with_no_chart_edge_seams() {
    let granite = Color::parse("#6e6d6b").unwrap();
    let rock = build_rock_part(
        RockParams {
            width: 1.25,
            height: 0.80,
            depth: Some(1.05),
            seed: Some(1),
            kind: RockKind::Boulder,
            sink: 0.14,
            budget: 650,
            roundness: Some(0.45),
            facets: Some(5),
            crags: Some(0.55),
            color: Some(granite.clone()),
            material: Some(make_mat(BaseMaterial::Granite, Some(granite), 0.2, 0.15, 1)),
            name: Some("boulder".to_string()),
            far_budget: None,
        },
        1,
    )
    .unwrap();
    let asset = Asset::new("boulder".to_string(), vec![SceneNode::Part(rock)], Some(650), None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let (scene, _) = asset.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
    let (tex_set, _) = bake_pbr_texture_set(&scene, BakeQuality::Draft, 0.003, 1).unwrap();

    let sz = tex_set.size as usize;
    let gutter = tex_set.layout.gutter_px as isize;
    // Reconstruct interior chart occupancy mask from packed triangles.
    let mut inside = vec![false; sz * sz];
    for chart in &tex_set.layout.charts {
        let mi = chart.rep_mesh_idx;
        for &ti in &tex_set.layout.chart_tris[chart.chart_id] {
            let uv = tex_set.layout.atlas_uvs[mi][ti];
            let p0 = [uv[0][0] * sz as f64, uv[0][1] * sz as f64];
            let p1 = [uv[1][0] * sz as f64, uv[1][1] * sz as f64];
            let p2 = [uv[2][0] * sz as f64, uv[2][1] * sz as f64];
            let area2 = (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p1[1] - p0[1]) * (p2[0] - p0[0]);
            if area2.abs() < 1e-9 {
                continue;
            }
            let min_x = p0[0].min(p1[0]).min(p2[0]).floor().max(0.0) as usize;
            let max_x = (p0[0].max(p1[0]).max(p2[0]).ceil() as usize).min(sz - 1);
            let min_y = p0[1].min(p1[1]).min(p2[1]).floor().max(0.0) as usize;
            let max_y = (p0[1].max(p1[1]).max(p2[1]).ceil() as usize).min(sz - 1);
            for py in min_y..=max_y {
                let cy = py as f64 + 0.5;
                for px in min_x..=max_x {
                    let cx = px as f64 + 0.5;
                    let w0 = ((p1[0] - cx) * (p2[1] - cy) - (p1[1] - cy) * (p2[0] - cx)) / area2;
                    let w1 = ((p2[0] - cx) * (p0[1] - cy) - (p2[1] - cy) * (p0[0] - cx)) / area2;
                    let w2 = 1.0 - w0 - w1;
                    if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                        inside[py * sz + px] = true;
                    }
                }
            }
        }
    }

    // 1. No extreme grazing/back-facing normal spikes (cyan/orange seams with nz < 0.30) inside charts.
    let mut inside_cnt = 0_usize;
    let mut extreme_cnt = 0_usize;
    for i in 0..(sz * sz) {
        if !inside[i] {
            continue;
        }
        inside_cnt += 1;
        let nz = (tex_set.normal_rgb[i * 3 + 2] as f64) * (2.0 / 255.0) - 1.0;
        if nz < 0.30 {
            extreme_cnt += 1;
        }
    }
    assert!(inside_cnt > 1000);
    let extreme_frac = extreme_cnt as f64 / inside_cnt as f64;
    assert!(
        extreme_frac < 0.002,
        "normal map has too many grazing/back-facing spike texels: {extreme_cnt}/{inside_cnt} ({:.3}%)",
        extreme_frac * 100.0
    );

    // 2. Dilation must extend PAST `gutter_px` (at least `gutter + 6` px into empty background)
    //    with valid unit-length normals (not raw background `(128, 128, 255)` or un-normalized averages).
    let mut dist = vec![i32::MAX; sz * sz];
    let mut q = std::collections::VecDeque::new();
    for i in 0..(sz * sz) {
        if inside[i] {
            dist[i] = 0;
            q.push_back(i);
        }
    }
    while let Some(cur) = q.pop_front() {
        let d = dist[cur];
        if d >= (gutter as i32) + 8 {
            continue;
        }
        let cx = (cur % sz) as isize;
        let cy = (cur / sz) as isize;
        for &(dx, dy) in &[(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let nx = cx + dx;
            let ny = cy + dy;
            if nx >= 0 && nx < sz as isize && ny >= 0 && ny < sz as isize {
                let nidx = (ny as usize) * sz + (nx as usize);
                if dist[nidx] == i32::MAX {
                    dist[nidx] = d + 1;
                    q.push_back(nidx);
                }
            }
        }
    }

    let check_band = (gutter as i32) + 4;
    let mut band_cnt = 0_usize;
    let mut band_non_default = 0_usize;
    let mut bad_len = 0_usize;
    for i in 0..(sz * sz) {
        if dist[i] == check_band {
            band_cnt += 1;
            let p = i * 3;
            let r = tex_set.normal_rgb[p];
            let g = tex_set.normal_rgb[p + 1];
            let b = tex_set.normal_rgb[p + 2];
            let nx = (r as f64) * (2.0 / 255.0) - 1.0;
            let ny = (g as f64) * (2.0 / 255.0) - 1.0;
            let nz = (b as f64) * (2.0 / 255.0) - 1.0;
            let len = (nx * nx + ny * ny + nz * nz).sqrt();
            if !(0.92..=1.08).contains(&len) {
                bad_len += 1;
            }
            if r != 128 || g != 128 || b != 255 {
                band_non_default += 1;
            }
        }
    }
    assert!(band_cnt >= 50);
    assert_eq!(
        bad_len, 0,
        "dilated normal texels at distance {check_band} px must stay unit-length"
    );
    assert!(
        band_non_default as f64 / band_cnt as f64 > 0.50,
        "normal dilation must extend past gutter_px ({gutter} px); at {check_band} px only {band_non_default}/{band_cnt} differed from default flat (128,128,255)"
    );
}

#[test]
fn granite_is_neutral_grey_and_materials_have_distinct_roughness() {
    use crate::material::{compose_material_texel, TexelMasks};

    // 1. Default granite hex and sampled granite (untinted & cool-grey `#62666b`) must read neutral grey, not blue-grey.
    let masks = TexelMasks {
        ao: 0.90,
        edge_wear: 0.0,
        cavity: 0.0,
        height_m: 0.45,
        asset_height_m: 0.85,
        up_facing: 0.5,
    };
    for tint in [None, Some(Color::parse("#62666b").unwrap())] {
        let mat = make_mat(BaseMaterial::Granite, tint.clone(), 0.2, 0.0, 0);
        let mut r_sum = 0.0_f64;
        let mut g_sum = 0.0_f64;
        let mut b_sum = 0.0_f64;
        let mut rough_sum = 0.0_f64;
        let n = 64;
        for i in 0..n {
            let u = (i % 8) as f64 * 0.23 + 0.07;
            let v = (i / 8) as f64 * 0.23 + 0.11;
            let s = compose_material_texel(
                &mat,
                u,
                v,
                [u, 0.45, v],
                false,
                2.0,
                None,
                masks,
            );
            r_sum += s.base_color[0] as f64;
            g_sum += s.base_color[1] as f64;
            b_sum += s.base_color[2] as f64;
            rough_sum += s.roughness as f64;
        }
        let mr = r_sum / n as f64;
        let mg = g_sum / n as f64;
        let mb = b_sum / n as f64;
        let mrough = rough_sum / n as f64;
        assert!(
            mb <= mr + 0.012 && (mr - mb).abs() < 0.025 && (mg - mb).abs() < 0.025,
            "granite (tint={tint:?}) must read neutral grey, not blue-grey: linear RGB=({mr:.4}, {mg:.4}, {mb:.4})"
        );
        assert!(
            (0.62..=0.80).contains(&mrough),
            "bare granite mean roughness should sit in crystalline mid-rough band 0.62..0.80 (got {mrough:.3})"
        );
    }

    // 2. Full baked boulder with granite, lichen, and soil stain must give each material its own roughness band.
    let granite = Color::parse("#62666b").unwrap();
    let lichen = Color::parse("#9aa46a").unwrap();
    let soil = Color::parse("#5b4c3a").unwrap();
    let rock = build_rock_part(
        RockParams {
            width: 1.36,
            height: 0.80,
            depth: Some(1.12),
            seed: Some(0),
            kind: RockKind::Boulder,
            sink: 0.16,
            budget: 650,
            roundness: Some(0.46),
            facets: Some(5),
            crags: Some(0.55),
            color: Some(granite.clone()),
            material: Some(make_mat(BaseMaterial::Granite, Some(granite), 0.22, 0.15, 0)),
            name: Some("boulder".to_string()),
            far_budget: None,
        },
        0,
    )
    .unwrap();
    let rock = unwrap_cover_part(
        part_cover_ex_full(
            &rock,
            lichen,
            Direction::Up,
            38.0,
            0.55,
            0.0,
            0.0,
            0.16,
            false,
            CoverKind::Lichen,
            false,
            Some(0),
            0,
        )
        .unwrap(),
    );
    let rock = part_stain(&rock, soil, 0.22, 0.78, Some(0), 0).unwrap();
    let asset = Asset::new("boulder".to_string(), vec![SceneNode::Part(rock)], Some(650), None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let (scene, _) = asset.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
    let (tex_set, _) = bake_pbr_texture_set(&scene, BakeQuality::Draft, 0.003, 0).unwrap();

    let sz = tex_set.size as usize;
    let pm = &scene.meshes[0];
    let mut stone_r = Vec::new();
    let mut lichen_r = Vec::new();
    let mut soil_r = Vec::new();
    for (ti, tri) in pm.triangles.iter().enumerate() {
        let uvs = tex_set.layout.atlas_uvs[0][ti];
        for &(b0, b1, b2) in &[(0.5, 0.25, 0.25), (0.25, 0.5, 0.25), (0.25, 0.25, 0.5)] {
            let p = tri.v[0].scale(b0).add(tri.v[1].scale(b1)).add(tri.v[2].scale(b2));
            let n = tri.v_normals[0]
                .scale(b0)
                .add(tri.v_normals[1].scale(b1))
                .add(tri.v_normals[2].scale(b2))
                .normalize();
            let u = uvs[0][0] * b0 + uvs[1][0] * b1 + uvs[2][0] * b2;
            let v = uvs[0][1] * b0 + uvs[1][1] * b1 + uvs[2][1] * b2;
            let px = ((u * sz as f64).floor() as usize).min(sz - 1);
            let py = ((v * sz as f64).floor() as usize).min(sz - 1);
            let idx = (py * sz + px) * 3;
            let bc = [
                tex_set.base_color_rgb[idx] as f64,
                tex_set.base_color_rgb[idx + 1] as f64,
                tex_set.base_color_rgb[idx + 2] as f64,
            ];
            let rough = tex_set.orm_rgb[idx + 1] as f64 / 255.0;
            if p.y > 0.015 && p.y < 0.11 {
                soil_r.push(rough);
            } else if p.y > 0.30 && n.y < 0.50 && n.y > 0.05 {
                stone_r.push(rough);
            } else if n.y > 0.85 && bc[1] > bc[2] + 12.0 {
                lichen_r.push(rough);
            }
        }
    }
    assert!(
        stone_r.len() >= 20 && lichen_r.len() >= 15 && soil_r.len() >= 20,
        "insufficient samples: stone={} lichen={} soil={}",
        stone_r.len(),
        lichen_r.len(),
        soil_r.len()
    );
    let mean_stone = stone_r.iter().sum::<f64>() / stone_r.len() as f64;
    let mean_lichen = lichen_r.iter().sum::<f64>() / lichen_r.len() as f64;
    let mean_soil = soil_r.iter().sum::<f64>() / soil_r.len() as f64;
    assert!(
        mean_soil < mean_stone - 0.08,
        "damp soil roughness ({mean_soil:.3}) must be distinctly lower than bare granite ({mean_stone:.3})"
    );
    assert!(
        mean_lichen > mean_stone + 0.12,
        "chalky lichen roughness ({mean_lichen:.3}) must be distinctly higher than bare granite ({mean_stone:.3})"
    );
}

/// Brief 12c section 2: lichen grows as colonies (distinct patches from a few centimetres to a
/// hand's width, bare stone between, few isolated specks), measured on a flat 1 m granite top.
#[test]
fn lichen_grows_in_colonies_with_bare_stone_between() {
    let granite = Color::parse("#62666b").unwrap();
    let lichen = Color::parse("#9aa46a").unwrap();
    let slab = Part::new_box(1.0, 0.20, 1.0, granite.clone(), None, Some("slab".to_string()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .apply_material(make_mat(BaseMaterial::Granite, Some(granite), 0.15, 0.10, 5));
    let covered = unwrap_cover_part(
        part_cover_ex_full(
            &slab,
            lichen,
            Direction::Up,
            35.0,
            0.45,
            0.0,
            0.0,
            0.16,
            false,
            CoverKind::Lichen,
            false,
            Some(5),
            5,
        )
        .unwrap(),
    );
    let bake = |p: Part| {
        let a = Asset::new("s".to_string(), vec![SceneNode::Part(p)], None, Some(boulder_palette()))
            .unwrap()
            .with_style(StyleKind::Realistic);
        let (s, _) = a.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
        let (t, _) = bake_pbr_texture_set(&s, BakeQuality::Draft, 0.003, 5).unwrap();
        (s, t)
    };
    let (_, t_bare) = bake(slab);
    let (s_cov, t_cov) = bake(covered);
    let sz = t_cov.size as usize;

    // Atlas texels of the top face (triangle interiors with normal +Y).
    let mut top = vec![false; sz * sz];
    let pm = &s_cov.meshes[0];
    for (ti, tri) in pm.triangles.iter().enumerate() {
        if tri.normal.y < 0.99 {
            continue;
        }
        let uv = t_cov.layout.atlas_uvs[0][ti];
        let p: Vec<[f64; 2]> = uv.iter().map(|q| [q[0] * sz as f64, q[1] * sz as f64]).collect();
        let area2 = (p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[1][1] - p[0][1]) * (p[2][0] - p[0][0]);
        if area2.abs() < 1e-9 {
            continue;
        }
        let x0 = p.iter().map(|q| q[0]).fold(f64::MAX, f64::min);
        let x1 = p.iter().map(|q| q[0]).fold(f64::MIN, f64::max);
        let y0 = p.iter().map(|q| q[1]).fold(f64::MAX, f64::min);
        let y1 = p.iter().map(|q| q[1]).fold(f64::MIN, f64::max);
        for py in (y0.floor().max(0.0) as usize)..=(y1.ceil() as usize).min(sz - 1) {
            for px in (x0.floor().max(0.0) as usize)..=(x1.ceil() as usize).min(sz - 1) {
                let (cx, cy) = (px as f64 + 0.5, py as f64 + 0.5);
                let w0 = ((p[1][0] - cx) * (p[2][1] - cy) - (p[1][1] - cy) * (p[2][0] - cx)) / area2;
                let w1 = ((p[2][0] - cx) * (p[0][1] - cy) - (p[2][1] - cy) * (p[0][0] - cx)) / area2;
                if w0 >= 0.0 && w1 >= 0.0 && 1.0 - w0 - w1 >= 0.0 {
                    top[py * sz + px] = true;
                }
            }
        }
    }
    let top_texels = top.iter().filter(|&&b| b).count();
    assert!(top_texels > 2000);
    let texel_m2 = 1.0 / top_texels as f64; // the top face is 1 m x 1 m

    let lich: Vec<bool> = (0..sz * sz)
        .map(|i| {
            top[i] && {
                let p = i * 3;
                (0..3)
                    .map(|k| (t_cov.base_color_rgb[p + k] as i32 - t_bare.base_color_rgb[p + k] as i32).abs())
                    .sum::<i32>()
                    > 24
            }
        })
        .collect();
    let lich_texels = lich.iter().filter(|&&b| b).count();
    let coverage = lich_texels as f64 / top_texels as f64;

    // Connected colonies (4-neighbour) on the top face.
    let mut seen = vec![false; sz * sz];
    let mut areas_cm2: Vec<f64> = Vec::new();
    for start in 0..sz * sz {
        if !lich[start] || seen[start] {
            continue;
        }
        let mut stack = vec![start];
        seen[start] = true;
        let mut n = 0usize;
        while let Some(c) = stack.pop() {
            n += 1;
            let (x, y) = ((c % sz) as isize, (c / sz) as isize);
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= sz as isize || ny >= sz as isize {
                    continue;
                }
                let j = ny as usize * sz + nx as usize;
                if lich[j] && !seen[j] {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        areas_cm2.push(n as f64 * texel_m2 * 1.0e4);
    }
    let total_cm2: f64 = areas_cm2.iter().sum();
    // Specks: patches under about 1 cm across (0.8 cm2).
    let speck_cm2: f64 = areas_cm2.iter().filter(|&&a| a < 0.8).sum();
    // Colonies from a few centimetres (3 cm across, about 7 cm2) up to a hand's width, merging.
    let colonies = areas_cm2.iter().filter(|&&a| a >= 7.0).count();
    let median = {
        let mut big: Vec<f64> = areas_cm2.iter().copied().filter(|&a| a >= 0.8).collect();
        big.sort_by(f64::total_cmp);
        big.get(big.len() / 2).copied().unwrap_or(0.0)
    };
    let speck_share = speck_cm2 / total_cm2.max(1e-9);
    eprintln!(
        "lichen colonies: coverage {:.1}%, patches {}, colonies>=7cm2 {}, median {:.1} cm2, specks {:.1}% of lichen area, texel {:.2} cm",
        coverage * 100.0,
        areas_cm2.len(),
        colonies,
        median,
        100.0 * speck_share,
        texel_m2.sqrt() * 100.0
    );
    assert!(
        (0.10..=0.85).contains(&coverage),
        "lichen must leave bare stone between colonies (coverage {:.1}%)",
        coverage * 100.0
    );
    assert!(colonies >= 8, "expected distinct colonies of 3 cm and more, got {colonies}");
    assert!(
        speck_share < 0.10,
        "isolated specks must stay few: {:.1}% of the lichen area",
        100.0 * speck_share
    );
    assert!(
        (3.0..=400.0).contains(&median),
        "typical colony must be centimetres to a hand's width, median {median:.1} cm2"
    );
}

/// Highest surface point straight above `(x, z)` among `tris`, if any triangle covers it.
fn top_height_at(tris: &[crate::scene::Triangle], x: f64, z: f64) -> Option<f64> {
    let mut best: Option<f64> = None;
    for t in tris {
        let [a, b, c] = t.v;
        let d = (b.z - c.z) * (a.x - c.x) + (c.x - b.x) * (a.z - c.z);
        if d.abs() < 1e-12 {
            continue;
        }
        let l1 = ((b.z - c.z) * (x - c.x) + (c.x - b.x) * (z - c.z)) / d;
        let l2 = ((c.z - a.z) * (x - c.x) + (a.x - c.x) * (z - c.z)) / d;
        let l3 = 1.0 - l1 - l2;
        if l1 < -1e-9 || l2 < -1e-9 || l3 < -1e-9 {
            continue;
        }
        let y = l1 * a.y + l2 * b.y + l3 * c.y;
        best = Some(best.map_or(y, |m: f64| m.max(y)));
    }
    best
}

/// Spread of the top surface height over the middle 80% of the footprint: a point counts when
/// the point 1/0.8 times as far from the footprint centre still lies on the rock.
fn top_spread_over_middle_80(tris: &[crate::scene::Triangle]) -> (f64, usize) {
    let (mut mnx, mut mnz, mut mxx, mut mxz) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for t in tris {
        for v in t.v {
            mnx = mnx.min(v.x);
            mnz = mnz.min(v.z);
            mxx = mxx.max(v.x);
            mxz = mxz.max(v.z);
        }
    }
    let (cx, cz) = (0.5 * (mnx + mxx), 0.5 * (mnz + mxz));
    let (mut lo, mut hi, mut n) = (f64::MAX, f64::MIN, 0_usize);
    let steps = 40;
    for i in 0..=steps {
        for j in 0..=steps {
            let x = mnx + (mxx - mnx) * i as f64 / steps as f64;
            let z = mnz + (mxz - mnz) * j as f64 / steps as f64;
            if top_height_at(tris, cx + (x - cx) / 0.8, cz + (z - cz) / 0.8).is_none() {
                continue;
            }
            if let Some(y) = top_height_at(tris, x, z) {
                lo = lo.min(y);
                hi = hi.max(y);
                n += 1;
            }
        }
    }
    (hi - lo, n)
}

#[test]
fn slab_keeps_a_flat_bedded_top_while_boulders_dome() {
    // kind="slab" stays tabular (slice 12b): its top varies by under 30% of its thickness over the
    // middle 80% of its footprint, sunk or not, at the shrine's step proportions. A boulder of the
    // same size domes well past that, so the measure tells the two apart.
    let granite = Color::parse("#6c6e70").unwrap();
    // (width, height, depth, sink, roundness, facets, crags): the shrine's two steps.
    let cases = [(1.0, 0.22, 0.86, 0.05, 0.25, 6_usize, 0.35), (0.66, 0.16, 0.58, 0.0, 0.2, 7, 0.3)];
    let build = |kind: RockKind, c: (f64, f64, f64, f64, f64, usize, f64), seed: i64| {
        let (w, h, d, sink, round, facets, crags) = c;
        let rock = build_rock_part(
            RockParams {
                width: w,
                height: h,
                depth: Some(d),
                seed: Some(seed),
                kind,
                sink,
                budget: 560,
                roundness: Some(round),
                facets: Some(facets),
                crags: Some(crags),
                color: Some(granite.clone()),
                material: None,
                name: Some("step".to_string()),
                far_budget: None,
            },
            seed,
        )
        .unwrap();
        let asset = Asset::new("step".to_string(), vec![SceneNode::Part(rock)], Some(560), None)
            .unwrap()
            .with_style(StyleKind::Realistic);
        let (scene, _) = asset.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
        scene.meshes[0].triangles.clone()
    };
    for &c in &cases {
        for seed in [1_i64, 2, 32, 63, 94] {
            let (spread, n) = top_spread_over_middle_80(&build(RockKind::Slab, c, seed));
            let frac = spread / c.1;
            eprintln!(
                "slab {:.2}x{:.2} sink {:.2} seed {seed}: top spread {:.1}% of thickness ({n} samples)",
                c.0,
                c.1,
                c.3,
                frac * 100.0
            );
            assert!(n > 200, "too few top samples ({n})");
            assert!(
                frac < 0.30,
                "slab seed {seed}: top varies by {:.0}% of its thickness over the middle 80%",
                frac * 100.0
            );
        }
        let (spread, _) = top_spread_over_middle_80(&build(RockKind::Boulder, c, 1));
        eprintln!("boulder same size: top spread {:.1}% of thickness", spread / c.1 * 100.0);
        assert!(spread / c.1 > 0.30, "boulder control should dome, got {:.0}%", spread / c.1 * 100.0);
    }
}
