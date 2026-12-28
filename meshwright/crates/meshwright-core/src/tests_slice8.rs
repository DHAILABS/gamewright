use std::time::Instant;

use serde_json::Value;

use crate::atlas::{build_atlas_layout, compute_mikktspace_tangents, PartUvMetrics};
use crate::bake::bake_pbr_texture_set;
use crate::checks::{apply_pbr_checks, run_checks};
use crate::cover::{part_cover_ex, CoverOutcome};
use crate::material::{
    compose_material_texel, sample_base_material, BaseMaterial, CoatingKind, MaterialSpec,
    TexelMasks,
};
use crate::math::{Anchor, Color, Direction, Palette, Vec3};
use crate::pbr::{
    aces_filmic_scalar, render_pbr_labeled_lineup_with_view, render_pbr_view, shade_pbr_pixel,
    PbrCameraKind, PbrChannel, StudioIbl,
};
use crate::render::{LineupView, RenderMode, SceneFrame};
use crate::rig::{Bone, Skeleton};
use crate::scene::{Asset, Part, SceneNode};
use crate::style::{BakeQuality, StyleKind};
use crate::{build_asset, build_asset_with_options, BuildOptions};

fn mat_base(base: BaseMaterial) -> MaterialSpec {
    MaterialSpec::new(base, None, None, None, 0.0, 0.0, 1.0, 0).unwrap()
}

fn parse_glb_json_and_bin(glb: &[u8]) -> (Value, Vec<u8>) {
    assert!(glb.len() >= 28);
    assert_eq!(&glb[0..4], b"glTF");
    let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    assert_eq!(&glb[16..20], b"JSON");
    let json: Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
    let bin_hdr = 20 + json_len;
    let bin_len = u32::from_le_bytes(glb[bin_hdr..bin_hdr + 4].try_into().unwrap()) as usize;
    assert_eq!(&glb[bin_hdr + 4..bin_hdr + 8], b"BIN\0");
    let bin = glb[bin_hdr + 8..bin_hdr + 8 + bin_len].to_vec();
    (json, bin)
}

#[test]
fn all_16_bases_and_6_coatings_determinism_ranges_tileability_and_metalness() {
    assert_eq!(BaseMaterial::ALL.len(), 16);
    assert_eq!(CoatingKind::ALL.len(), 6);

    let period_m = 2.0;
    for base in BaseMaterial::ALL {
        let s1 = sample_base_material(base, None, 0.37, 0.81, false, period_m, 1.0, 42);
        let s2 = sample_base_material(base, None, 0.37, 0.81, false, period_m, 1.0, 42);
        assert_eq!(s1.base_color, s2.base_color, "non-deterministic base {base:?}");
        assert_eq!(s1.roughness, s2.roughness);
        assert_eq!(s1.metalness, s2.metalness);
        assert_eq!(s1.micro_normal, s2.micro_normal);

        for ch in s1.base_color {
            assert!((0.0..=1.0).contains(&ch), "{base:?} color out of range: {ch}");
        }
        assert!(
            (0.04..=1.0).contains(&s1.roughness),
            "{base:?} roughness out of range: {}",
            s1.roughness
        );
        let nlen = (s1.micro_normal[0].powi(2)
            + s1.micro_normal[1].powi(2)
            + s1.micro_normal[2].powi(2))
        .sqrt();
        assert!((nlen - 1.0).abs() < 1e-4, "{base:?} micro_normal not unit: {nlen}");
        assert!(s1.micro_normal[2] > 0.0, "{base:?} micro_normal z <= 0");

        if base.is_metallic() {
            assert!(
                s1.metalness >= 0.80,
                "metal {base:?} expected metalness >= 0.80, got {}",
                s1.metalness
            );
        } else {
            assert!(
                s1.metalness <= 1e-4,
                "dielectric {base:?} expected metalness 0.0, got {}",
                s1.metalness
            );
        }

        // Exact world-space tileability across `period_m`
        let a = sample_base_material(base, None, 0.25, 0.60, false, period_m, 1.0, 7);
        let b_u = sample_base_material(base, None, 0.25 + period_m, 0.60, false, period_m, 1.0, 7);
        let b_v = sample_base_material(base, None, 0.25, 0.60 + period_m, false, period_m, 1.0, 7);
        for c in 0..3 {
            assert!(
                (a.base_color[c] - b_u.base_color[c]).abs() < 1e-5,
                "{base:?} U not periodic"
            );
            assert!(
                (a.base_color[c] - b_v.base_color[c]).abs() < 1e-5,
                "{base:?} V not periodic"
            );
        }
        assert!((a.roughness - b_u.roughness).abs() < 1e-5, "{base:?} roughness U not periodic");
        assert!((a.roughness - b_v.roughness).abs() < 1e-5, "{base:?} roughness V not periodic");
    }

    let masks = TexelMasks {
        ao: 0.72,
        edge_wear: 0.55,
        cavity: 0.65,
        height_m: 0.12,
        asset_height_m: 1.0,
        up_facing: 0.8,
    };
    for coat in CoatingKind::ALL {
        let ct = if matches!(coat, CoatingKind::Paint | CoatingKind::Enamel) {
            Some(Color::parse("#a03228").unwrap())
        } else {
            None
        };
        let mat = MaterialSpec::new(BaseMaterial::Steel, None, Some(coat), ct, 0.45, 0.30, 1.0, 11).unwrap();

        let c1 = compose_material_texel(&mat, 0.4, 0.6, [0.2, 0.12, 0.3], false, 2.0, None, masks);
        let c2 = compose_material_texel(&mat, 0.4, 0.6, [0.2, 0.12, 0.3], false, 2.0, None, masks);
        assert_eq!(c1.base_color, c2.base_color, "coating {coat:?} non-deterministic");
        assert!((0.04..=1.0).contains(&c1.roughness));
        assert!((0.0..=1.0).contains(&c1.metalness));
        let nl = (c1.micro_normal[0].powi(2)
            + c1.micro_normal[1].powi(2)
            + c1.micro_normal[2].powi(2))
        .sqrt();
        assert!((nl - 1.0).abs() < 1e-4, "coating {coat:?} normal not unit");
    }
}

