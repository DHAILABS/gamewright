//! Slice 73: tiling materials for large painted and realistic models.

use std::sync::Arc;

use crate::bake::encode_rgb8_png;
use crate::building::{build_boards_group, build_roof_group, BoardRun, RoofKind};
use crate::image::{ImageData, ImageKind, ImageSpec, ImageTileMode};
use crate::material::{BaseMaterial, MaterialSpec};
use crate::math::{Aabb, Anchor, Color, Direction, Vec3};
use crate::render::RenderMode;
use crate::scene::{Asset, Group, Part, SceneNode};
use crate::style::{BakeQuality, StyleKind};
use crate::texels::LargeSet;
use crate::tiled::{bake_tiled_texture_set, MaterialMode};
use crate::{build_asset_with_options, BuildOptions};

fn parse_glb_json(glb: &[u8]) -> serde_json::Value {
    assert!(glb.len() >= 20, "GLB too small");
    assert_eq!(&glb[0..4], b"glTF", "bad GLB magic");
    let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    assert_eq!(&glb[16..20], b"JSON", "missing JSON chunk");
    let json_bytes = &glb[20..20 + json_len];
    serde_json::from_slice(json_bytes).expect("valid glTF JSON")
}

fn mat_basic(base: BaseMaterial, hex: &str) -> MaterialSpec {
    MaterialSpec::new(
        base,
        Some(Color::parse(hex).unwrap()),
        None,
        None,
        0.15,
        0.15,
        1.0,
        0,
    )
    .unwrap()
}

fn apply_material_to_group(g: &mut Group, mat: &MaterialSpec) {
    for ch in &mut g.children {
        match ch {
            SceneNode::Part(p) => {
                p.material = Some(mat.clone());
            }
            SceneNode::Group(sg) => apply_material_to_group(sg, mat),
            _ => {}
        }
    }
}

fn hall_16x8(style: StyleKind, materials: MaterialMode, density: Option<f64>) -> Asset {
    let oak = mat_basic(BaseMaterial::Oak, "#7a5534");
    let stone = mat_basic(BaseMaterial::Granite, "#8a867e");
    let daub = mat_basic(BaseMaterial::Plaster, "#cbbda3");
    let shingle = mat_basic(BaseMaterial::WeatheredWood, "#543d2c");
    let iron = mat_basic(BaseMaterial::CastIron, "#3d3f44");

    let mut nodes: Vec<SceneNode> = Vec::new();

    // Stone plinth 16 x 8 m
    let mut plinth = Part::new_box(
        16.0,
        0.5,
        8.0,
        Color::parse("#8a867e").unwrap(),
        None,
        Some("plinth".into()),
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.0, 0.0));
    plinth.material = Some(stone);
    nodes.push(SceneNode::Part(plinth));

    // Four plaster walls (front, back, left, right) on top of plinth (y = 0.5..4.1)
    let make_wall = |a: Vec3, b: Vec3, nm: &str| {
        let mut p = Part::new_wall(
            a,
            b,
            3.6,
            0.30,
            Color::parse("#cbbda3").unwrap(),
            Vec::new(),
            Some(nm.into()),
        )
        .unwrap();
        p.material = Some(daub.clone());
        p
    };
    nodes.push(SceneNode::Part(make_wall(
        Vec3::new(-7.8, 0.5, 3.8),
        Vec3::new(7.8, 0.5, 3.8),
        "wall_front",
    )));
    nodes.push(SceneNode::Part(make_wall(
        Vec3::new(-7.8, 0.5, -3.8),
        Vec3::new(7.8, 0.5, -3.8),
        "wall_back",
    )));
    nodes.push(SceneNode::Part(make_wall(
        Vec3::new(-7.8, 0.5, -3.65),
        Vec3::new(-7.8, 0.5, 3.65),
        "wall_left",
    )));
    nodes.push(SceneNode::Part(make_wall(
        Vec3::new(7.8, 0.5, -3.65),
        Vec3::new(7.8, 0.5, 3.65),
        "wall_right",
    )));

    // Cladding boards along the front facade (oak)
    let mut cladding = build_boards_group(
        Vec3::new(-7.8, 0.5, 3.96),
        Vec3::new(7.8, 0.5, 3.96),
        3.6,
        0.04,
        0.32,
        vec![Color::parse("#7a5534").unwrap()],
        BoardRun::Up,
        0.008,
        &[],
        0.004,
        0.0,
        42,
        "front_boards".into(),
    )
    .unwrap();
    apply_material_to_group(&mut cladding, &oak);
    nodes.push(SceneNode::Group(cladding));

    // Corner posts and eave beam
    for (idx, &(px, pz)) in [
        (-7.9, 3.9),
        (0.0, 3.9),
        (7.9, 3.9),
        (-7.9, -3.9),
        (0.0, -3.9),
        (7.9, -3.9),
    ]
    .iter()
    .enumerate()
    {
        let mut post = Part::new_box(
            0.28,
            3.7,
            0.28,
            Color::parse("#7a5534").unwrap(),
            None,
            Some(format!("post_{idx}")),
        )
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(px, 0.5, pz));
        post.material = Some(oak.clone());
        nodes.push(SceneNode::Part(post));
    }
    let mut beam = Part::new_box(
        16.2,
        0.26,
        0.28,
        Color::parse("#7a5534").unwrap(),
        None,
        Some("eave_beam".into()),
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 4.0, 3.9));
    beam.material = Some(oak);
    nodes.push(SceneNode::Part(beam));

    // Iron bracket on beam
    let mut bracket = Part::new_box(
        0.30,
        0.30,
        0.32,
        Color::parse("#3d3f44").unwrap(),
        None,
        Some("iron_bracket".into()),
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 3.98, 3.9));
    bracket.material = Some(iron);
    nodes.push(SceneNode::Part(bracket));

    // Gable roof 16 x 8 m with shingle courses sitting on wall top y = 4.1
    let roof_base = Aabb {
        min: Vec3::new(-8.0, 0.5, -4.0),
        max: Vec3::new(8.0, 4.1, 4.0),
    };
    let mut roof = build_roof_group(
        roof_base,
        35.0,
        0.18,
        Color::parse("#543d2c").unwrap(),
        0.45,
        Some(0.45),
        Direction::Right,
        RoofKind::Gable,
        Direction::Front,
        8,
        Some(vec![Color::parse("#543d2c").unwrap()]),
        0.008,
        Some(Color::parse("#cbbda3").unwrap()),
        99,
        "hall_roof".into(),
    )
    .unwrap();
    apply_material_to_group(&mut roof, &shingle);
    nodes.push(SceneNode::Group(roof));

    let mut large = LargeSet::default();
    large.texel_density = density;

    Asset::new("great_hall".into(), nodes, None, None)
        .unwrap()
        .with_style(style)
        .with_large_set(large)
        .with_materials(materials)
}

