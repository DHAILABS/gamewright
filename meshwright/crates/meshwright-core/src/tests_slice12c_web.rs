//! Slice 12c: the web session's stone-ruin findings (5 December, 20:40).
//!
//! 1. `merge(...)` of `rock(...)` parts with boxes must keep the rocks' surface, unwrap and
//!    materials (it gave white shards, `uv_stretch` 59x and `faceted_curve`).
//! 2. A rock inside a larger asset must not grow a far form the script did not ask for, and any
//!    far form must cover the whole asset.

use crate::bake::bake_pbr_texture_set;
use crate::cover::{part_cover_ex_full, CoverKind, CoverOutcome};
use crate::material::{BaseMaterial, MaterialSpec};
use crate::math::{Anchor, Color, Direction, Palette, Vec3};
use crate::render::RenderMode;
use crate::rock_gen::{build_rock_part, RockKind, RockParams};
use crate::scene::{Asset, Part, SceneMesh, SceneNode};
use crate::stain::part_stain;
use crate::style::{BakeQuality, StyleKind};

fn mat(base: BaseMaterial, tint: &str, seed: i64) -> MaterialSpec {
    MaterialSpec::new(base, Some(Color::parse(tint).unwrap()), None, None, 0.25, 0.15, 1.0, seed)
        .expect("valid material")
}

fn palette() -> Palette {
    Palette::new(
        None,
        vec![
            ("granite".to_string(), "#6e6d6b".to_string()),
            ("dressed".to_string(), "#8a857c".to_string()),
            ("lichen".to_string(), "#828c5a".to_string()),
            ("soil".to_string(), "#5b4c3a".to_string()),
        ],
    )
    .expect("valid palette")
}

/// A lichen-covered, soil-stained boulder centred at `x`.
fn covered_rock(x: f64, seed: i64, name: &str) -> Part {
    let granite = Color::parse("#6e6d6b").unwrap();
    let rock = build_rock_part(
        RockParams {
            width: 0.70,
            height: 0.50,
            depth: Some(0.60),
            seed: Some(seed),
            kind: RockKind::Boulder,
            sink: 0.06,
            budget: 400,
            roundness: Some(0.46),
            facets: Some(4),
            crags: Some(0.5),
            color: Some(granite),
            material: Some(mat(BaseMaterial::Granite, "#6e6d6b", seed)),
            name: Some(name.to_string()),
            far_budget: None,
        },
        seed,
    )
    .unwrap();
    let rock = match part_cover_ex_full(
        &rock,
        Color::parse("#828c5a").unwrap(),
        Direction::Up,
        35.0,
        0.6,
        0.0,
        0.0,
        0.16,
        false,
        CoverKind::Lichen,
        false,
        Some(seed),
        seed,
    )
    .unwrap()
    {
        CoverOutcome::Part(p) => p,
        _ => panic!("expected a part"),
    };
    part_stain(&rock, Color::parse("#5b4c3a").unwrap(), 0.12, 0.7, Some(seed), seed)
        .unwrap()
        .translate(Vec3::new(x, 0.0, 0.0))
}