#[test]
fn atlas_no_overlaps_gutters_uniform_density_efficiency_and_copy_sharing() {
    let mat_oak = mat_base(BaseMaterial::Oak);
    let post = Part::new_box(0.08, 0.90, 0.08, Color::parse("#8a6a45").unwrap(), None, Some("post".into()))
        .unwrap()
        .apply_material(mat_oak.clone())
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.6, 0.0, 0.0));
    let posts = post
        .repeat(6, Direction::parse("left").unwrap(), 0.24, Some("posts".into()))
        .unwrap();
    let rail = Part::new_box(1.30, 0.08, 0.06, Color::parse("#8a6a45").unwrap(), None, Some("rail".into()))
        .unwrap()
        .apply_material(mat_oak)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.65, 0.0));

    let asset_shared = Asset::new(
        "fence_shared".into(),
        vec![SceneNode::Group(posts.clone()), SceneNode::Part(rail.clone())],
        Some(1000),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);

    let scene = asset_shared.build_scene_mesh();
    let layout = build_atlas_layout(&scene, 512, 4).unwrap();

    assert!(layout.packing_efficiency > 0.20 && layout.packing_efficiency <= 1.0);
    assert!(layout.texel_density_ppm > 10.0);
    assert!(layout.gutter_px >= 4);

    for i in 0..layout.charts.len() {
        let a = layout.charts[i];
        assert!(a.px_x + a.px_w <= layout.atlas_size);
        assert!(a.px_y + a.px_h <= layout.atlas_size);
        for j in (i + 1)..layout.charts.len() {
            let b = layout.charts[j];
            let sep_x = a.px_x + a.px_w + layout.gutter_px <= b.px_x
                || b.px_x + b.px_w + layout.gutter_px <= a.px_x;
            let sep_y = a.px_y + a.px_h + layout.gutter_px <= b.px_y
                || b.px_y + b.px_h + layout.gutter_px <= a.px_y;
            assert!(
                sep_x || sep_y,
                "charts {} and {} overlap or violate {} px gutter: {:?} vs {:?}",
                i,
                j,
                layout.gutter_px,
                a,
                b
            );
        }
    }

    let mut densities: Vec<f64> = layout
        .part_metrics
        .iter()
        .map(|m| m.texel_density_ppm)
        .collect();
    densities.sort_by(|a, b| a.total_cmp(b));
    let median = densities[densities.len() / 2];
    for m in &layout.part_metrics {
        let rel = (m.texel_density_ppm - median).abs() / median;
        assert!(
            rel <= 0.10,
            "part '{}' density {:.2} deviates >10% from median {:.2}",
            m.part_name,
            m.texel_density_ppm,
            median
        );
    }

    let shared_groups = layout.copy_groups.iter().filter(|g| g.members.len() > 1).count();
    assert_eq!(shared_groups, 1, "6 repeated posts should share 1 copy group");

    let asset_unique = Asset::new(
        "fence_unique".into(),
        vec![SceneNode::Group(posts), SceneNode::Part(rail)],
        Some(1000),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic)
    .with_unique_uv(true);
    let layout_unique = build_atlas_layout(&asset_unique.build_scene_mesh(), 512, 4).unwrap();
    assert_eq!(
        layout_unique.copy_groups.iter().filter(|g| g.members.len() > 1).count(),
        0,
        "unique_uv=true must give every copy its own chart"
    );
    assert!(
        layout_unique.charts.len() > layout.charts.len(),
        "unique_uv=true must allocate more charts than shared copies"
    );
    assert!(
        layout.texel_density_ppm > layout_unique.texel_density_ppm,
        "shared copies should yield higher texel density"
    );
}

#[test]
fn masks_edge_wear_occlusion_and_cavity_match_geometry() {
    let mat_steel = MaterialSpec::new(
        BaseMaterial::Steel,
        None,
        Some(CoatingKind::Paint),
        Some(Color::parse("#a83428").unwrap()),
        0.5,
        0.0,
        1.0,
        0,
    )
    .unwrap();
    let box_part = Part::new_box(0.40, 0.40, 0.40, Color::parse("#a83428").unwrap(), None, Some("cube".into()))
        .unwrap()
        .apply_material(mat_steel)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let asset = Asset::new("cube_mask".into(), vec![SceneNode::Part(box_part)], Some(100), None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let scene = asset.build_scene_mesh();
    let (pbr, _) = bake_pbr_texture_set(&scene, BakeQuality::Draft, 0.003, 0).unwrap();

    let pm = &scene.meshes[0];
    let mut edge_wear_sum = 0.0_f64;
    let mut edge_cnt = 0_usize;
    let mut center_wear_sum = 0.0_f64;
    let mut center_cnt = 0_usize;
    let s = pbr.size as usize;

    for (ti, tri) in pm.triangles.iter().enumerate() {
        if tri.normal.z < 0.9 {
            continue;
        }
        let uvs = pbr.layout.atlas_uvs[0][ti];
        for i in 0..=24 {
            for j in 0..=(24 - i) {
                let a = i as f64 / 24.0;
                let b = j as f64 / 24.0;
                let c = 1.0 - a - b;
                let wp = Vec3::new(
                    tri.v[0].x * a + tri.v[1].x * b + tri.v[2].x * c,
                    tri.v[0].y * a + tri.v[1].y * b + tri.v[2].y * c,
                    tri.v[0].z * a + tri.v[1].z * b + tri.v[2].z * c,
                );
                let u = uvs[0][0] * a + uvs[1][0] * b + uvs[2][0] * c;
                let v = uvs[0][1] * a + uvs[1][1] * b + uvs[2][1] * c;
                let px = ((u * s as f64).floor() as usize).min(s - 1);
                let py = ((v * s as f64).floor() as usize).min(s - 1);
                let ew = pbr.mask_edge_wear[py * s + px] as f64;
                if wp.x.abs() < 0.08 && (wp.y - 0.20).abs() < 0.08 {
                    center_wear_sum += ew;
                    center_cnt += 1;
                } else if (0.20 - wp.x.abs()) < 0.004 || (0.20 - (wp.y - 0.20).abs()) < 0.004 {
                    edge_wear_sum += ew;
                    edge_cnt += 1;
                }
            }
        }
    }
    assert!(edge_cnt > 0 && center_cnt > 0);
    let avg_edge = edge_wear_sum / edge_cnt as f64;
    let avg_center = center_wear_sum / center_cnt as f64;
    assert!(
        avg_edge > avg_center + 0.35,
        "expected convex edge wear ({avg_edge:.3}) >> face center ({avg_center:.3})"
    );

    let mat_stone = mat_base(BaseMaterial::Granite);
    let base_slab = Part::new_box(0.80, 0.12, 0.80, Color::parse("#888888").unwrap(), None, Some("slab".into()))
        .unwrap()
        .apply_material(mat_stone.clone())
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let top_block = Part::new_box(0.30, 0.30, 0.30, Color::parse("#888888").unwrap(), None, Some("block".into()))
        .unwrap()
        .apply_material(mat_stone)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.12, 0.0));
    let stacked = Asset::new(
        "stacked".into(),
        vec![SceneNode::Part(base_slab), SceneNode::Part(top_block)],
        Some(200),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);
    let sc2 = stacked.build_scene_mesh();
    let (pbr2, _) = bake_pbr_texture_set(&sc2, BakeQuality::Draft, 0.003, 0).unwrap();
    let s2 = pbr2.size as usize;

    let mut under_ao = Vec::new();
    let mut open_ao = Vec::new();
    let mut groove_cav = Vec::new();
    let mut open_cav = Vec::new();

    for (ti, tri) in sc2.meshes[0].triangles.iter().enumerate() {
        if tri.normal.y < 0.9 {
            continue;
        }
        let uvs = pbr2.layout.atlas_uvs[0][ti];
        for i in 0..=20 {
            for j in 0..=(20 - i) {
                let a = i as f64 / 20.0;
                let b = j as f64 / 20.0;
                let c = 1.0 - a - b;
                let wp = Vec3::new(
                    tri.v[0].x * a + tri.v[1].x * b + tri.v[2].x * c,
                    tri.v[0].y * a + tri.v[1].y * b + tri.v[2].y * c,
                    tri.v[0].z * a + tri.v[1].z * b + tri.v[2].z * c,
                );
                let u = uvs[0][0] * a + uvs[1][0] * b + uvs[2][0] * c;
                let v = uvs[0][1] * a + uvs[1][1] * b + uvs[2][1] * c;
                let px = ((u * s2 as f64).floor() as usize).min(s2 - 1);
                let py = ((v * s2 as f64).floor() as usize).min(s2 - 1);
                let ao = pbr2.mask_ao[py * s2 + px] as f64;
                let cav = pbr2.mask_cavity[py * s2 + px] as f64;
                if wp.x.abs() < 0.10 && wp.z.abs() < 0.10 {
                    under_ao.push(ao);
                    groove_cav.push(cav);
                } else if wp.x.abs() > 0.32 && wp.z.abs() > 0.32 {
                    open_ao.push(ao);
                    open_cav.push(cav);
                }
            }
        }
    }
    let mean = |xs: &[f64]| xs.iter().sum::<f64>() / xs.len().max(1) as f64;
    assert!(!under_ao.is_empty() && !open_ao.is_empty());
    assert!(
        mean(&under_ao) < mean(&open_ao) - 0.30,
        "AO under resting block ({:.3}) should be much darker than exposed corner ({:.3})",
        mean(&under_ao),
        mean(&open_ao)
    );
    assert!(
        mean(&groove_cav) > mean(&open_cav) + 0.25,
        "cavity in occluded groove ({:.3}) should exceed exposed corner ({:.3})",
        mean(&groove_cav),
        mean(&open_cav)
    );
}