#[test]
fn tiled_hall_painted_density_samplers_and_cap() {
    let asset = hall_16x8(StyleKind::Painted, MaterialMode::Tiled, Some(512.0));
    let art = build_asset_with_options(
        &asset,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            quality: BakeQuality::Standard,
            ..BuildOptions::default()
        },
    )
    .expect("build tiled hall");

    assert!(art.check.ok, "errors: {:?}", art.check.errors);
    let report = art.check.tiled.as_ref().expect("report.tiled present");
    assert_eq!(report.mode, "tiled");
    assert!(
        report.tiles.len() >= 4,
        "expected one tile set per material (oak, stone, daub, shingle, iron), got {}",
        report.tiles.len()
    );

    // Every tile dimension capped at <= 2048 px
    for t in &report.tiles {
        assert!(t.pixels[0] <= 2048 && t.pixels[1] <= 2048, "tile exceeded 2048: {t:?}");
        assert!(t.bytes > 0);
    }

    // Walls and roof parts within 10% of 512 px/m
    for part in &art.check.parts {
        if part.name.starts_with("wall_")
            || part.path.contains("hall_roof")
            || part.path.contains("front_boards")
        {
            let ppm = part.px_per_m.expect("px_per_m reported");
            let rel = (ppm - 512.0).abs() / 512.0;
            assert!(
                rel <= 0.10,
                "part '{}' ({}) has px_per_m={ppm:.1}, outside 10% of 512",
                part.name,
                part.path
            );
        }
    }

    // Verify GLB repeat samplers & mipmaps
    let glb = art.glb.as_ref().expect("GLB bytes");
    let json = parse_glb_json(glb);
    let samplers = json["samplers"].as_array().expect("samplers");
    let has_repeat = samplers.iter().any(|s| {
        s["wrapS"].as_u64() == Some(10497)
            && s["wrapT"].as_u64() == Some(10497)
            && s["minFilter"].as_u64() == Some(9987)
    });
    assert!(
        has_repeat,
        "missing WRAP_REPEAT + mipmap sampler in GLB: {samplers:?}"
    );

    let textures = json["textures"].as_array().expect("textures");
    assert!(
        textures.len() >= report.tiles.len() * 2 + 2,
        "expected base + normal per tile plus overlay & occlusion"
    );
    let mats = json["materials"].as_array().expect("materials");
    for m in mats {
        let bc_ti = m["pbrMetallicRoughness"]["baseColorTexture"]["index"]
            .as_u64()
            .expect("baseColorTexture") as usize;
        let bc_si = textures[bc_ti]["sampler"].as_u64().unwrap() as usize;
        assert_eq!(samplers[bc_si]["wrapS"].as_u64(), Some(10497), "base tile must repeat");
        assert_eq!(samplers[bc_si]["wrapT"].as_u64(), Some(10497), "base tile must repeat");

        let nrm_ti = m["normalTexture"]["index"].as_u64().expect("normalTexture") as usize;
        let nrm_si = textures[nrm_ti]["sampler"].as_u64().unwrap() as usize;
        assert_eq!(samplers[nrm_si]["wrapS"].as_u64(), Some(10497), "normal tile must repeat");
        assert_eq!(samplers[nrm_si]["wrapT"].as_u64(), Some(10497), "normal tile must repeat");

        // Overlay occlusionTexture on TEXCOORD_1 with CLAMP_TO_EDGE
        assert_eq!(m["occlusionTexture"]["texCoord"].as_u64(), Some(1));
        let occ_ti = m["occlusionTexture"]["index"].as_u64().unwrap() as usize;
        let occ_si = textures[occ_ti]["sampler"].as_u64().unwrap() as usize;
        assert_eq!(samplers[occ_si]["wrapS"].as_u64(), Some(33071), "occlusion must clamp");
        assert_eq!(samplers[occ_si]["wrapT"].as_u64(), Some(33071), "occlusion must clamp");

        // extras.meshwright.overlay metadata
        let ov_ex = &m["extras"]["meshwright"]["overlay"];
        assert_eq!(ov_ex["texCoord"].as_u64(), Some(1));
        assert_eq!(ov_ex["blend"].as_str(), Some("multiply_2x"));
        let ov_ti = ov_ex["texture"].as_u64().unwrap() as usize;
        let ov_si = textures[ov_ti]["sampler"].as_u64().unwrap() as usize;
        assert_eq!(samplers[ov_si]["wrapS"].as_u64(), Some(33071), "overlay must clamp");
    }

    // Every mesh primitive carries both TEXCOORD_0 and TEXCOORD_1
    for mesh in json["meshes"].as_array().unwrap() {
        for prim in mesh["primitives"].as_array().unwrap() {
            assert!(prim["attributes"]["TEXCOORD_0"].is_u64(), "missing TEXCOORD_0");
            assert!(prim["attributes"]["TEXCOORD_1"].is_u64(), "missing TEXCOORD_1");
        }
    }

    // Overlay report density around 16-32 px/m on the 16x8m hall
    let ov_rep = report.overlay.as_ref().expect("overlay report present");
    assert!(ov_rep.size <= 1024 && ov_rep.size >= 128);
    assert!(
        ov_rep.px_per_m >= 12.0 && ov_rep.px_per_m <= 48.0,
        "expected low-res overlay (~16-32 px/m), got {:.1}",
        ov_rep.px_per_m
    );
    assert!(!ov_rep.lit);
}