fn block(x: f64, name: &str) -> Part {
    Part::new_box(0.6, 0.4, 0.45, Color::parse("#8a857c").unwrap(), None, Some(name.to_string()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(x, 0.0, 0.0))
        .apply_material(mat(BaseMaterial::Limestone, "#8a857c", 3))
}

fn realistic(name: &str, nodes: Vec<SceneNode>, far: bool) -> Asset {
    let a = Asset::new(name.to_string(), nodes, Some(4000), Some(palette()))
        .unwrap()
        .with_style(StyleKind::Realistic);
    if far {
        a.with_far_auto(true, Some(200)).unwrap()
    } else {
        a
    }
}

/// Mean baked base colour (0..255) at triangle centroids, over triangles whose centroid x is
/// below (`rock_side`) or above zero, together with the share of near-white samples.
fn side_albedo(scene: &SceneMesh, rock_side: bool) -> ([f64; 3], f64, usize) {
    let (tex, _) = bake_pbr_texture_set(scene, BakeQuality::Draft, 0.003, 0).unwrap();
    let sz = tex.size as usize;
    let mut sum = [0.0_f64; 3];
    let mut white = 0usize;
    let mut n = 0usize;
    for (mi, pm) in scene.meshes.iter().enumerate() {
        for (ti, tri) in pm.triangles.iter().enumerate() {
            let c = tri.v[0].add(tri.v[1]).add(tri.v[2]).scale(1.0 / 3.0);
            if (c.x < 0.0) != rock_side || c.y < 0.0 {
                continue;
            }
            let uv = tex.layout.atlas_uvs[mi][ti];
            let u = (uv[0][0] + uv[1][0] + uv[2][0]) / 3.0;
            let v = (uv[0][1] + uv[1][1] + uv[2][1]) / 3.0;
            let px = ((u * sz as f64).floor() as usize).min(sz - 1);
            let py = ((v * sz as f64).floor() as usize).min(sz - 1);
            let i = (py * sz + px) * 3;
            let rgb = [
                tex.base_color_rgb[i] as f64,
                tex.base_color_rgb[i + 1] as f64,
                tex.base_color_rgb[i + 2] as f64,
            ];
            if rgb.iter().all(|&ch| ch > 225.0) {
                white += 1;
            }
            for k in 0..3 {
                sum[k] += rgb[k];
            }
            n += 1;
        }
    }
    let nf = n.max(1) as f64;
    ([sum[0] / nf, sum[1] / nf, sum[2] / nf], white as f64 / nf, n)
}

#[test]
fn merged_rocks_keep_surface_unwrap_covers_and_materials() {
    let rock = covered_rock(-0.6, 1, "rock");
    let wall = block(0.6, "wall");
    let merged = Part::merge(
        "ruin".to_string(),
        vec![SceneNode::Part(rock.clone()), SceneNode::Part(wall.clone())],
    )
    .unwrap();
    assert!(merged.needs_general_unwrap, "a merge with a rock must keep the general unwrap");
    assert!(merged.bake_source.is_some(), "a merge with a rock must keep its high-detail bake source");

    // Builds clean: no stretched rock charts, no faceted-curve warning on the low rock.
    let merged_asset = realistic("ruin", vec![SceneNode::Part(merged)], false);
    let art = crate::build_asset_with_options(
        &merged_asset,
        None,
        RenderMode::None,
        None,
        crate::BuildOptions {
            quality: BakeQuality::Draft,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(art.check.ok, "{:?}", art.check.errors);
    for w in &art.check.warnings {
        assert!(
            !matches!(w.code.as_str(), "uv_stretch" | "faceted_curve" | "low_texel_density"),
            "merged rock must build as cleanly as a separate rock: {w:?}"
        );
    }

    // Same look as the separate parts: rock keeps lichen and stone, wall gets no lichen.
    let sep_asset = realistic(
        "ruin",
        vec![SceneNode::Part(rock), SceneNode::Part(wall)],
        false,
    );
    let (sep, _) = sep_asset.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
    let (mer, _) = merged_asset.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
    assert_eq!(mer.meshes.len(), 1);
    let (sep_rock, _, n_sr) = side_albedo(&sep, true);
    let (mer_rock, mer_white, n_mr) = side_albedo(&mer, true);
    let (sep_wall, _, _) = side_albedo(&sep, false);
    let (mer_wall, _, _) = side_albedo(&mer, false);
    assert!(n_sr > 50 && n_mr > 50);
    assert!(mer_white < 0.01, "merged rock renders white shards ({:.1}% near-white)", mer_white * 100.0);
    let d = |a: [f64; 3], b: [f64; 3]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
    assert!(
        d(sep_rock, mer_rock) < 8.0,
        "merged rock colour {mer_rock:?} must match the separate rock {sep_rock:?}"
    );
    assert!(
        d(sep_wall, mer_wall) < 8.0,
        "merged wall colour {mer_wall:?} must match the separate wall {sep_wall:?} (no borrowed lichen or stain)"
    );
    // The rock's lichen and stain are still evaluated on its own triangles, and only there.
    let pm = &mer.meshes[0];
    for (ti, tri) in pm.triangles.iter().enumerate() {
        let c = tri.v[0].add(tri.v[1]).add(tri.v[2]).scale(1.0 / 3.0);
        let (covers, stains) = pm.covers_at(ti);
        if c.x < 0.0 {
            assert!(covers.iter().any(|op| op.kind == CoverKind::Lichen) && stains.len() == 1);
        } else {
            assert!(covers.is_empty() && stains.is_empty(), "wall triangle {ti} took the rock's covers");
        }
    }
}

/// Round 2 (after merging slice 20): blobs and subdivided cages merged with a box keep their
/// unwrap, smooth surface and covers, each on its own triangles.
#[test]
fn merged_blob_and_cage_keep_surface_and_covers() {
    use crate::blob::{build_blob_part, BlobParams, BlobShape};
    use crate::subdiv::build_box_cage;

    let moss = Color::parse("#4b6238").unwrap();
    let blob = build_blob_part(
        BlobParams {
            shapes: vec![BlobShape::sphere(0.25, None, None).unwrap()],
            minus: Vec::new(),
            intersect: Vec::new(),
            blend: 0.0,
            minus_blend: None,
            intersect_blend: None,
            detail: Some(0.02),
            budget: Some(600),
            noise: Vec::new(),
            color: Color::parse("#6e6d6b").unwrap(),
            material: Some(mat(BaseMaterial::Granite, "#6e6d6b", 4)),
            smooth: true,
            crease: 45.0,
            seed: Some(4),
            name: Some("blob".to_string()),
        },
        4,
    )
    .unwrap()
    .translate(Vec3::new(-0.6, 0.25, 0.0));
    let blob = match part_cover_ex_full(
        &blob, moss.clone(), Direction::Up, 40.0, 0.6, 0.0, 0.0, 0.16, false, CoverKind::Moss,
        false, Some(4), 4,
    )
    .unwrap()
    {
        CoverOutcome::Part(p) => p,
        _ => panic!("expected a part"),
    };
    let cage = build_box_cage(
        0.30,
        0.20,
        0.30,
        (2, 2, 2),
        None,
        Color::parse("#8a857c").unwrap(),
        None,
        Some("cage".into()),
    )
    .unwrap()
    .subdivide_smooth(2, &[], 45.0)
    .unwrap()
    .apply_material(mat(BaseMaterial::Limestone, "#8a857c", 5))
    .translate(Vec3::new(0.0, 0.1, 0.6));
    let wall = block(0.6, "wall");

    let merged = Part::merge(
        "garden".to_string(),
        vec![
            SceneNode::Part(blob.clone()),
            SceneNode::Part(cage.clone()),
            SceneNode::Part(wall.clone()),
        ],
    )
    .unwrap();
    assert!(merged.needs_general_unwrap, "a merge with a blob must keep the general unwrap");
    assert!(
        merged.baked_meta.as_ref().and_then(|m| m.cover_sets.as_ref()).is_some(),
        "the blob's moss must stay per triangle"
    );

    let asset = realistic("garden", vec![SceneNode::Part(merged)], false);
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
    assert!(art.check.ok, "{:?}", art.check.errors);
    let sep = realistic(
        "garden",
        vec![SceneNode::Part(blob), SceneNode::Part(cage), SceneNode::Part(wall)],
        false,
    );
    let sep_art = crate::build_asset_with_options(
        &sep,
        None,
        RenderMode::None,
        None,
        crate::BuildOptions {
            quality: BakeQuality::Draft,
            ..Default::default()
        },
    )
    .unwrap();
    let codes = |a: &crate::BuildArtifacts| -> Vec<String> {
        let mut v: Vec<String> = a
            .check
            .warnings
            .iter()
            .map(|w| w.code.clone())
            .filter(|c| matches!(c.as_str(), "uv_stretch" | "faceted_curve" | "low_texel_density"))
            .collect();
        v.sort();
        v.dedup();
        v
    };
    assert_eq!(
        codes(&art),
        codes(&sep_art),
        "merging must not add surface warnings the separate parts do not have"
    );

    let (scene, _) = asset.build_scene_mesh_for_style(StyleKind::Realistic).unwrap();
    let pm = &scene.meshes[0];
    let mut blob_with_moss = 0usize;
    for (ti, tri) in pm.triangles.iter().enumerate() {
        let c = tri.v[0].add(tri.v[1]).add(tri.v[2]).scale(1.0 / 3.0);
        let (covers, _) = pm.covers_at(ti);
        let is_blob = c.x < -0.2;
        if is_blob {
            assert!(covers.iter().any(|op| op.kind == CoverKind::Moss));
            blob_with_moss += 1;
        } else {
            assert!(covers.is_empty(), "cage or wall triangle {ti} took the blob's moss");
        }
    }
    assert!(blob_with_moss > 50);
    let (_, white, n) = side_albedo(&scene, true);
    assert!(n > 50 && white < 0.01, "merged blob renders white ({:.1}%)", white * 100.0);
}

#[test]
fn merged_rock_covers_stay_on_rock_triangles_in_flat_style() {
    let rock = covered_rock(-0.6, 2, "rock");
    let wall = block(0.6, "wall");
    let merged = Part::merge(
        "ruin".to_string(),
        vec![SceneNode::Part(rock), SceneNode::Part(wall)],
    )
    .unwrap();
    let asset = Asset::new("ruin".to_string(), vec![SceneNode::Part(merged)], Some(4000), Some(palette()))
        .unwrap();
    let (scene, _) = asset.build_scene_mesh_for_style(StyleKind::Flat).unwrap();
    let pm = &scene.meshes[0];
    let mut rock_coloured = 0usize;
    let mut wall_coloured = 0usize;
    for tri in &pm.triangles {
        let c = tri.v[0].add(tri.v[1]).add(tri.v[2]).scale(1.0 / 3.0);
        if tri.vertex_colors.is_some() {
            if c.x < 0.0 {
                rock_coloured += 1;
            } else {
                wall_coloured += 1;
            }
        }
    }
    assert!(rock_coloured > 10, "the rock's lichen must survive the merge in flat style");
    assert_eq!(wall_coloured, 0, "the wall must not take the rock's lichen");
}

#[test]
fn rock_in_larger_asset_adds_no_far_form_and_far_form_covers_everything() {
    let rock = covered_rock(-0.6, 3, "rock");
    let wall = block(0.6, "wall");

    // A rock alone, or a merge of rocks alone, still asks for its far form.
    let alone = realistic("boulder", vec![SceneNode::Part(rock.clone())], false);
    assert!(alone.far_auto, "a rock-only asset keeps its default far form");
    let pile = Part::merge(
        "pile".to_string(),
        vec![
            SceneNode::Part(rock.clone()),
            SceneNode::Part(covered_rock(0.6, 4, "rock_b")),
        ],
    )
    .unwrap();
    assert!(pile.auto_far_budget.is_some());
    assert!(realistic("pile", vec![SceneNode::Part(pile)], false).far_auto);

    // A rock inside a larger asset adds nothing the script did not ask for.
    let mixed = realistic(
        "ruin",
        vec![SceneNode::Part(rock.clone()), SceneNode::Part(wall.clone())],
        false,
    );
    assert!(!mixed.far_auto, "a rock part must not give the whole asset a far form");
    let art = crate::build_asset_with_options(
        &mixed,
        None,
        RenderMode::None,
        None,
        crate::BuildOptions {
            quality: BakeQuality::Draft,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(art.far_glb.is_none());
    assert!(!art.check.warnings.iter().any(|w| w.code.starts_with("far_")));

    // Asked for explicitly, the far form covers rock and wall alike.
    let asked = realistic(
        "ruin",
        vec![SceneNode::Part(rock), SceneNode::Part(wall)],
        true,
    );
    let art = crate::build_asset_with_options(
        &asked,
        None,
        RenderMode::None,
        None,
        crate::BuildOptions {
            quality: BakeQuality::Draft,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(art.far_glb.is_some());
    for w in &art.check.warnings {
        assert!(
            !matches!(w.code.as_str(), "far_outline" | "far_colour"),
            "explicit far form must cover the whole asset: {w:?}"
        );
    }
}