#[test]
fn tiled_kit_piece_has_no_wear_stripe_at_tile_seam() {
    let mat = MaterialSpec::new(
        BaseMaterial::Steel,
        None,
        Some(CoatingKind::Paint),
        Some(Color::parse("#9c342b").unwrap()),
        0.55,
        0.0,
        1.0,
        0,
    )
    .unwrap();
    let slab = Part::new_box(1.0, 0.8, 0.2, Color::parse("#9c342b").unwrap(), None, Some("panel".into()))
        .unwrap()
        .apply_material(mat)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let asset = Asset::new("tiled_panel".into(), vec![SceneNode::Part(slab)], Some(100), None)
        .unwrap()
        .with_tile(Some(1.0), vec![])
        .unwrap()
        .with_style(StyleKind::Realistic);
    let scene = asset.build_scene_mesh();
    let (pbr, _) = bake_pbr_texture_set(&scene, BakeQuality::Draft, 0.003, 0).unwrap();
    let s = pbr.size as usize;

    let mut seam_ew = Vec::new();
    let mut top_edge_ew = Vec::new();
    for (ti, tri) in scene.meshes[0].triangles.iter().enumerate() {
        if tri.normal.z < 0.9 {
            continue;
        }
        let uvs = pbr.layout.atlas_uvs[0][ti];
        for i in 0..=24 {
            for j in 0..=(24 - i) {
                let a = i as f64 / 24.0;
                let b = j as f64 / 24.0;
                let c = 1.0 - a - b;
                let wp = Vec3::new(
                    tri.v[0].x * a + tri.v[1].x * b + tri.v[2].x * c,
                    tri.v[0].y * a + tri.v[1].y * b + tri.v[2].y * c,
                    tri.v[0].z * a + tri.v[1].z * b + tri.v[2].z * c,
                );
                let u = uvs[0][0] * a + uvs[1][0] * b + uvs[2][0] * c;
                let v = uvs[0][1] * a + uvs[1][1] * b + uvs[2][1] * c;
                let px = ((u * s as f64).floor() as usize).min(s - 1);
                let py = ((v * s as f64).floor() as usize).min(s - 1);
                let ew = pbr.mask_edge_wear[py * s + px] as f64;
                if (wp.y - 0.40).abs() < 0.15 && (0.50 - wp.x.abs()) < 0.004 {
                    seam_ew.push(ew);
                }
                if wp.x.abs() < 0.25 && (0.80 - wp.y).abs() < 0.004 {
                    top_edge_ew.push(ew);
                }
            }
        }
    }
    let mean = |xs: &[f64]| xs.iter().sum::<f64>() / xs.len().max(1) as f64;
    assert!(!seam_ew.is_empty() && !top_edge_ew.is_empty());
    assert!(
        mean(&seam_ew) < 0.05,
        "tiled seam x=±0.5 must NOT get a convex wear stripe (got {:.3})",
        mean(&seam_ew)
    );
    assert!(
        mean(&top_edge_ew) > 0.35,
        "actual top horizontal convex edge should still have edge wear (got {:.3})",
        mean(&top_edge_ew)
    );
}