#[test]
fn tiled_overlay_lit_has_no_baked_sun() {
    let stone = mat_basic(BaseMaterial::Granite, "#8a867e");
    let mut pillar = Part::new_box(
        2.0,
        2.0,
        2.0,
        Color::parse("#8a867e").unwrap(),
        None,
        Some("pillar".into()),
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.0, 0.0));
    pillar.material = Some(stone);

    let mut large = LargeSet::default();
    large.texel_density = Some(256.0);

    let unlit_asset = Asset::new("cube_unlit".into(), vec![SceneNode::Part(pillar.clone())], None, None)
        .unwrap()
        .with_style(StyleKind::Painted)
        .with_large_set(large.clone())
        .with_materials(MaterialMode::Tiled);

    let mut lit_cfg = crate::painted::PaintedConfig::default();
    lit_cfg.lit = true;
    let lit_asset = Asset::new("cube_lit".into(), vec![SceneNode::Part(pillar)], None, None)
        .unwrap()
        .with_style(StyleKind::Painted)
        .with_painted(lit_cfg)
        .with_large_set(large)
        .with_materials(MaterialMode::Tiled);

    let sample_face_luma = |asset: &Asset, face_dir: Vec3| -> f64 {
        let scene = asset.build_scene_mesh();
        let (ts, _, _) = bake_tiled_texture_set(
            &scene,
            true,
            scene.painted.lit,
            &scene.painted,
            BakeQuality::Standard,
            0,
        )
        .unwrap();
        let ov = ts.overlay.as_ref().expect("overlay");
        let pm = &scene.meshes[0];
        let mut sum = 0.0_f64;
        let mut cnt = 0_usize;
        for (ti, tri) in pm.triangles.iter().enumerate() {
            if tri.normal.dot(face_dir) > 0.9 {
                let uvs = ov.layout.atlas_uvs[0][ti];
                let u = (uvs[0][0] + uvs[1][0] + uvs[2][0]) / 3.0;
                let v = (uvs[0][1] + uvs[1][1] + uvs[2][1]) / 3.0;
                let c = ov.overlay_mips.sample_trilinear(u, v, 0.0);
                sum += (0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]) as f64;
                cnt += 1;
            }
        }
        assert!(cnt > 0);
        sum / (cnt as f64)
    };

    // Unlit: +X (sun side) is significantly brighter than -X (shadow side)
    let unlit_pos_x = sample_face_luma(&unlit_asset, Vec3::new(1.0, 0.0, 0.0));
    let unlit_neg_x = sample_face_luma(&unlit_asset, Vec3::new(-1.0, 0.0, 0.0));
    assert!(
        unlit_pos_x - unlit_neg_x > 0.04,
        "unlit overlay should have baked sun asymmetry: +X={unlit_pos_x:.4}, -X={unlit_neg_x:.4}"
    );

    // Lit: +X and -X are symmetrical (no baked directional sun!)
    let lit_pos_x = sample_face_luma(&lit_asset, Vec3::new(1.0, 0.0, 0.0));
    let lit_neg_x = sample_face_luma(&lit_asset, Vec3::new(-1.0, 0.0, 0.0));
    assert!(
        (lit_pos_x - lit_neg_x).abs() < 0.025,
        "lit overlay must NOT bake directional sun: +X={lit_pos_x:.4}, -X={lit_neg_x:.4}"
    );
}

#[test]
fn tiled_hall_tiles_are_periodic_and_light_free() {
    let asset = hall_16x8(StyleKind::Painted, MaterialMode::Tiled, Some(256.0));
    let scene = asset.build_scene_mesh();
    let (tiled_set, _, _) = bake_tiled_texture_set(
        &scene,
        true,
        false,
        &scene.painted,
        BakeQuality::Standard,
        0,
    )
    .expect("bake tiled");

    for tile in &tiled_set.tiles {
        let w = tile.px_w as usize;
        let h = tile.px_h as usize;

        // 1. Periodic seam check: compare column 0 vs column w-1, row 0 vs row h-1
        let mut lr_diff = 0.0_f64;
        for y in 0..h {
            let a = (y * w) * 3;
            let b = (y * w + (w - 1)) * 3;
            for c in 0..3 {
                lr_diff += (tile.base_color_rgb[a + c] as f64
                    - tile.base_color_rgb[b + c] as f64)
                    .abs()
                    / 255.0;
            }
        }
        lr_diff /= (h * 3) as f64;

        let mut tb_diff = 0.0_f64;
        for x in 0..w {
            let a = x * 3;
            let b = ((h - 1) * w + x) * 3;
            for c in 0..3 {
                tb_diff += (tile.base_color_rgb[a + c] as f64
                    - tile.base_color_rgb[b + c] as f64)
                    .abs()
                    / 255.0;
            }
        }
        tb_diff /= (w * 3) as f64;

        assert!(
            lr_diff < 0.04,
            "tile '{}' left/right seam too high: {lr_diff:.4}",
            tile.name
        );
        assert!(
            tb_diff < 0.04,
            "tile '{}' top/bottom seam too high: {tb_diff:.4}",
            tile.name
        );

        // 2. Light-free check: top half and bottom half mean luminance match closely
        let mut top_lum = 0.0_f64;
        let mut bot_lum = 0.0_f64;
        let half = h / 2;
        for y in 0..half {
            for x in 0..w {
                let i = (y * w + x) * 3;
                top_lum += (0.2126 * tile.base_color_rgb[i] as f64
                    + 0.7152 * tile.base_color_rgb[i + 1] as f64
                    + 0.0722 * tile.base_color_rgb[i + 2] as f64)
                    / 255.0;
            }
        }
        for y in half..h {
            for x in 0..w {
                let i = (y * w + x) * 3;
                bot_lum += (0.2126 * tile.base_color_rgb[i] as f64
                    + 0.7152 * tile.base_color_rgb[i + 1] as f64
                    + 0.0722 * tile.base_color_rgb[i + 2] as f64)
                    / 255.0;
            }
        }
        top_lum /= (half * w) as f64;
        bot_lum /= ((h - half) * w) as f64;
        assert!(
            (top_lum - bot_lum).abs() < 0.04,
            "painted tile '{}' has vertical light gradient: top={top_lum:.3}, bot={bot_lum:.3}",
            tile.name
        );
    }

    // Per-piece UV offsets applied on boards & roof courses
    let board_offsets: Vec<_> = scene
        .meshes
        .iter()
        .enumerate()
        .filter(|(_, m)| m.path.contains("front_boards"))
        .filter_map(|(i, _)| tiled_set.piece_uv_offsets[i])
        .collect();
    assert!(
        board_offsets.len() >= 10,
        "boards should receive per-piece UV offsets, got {}",
        board_offsets.len()
    );
    let first = board_offsets[0];
    assert!(
        board_offsets
            .iter()
            .any(|&o| (o.0 - first.0).abs() > 0.05 || (o.1 - first.1).abs() > 0.05),
        "sibling boards should vary UV offsets"
    );
}

#[test]
fn atlas_mode_gives_exact_same_bytes_as_default() {
    let default_asset = hall_16x8(StyleKind::Painted, MaterialMode::Atlas, None);
    let mut explicit_atlas = hall_16x8(StyleKind::Painted, MaterialMode::Atlas, None);
    explicit_atlas.materials = MaterialMode::Atlas;

    let opts = BuildOptions {
        quality: BakeQuality::Draft,
        ..BuildOptions::default()
    };
    let a = build_asset_with_options(&default_asset, None, RenderMode::None, None, opts).unwrap();
    let b = build_asset_with_options(&explicit_atlas, None, RenderMode::None, None, opts).unwrap();
    assert!(a.check.tiled.is_none());
    assert!(a.check.atlas.is_some());
    assert_eq!(a.glb, b.glb, "materials='atlas' must emit byte-identical GLB");
}

#[test]
fn realistic_tiled_exports_base_orm_and_normal_tiles() {
    let asset = hall_16x8(StyleKind::Realistic, MaterialMode::Tiled, Some(512.0));
    let art = build_asset_with_options(
        &asset,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            quality: BakeQuality::Standard,
            ..BuildOptions::default()
        },
    )
    .expect("build realistic tiled");
    assert!(art.check.ok, "errors: {:?}", art.check.errors);
    let rep = art.check.tiled.as_ref().expect("tiled report");
    for t in &rep.tiles {
        assert!(t.base_color_bytes > 0);
        assert!(t.orm_bytes > 0, "realistic tile '{}' must have ORM map", t.material);
        assert!(t.normal_bytes > 0);
        assert!(t.pixels[0] <= 2048 && t.pixels[1] <= 2048);
    }

    let json = parse_glb_json(art.glb.as_ref().unwrap());
    let mats = json["materials"].as_array().unwrap();
    assert!(!mats.is_empty());
    for m in mats {
        assert!(m["pbrMetallicRoughness"]["baseColorTexture"].is_object());
        assert!(m["pbrMetallicRoughness"]["metallicRoughnessTexture"].is_object());
        assert!(m["normalTexture"].is_object());
    }
}

#[test]
fn kit_piece_tile_meets_without_seam_in_tiled_mode() {
    let stone = mat_basic(BaseMaterial::Granite, "#8a867e");
    let mut wall = Part::new_wall(
        Vec3::new(-2.0, 0.0, 0.0),
        Vec3::new(2.0, 0.0, 0.0),
        3.0,
        0.35,
        Color::parse("#8a867e").unwrap(),
        Vec::new(),
        Some("kit_wall".into()),
    )
    .unwrap();
    wall.material = Some(stone);

    let mut large = LargeSet::default();
    large.texel_density = Some(512.0);
    let asset = Asset::new("wall_kit".into(), vec![SceneNode::Part(wall)], None, None)
        .unwrap()
        .with_tile(Some(4.0), Vec::new())
        .unwrap()
        .with_style(StyleKind::Painted)
        .with_large_set(large)
        .with_materials(MaterialMode::Tiled);

    let scene = asset.build_scene_mesh();
    let (tiled_set, _, _) = bake_tiled_texture_set(
        &scene,
        true,
        false,
        &scene.painted,
        BakeQuality::Standard,
        0,
    )
    .expect("bake tiled kit");

    // Wall touches x = -2 and x = +2 so it must NOT receive a random per-piece offset
    assert!(tiled_set.piece_uv_offsets[0].is_none());

    // Sample the tile at x = -2.0 and x = +2.0 across wall height y in [0.1, 2.9]
    let tile = &tiled_set.tiles[0];
    let mut max_gap = 0.0_f64;
    for yi in 0..32 {
        let y = 0.1 + 2.8 * (yi as f64) / 31.0;
        let u_left = -2.0 / tile.tile_w_m;
        let u_right = 2.0 / tile.tile_w_m;
        let v = y / tile.tile_h_m;
        let c_l = tile.base_color_mips.sample_trilinear_repeat(u_left, v, 0.0);
        let c_r = tile.base_color_mips.sample_trilinear_repeat(u_right, v, 0.0);
        let d = ((c_l[0] - c_r[0]).abs() + (c_l[1] - c_r[1]).abs() + (c_l[2] - c_r[2]).abs())
            as f64
            / 3.0;
        max_gap = max_gap.max(d);
    }
    assert!(
        max_gap < 0.12,
        "kit wall join colour gap {max_gap:.4} must be under atlas_seam threshold 0.12"
    );
}

#[test]
fn imported_image_tile_auto_exports_repeating_and_capped() {
    // Build a synthetic 128x128 RGB8 non-seamless test image (wood-like horizontal gradient + grain)
    let w = 128_u32;
    let h = 128_u32;
    let mut rgb = vec![0_u8; (w * h * 3) as usize];
    for y in 0..h {
        for x in 0..w {
            let fx = x as f64 / w as f64;
            let fy = y as f64 / h as f64;
            let r = (135.0 + 30.0 * fx + 14.0 * (fy * 18.0).sin()).clamp(0.0, 255.0) as u8;
            let g = (98.0 + 20.0 * fx + 10.0 * (fy * 18.0).sin()).clamp(0.0, 255.0) as u8;
            let b = (66.0 + 12.0 * fx).clamp(0.0, 255.0) as u8;
            let i = ((y * w + x) * 3) as usize;
            rgb[i] = r;
            rgb[i + 1] = g;
            rgb[i + 2] = b;
        }
    }
    let png = encode_rgb8_png(w, h, &rgb).expect("encode test png");
    let img_data = Arc::new(
        ImageData::from_bytes(
            "test_planks.png".into(),
            &png,
            "tile".into(),
            1.0,
            "test_planks.png".into(),
        )
        .expect("decode test image"),
    );
    let img_spec = ImageSpec::new(
        img_data,
        Some(1.0),
        Some(ImageKind::Wood),
        None,
        None,
        1.0,
        true,
        ImageTileMode::Auto,
        0.0,
    )
    .expect("valid image spec");
    let mut mat = MaterialSpec::new(
        BaseMaterial::Oak,
        None,
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
    )
    .unwrap();
    mat.image_base = Some(img_spec);

    let mut wall = Part::new_wall(
        Vec3::new(-4.0, 0.0, 0.0),
        Vec3::new(4.0, 0.0, 0.0),
        3.0,
        0.25,
        Color::parse("#8a6845").unwrap(),
        Vec::new(),
        Some("img_wall".into()),
    )
    .unwrap();
    wall.material = Some(mat);

    let mut large = LargeSet::default();
    large.texel_density = Some(512.0);
    let asset = Asset::new("img_hall".into(), vec![SceneNode::Part(wall)], None, None)
        .unwrap()
        .with_style(StyleKind::Painted)
        .with_large_set(large)
        .with_materials(MaterialMode::Tiled);

    let scene = asset.build_scene_mesh();
    let (tiled_set, _, _) = bake_tiled_texture_set(
        &scene,
        true,
        false,
        &scene.painted,
        BakeQuality::Standard,
        0,
    )
    .expect("bake image tiled");

    assert_eq!(tiled_set.tiles.len(), 1);
    let tile = &tiled_set.tiles[0];
    assert!(tile.is_image);
    assert!(tile.px_w <= 2048 && tile.px_h <= 2048);
    // 8m wall with 1m tile -> tile="auto" enables periodic stochastic macro-tile (ku >= 2)
    assert!(
        tile.stochastic_macro.0 >= 2 || tile.stochastic_macro.1 >= 2,
        "expected stochastic macro-tile breakup on large wall, got {:?}",
        tile.stochastic_macro
    );

    // Seam-repaired periodic edges must wrap cleanly
    let tw = tile.px_w as usize;
    let th = tile.px_h as usize;
    let mut lr = 0.0_f64;
    for y in 0..th {
        let a = (y * tw) * 3;
        let b = (y * tw + (tw - 1)) * 3;
        for c in 0..3 {
            lr += (tile.base_color_rgb[a + c] as f64 - tile.base_color_rgb[b + c] as f64).abs()
                / 255.0;
        }
    }
    lr /= (th * 3) as f64;
    assert!(lr < 0.05, "repaired image tile wrap seam too strong: {lr:.4}");
}