#[test]
fn composition_paint_wears_at_edges_and_untinted_bases_are_palette_exempt() {
    let masks_edge = TexelMasks {
        ao: 0.95,
        edge_wear: 0.95,
        cavity: 0.0,
        height_m: 0.5,
        asset_height_m: 1.0,
        up_facing: 0.5,
    };
    let mut mat = MaterialSpec::new(
        BaseMaterial::Steel,
        None,
        Some(CoatingKind::Paint),
        Some(Color::parse("#9e2b24").unwrap()),
        0.0,
        0.0,
        1.0,
        3,
    )
    .unwrap();

    let pristine = compose_material_texel(&mat, 0.2, 0.3, [0.1, 0.5, 0.2], false, 2.0, None, masks_edge);
    assert!(pristine.metalness < 0.05, "pristine paint must cover steel");

    mat.wear = 0.75;
    let worn = compose_material_texel(&mat, 0.2, 0.3, [0.1, 0.5, 0.2], false, 2.0, None, masks_edge);
    assert!(
        worn.metalness > 0.70,
        "worn paint at convex edge should expose metallic steel (got {})",
        worn.metalness
    );

    let pal = Palette::new(None, vec![("red".into(), "#9e2b24".into())]).unwrap();
    let brass_part = Part::new_box(0.2, 0.2, 0.2, Color::parse("#cfa84c").unwrap(), None, Some("knob".into()))
        .unwrap()
        .apply_material(mat_base(BaseMaterial::Brass))
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let ok_asset = Asset::new("untinted_ok".into(), vec![SceneNode::Part(brass_part)], Some(100), Some(pal.clone()))
        .unwrap()
        .with_style(StyleKind::Realistic);
    let chk_ok = run_checks(&ok_asset, &ok_asset.build_scene_mesh(), None);
    assert!(
        !chk_ok.warnings.iter().any(|w| w.code == "off_palette"),
        "untinted brass base must be exempt from off_palette: {:?}",
        chk_ok.warnings
    );

    let tinted_oak = MaterialSpec::new(
        BaseMaterial::Oak,
        Some(Color::parse("#2255cc").unwrap()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
    )
    .unwrap();
    let bad_part = Part::new_box(0.2, 0.2, 0.2, Color::parse("#2255cc").unwrap(), None, Some("bad".into()))
        .unwrap()
        .apply_material(tinted_oak)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let bad_asset = Asset::new("tinted_bad".into(), vec![SceneNode::Part(bad_part)], Some(100), Some(pal))
        .unwrap()
        .with_style(StyleKind::Realistic);
    let chk_bad = run_checks(&bad_asset, &bad_asset.build_scene_mesh(), None);
    assert!(
        chk_bad.warnings.iter().any(|w| w.code == "off_palette"),
        "explicit off-palette tint must trigger off_palette"
    );
}

#[test]
fn gltf_has_three_textures_shared_orm_and_valid_mikktspace_tangents() {
    let mat_oak = mat_base(BaseMaterial::Oak);
    let p_l = Part::new_box(0.30, 0.40, 0.20, Color::parse("#8b6844").unwrap(), None, Some("left_box".into()))
        .unwrap()
        .apply_material(mat_oak)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.25, 0.0, 0.0));
    let p_r = p_l
        .mirrored(Direction::parse("left").unwrap(), Vec3::ZERO, Some("right_box".into()))
        .unwrap();
    let asset = Asset::new(
        "pbr_glb_test".into(),
        vec![SceneNode::Part(p_l), SceneNode::Part(p_r)],
        Some(200),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);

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
    let glb = out.glb.as_ref().unwrap();
    let (json, bin) = parse_glb_json_and_bin(glb);

    let images = json["images"].as_array().unwrap();
    assert_eq!(images.len(), 3, "expected 3 embedded PBR images");
    assert_eq!(images[0]["mimeType"], "image/jpeg");
    assert_eq!(images[1]["mimeType"], "image/jpeg");
    assert_eq!(images[2]["mimeType"], "image/png");

    let mat0 = &json["materials"][0];
    let bc_tex = mat0["pbrMetallicRoughness"]["baseColorTexture"]["index"].as_u64().unwrap();
    let mr_tex = mat0["pbrMetallicRoughness"]["metallicRoughnessTexture"]["index"].as_u64().unwrap();
    let occ_tex = mat0["occlusionTexture"]["index"].as_u64().unwrap();
    let nrm_tex = mat0["normalTexture"]["index"].as_u64().unwrap();
    assert_eq!(bc_tex, 0);
    assert_eq!(mr_tex, 1);
    assert_eq!(occ_tex, 1, "occlusionTexture must share ORM texture 1");
    assert_eq!(nrm_tex, 2);

    let accessors = json["accessors"].as_array().unwrap();
    let bvs = json["bufferViews"].as_array().unwrap();
    let meshes = json["meshes"].as_array().unwrap();
    assert_eq!(meshes.len(), 2);

    let mut mesh_ws = Vec::new();
    for m in meshes {
        let prim = &m["primitives"][0];
        let t_acc_idx = prim["attributes"]["TANGENT"]
            .as_u64()
            .expect("TANGENT attribute missing") as usize;
        let acc = &accessors[t_acc_idx];
        assert_eq!(acc["type"], "VEC4");
        assert_eq!(acc["componentType"], 5126);
        let count = acc["count"].as_u64().unwrap() as usize;
        let bv = &bvs[acc["bufferView"].as_u64().unwrap() as usize];
        let off = bv["byteOffset"].as_u64().unwrap_or(0) as usize;
        let mut ws = Vec::with_capacity(count);
        for i in 0..count {
            let p = off + i * 16;
            let tx = f32::from_le_bytes(bin[p..p + 4].try_into().unwrap());
            let ty = f32::from_le_bytes(bin[p + 4..p + 8].try_into().unwrap());
            let tz = f32::from_le_bytes(bin[p + 8..p + 12].try_into().unwrap());
            let tw = f32::from_le_bytes(bin[p + 12..p + 16].try_into().unwrap());
            let len = (tx * tx + ty * ty + tz * tz).sqrt();
            assert!((len - 1.0).abs() < 1e-3, "non-unit tangent length {len}");
            assert!((tw.abs() - 1.0).abs() < 1e-4, "tangent w must be ±1, got {tw}");
            ws.push(tw);
        }
        mesh_ws.push(ws);
    }
    assert_eq!(mesh_ws[0].len(), mesh_ws[1].len());
    let flipped = mesh_ws[0]
        .iter()
        .zip(mesh_ws[1].iter())
        .filter(|(&w0, &w1)| (w0 + w1).abs() < 1e-4)
        .count();
    assert!(
        flipped > mesh_ws[0].len() / 2,
        "expected mirrored copy to flip tangent handedness w (flipped {flipped}/{})",
        mesh_ws[0].len()
    );

    // Direct MikkTSpace verification on a known front-facing quad:
    // uv.rs maps Front (+Z): u = +X, v = -Y (glTF V-down).
    // Thus T = (+1, 0, 0), B = (0, -1, 0), and cross(N, T) = (0, +1, 0) => B = cross(N, T) * (-1) => w = -1!
    let quad_part = Part::new_box(1.0, 1.0, 1.0, Color::parse("#888888").unwrap(), None, Some("q".into())).unwrap();
    let qscene = Asset::new("q".into(), vec![SceneNode::Part(quad_part)], None, None)
        .unwrap()
        .build_scene_mesh();
    let qpm = &qscene.meshes[0];
    let raw_uvs: Vec<[[f64; 2]; 3]> = qpm.triangles.iter().map(|t| t.uv).collect();
    let ts = compute_mikktspace_tangents(qpm, &raw_uvs);
    for (ti, tri) in qpm.triangles.iter().enumerate() {
        if tri.normal.z > 0.99 {
            for c in 0..3 {
                let t = ts[ti][c];
                assert!(
                    t[0] > 0.99 && t[1].abs() < 1e-3 && t[2].abs() < 1e-3,
                    "bad front tangent {:?}",
                    t
                );
                let b_vec = tri.normal.cross(Vec3::new(t[0] as f64, t[1] as f64, t[2] as f64)).scale(t[3] as f64);
                assert!(
                    b_vec.y < -0.99,
                    "expected bitangent B = cross(N, T) * w along +v (-Y), got {:?} (w={})",
                    b_vec,
                    t[3]
                );
            }
        }
    }
}

#[test]
fn renderer_metal_vs_dielectric_shadow_aces_monotone_and_determinism() {
    let mut prev = -1.0_f32;
    for i in 0..=200 {
        let x = i as f32 * 0.1;
        let y = aces_filmic_scalar(x);
        assert!(y >= prev, "ACES not monotone at x={x}: {y} < {prev}");
        if x <= 6.5 {
            assert!(y > prev, "ACES not strictly increasing on [0, 6.5] at x={x}: {y} <= {prev}");
        }
        assert!((0.0..=1.0).contains(&y), "ACES out of [0,1] at x={x}: {y}");
        prev = y;
    }

    // 2. Metal vs dielectric spheres differ as expected under the built-in studio IBL:
    //    check both direct shader response at the key-light specular half-vector and full rendered spheres.
    let ibl = StudioIbl::global();
    // Point normal along the half-vector between view (+Z slightly up) and key light (+X,+Y,+Z)
    let v = [0.25_f32, 0.35, 0.9028];
    let n = [0.46_f32, 0.60, 0.6545];
    let metal_px = shade_pbr_pixel([0.82, 0.62, 0.24], 0.16, 1.0, 1.0, n, v, 1.0, ibl);
    let diel_px = shade_pbr_pixel([0.82, 0.62, 0.24], 0.85, 0.0, 1.0, n, v, 1.0, ibl);
    let diff = (metal_px[0] - diel_px[0]).abs()
        + (metal_px[1] - diel_px[1]).abs()
        + (metal_px[2] - diel_px[2]).abs();
    assert!(diff > 0.25, "metal and dielectric should shade distinctly at highlight (diff={diff:.4})");

    // Also render two actual lathe spheres (glossy brass metal vs matte dyed plaster of same colour)
    let sphere_profile: Vec<(f64, f64)> = (0..=12)
        .map(|i| {
            let a = -std::f64::consts::FRAC_PI_2 + std::f64::consts::PI * (i as f64 / 12.0);
            (0.25 * a.cos().max(0.0), 0.25 + 0.25 * a.sin())
        })
        .collect();
    let metal_sphere = Part::new_lathe(
        sphere_profile.clone(),
        20,
        vec![Color::parse("#cfa84c").unwrap()],
        None,
        Some("metal_sphere".into()),
    )
    .unwrap()
    .apply_material(mat_base(BaseMaterial::Brass))
    .smooth(40.0)
    .unwrap();
    let diel_mat = MaterialSpec::new(
        BaseMaterial::Plaster,
        Some(Color::parse("#cfa84c").unwrap()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
    )
    .unwrap();
    let diel_sphere = Part::new_lathe(
        sphere_profile,
        20,
        vec![Color::parse("#cfa84c").unwrap()],
        None,
        Some("diel_sphere".into()),
    )
    .unwrap()
    .apply_material(diel_mat)
    .smooth(40.0)
    .unwrap();
    let a_m = Asset::new("ms".into(), vec![SceneNode::Part(metal_sphere)], Some(1000), None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let a_d = Asset::new("ds".into(), vec![SceneNode::Part(diel_sphere)], Some(1000), None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let sm = a_m.build_scene_mesh();
    let sd = a_d.build_scene_mesh();
    let (pm, _) = bake_pbr_texture_set(&sm, BakeQuality::Draft, 0.003, 0).unwrap();
    let (pd, _) = bake_pbr_texture_set(&sd, BakeQuality::Draft, 0.003, 0).unwrap();
    let fm = SceneFrame::from_scenes(&sm, None, 30.0, 1.12);
    let im = render_pbr_view(
        &sm,
        &pm,
        fm,
        PbrCameraKind::Perspective { azimuth_deg: 35.0, elevation_deg: 30.0 },
        128,
        128,
        1,
        PbrChannel::Shaded,
        None,
        &[0.0],
        false,
        None,
    );
    let id = render_pbr_view(
        &sd,
        &pd,
        fm,
        PbrCameraKind::Perspective { azimuth_deg: 35.0, elevation_deg: 30.0 },
        128,
        128,
        1,
        PbrChannel::Shaded,
        None,
        &[0.0],
        false,
        None,
    );
    let mut max_m = 0_u8;
    let mut max_d = 0_u8;
    let mut mean_abs_diff = 0.0_f64;
    for (pmx, pdx) in im.rgb.chunks_exact(3).zip(id.rgb.chunks_exact(3)) {
        max_m = max_m.max(pmx[0]);
        max_d = max_d.max(pdx[0]);
        mean_abs_diff += (pmx[0] as f64 - pdx[0] as f64).abs();
    }
    mean_abs_diff /= (128 * 128) as f64;
    assert!(
        max_m > max_d + 8 && mean_abs_diff > 2.0,
        "metal sphere (max={max_m}) and dielectric sphere (max={max_d}) should differ clearly (mean_diff={mean_abs_diff:.2})"
    );

    let box_p = Part::new_box(0.50, 0.60, 0.50, Color::parse("#887766").unwrap(), None, Some("b".into()))
        .unwrap()
        .apply_material(mat_base(BaseMaterial::Sandstone))
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let asset = Asset::new("shadow_box".into(), vec![SceneNode::Part(box_p)], Some(100), None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let scene = asset.build_scene_mesh();
    let (pbr, _) = bake_pbr_texture_set(&scene, BakeQuality::Draft, 0.003, 0).unwrap();
    let frame = SceneFrame::from_scenes(&scene, None, 30.0, 1.12);
    let top = render_pbr_view(
        &scene,
        &pbr,
        frame,
        PbrCameraKind::OrthoTop,
        256,
        256,
        1,
        PbrChannel::Shaded,
        None,
        &[0.0],
        true,
        None,
    );
    let mut bg_corner = Vec::new();
    let mut shadowed_min = 255_u8;
    for y in 4..252 {
        for x in 4..252 {
            if (x as i32 - 128).abs() < 55 && (y as i32 - 128).abs() < 55 {
                continue;
            }
            let p = (y * 256 + x) * 3;
            let r = top.rgb[p];
            let g = top.rgb[p + 1];
            let b = top.rgb[p + 2];
            if (r as i32 - g as i32).abs() <= 2 && (g as i32 - b as i32).abs() <= 2 {
                if x > 200 && y > 200 {
                    bg_corner.push(r);
                }
                if r < shadowed_min {
                    shadowed_min = r;
                }
            }
        }
    }
    let avg_bg = bg_corner.iter().map(|&v| v as f64).sum::<f64>() / bg_corner.len().max(1) as f64;
    assert!(
        (shadowed_min as f64) < avg_bg - 20.0,
        "expected visible cast shadow on ground (min={shadowed_min}, bg={avg_bg:.1})"
    );

    let flat_asset = Asset::new(
        "flat_compat".into(),
        vec![SceneNode::Part(
            Part::new_box(0.4, 0.5, 0.3, Color::parse("#778899").unwrap(), None, Some("p".into()))
                .unwrap()
                .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO),
        )],
        Some(100),
        None,
    )
    .unwrap();
    let legacy = build_asset(&flat_asset, RenderMode::Sheet).unwrap();
    let via_opts = build_asset_with_options(
        &flat_asset,
        None,
        RenderMode::Sheet,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Flat),
            quality: BakeQuality::Standard,
            build_seed: 0,
        },
    )
    .unwrap();
    assert_eq!(legacy.glb, via_opts.glb);
    assert_eq!(legacy.png, via_opts.png);
    assert_eq!(legacy.sheet_png, via_opts.sheet_png);

    let r1 = build_asset_with_options(
        &asset,
        None,
        RenderMode::Sheet,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Realistic),
            quality: BakeQuality::Draft,
            build_seed: 0,
        },
    )
    .unwrap();
    let r2 = build_asset_with_options(
        &asset,
        None,
        RenderMode::Sheet,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Realistic),
            quality: BakeQuality::Draft,
            build_seed: 0,
        },
    )
    .unwrap();
    assert_eq!(r1.glb, r2.glb);
    assert_eq!(r1.png, r2.png);
    assert_eq!(r1.sheet_png, r2.sheet_png);
}