#[test]
fn look_json_lit_shorthand_produces_lit_painted() {
    let lk = crate::look::LookConfig::from_json_str(r#"{"lit": true}"#).expect("parse lit");
    assert_eq!(lk.preset, "painted");
    assert!(lk.painted_lit);
    assert!(!lk.exports_unlit());

    let lk2 = crate::look::LookConfig::from_json_str(r#"{"preset": "painted", "lit": true}"#)
        .expect("parse preset painted + lit");
    assert!(lk2.painted_lit);
    assert!(!lk2.exports_unlit());

    let lk3 = crate::look::LookConfig::from_json_str(r#"{"preset": "painted", "lit": false}"#)
        .expect("parse preset painted + lit false");
    assert!(!lk3.painted_lit);
    assert!(lk3.exports_unlit());
}

#[test]
fn tiled_checks_measure_tiles_not_overlay_and_warn_tile_repeats() {
    // 1. 16x8m hall at 512 px/m: low-res overlay (~28 px/m) must NOT trigger `texel_density`,
    //    and normal 2m tiles / offset boards must NOT trigger `tile_repeats`.
    let hall = hall_16x8(StyleKind::Painted, MaterialMode::Tiled, Some(512.0));
    let art = build_asset_with_options(
        &hall,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            quality: BakeQuality::Standard,
            ..BuildOptions::default()
        },
    )
    .expect("build hall");
    assert!(
        !art.check.warnings.iter().any(|w| w.code == "texel_density"),
        "overlay must not trigger texel_density: {:?}",
        art.check.warnings
    );
    assert!(
        !art.check.warnings.iter().any(|w| w.code == "tile_repeats"),
        "normal hall should not trigger tile_repeats: {:?}",
        art.check.warnings
    );

    // 2. Unbroken 10m wall with a plain (non-auto) 1m image tile MUST trigger `tile_repeats`.
    let w = 64_u32;
    let h = 64_u32;
    let rgb = vec![128_u8; (w * h * 3) as usize];
    let png = encode_rgb8_png(w, h, &rgb).unwrap();
    let img_data = Arc::new(
        ImageData::from_bytes("plain_tile.png".into(), &png, "tile".into(), 1.0, "plain_tile.png".into())
            .unwrap(),
    );
    let img_plain = ImageSpec::new(
        img_data.clone(),
        Some(1.0),
        Some(ImageKind::Stone),
        None,
        None,
        1.0,
        true,
        ImageTileMode::Plain,
        0.0,
    )
    .unwrap();
    let mut mat_plain = MaterialSpec::new(BaseMaterial::Granite, None, None, None, 0.0, 0.0, 1.0, 0).unwrap();
    mat_plain.image_base = Some(img_plain);
    let mut big_wall = Part::new_wall(
        Vec3::new(-5.0, 0.0, 0.0),
        Vec3::new(5.0, 0.0, 0.0),
        3.0,
        0.3,
        Color::parse("#808080").unwrap(),
        Vec::new(),
        Some("plain_wall".into()),
    )
    .unwrap();
    big_wall.material = Some(mat_plain);
    let mut large = LargeSet::default();
    large.texel_density = Some(512.0);
    let plain_asset = Asset::new("plain_hall".into(), vec![SceneNode::Part(big_wall)], None, None)
        .unwrap()
        .with_style(StyleKind::Painted)
        .with_large_set(large.clone())
        .with_materials(MaterialMode::Tiled);
    let art_plain = build_asset_with_options(
        &plain_asset,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            quality: BakeQuality::Standard,
            ..BuildOptions::default()
        },
    )
    .unwrap();
    assert!(
        art_plain.check.warnings.iter().any(|w| w.code == "tile_repeats"),
        "expected tile_repeats warning on 10m plain-tiled wall, got: {:?}",
        art_plain.check.warnings
    );

    // 3. Same wall with `tile="auto"` breaks up repetition -> NO `tile_repeats` warning.
    let img_auto = ImageSpec::new(
        img_data,
        Some(1.0),
        Some(ImageKind::Stone),
        None,
        None,
        1.0,
        true,
        ImageTileMode::Auto,
        0.0,
    )
    .unwrap();
    let mut mat_auto = MaterialSpec::new(BaseMaterial::Granite, None, None, None, 0.0, 0.0, 1.0, 0).unwrap();
    mat_auto.image_base = Some(img_auto);
    let mut auto_wall = Part::new_wall(
        Vec3::new(-5.0, 0.0, 0.0),
        Vec3::new(5.0, 0.0, 0.0),
        3.0,
        0.3,
        Color::parse("#808080").unwrap(),
        Vec::new(),
        Some("auto_wall".into()),
    )
    .unwrap();
    auto_wall.material = Some(mat_auto);
    let auto_asset = Asset::new("auto_hall".into(), vec![SceneNode::Part(auto_wall)], None, None)
        .unwrap()
        .with_style(StyleKind::Painted)
        .with_large_set(large)
        .with_materials(MaterialMode::Tiled);
    let art_auto = build_asset_with_options(
        &auto_asset,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            quality: BakeQuality::Standard,
            ..BuildOptions::default()
        },
    )
    .unwrap();
    assert!(
        !art_auto.check.warnings.iter().any(|w| w.code == "tile_repeats"),
        "tile='auto' should silence tile_repeats: {:?}",
        art_auto.check.warnings
    );
}

#[test]
fn round2_item1_boards_have_distinct_color0_dark_gaps_and_dark_backing() {
    let oak = mat_basic(BaseMaterial::Oak, "#7a5534");
    let daub = mat_basic(BaseMaterial::Plaster, "#cbbda3");
    let mut backing = Part::new_wall(
        Vec3::new(-3.0, 0.0, 0.0),
        Vec3::new(3.0, 0.0, 0.0),
        3.0,
        0.30,
        Color::parse("#cbbda3").unwrap(),
        Vec::new(),
        Some("wall_backing".into()),
    )
    .unwrap();
    backing.material = Some(daub);

    let mut cladding = build_boards_group(
        Vec3::new(-3.0, 0.0, 0.16),
        Vec3::new(3.0, 0.0, 0.16),
        3.0,
        0.04,
        0.30,
        vec![
            Color::parse("#7a5534").unwrap(),
            Color::parse("#6e4b2d").unwrap(),
            Color::parse("#855e3b").unwrap(),
        ],
        BoardRun::Up,
        0.008,
        &[],
        0.004,
        0.0,
        42,
        "cladding".into(),
    )
    .unwrap();
    apply_material_to_group(&mut cladding, &oak);

    let mut large = LargeSet::default();
    large.texel_density = Some(512.0);
    let asset = Asset::new(
        "board_wall".into(),
        vec![SceneNode::Part(backing), SceneNode::Group(cladding)],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Painted)
    .with_large_set(large)
    .with_materials(MaterialMode::Tiled);

    let scene = asset.build_scene_mesh();
    let (ts, _, _) = bake_tiled_texture_set(
        &scene,
        true,
        false,
        &scene.painted,
        BakeQuality::Standard,
        0,
    )
    .unwrap();

    // 1. Distinct per-board shades in COLOR_0 even with explicit material tint
    let mut dark_board_luma = Vec::new();
    let mut light_board_luma = Vec::new();
    let mut front_luma_sum = 0.0_f64;
    let mut front_cnt = 0_usize;
    let mut gap_side_luma_sum = 0.0_f64;
    let mut gap_side_cnt = 0_usize;

    for (mi, pm) in scene.meshes.iter().enumerate() {
        if !pm.path.contains("cladding") {
            continue;
        }
        let hex = pm.colors[0].hex.as_str();
        let mut board_front_luma = 0.0_f64;
        let mut board_front_n = 0_usize;
        for (ti, tri) in pm.triangles.iter().enumerate() {
            let vc = ts.vertex_colors[mi][ti];
            let luma = (0..3)
                .map(|k| (0.2126 * vc[k][0] + 0.7152 * vc[k][1] + 0.0722 * vc[k][2]) as f64)
                .sum::<f64>()
                / 3.0;
            if tri.normal.z > 0.9 {
                board_front_luma += luma;
                board_front_n += 1;
                front_luma_sum += luma;
                front_cnt += 1;
            } else if tri.normal.x.abs() > 0.9 && pm.bounds.center().x.abs() < 2.2 {
                // Interior board side faces sitting inside an 8 mm gap
                gap_side_luma_sum += luma;
                gap_side_cnt += 1;
            }
        }
        if board_front_n > 0 {
            let avg = board_front_luma / board_front_n as f64;
            if hex == "#6e4b2d" {
                dark_board_luma.push(avg);
            } else if hex == "#855e3b" {
                light_board_luma.push(avg);
            }
        }
    }

    assert!(!dark_board_luma.is_empty() && !light_board_luma.is_empty());
    let mean_dark = dark_board_luma.iter().sum::<f64>() / dark_board_luma.len() as f64;
    let mean_light = light_board_luma.iter().sum::<f64>() / light_board_luma.len() as f64;
    assert!(
        mean_light - mean_dark > 0.10,
        "boards must preserve colors= shade variation despite material tint: light={mean_light:.3}, dark={mean_dark:.3}"
    );

    let mean_front = front_luma_sum / front_cnt as f64;
    let mean_gap = gap_side_luma_sum / gap_side_cnt as f64;
    assert!(
        mean_gap < mean_front * 0.45,
        "board side faces in 8 mm gaps must be deeply darkened: gap={mean_gap:.3} vs front={mean_front:.3}"
    );

    // 2. Backing plaster wall behind cladding reads dark in the overlay (not pale!)
    let ov = ts.overlay.as_ref().expect("overlay");
    let wall_mi = scene.meshes.iter().position(|m| m.name == "wall_backing").unwrap();
    let wall_pm = &scene.meshes[wall_mi];
    let mut backing_mul_sum = 0.0_f64;
    let mut backing_n = 0_usize;
    for (ti, tri) in wall_pm.triangles.iter().enumerate() {
        if tri.normal.z > 0.9 {
            let uvs = ov.layout.atlas_uvs[wall_mi][ti];
            let u = (uvs[0][0] + uvs[1][0] + uvs[2][0]) / 3.0;
            let v = (uvs[0][1] + uvs[1][1] + uvs[2][1]) / 3.0;
            let s = ov.overlay_mips.sample_trilinear(u, v, 0.0);
            let mul_luma = 2.0 * (0.2126 * s[0] + 0.7152 * s[1] + 0.0722 * s[2]) as f64;
            backing_mul_sum += mul_luma;
            backing_n += 1;
        }
    }
    let mean_backing_mul = backing_mul_sum / backing_n.max(1) as f64;
    assert!(
        mean_backing_mul < 0.30,
        "backing wall behind cladding must read dark (< 0.30), got {mean_backing_mul:.3}"
    );

    // 3. GLB exports COLOR_0 on every tiled primitive
    let art = build_asset_with_options(
        &asset,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            quality: BakeQuality::Standard,
            ..BuildOptions::default()
        },
    )
    .unwrap();
    let json = parse_glb_json(art.glb.as_ref().unwrap());
    for mesh in json["meshes"].as_array().unwrap() {
        for prim in mesh["primitives"].as_array().unwrap() {
            assert!(prim["attributes"]["COLOR_0"].is_u64(), "missing COLOR_0 on tiled primitive");
        }
    }
}