#[test]
fn all_four_new_pbr_checks_fire_on_bad_cases() {
    // 1. metal_tint
    let dark_metal = MaterialSpec::new(
        BaseMaterial::Steel,
        Some(Color::parse("#050505").unwrap()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
    )
    .unwrap();
    let p_dark = Part::new_box(0.3, 0.3, 0.3, Color::parse("#050505").unwrap(), None, Some("dark_iron_bar".into()))
        .unwrap()
        .apply_material(dark_metal)
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let a_dark = Asset::new("dark_metal".into(), vec![SceneNode::Part(p_dark)], Some(100), None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let chk = run_checks(&a_dark, &a_dark.build_scene_mesh(), None);
    let mt = chk
        .warnings
        .iter()
        .find(|w| w.code == "metal_tint")
        .expect("expected metal_tint warning");
    assert_eq!(mt.part.as_deref(), Some("dark_iron_bar"));

    // 2. texture_budget
    let p_ok = Part::new_box(0.3, 0.3, 0.3, Color::parse("#8a6a45").unwrap(), None, Some("crate".into()))
        .unwrap()
        .apply_material(mat_base(BaseMaterial::Oak))
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let a_cap = Asset::new("capped".into(), vec![SceneNode::Part(p_ok)], Some(100), None)
        .unwrap()
        .with_style(StyleKind::Realistic)
        .with_texture_budget(Some(512))
        .unwrap();
    let out_cap = build_asset_with_options(
        &a_cap,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Realistic),
            quality: BakeQuality::Standard,
            build_seed: 0,
        },
    )
    .unwrap();
    assert!(
        out_cap.check.warnings.iter().any(|w| w.code == "texture_budget"),
        "expected texture_budget warning: {:?}",
        out_cap.check.warnings
    );

    // 3. uv_stretch: a heavily twisted cylinder shears its analytic cylindrical UVs well past 1.5x
    let p_stretch = Part::new_cylinder(0.20, 0.50, 16, vec![Color::parse("#9e2b24").unwrap()], None, Some("twisted_post".into()))
        .unwrap()
        .twist(200.0, Direction::parse("up").unwrap())
        .unwrap()
        .apply_material(mat_base(BaseMaterial::Steel))
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let a_stretch = Asset::new("stretch_test".into(), vec![SceneNode::Part(p_stretch)], Some(500), None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    let out_stretch = build_asset_with_options(
        &a_stretch,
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
    let uv_w = out_stretch
        .check
        .warnings
        .iter()
        .find(|w| w.code == "uv_stretch")
        .expect("expected uv_stretch warning on twisted post");
    assert_eq!(uv_w.part.as_deref(), Some("twisted_post"));

    // 4. texel_density
    let sc_cap = a_cap.build_scene_mesh();
    let mut chk_td = run_checks(&a_cap, &sc_cap, None);
    let (pbr, _) = bake_pbr_texture_set(&sc_cap, BakeQuality::Draft, 0.003, 0).unwrap();
    let mut pbr_mod = (*pbr).clone();
    pbr_mod.layout.part_metrics = vec![
        PartUvMetrics {
            mesh_idx: 0,
            part_name: "good_a".into(),
            texel_density_ppm: 600.0,
            max_stretch: 1.0,
            world_area_m2: 0.25,
            charts: 1,
        },
        PartUvMetrics {
            mesh_idx: 1,
            part_name: "good_b".into(),
            texel_density_ppm: 610.0,
            max_stretch: 1.0,
            world_area_m2: 0.25,
            charts: 1,
        },
        PartUvMetrics {
            mesh_idx: 2,
            part_name: "blurry_panel".into(),
            texel_density_ppm: 220.0,
            max_stretch: 1.0,
            world_area_m2: 0.25,
            charts: 1,
        },
    ];
    apply_pbr_checks(&mut chk_td, &a_cap, &pbr_mod, 512);
    let td_w = chk_td
        .warnings
        .iter()
        .find(|w| w.code == "texel_density")
        .expect("expected texel_density warning");
    assert_eq!(td_w.part.as_deref(), Some("blurry_panel"));
}

#[test]
fn target_scale_6000_tri_realistic_build_size_and_cache_speed() {
    let mat_oak = mat_base(BaseMaterial::Oak);
    let mat_iron = MaterialSpec::new(
        BaseMaterial::CastIron,
        None,
        Some(CoatingKind::Rust),
        None,
        0.35,
        0.45,
        1.0,
        0,
    )
    .unwrap();
    let mat_brass = mat_base(BaseMaterial::Brass);

    let top = Part::new_box_ex(
        1.40,
        0.08,
        0.70,
        Color::parse("#8a6a45").unwrap(),
        None,
        Some(0.006),
        false,
        None,
        None,
        Some("bench_top".into()),
    )
    .unwrap()
    .apply_material(mat_oak)
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.80, 0.0));

    let leg_fl = Part::new_cylinder(0.04, 0.80, 16, vec![Color::parse("#5c6066").unwrap()], None, Some("leg_fl".into()))
        .unwrap()
        .apply_material(mat_iron)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.60, 0.0, 0.26));
    let leg_fr = leg_fl.mirrored(Direction::parse("left").unwrap(), Vec3::ZERO, Some("leg_fr".into())).unwrap();
    let leg_bl = leg_fl.mirrored(Direction::parse("front").unwrap(), Vec3::ZERO, Some("leg_bl".into())).unwrap();
    let leg_br = leg_fr.mirrored(Direction::parse("front").unwrap(), Vec3::ZERO, Some("leg_br".into())).unwrap();

    let bolt = Part::new_cylinder(0.012, 0.025, 24, vec![Color::parse("#cfa84c").unwrap()], None, Some("bolt".into()))
        .unwrap()
        .apply_material(mat_brass)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.62, 0.88, 0.28));
    let bolts_front = bolt
        .repeat(30, Direction::parse("left").unwrap(), 0.042, Some("bolts_front".into()))
        .unwrap();
    let bolts_back = bolts_front
        .mirrored(Direction::parse("front").unwrap(), Vec3::ZERO, Some("bolts_back".into()))
        .unwrap();

    let asset = Asset::new(
        "heavy_bench".into(),
        vec![
            SceneNode::Part(top),
            SceneNode::Part(leg_fl),
            SceneNode::Part(leg_fr),
            SceneNode::Part(leg_bl),
            SceneNode::Part(leg_br),
            SceneNode::Group(bolts_front),
            SceneNode::Group(bolts_back),
        ],
        Some(8000),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);

    assert!(
        asset.triangles >= 5500,
        "expected ~6,000 triangles, got {}",
        asset.triangles
    );

    let t0 = Instant::now();
    let cold = build_asset_with_options(
        &asset,
        None,
        RenderMode::Sheet,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Realistic),
            quality: BakeQuality::Standard,
            build_seed: 99,
        },
    )
    .unwrap();
    let cold_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let glb_len = cold.glb.as_ref().unwrap().len();
    assert!(
        glb_len < 3 * 1024 * 1024,
        "expected GLB < 3 MB at 1024 px, got {} bytes",
        glb_len
    );
    assert!(cold.bake_ms > 0.0 && cold.render_ms > 0.0);

    let warm = build_asset_with_options(
        &asset,
        None,
        RenderMode::Sheet,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Realistic),
            quality: BakeQuality::Standard,
            build_seed: 99,
        },
    )
    .unwrap();
    assert!(
        warm.bake_ms < cold.bake_ms * 0.25,
        "expected cache hit bake_ms ({:.2}) << cold ({:.2}) (cold total {:.1} ms)",
        warm.bake_ms,
        cold.bake_ms,
        cold_ms
    );
    println!(
        "target_scale 6000-tri: tris={}, glb={} B, cold_total={:.1} ms (bake={:.1}, render={:.1}), warm_bake={:.2} ms",
        asset.triangles, glb_len, cold_ms, cold.bake_ms, cold.render_ms, warm.bake_ms
    );
}