#[test]
fn round2_item2_tiles_suppress_macro_blotches_and_overlay_adds_slow_variation() {
    // 1. Check procedural painted tiles have minimal 4x4 macro quadrant luminance drift
    //    (eliminating 2 m diamond blotch repetition) while keeping crisp grain/stroke detail.
    let asset = hall_16x8(StyleKind::Painted, MaterialMode::Tiled, Some(256.0));
    let scene = asset.build_scene_mesh();
    let (ts, _, _) = bake_tiled_texture_set(
        &scene,
        true,
        false,
        &scene.painted,
        BakeQuality::Standard,
        0,
    )
    .unwrap();

    for tile in &ts.tiles {
        let w = tile.px_w as usize;
        let h = tile.px_h as usize;
        let mut quad_means = Vec::with_capacity(16);
        let mut px_sum = 0.0_f64;
        let mut px_sq = 0.0_f64;
        let n_px = (w * h) as f64;
        for qy in 0..4 {
            let y0 = qy * h / 4;
            let y1 = (qy + 1) * h / 4;
            for qx in 0..4 {
                let x0 = qx * w / 4;
                let x1 = (qx + 1) * w / 4;
                let mut qsum = 0.0_f64;
                let mut qn = 0_usize;
                for y in y0..y1 {
                    for x in x0..x1 {
                        let o = (y * w + x) * 3;
                        let lum = (0.2126 * tile.base_color_rgb[o] as f64
                            + 0.7152 * tile.base_color_rgb[o + 1] as f64
                            + 0.0722 * tile.base_color_rgb[o + 2] as f64)
                            / 255.0;
                        qsum += lum;
                        qn += 1;
                        px_sum += lum;
                        px_sq += lum * lum;
                    }
                }
                quad_means.push(qsum / qn.max(1) as f64);
            }
        }
        let q_mean = quad_means.iter().sum::<f64>() / 16.0;
        let q_var = quad_means
            .iter()
            .map(|&v| (v - q_mean) * (v - q_mean))
            .sum::<f64>()
            / 16.0;
        let q_std = q_var.sqrt();
        let px_mean = px_sum / n_px;
        let px_std = (px_sq / n_px - px_mean * px_mean).max(0.0).sqrt();

        assert!(
            q_std < 0.015,
            "tile '{}' has macro blotch drift (4x4 quadrant std={q_std:.4}, expected < 0.015)",
            tile.name
        );
        assert!(
            px_std > 0.012,
            "tile '{}' lost mid/high-frequency brushwork (px_std={px_std:.4})",
            tile.name
        );
    }

    // 2. Check a 12 m plaster wall's UV2 overlay carries real non-periodic 0.5-3 m blotch variation
    //    across 2 m intervals (both unlit and lit painted modes).
    for lit_flag in [false, true] {
        let daub = mat_basic(BaseMaterial::Plaster, "#cbbda3");
        let mut wall = Part::new_wall(
            Vec3::new(-6.0, 0.0, 0.0),
            Vec3::new(6.0, 0.0, 0.0),
            3.6,
            0.30,
            Color::parse("#cbbda3").unwrap(),
            Vec::new(),
            Some("long_plaster".into()),
        )
        .unwrap();
        wall.material = Some(daub);
        let mut large = LargeSet::default();
        large.texel_density = Some(256.0);
        let mut pcfg = crate::painted::PaintedConfig::default();
        pcfg.lit = lit_flag;
        let wall_asset = Asset::new("long_wall".into(), vec![SceneNode::Part(wall)], None, None)
            .unwrap()
            .with_style(StyleKind::Painted)
            .with_painted(pcfg)
            .with_large_set(large)
            .with_materials(MaterialMode::Tiled);
        let wscene = wall_asset.build_scene_mesh();
        let (wts, _, _) = bake_tiled_texture_set(
            &wscene,
            true,
            lit_flag,
            &wscene.painted,
            BakeQuality::Standard,
            7,
        )
        .unwrap();
        let ov = wts.overlay.as_ref().expect("overlay");
        let pm = &wscene.meshes[0];

        // Sample the +Z face at x = -5, -3, -1, +1, +3, +5 (2 m apart, same y = 2.0 m)
        let mut samples = Vec::new();
        for &sx in &[-5.0_f64, -3.0, -1.0, 1.0, 3.0, 5.0] {
            let mut found = None;
            for (ti, tri) in pm.triangles.iter().enumerate() {
                if tri.normal.z < 0.9 {
                    continue;
                }
                // Solve 2D barycentric in (x, y) for point (sx, 2.0)
                let (x0, y0) = (tri.v[0].x, tri.v[0].y);
                let (x1, y1) = (tri.v[1].x, tri.v[1].y);
                let (x2, y2) = (tri.v[2].x, tri.v[2].y);
                let det = (y1 - y2) * (x0 - x2) + (x2 - x1) * (y0 - y2);
                if det.abs() < 1e-9 {
                    continue;
                }
                let b0 = ((y1 - y2) * (sx - x2) + (x2 - x1) * (2.0 - y2)) / det;
                let b1 = ((y2 - y0) * (sx - x2) + (x0 - x2) * (2.0 - y2)) / det;
                let b2 = 1.0 - b0 - b1;
                if b0 >= -1e-4 && b1 >= -1e-4 && b2 >= -1e-4 {
                    let uvs = ov.layout.atlas_uvs[0][ti];
                    let u = uvs[0][0] * b0 + uvs[1][0] * b1 + uvs[2][0] * b2;
                    let v = uvs[0][1] * b0 + uvs[1][1] * b1 + uvs[2][1] * b2;
                    let c = ov.overlay_mips.sample_trilinear(u, v, 0.0);
                    let lum = 2.0 * (0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]) as f64;
                    found = Some(lum);
                    break;
                }
            }
            samples.push(found.expect("point on +Z wall"));
        }
        let min_s = samples.iter().copied().fold(f64::INFINITY, f64::min);
        let max_s = samples.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        assert!(
            max_s - min_s > 0.06,
            "lit={lit_flag} overlay must carry slow 0.5-3 m blotches across 12 m wall (spread={:.4}, samples={samples:?})",
            max_s - min_s
        );
    }
}