#[test]
fn slice7b_merge_soft_cover_and_cover_shell_in_realistic_pbr() {
    let snow = Color::parse("#eef2f6").unwrap();

    // 1. Soft cover over metallic cast_iron: covered top composes snow colour, becomes rough dielectric
    //    (roughness >= 0.76, metalness < 0.15) while bare side faces remain dark metallic cast_iron!
    let iron_box = Part::new_box(0.50, 0.40, 0.50, Color::parse("#5c6066").unwrap(), None, Some("iron_block".into()))
        .unwrap()
        .apply_material(mat_base(BaseMaterial::CastIron))
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let covered_iron = match part_cover_ex(
        &iron_box,
        snow.clone(),
        Direction::Up,
        35.0,
        1.0,
        0.30,
        0.0,
        0.2,
        true,
        Some(1),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Part(p) => p,
        CoverOutcome::Group(_) => panic!("soft cover with shell=0 should return Part"),
    };

    // 2. Cover shell over oak roof block: shell gets its own atlas chart and snow-like rough dielectric material.
    let oak_slab = Part::new_box(0.60, 0.12, 0.60, Color::parse("#8a6a45").unwrap(), None, Some("oak_roof".into()))
        .unwrap()
        .apply_material(mat_base(BaseMaterial::Oak))
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.85, 0.0, 0.0));
    let shelled_oak = match part_cover_ex(
        &oak_slab,
        snow.clone(),
        Direction::Up,
        35.0,
        1.0,
        0.25,
        0.03,
        0.2,
        true,
        Some(2),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Group(g) => g,
        CoverOutcome::Part(_) => panic!("shell > 0 should return Group"),
    };

    let asset = Asset::new(
        "pbr_cover_merge".into(),
        vec![SceneNode::Part(covered_iron), SceneNode::Group(shelled_oak)],
        Some(2000),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);
    let scene = asset.build_scene_mesh();
    let (pbr, _) = bake_pbr_texture_set(&scene, BakeQuality::Draft, 0.003, 0).unwrap();
    let s = pbr.size as usize;

    // Inspect iron_block (mesh 0): top face (+Y) vs side face (+Z)
    let m_iron = &scene.meshes[0];
    let mut top_luma = Vec::new();
    let mut top_metal = Vec::new();
    let mut top_rough = Vec::new();
    let mut side_luma = Vec::new();
    let mut side_metal = Vec::new();
    for (ti, tri) in m_iron.triangles.iter().enumerate() {
        let uvs = pbr.layout.atlas_uvs[0][ti];
        let u = (uvs[0][0] + uvs[1][0] + uvs[2][0]) / 3.0;
        let v = (uvs[0][1] + uvs[1][1] + uvs[2][1]) / 3.0;
        let px = ((u * s as f64).floor() as usize).min(s - 1);
        let py = ((v * s as f64).floor() as usize).min(s - 1);
        let p = (py * s + px) * 3;
        let luma = (pbr.base_color_rgb[p] as f64 + pbr.base_color_rgb[p + 1] as f64 + pbr.base_color_rgb[p + 2] as f64) / 3.0;
        let rough = pbr.orm_rgb[p + 1] as f64 / 255.0;
        let metal = pbr.orm_rgb[p + 2] as f64 / 255.0;
        if tri.normal.y > 0.9 {
            top_luma.push(luma);
            top_rough.push(rough);
            top_metal.push(metal);
        } else if tri.normal.z > 0.9 {
            side_luma.push(luma);
            side_metal.push(metal);
        }
    }
    let mean = |xs: &[f64]| xs.iter().sum::<f64>() / xs.len().max(1) as f64;
    assert!(!top_luma.is_empty() && !side_luma.is_empty());
    assert!(
        mean(&top_luma) > mean(&side_luma) + 70.0,
        "soft snow top luma ({:.1}) should be much brighter than bare cast_iron side ({:.1})",
        mean(&top_luma),
        mean(&side_luma)
    );
    assert!(
        mean(&top_metal) < 0.25 && mean(&side_metal) > 0.75,
        "soft snow top should become dielectric ({:.2}) while cast_iron side stays metallic ({:.2})",
        mean(&top_metal),
        mean(&side_metal)
    );
    assert!(
        mean(&top_rough) > 0.74,
        "soft snow top should be rough dielectric ({:.2})",
        mean(&top_rough)
    );

    // Inspect oak_roof_cover shell: own atlas chart, bright snow albedo, rough dielectric (metalness ~ 0)
    let shell_mi = scene
        .meshes
        .iter()
        .position(|m| m.name == "oak_roof_cover")
        .expect("oak_roof_cover mesh missing");
    let oak_mi = scene
        .meshes
        .iter()
        .position(|m| m.name == "oak_roof")
        .expect("oak_roof mesh missing");
    assert!(scene.meshes[shell_mi].cover_shell_meta.is_some());
    let shell_charts: std::collections::HashSet<usize> =
        pbr.layout.tri_chart_id[shell_mi].iter().copied().collect();
    let oak_charts: std::collections::HashSet<usize> =
        pbr.layout.tri_chart_id[oak_mi].iter().copied().collect();
    assert!(!shell_charts.is_empty());
    assert!(
        shell_charts.is_disjoint(&oak_charts),
        "cover shell must have its own atlas chart(s), disjoint from base part"
    );

    let mut shell_luma = Vec::new();
    let mut shell_rough = Vec::new();
    let mut shell_metal = Vec::new();
    for (ti, tri) in scene.meshes[shell_mi].triangles.iter().enumerate() {
        if tri.normal.y < 0.5 {
            continue;
        }
        let uvs = pbr.layout.atlas_uvs[shell_mi][ti];
        let u = (uvs[0][0] + uvs[1][0] + uvs[2][0]) / 3.0;
        let v = (uvs[0][1] + uvs[1][1] + uvs[2][1]) / 3.0;
        let px = ((u * s as f64).floor() as usize).min(s - 1);
        let py = ((v * s as f64).floor() as usize).min(s - 1);
        let p = (py * s + px) * 3;
        shell_luma.push((pbr.base_color_rgb[p] as f64 + pbr.base_color_rgb[p + 1] as f64 + pbr.base_color_rgb[p + 2] as f64) / 3.0);
        shell_rough.push(pbr.orm_rgb[p + 1] as f64 / 255.0);
        shell_metal.push(pbr.orm_rgb[p + 2] as f64 / 255.0);
    }
    assert!(!shell_luma.is_empty());
    assert!(mean(&shell_luma) > 190.0, "snow shell should be bright (got {:.1})", mean(&shell_luma));
    assert!(mean(&shell_rough) > 0.78, "snow shell should be rough dielectric (got {:.2})", mean(&shell_rough));
    assert!(mean(&shell_metal) < 0.02, "snow shell should be non-metallic (got {:.3})", mean(&shell_metal));
}

#[test]
fn slice7b_merge_pbr_parts_bones_overlay_and_pbr_lineup_views() {
    // 1. Rigged asset in realistic mode renders bones overlay on the `parts` tile & populates report.rig
    let root_bone = Bone::new("root".into(), Vec3::new(0.0, 0.1, 0.0), Vec3::new(0.0, 0.6, 0.0), None).unwrap();
    let arm_bone = Bone::new("arm".into(), Vec3::new(0.0, 0.6, 0.0), Vec3::new(0.35, 0.7, 0.0), Some("root".into())).unwrap();
    let skel = Skeleton::new("rig".into(), vec![root_bone, arm_bone], None).unwrap();
    let body = Part::new_box(0.24, 0.55, 0.24, Color::parse("#6d5540").unwrap(), None, Some("body".into()))
        .unwrap()
        .apply_material(mat_base(BaseMaterial::Oak))
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .on_bone("root".into())
        .unwrap();
    let arm = Part::new_box(0.32, 0.10, 0.10, Color::parse("#5c6066").unwrap(), None, Some("arm_part".into()))
        .unwrap()
        .apply_material(mat_base(BaseMaterial::CastIron))
        .place(Anchor::parse("right").unwrap(), Vec3::new(0.12, 0.55, 0.0))
        .on_bone("arm".into())
        .unwrap();
    let rigged = Asset::new(
        "pbr_rig".into(),
        vec![SceneNode::Skeleton(skel), SceneNode::Part(body), SceneNode::Part(arm)],
        Some(500),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);

    let out_parts = build_asset_with_options(
        &rigged,
        None,
        RenderMode::Tile(crate::render::TileKind::Parts),
        None,
        BuildOptions {
            style_override: Some(StyleKind::Realistic),
            quality: BakeQuality::Draft,
            build_seed: 0,
        },
    )
    .unwrap();
    assert!(out_parts.check.rig.is_some(), "realistic rigged asset must report rig section");
    let parts_png = out_parts.png.as_ref().expect("parts tile png");
    let dec = png::Decoder::new(parts_png.as_slice());
    let mut reader = dec.read_info().unwrap();
    let mut buf = vec![0_u8; reader.output_buffer_size()];
    reader.next_frame(&mut buf).unwrap();
    // Gold bone shafts (R > 210, G > 170, B < 90) must be visible on the realistic parts tile!
    let gold_px = buf
        .chunks_exact(3)
        .filter(|px| px[0] > 210 && px[1] > 165 && px[2] < 95)
        .count();
    assert!(gold_px > 40, "expected gold bone overlay pixels on realistic parts tile (found {gold_px})");

    // 2. PBR lineup views (front, front left, top) render cleanly and differ across angles
    let sc0 = rigged.build_scene_mesh();
    let items = vec![("seed 0".to_string(), &sc0, 0_i64), ("seed 1".to_string(), &sc0, 1_i64)];
    let lu_f = render_pbr_labeled_lineup_with_view(&items, None, LineupView::Front, BakeQuality::Draft, 0.003).unwrap();
    let lu_fl = render_pbr_labeled_lineup_with_view(&items, None, LineupView::FrontLeft, BakeQuality::Draft, 0.003).unwrap();
    let lu_t = render_pbr_labeled_lineup_with_view(&items, None, LineupView::Top, BakeQuality::Draft, 0.003).unwrap();
    assert_eq!((lu_f.width, lu_f.height), (1024, 556));
    assert_eq!((lu_fl.width, lu_fl.height), (1024, 556));
    assert_eq!((lu_t.width, lu_t.height), (1024, 556));
    assert_ne!(lu_f.rgb, lu_fl.rgb);
    assert_ne!(lu_f.rgb, lu_t.rgb);
    assert_ne!(lu_fl.rgb, lu_t.rgb);
}