#[test]
fn round2_item3_painted_tiles_have_bold_shapes_and_real_periodic_normals() {
    let asset = hall_16x8(StyleKind::Painted, MaterialMode::Tiled, Some(256.0));
    let scene = asset.build_scene_mesh();
    let (ts, _, _) = bake_tiled_texture_set(
        &scene,
        true,
        true,
        &scene.painted,
        BakeQuality::Standard,
        0,
    )
    .unwrap();

    let mut checked_wood = false;
    let mut checked_stone = false;
    let mut checked_iron = false;

    for tile in &ts.tiles {
        let w = tile.px_w as usize;
        let h = tile.px_h as usize;

        // 1. Measure normal-map XY tilt energy (deviation from flat (128, 128, 255))
        let mut xy_tilt_sum = 0.0_f64;
        let mut strong_slope_px = 0_usize;
        for px in tile.normal_rgb.chunks_exact(3) {
            let nx = (px[0] as f64 / 255.0) * 2.0 - 1.0;
            let ny = (px[1] as f64 / 255.0) * 2.0 - 1.0;
            let tilt = nx.hypot(ny);
            xy_tilt_sum += tilt;
            if tilt > 0.25 {
                strong_slope_px += 1;
            }
        }
        let mean_tilt = xy_tilt_sum / (w * h) as f64;
        let strong_frac = strong_slope_px as f64 / (w * h) as f64;

        // 2. Verify normal map periodicity across wrap edges by comparing the wrap-edge 1 px step
        //    against the interior row-to-row / col-to-col distribution (avoids false positives when
        //    y=0 happens to land on the steep flank of a horizontal wood-grain groove).
        let mut nrm_lr = 0.0_f64;
        for y in 0..h {
            let a = (y * w) * 3;
            let b = (y * w + (w - 1)) * 3;
            for c in 0..3 {
                nrm_lr += (tile.normal_rgb[a + c] as f64 - tile.normal_rgb[b + c] as f64).abs() / 255.0;
            }
        }
        nrm_lr /= (h * 3) as f64;
        let mut max_int_lr = 0.0_f64;
        for sx in (0..w - 1).step_by((w / 16).max(1)) {
            let mut d = 0.0_f64;
            for y in 0..h {
                let m0 = (y * w + sx) * 3;
                let m1 = (y * w + sx + 1) * 3;
                for c in 0..3 {
                    d += (tile.normal_rgb[m0 + c] as f64 - tile.normal_rgb[m1 + c] as f64).abs() / 255.0;
                }
            }
            max_int_lr = max_int_lr.max(d / (h * 3) as f64);
        }

        let mut nrm_tb = 0.0_f64;
        for x in 0..w {
            let a = x * 3;
            let b = ((h - 1) * w + x) * 3;
            for c in 0..3 {
                nrm_tb += (tile.normal_rgb[a + c] as f64 - tile.normal_rgb[b + c] as f64).abs() / 255.0;
            }
        }
        nrm_tb /= (w * 3) as f64;
        let mut max_int_tb = 0.0_f64;
        for sy in (0..h - 1).step_by((h / 16).max(1)) {
            let mut d = 0.0_f64;
            for x in 0..w {
                let m0 = (sy * w + x) * 3;
                let m1 = ((sy + 1) * w + x) * 3;
                for c in 0..3 {
                    d += (tile.normal_rgb[m0 + c] as f64 - tile.normal_rgb[m1 + c] as f64).abs() / 255.0;
                }
            }
            max_int_tb = max_int_tb.max(d / (w * 3) as f64);
        }

        assert!(
            nrm_lr <= max_int_lr * 1.25 + 0.015 && nrm_tb <= max_int_tb * 1.25 + 0.015,
            "normal tile '{}' has wrap seam (lr={nrm_lr:.4} vs max_int={max_int_lr:.4}, tb={nrm_tb:.4} vs max_int={max_int_tb:.4})",
            tile.name
        );

        // 3. Measure base-colour dynamic range (p95 - p05 sRGB luminance)
        let mut lumas: Vec<f32> = tile
            .base_color_rgb
            .chunks_exact(3)
            .map(|p| (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32) / 255.0)
            .collect();
        lumas.sort_by(|a, b| a.total_cmp(b));
        let p05 = lumas[lumas.len() / 20];
        let p95 = lumas[lumas.len() * 19 / 20];
        let luma_span = p95 - p05;

        match tile.base_material {
            BaseMaterial::Oak | BaseMaterial::WeatheredWood => {
                checked_wood = true;
                assert!(
                    mean_tilt > 0.10 && strong_frac > 0.08,
                    "wood tile '{}' normal relief too flat (mean_tilt={mean_tilt:.3}, strong={strong_frac:.3})",
                    tile.name
                );
                assert!(
                    luma_span > 0.14,
                    "wood tile '{}' needs bolder value steps (p95-p05={luma_span:.3})",
                    tile.name
                );
            }
            BaseMaterial::Granite => {
                checked_stone = true;
                assert!(
                    mean_tilt > 0.16 && strong_frac > 0.20,
                    "stone tile '{}' normal relief too flat (mean_tilt={mean_tilt:.3}, strong={strong_frac:.3})",
                    tile.name
                );
                assert!(
                    luma_span > 0.22,
                    "stone tile '{}' needs chunky faceted contrast (p95-p05={luma_span:.3})",
                    tile.name
                );
            }
            BaseMaterial::CastIron => {
                checked_iron = true;
                assert!(
                    mean_tilt > 0.15 && strong_frac > 0.18,
                    "iron tile '{}' normal relief too flat (mean_tilt={mean_tilt:.3}, strong={strong_frac:.3})",
                    tile.name
                );
                assert!(
                    luma_span > 0.14,
                    "iron tile '{}' needs hammered patch + bright edge contrast (p95-p05={luma_span:.3})",
                    tile.name
                );
            }
            BaseMaterial::Plaster => {
                assert!(
                    mean_tilt > 0.05,
                    "plaster tile '{}' normal relief too flat (mean_tilt={mean_tilt:.3})",
                    tile.name
                );
            }
            _ => {}
        }
    }

    assert!(checked_wood && checked_stone && checked_iron);
}

#[test]
fn round2_item4_atlas_and_tiled_share_identical_backdrop_and_light() {
    for lit_flag in [false, true] {
        let stone = mat_basic(BaseMaterial::Granite, "#8a867e");
        let mut pillar = Part::new_box(
            1.4,
            1.6,
            1.4,
            Color::parse("#8a867e").unwrap(),
            None,
            Some("pillar".into()),
        )
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.0, 0.0));
        pillar.material = Some(stone);

        let mut pcfg = crate::painted::PaintedConfig::default();
        pcfg.lit = lit_flag;
        let mut large = LargeSet::default();
        large.texel_density = Some(256.0);

        let atlas_asset = Asset::new("p_atlas".into(), vec![SceneNode::Part(pillar.clone())], None, None)
            .unwrap()
            .with_style(StyleKind::Painted)
            .with_painted(pcfg.clone())
            .with_materials(MaterialMode::Atlas);
        let tiled_asset = Asset::new("p_tiled".into(), vec![SceneNode::Part(pillar)], None, None)
            .unwrap()
            .with_style(StyleKind::Painted)
            .with_painted(pcfg)
            .with_large_set(large)
            .with_materials(MaterialMode::Tiled);

        let atlas_scene = atlas_asset.build_scene_mesh();
        let tiled_scene = tiled_asset.build_scene_mesh();

        let (p_set, _) =
            crate::painted::bake_painted_texture_set(&atlas_scene, BakeQuality::Draft, 0.004, 0)
                .unwrap();
        let (t_set, _, _) = bake_tiled_texture_set(
            &tiled_scene,
            true,
            lit_flag,
            &tiled_scene.painted,
            BakeQuality::Draft,
            0,
        )
        .unwrap();

        let a_out = crate::painted::render_painted_mode(
            &atlas_scene,
            None,
            None,
            None,
            &p_set,
            RenderMode::View,
            None,
        )
        .unwrap();
        let t_out = crate::tiled_render::render_tiled_mode(
            &tiled_scene,
            None,
            None,
            None,
            &t_set,
            RenderMode::View,
            None,
        )
        .unwrap();

        let a_img = a_out.view.expect("atlas view");
        let t_img = t_out.view.expect("tiled view");
        assert_eq!((a_img.width, a_img.height), (t_img.width, t_img.height));

        let w = a_img.width as usize;
        let h = a_img.height as usize;
        // Check all 4 outer backdrop/floor corners (sky top-left, sky top-right, floor bottom-left, floor bottom-right)
        for &(x, y) in &[(4, 4), (w - 5, 4), (4, h - 5), (w - 5, h - 5)] {
            let o = (y * w + x) * 3;
            for c in 0..3 {
                let da = a_img.rgb[o + c] as i32;
                let dt = t_img.rgb[o + c] as i32;
                assert!(
                    (da - dt).abs() <= 2,
                    "lit={lit_flag} backdrop mismatch at ({x},{y}) ch {c}: atlas={da} vs tiled={dt}"
                );
            }
        }
    }
}






