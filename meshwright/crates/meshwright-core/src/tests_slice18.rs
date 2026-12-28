use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;

use crate::cover::{part_cover_ex, CoverOutcome};
use crate::curves::DetailLevel;
use crate::decal::{DecalLayer, DecalPlacement};
use crate::image::{ImageData, ImageKind, ImageSpec, ImageTileMode};
use crate::material::{BaseMaterial, CoatingKind, MaterialSpec};
use crate::math::{Anchor, Color, Direction, Palette, Vec3};
use crate::neutral::{validate_masks, MaskChannel};
use crate::render::{RenderMode, TileKind};
use crate::rig::Section;
use crate::scene::{Asset, Group, Part, PartKind, SceneNode, Socket};
use crate::style::{BakeQuality, StyleKind};
use crate::{build_asset_with_options, BuildOptions};

fn parse_glb(bytes: &[u8]) -> (Value, Vec<u8>) {
    assert!(bytes.len() >= 28, "glb too short");
    assert_eq!(&bytes[0..4], b"glTF", "missing glTF magic");
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    assert_eq!(&bytes[16..20], b"JSON");
    let json_bytes = &bytes[20..20 + json_len];
    let json: Value = serde_json::from_slice(json_bytes).expect("valid glTF json");
    let bin_hdr = 20 + json_len;
    assert!(bytes.len() >= bin_hdr + 8);
    let bin_len = u32::from_le_bytes(bytes[bin_hdr..bin_hdr + 4].try_into().unwrap()) as usize;
    assert_eq!(&bytes[bin_hdr + 4..bin_hdr + 8], b"BIN\0");
    let bin = bytes[bin_hdr + 8..bin_hdr + 8 + bin_len].to_vec();
    (json, bin)
}

fn read_accessor_f32(json: &Value, bin: &[u8], acc_idx: usize) -> Vec<f32> {
    let acc = &json["accessors"][acc_idx];
    let bv = &json["bufferViews"][acc["bufferView"].as_u64().unwrap() as usize];
    let offset = bv["byteOffset"].as_u64().unwrap_or(0) as usize
        + acc["byteOffset"].as_u64().unwrap_or(0) as usize;
    let count = acc["count"].as_u64().unwrap() as usize;
    let comps = match acc["type"].as_str().unwrap() {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT4" => 16,
        other => panic!("unexpected accessor type {other}"),
    };
    let n = count * comps;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let b = offset + i * 4;
        out.push(f32::from_le_bytes(bin[b..b + 4].try_into().unwrap()));
    }
    out
}

fn read_accessor_indices(json: &Value, bin: &[u8], acc_idx: usize) -> Vec<u32> {
    let acc = &json["accessors"][acc_idx];
    let bv = &json["bufferViews"][acc["bufferView"].as_u64().unwrap() as usize];
    let offset = bv["byteOffset"].as_u64().unwrap_or(0) as usize
        + acc["byteOffset"].as_u64().unwrap_or(0) as usize;
    let count = acc["count"].as_u64().unwrap() as usize;
    let comp_type = acc["componentType"].as_u64().unwrap();
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        match comp_type {
            5123 => {
                let b = offset + i * 2;
                out.push(u16::from_le_bytes(bin[b..b + 2].try_into().unwrap()) as u32);
            }
            5125 => {
                let b = offset + i * 4;
                out.push(u32::from_le_bytes(bin[b..b + 4].try_into().unwrap()));
            }
            other => panic!("unexpected index componentType {other}"),
        }
    }
    out
}

fn linear_to_srgb_u8(c: f64) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn png_dimensions(png: &[u8]) -> (u32, u32) {
    assert!(png.len() > 24);
    assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n");
    let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
    let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
    (w, h)
}

fn with_mat(mut part: Part, mat: MaterialSpec) -> Part {
    part.material = Some(mat);
    part
}

#[test]
fn neutral_glb_materials_exact_tints_factors_and_extras() {
    let pal = Palette::new(
        None,
        vec![
            ("stone".into(), "#6e6960".into()),
            ("oak".into(), "#6b492e".into()),
            ("iron".into(), "#383b40".into()),
            ("copper".into(), "#b86b42".into()),
        ],
    )
    .unwrap();

    let c_stone = Color::parse_named("stone".into(), "#6e6960").unwrap();
    let c_oak = Color::parse_named("oak".into(), "#6b492e").unwrap();
    let c_iron = Color::parse_named("iron".into(), "#383b40").unwrap();
    let c_copper = Color::parse_named("copper".into(), "#b86b42").unwrap();

    let m_stone =
        MaterialSpec::new(BaseMaterial::Granite, Some(c_stone.clone()), None, None, 0.4, 0.3, 1.0, 1)
            .unwrap();
    let m_oak = MaterialSpec::new(
        BaseMaterial::Oak,
        Some(c_oak.clone()),
        Some(CoatingKind::Varnish),
        None,
        0.2,
        0.1,
        1.0,
        2,
    )
    .unwrap();
    let m_iron = MaterialSpec::new(
        BaseMaterial::CastIron,
        None,
        Some(CoatingKind::Blacking),
        Some(c_iron.clone()),
        0.3,
        0.2,
        1.0,
        3,
    )
    .unwrap();
    let m_copper = MaterialSpec::new(
        BaseMaterial::Copper,
        Some(c_copper.clone()),
        Some(CoatingKind::Verdigris),
        None,
        0.2,
        0.1,
        1.0,
        4,
    )
    .unwrap();

    let p1 = with_mat(
        Part::new_box(0.4, 0.4, 0.4, c_stone.clone(), None, Some("stone_a".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.3, 0.0, 0.0)),
        m_stone.clone(),
    );
    let p2 = with_mat(
        Part::new_box(0.4, 0.4, 0.4, c_stone, None, Some("stone_b".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.1, 0.0, 0.0)),
        m_stone,
    );
    let p3 = with_mat(
        Part::new_box(0.3, 0.3, 0.3, c_oak, None, Some("oak_top".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.3, 0.4, 0.0)),
        m_oak,
    );
    let p4 = with_mat(
        Part::new_box(0.2, 0.2, 0.2, c_iron, None, Some("iron_cap".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.1, 0.4, 0.0)),
        m_iron,
    );
    let p5 = with_mat(
        Part::new_box(0.2, 0.2, 0.2, c_copper, None, Some("copper_cap".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.1, 0.6, 0.0)),
        m_copper,
    );

    let asset = Asset::new(
        "mat_check".into(),
        vec![p1, p2, p3, p4, p5].into_iter().map(SceneNode::Part).collect(),
        Some(1000),
        Some(pal),
    )
    .unwrap()
    .with_style(StyleKind::Neutral);
    let art = build_asset_with_options(&asset, None, RenderMode::None, None, BuildOptions::default())
        .expect("build neutral");
    assert!(art.check.ok, "errors: {:?}", art.check.errors);
    assert_eq!(art.check.texture_bytes, 0);
    assert_eq!(art.check.style.as_deref(), Some("neutral"));

    let glb = art.glb.as_ref().expect("glb bytes");
    let (json, _bin) = parse_glb(glb);

    assert!(json.get("images").is_none(), "neutral must export zero images");
    assert!(json.get("textures").is_none(), "neutral must export zero textures");
    assert!(json.get("samplers").is_none(), "neutral must export zero samplers");
    assert!(
        json.get("extensionsUsed").is_none(),
        "neutral must not declare KHR_materials_unlit or other extensions"
    );

    let mats = json["materials"].as_array().expect("materials array");
    assert_eq!(mats.len(), 4, "stone_a and stone_b must share one material slot");

    let by_name: HashMap<&str, &Value> = mats
        .iter()
        .map(|m| (m["name"].as_str().unwrap(), m))
        .collect();

    let check_mat = |name: &str, hex: &str, base: &str, coating: Option<&str>, rough: f64, metal: f64| {
        let m = by_name[name];
        let pbr = &m["pbrMetallicRoughness"];
        let bcf = pbr["baseColorFactor"].as_array().unwrap();
        let got_hex = format!(
            "#{:02x}{:02x}{:02x}",
            linear_to_srgb_u8(bcf[0].as_f64().unwrap()),
            linear_to_srgb_u8(bcf[1].as_f64().unwrap()),
            linear_to_srgb_u8(bcf[2].as_f64().unwrap()),
        );
        assert_eq!(got_hex, hex, "exact tint mismatch for {name}");
        assert!(
            (pbr["roughnessFactor"].as_f64().unwrap() - rough).abs() < 1e-4,
            "roughness mismatch for {name}"
        );
        assert!(
            (pbr["metallicFactor"].as_f64().unwrap() - metal).abs() < 1e-4,
            "metalness mismatch for {name}"
        );
        let ext = &m["extras"]["meshwright"];
        assert_eq!(ext["name"].as_str(), Some(name));
        assert_eq!(ext["base"].as_str(), Some(base));
        assert_eq!(ext["coating"].as_str(), coating);
        assert_eq!(ext["tint"].as_str(), Some(hex));
    };

    check_mat("stone", "#6e6960", "granite", None, 0.80, 0.0);
    check_mat("oak", "#6b492e", "oak", Some("varnish"), 0.21, 0.0);
    check_mat("iron", "#383b40", "cast_iron", Some("blacking"), 0.50, 0.25);
    // Crevice deposit coating (verdigris) keeps underlying copper factors
    check_mat("copper", "#b86b42", "copper", Some("verdigris"), 0.26, 0.96);

    // Verify stone_a and stone_b reference the same material index
    let meshes = json["meshes"].as_array().unwrap();
    let stone_a_mat = meshes
        .iter()
        .find(|m| m["name"] == "stone_a")
        .unwrap()["primitives"][0]["material"]
        .as_u64()
        .unwrap();
    let stone_b_mat = meshes
        .iter()
        .find(|m| m["name"] == "stone_b")
        .unwrap()["primitives"][0]["material"]
        .as_u64()
        .unwrap();
    assert_eq!(stone_a_mat, stone_b_mat);
}

#[test]
fn neutral_strips_surface_visuals_and_keeps_cover_shell() {
    let pal = Palette::new(
        None,
        vec![
            ("stone".into(), "#706c65".into()),
            ("snow".into(), "#eef2f6".into()),
        ],
    )
    .unwrap();
    let c_stone = Color::parse_named("stone".into(), "#706c65").unwrap();
    let c_snow = Color::parse_named("snow".into(), "#eef2f6").unwrap();

    let m_stone =
        MaterialSpec::new(BaseMaterial::Granite, Some(c_stone.clone()), None, None, 0.5, 0.4, 1.0, 1)
            .unwrap();

    let base_box = with_mat(
        Part::new_box_ex(
            0.8,
            0.6,
            0.8,
            c_stone.clone(),
            None,
            Some(0.02),
            false,
            None,
            None,
            Some("rock".into()),
        )
        .unwrap()
        .gradient(
            Color::parse("#4a4843").unwrap(),
            Color::parse("#8d8980").unwrap(),
            Direction::Up,
            0.0,
            1.0,
        )
        .expect("gradient")
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO),
        m_stone,
    );

    // Soft cover (no shell) -> exports nothing visual in neutral
    let soft_out = part_cover_ex(
        &base_box,
        c_snow.clone(),
        Direction::Up,
        45.0,
        0.7,
        0.2,
        0.0,
        0.1,
        false,
        Some(1),
        0,
    )
    .expect("soft cover");
    let soft_node = match soft_out {
        CoverOutcome::Part(p) => SceneNode::Part(p),
        CoverOutcome::Group(g) => SceneNode::Group(g),
    };
    let asset_soft = Asset::new("soft_only".into(), vec![soft_node], Some(2000), Some(pal.clone()))
        .unwrap()
        .with_style(StyleKind::Neutral);
    let art_soft =
        build_asset_with_options(&asset_soft, None, RenderMode::None, None, BuildOptions::default())
            .expect("build soft");
    let (json_soft, _) = parse_glb(art_soft.glb.as_ref().unwrap());
    assert_eq!(json_soft["meshes"].as_array().unwrap().len(), 1);
    for mesh in json_soft["meshes"].as_array().unwrap() {
        for prim in mesh["primitives"].as_array().unwrap() {
            assert!(
                prim["attributes"].get("COLOR_0").is_none(),
                "no COLOR_0 when masks not requested"
            );
        }
    }

    // Shell cover -> still builds its shell mesh in neutral
    let shell_out = part_cover_ex(
        &base_box,
        c_snow,
        Direction::Up,
        45.0,
        0.8,
        0.0,
        0.04,
        0.1,
        false,
        Some(2),
        0,
    )
    .expect("shell cover");
    let shell_node = match shell_out {
        CoverOutcome::Part(p) => SceneNode::Part(p),
        CoverOutcome::Group(g) => SceneNode::Group(g),
    };
    let asset_shell = Asset::new("with_shell".into(), vec![shell_node], Some(4000), Some(pal))
        .unwrap()
        .with_style(StyleKind::Neutral);
    let art_shell =
        build_asset_with_options(&asset_shell, None, RenderMode::None, None, BuildOptions::default())
            .expect("build shell");
    let (json_shell, _) = parse_glb(art_shell.glb.as_ref().unwrap());
    assert!(
        json_shell["meshes"].as_array().unwrap().len() >= 2,
        "cover(shell=...) must still build its shell in neutral"
    );
}

#[test]
fn neutral_masks_packing_order_extras_and_validation() {
    assert!(validate_masks(&[]).is_ok());
    assert!(validate_masks(&[MaskChannel::Wear, MaskChannel::Cover]).is_ok());
    assert!(MaskChannel::parse("unknown").is_err());
    assert!(validate_masks(&[MaskChannel::Wear, MaskChannel::Wear]).is_err());
    assert!(validate_masks(&[
        MaskChannel::Wear,
        MaskChannel::Cover,
        MaskChannel::Grime,
        MaskChannel::Gradient,
        MaskChannel::Wear,
    ])
    .is_err());

    let c_stone = Color::parse_named("stone".into(), "#6e6960").unwrap();
    let m_stone =
        MaterialSpec::new(BaseMaterial::Granite, Some(c_stone.clone()), None, None, 0.6, 0.6, 1.0, 1)
            .unwrap();
    let base_part = with_mat(
        Part::new_box_ex(
            0.8,
            0.8,
            0.8,
            c_stone,
            None,
            Some(0.03),
            false,
            None,
            None,
            Some("block".into()),
        )
        .unwrap()
        .gradient(
            Color::parse("#444444").unwrap(),
            Color::parse("#bbbbbb").unwrap(),
            Direction::Up,
            0.0,
            1.0,
        )
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO),
        m_stone,
    );
    let covered = match part_cover_ex(
        &base_part,
        Color::parse("#4f6642").unwrap(),
        Direction::Up,
        45.0,
        0.8,
        0.2,
        0.0,
        0.1,
        false,
        Some(7),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Part(p) => SceneNode::Part(p),
        CoverOutcome::Group(g) => SceneNode::Group(g),
    };

    let asset = Asset::new("masked_block".into(), vec![covered], Some(2000), None)
        .unwrap()
        .with_style(StyleKind::Neutral)
        .with_masks(vec![
            MaskChannel::Cover,
            MaskChannel::Wear,
            MaskChannel::Grime,
            MaskChannel::Gradient,
        ])
        .unwrap();

    let art = build_asset_with_options(&asset, None, RenderMode::None, None, BuildOptions::default())
        .expect("build masked");
    assert!(art.check.ok);
    assert_eq!(
        art.check.masks.as_deref(),
        Some(
            &[
                "cover".to_string(),
                "wear".to_string(),
                "grime".to_string(),
                "gradient".to_string()
            ][..]
        )
    );

    let (json, bin) = parse_glb(art.glb.as_ref().unwrap());
    let asset_masks = &json["asset"]["extras"]["meshwright"]["masks"];
    assert_eq!(asset_masks["r"], "cover");
    assert_eq!(asset_masks["g"], "wear");
    assert_eq!(asset_masks["b"], "grime");
    assert_eq!(asset_masks["a"], "gradient");
    assert_eq!(json["nodes"][0]["extras"]["meshwright"]["masks"], *asset_masks);

    let col_idx = json["meshes"][0]["primitives"][0]["attributes"]["COLOR_0"]
        .as_u64()
        .expect("COLOR_0 present") as usize;
    assert_eq!(json["accessors"][col_idx]["type"], "VEC4");
    let cols = read_accessor_f32(&json, &bin, col_idx);
    assert!(!cols.is_empty() && cols.len() % 4 == 0);
    let mut mins = [1.0_f32; 4];
    let mut maxs = [0.0_f32; 4];
    for c in cols.chunks_exact(4) {
        for k in 0..4 {
            assert!((0.0..=1.0).contains(&c[k]));
            mins[k] = mins[k].min(c[k]);
            maxs[k] = maxs[k].max(c[k]);
        }
    }
    for k in 0..4 {
        assert!(maxs[k] > 0.15, "mask channel {k} max too low: {}", maxs[k]);
    }
    assert!(mins[3] < 0.05 && maxs[3] > 0.95);
    assert!(mins[0] < 0.05 && maxs[0] > 0.5);
}

#[test]
fn band_after_displace_works_and_errors_on_fractured() {
    let profile = vec![(0.24, 0.0), (0.30, 0.42), (0.24, 0.84)];
    let lathe = Part::new_lathe_ex(
        profile,
        Some(12),
        false,
        None,
        None,
        vec![Color::parse("#7b5431").unwrap()],
        None,
        Some("barrel".into()),
        PartKind::Lathe,
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.2, 0.0, -0.1));

    let displaced = lathe.displace(0.012, 0.18, Some(42), 0, None).unwrap();
    let band = displaced
        .band(0.36, 0.48, 0.015, Color::parse("#383b40").unwrap(), Some("hoop".into()))
        .expect("band() must succeed after displace()");
    let bm = band.build_mesh("hoop".into(), "hoop".into());
    assert!(!bm.triangles.is_empty());
    assert!((bm.bounds.min.y - 0.36).abs() < 0.01);
    assert!((bm.bounds.max.y - 0.48).abs() < 0.01);
    let cx = 0.5 * (bm.bounds.min.x + bm.bounds.max.x);
    let cz = 0.5 * (bm.bounds.min.z + bm.bounds.max.z);
    assert!((cx - 0.2).abs() < 0.02, "band cx={cx}");
    assert!((cz - (-0.1)).abs() < 0.02, "band cz={cz}");

    let bx = Part::new_box(0.4, 0.4, 0.4, Color::parse("#7b5431").unwrap(), None, Some("bx".into()))
        .unwrap();
    assert!(bx.band(0.1, 0.2, 0.01, Color::parse("#383b40").unwrap(), Some("bad".into())).is_err());

    let faceted = lathe.facet(8, 0.2, Some(1), 0, None).unwrap();
    assert!(faceted
        .band(0.1, 0.2, 0.01, Color::parse("#383b40").unwrap(), Some("bad2".into()))
        .is_err());
}

#[test]
fn detail_reaches_walled_lathe_displaced_and_loft() {
    let profile = vec![(0.40, 0.0), (0.45, 0.80)];
    let walled = Part::new_lathe_ex(
        profile,
        None,
        false,
        None,
        Some(0.06),
        vec![Color::parse("#6e6960").unwrap()],
        None,
        Some("well_ring".into()),
        PartKind::Lathe,
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);

    // Without detail -> sides from its size (slice 39c round 2): a 0.45 m radius takes 28 sides
    // (28 * 8 = 224 tris for a 2-point walled lathe); it was a fixed 8 (64 tris)
    let legacy_scene = Asset::new("legacy".into(), vec![SceneNode::Part(walled.clone())], Some(2000), None)
        .unwrap()
        .build_scene_mesh();
    assert_eq!(legacy_scene.meshes[0].triangles.len(), 224);
    assert_eq!(crate::scene::default_round_sides(0.45), 28);
    assert_eq!(crate::scene::default_round_sides(0.02), 8);

    // With detail="medium" -> 24 sides (24 * 8 = 192 tris)
    let med_scene = Asset::new("med".into(), vec![SceneNode::Part(walled.clone())], Some(2000), None)
        .unwrap()
        .with_detail(DetailLevel::Medium)
        .build_scene_mesh();
    assert_eq!(med_scene.meshes[0].triangles.len(), 192);

    // Even after displace() and gradient(), detail="medium" still reaches the walled lathe
    let displaced_walled = walled
        .displace(0.01, 0.25, Some(3), 0, None)
        .unwrap()
        .gradient(
            Color::parse("#555555").unwrap(),
            Color::parse("#888888").unwrap(),
            Direction::Up,
            0.0,
            1.0,
        )
        .unwrap();
    let med_disp_scene =
        Asset::new("med_disp".into(), vec![SceneNode::Part(displaced_walled)], Some(2000), None)
            .unwrap()
            .with_detail(DetailLevel::Medium)
            .build_scene_mesh();
    assert_eq!(med_disp_scene.meshes[0].triangles.len(), 192);

    // Loft with sides=None also responds to detail="medium"
    let loft_part = Part::new_loft_ex(
        &[
            Section::new(Vec3::new(0.0, 0.0, 0.0), 0.40, 0.40, 1.0).unwrap(),
            Section::new(Vec3::new(0.0, 0.5, 0.0), 0.28, 0.28, 1.0).unwrap(),
        ],
        None,
        Color::parse("#6b492e").unwrap(),
        true,
        Some("post".into()),
    )
    .unwrap();
    let loft_legacy =
        Asset::new("loft_l".into(), vec![SceneNode::Part(loft_part.clone())], Some(2000), None)
            .unwrap()
            .build_scene_mesh();
    let loft_med = Asset::new("loft_m".into(), vec![SceneNode::Part(loft_part)], Some(2000), None)
        .unwrap()
        .with_detail(DetailLevel::Medium)
        .build_scene_mesh();
    assert!(
        loft_med.meshes[0].triangles.len() > loft_legacy.meshes[0].triangles.len() * 2,
        "loft with sides=None must respond to detail=medium: {} vs {}",
        loft_med.meshes[0].triangles.len(),
        loft_legacy.meshes[0].triangles.len()
    );
}

#[test]
fn neutral_checks_and_materials_tile_and_sheet_layout() {
    let pal = Palette::new(None, vec![("stone".into(), "#6e6960".into())]).unwrap();
    let c_stone = Color::parse_named("stone".into(), "#6e6960").unwrap();
    let m = MaterialSpec::new(BaseMaterial::Granite, Some(c_stone.clone()), None, None, 0.0, 0.0, 1.0, 0)
        .unwrap();
    let box_ok = with_mat(
        Part::new_box(0.5, 0.5, 0.5, c_stone.clone(), None, Some("body".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO),
        m.clone(),
    );

    // Materials tile standalone
    let asset = Asset::new(
        "simple".into(),
        vec![SceneNode::Part(box_ok.clone())],
        Some(500),
        Some(pal.clone()),
    )
    .unwrap()
    .with_style(StyleKind::Neutral);
    let art_mats = build_asset_with_options(
        &asset,
        None,
        RenderMode::Tile(TileKind::Materials),
        None,
        BuildOptions::default(),
    )
    .expect("materials tile");
    assert!(art_mats.check.ok);
    let (w, h) = png_dimensions(art_mats.png.as_ref().unwrap());
    assert_eq!((w, h), (1024, 1024));

    // Unjointed neutral sheet = 4 columns x 2 rows = 2048x1024
    let art_sheet = build_asset_with_options(&asset, None, RenderMode::Sheet, None, BuildOptions::default())
        .expect("sheet");
    assert!(art_sheet.check.ok);
    let (sw, sh) = png_dimensions(art_sheet.sheet_png.as_ref().unwrap());
    assert_eq!((sw, sh), (2048, 1024));

    // Jointed neutral sheet = 5 columns x 2 rows = 2560x1024
    let lever = with_mat(
        Part::new_box(0.1, 0.3, 0.1, c_stone, None, Some("lever".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.5, 0.0)),
        m,
    );
    let grp = Group::new("arm".into(), vec![SceneNode::Part(lever)])
        .unwrap()
        .spin(Vec3::new(0.0, 0.5, 0.0), Direction::Left)
        .unwrap();
    let jointed = Asset::new(
        "jointed".into(),
        vec![SceneNode::Part(box_ok), SceneNode::Group(grp)],
        Some(500),
        Some(pal.clone()),
    )
    .unwrap()
    .with_style(StyleKind::Neutral);
    let art_j = build_asset_with_options(&jointed, None, RenderMode::Sheet, None, BuildOptions::default())
        .expect("jointed sheet");
    let (jw, jh) = png_dimensions(art_j.sheet_png.as_ref().unwrap());
    assert_eq!((jw, jh), (2560, 1024));

    // Checks fire in neutral: not_grounded + over_budget + off_palette
    let floating = Part::new_box(
        0.5,
        0.5,
        0.5,
        Color::parse("#ff00ff").unwrap(),
        None,
        Some("bad".into()),
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.5, 0.0));
    let bad_asset = Asset::new("bad".into(), vec![SceneNode::Part(floating)], Some(4), Some(pal))
        .unwrap()
        .with_style(StyleKind::Neutral);
    let art_bad =
        build_asset_with_options(&bad_asset, None, RenderMode::None, None, BuildOptions::default())
            .expect("bad check");
    assert!(!art_bad.check.ok);
    let codes: Vec<&str> = art_bad
        .check
        .errors
        .iter()
        .chain(art_bad.check.warnings.iter())
        .map(|i| i.code.as_str())
        .collect();
    assert!(codes.contains(&"over_budget"), "got {codes:?}");
    assert!(codes.contains(&"not_grounded"), "got {codes:?}");
    assert!(codes.contains(&"off_palette"), "got {codes:?}");
    assert!(!codes.iter().any(|c| c.starts_with("painted_")));
}

#[test]
fn neutral_vs_painted_geometry_buffers_identical() {
    let pal = Palette::new(
        None,
        vec![
            ("oak".into(), "#6b492e".into()),
            ("iron".into(), "#383b40".into()),
        ],
    )
    .unwrap();
    let c_oak = Color::parse_named("oak".into(), "#6b492e").unwrap();
    let c_iron = Color::parse_named("iron".into(), "#383b40").unwrap();
    let m_oak = MaterialSpec::new(BaseMaterial::Oak, Some(c_oak.clone()), None, None, 0.35, 0.0, 1.0, 1)
        .unwrap();
    let m_iron = MaterialSpec::new(
        BaseMaterial::CastIron,
        None,
        Some(CoatingKind::Blacking),
        Some(c_iron.clone()),
        0.2,
        0.0,
        1.0,
        2,
    )
    .unwrap();

    let post = with_mat(
        Part::new_lathe_ex(
            vec![(0.18, 0.0), (0.14, 0.9)],
            None,
            false,
            None,
            Some(0.03),
            vec![c_oak],
            None,
            Some("post".into()),
            PartKind::Lathe,
        )
        .unwrap()
        .smooth(35.0)
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO),
        m_oak,
    );
    let cap = with_mat(
        Part::new_box_ex(
            0.32,
            0.12,
            0.32,
            c_iron,
            None,
            Some(0.01),
            false,
            None,
            None,
            Some("cap".into()),
        )
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.9, 0.0)),
        m_iron,
    );
    let arm = Group::new("spinner".into(), vec![SceneNode::Part(cap)])
        .unwrap()
        .spin(Vec3::new(0.0, 0.9, 0.0), Direction::Up)
        .unwrap();
    let sock = Socket::new("top_mount".into(), Vec3::new(0.0, 1.02, 0.0), Direction::Up).unwrap();

    let asset = Asset::new(
        "geo_parity".into(),
        vec![SceneNode::Part(post), SceneNode::Group(arm), SceneNode::Socket(sock)],
        Some(2000),
        Some(pal),
    )
    .unwrap()
    .with_detail(DetailLevel::Medium)
    .with_style(StyleKind::Neutral);

    let art_n =
        build_asset_with_options(&asset, None, RenderMode::None, None, BuildOptions::default()).unwrap();
    let art_p = build_asset_with_options(
        &asset,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Painted),
            quality: BakeQuality::default(),
            build_seed: 0,
        },
    )
    .unwrap();
    let art_f = build_asset_with_options(
        &asset,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Flat),
            quality: BakeQuality::default(),
            build_seed: 0,
        },
    )
    .unwrap();

    let (jn, bn) = parse_glb(art_n.glb.as_ref().unwrap());
    let (jp, bp) = parse_glb(art_p.glb.as_ref().unwrap());
    let (jf, bf) = parse_glb(art_f.glb.as_ref().unwrap());

    assert_eq!(
        jn["nodes"].as_array().unwrap().len(),
        jp["nodes"].as_array().unwrap().len()
    );
    assert_eq!(jn["animations"], jp["animations"]);

    let mn = jn["meshes"].as_array().unwrap();
    let mp = jp["meshes"].as_array().unwrap();
    let mf = jf["meshes"].as_array().unwrap();
    assert_eq!(mn.len(), mp.len());
    for i in 0..mn.len() {
        assert_eq!(mn[i]["name"], mp[i]["name"]);
        let pn = &mn[i]["primitives"][0];
        let pp = &mp[i]["primitives"][0];
        let pf = &mf[i]["primitives"][0];

        // Slice 28: every export welds identical corners, and the styles' different UVs weld
        // differently, so compare each triangle corner through the index buffers.
        let idx_n = read_accessor_indices(&jn, &bn, pn["indices"].as_u64().unwrap() as usize);
        let idx_p = read_accessor_indices(&jp, &bp, pp["indices"].as_u64().unwrap() as usize);
        let idx_f = read_accessor_indices(&jf, &bf, pf["indices"].as_u64().unwrap() as usize);
        assert_eq!(idx_n.len(), idx_p.len(), "triangle count mismatch on mesh {}", mn[i]["name"]);
        let expand = |vals: Vec<f32>, comps: usize, idx: &[u32]| -> Vec<f32> {
            idx.iter()
                .flat_map(|&k| vals[k as usize * comps..(k as usize + 1) * comps].to_vec())
                .collect()
        };

        let pos_n = expand(read_accessor_f32(&jn, &bn, pn["attributes"]["POSITION"].as_u64().unwrap() as usize), 3, &idx_n);
        let pos_p = expand(read_accessor_f32(&jp, &bp, pp["attributes"]["POSITION"].as_u64().unwrap() as usize), 3, &idx_p);
        assert_eq!(pos_n, pos_p, "POSITION mismatch on mesh {}", mn[i]["name"]);

        let nrm_n = expand(read_accessor_f32(&jn, &bn, pn["attributes"]["NORMAL"].as_u64().unwrap() as usize), 3, &idx_n);
        let nrm_p = expand(read_accessor_f32(&jp, &bp, pp["attributes"]["NORMAL"].as_u64().unwrap() as usize), 3, &idx_p);
        assert_eq!(nrm_n, nrm_p, "NORMAL mismatch on mesh {}", mn[i]["name"]);

        // Neutral world-scale TEXCOORD_0 matches flat world-scale TEXCOORD_0
        let uv_n = expand(read_accessor_f32(&jn, &bn, pn["attributes"]["TEXCOORD_0"].as_u64().unwrap() as usize), 2, &idx_n);
        let uv_f = expand(read_accessor_f32(&jf, &bf, pf["attributes"]["TEXCOORD_0"].as_u64().unwrap() as usize), 2, &idx_f);
        assert_eq!(
            uv_n, uv_f,
            "world-scale TEXCOORD_0 mismatch vs flat on mesh {}",
            mn[i]["name"]
        );
    }
}

#[test]
fn neutral_image_base_and_decals_export_metadata_and_skip_checks() {
    // Build a synthetic 32x32 RGB PNG with harsh left-right seam & brightness jump
    // so realistic mode triggers image_seam + image_blurry + image_repeats + decal_off_surface.
    let w: u32 = 32;
    let h: u32 = 32;
    let mut rgb = vec![0_u8; (w * h * 3) as usize];
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 3) as usize;
            if x < w / 2 {
                rgb[idx] = 220;
                rgb[idx + 1] = 140;
                rgb[idx + 2] = 60;
            } else {
                rgb[idx] = 40;
                rgb[idx + 1] = 80;
                rgb[idx + 2] = 120;
            }
        }
    }
    let mut png_bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png_bytes, w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().expect("png header");
        writer.write_image_data(&rgb).expect("png data");
    }

    let img_data = Arc::new(
        ImageData::from_bytes(
            "plank_photo".to_string(),
            &png_bytes,
            "tile".to_string(),
            0.25,
            "unit_test".to_string(),
        )
        .expect("ImageData::from_bytes"),
    );
    let want_avg_hex = img_data.analysis.average_color.clone();

    let img_spec = ImageSpec::new(
        img_data.clone(),
        Some(0.25),
        Some(ImageKind::Wood),
        None,
        None,
        0.5,
        false,
        ImageTileMode::Plain,
        0.0,
    )
    .unwrap();
    let decal_img_spec = ImageSpec::new(
        img_data,
        Some(0.25),
        None,
        None,
        None,
        0.0,
        false,
        ImageTileMode::Plain,
        0.0,
    )
    .unwrap();

    let mat_img = MaterialSpec::new(
        img_spec.fallback_base_material(),
        None,
        None,
        None,
        0.3,
        0.2,
        1.0,
        1,
    )
    .unwrap()
    .with_image_base(Some(img_spec));

    // Part 1: image-backed box with a planar top decal (placed off-surface at (2.0, 2.0) to prove check skip)
    let box_part = with_mat(
        Part::new_box(1.0, 0.5, 1.0, Color::parse("#887766").unwrap(), None, Some("chest_lid".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.0, 0.0)),
        mat_img,
    )
    .apply_decal(
        decal_img_spec.clone(),
        DecalPlacement::Direction(Direction::Up),
        [0.10, -0.05],
        [0.32, 0.24],
        15.0,
        DecalLayer::Paint,
        None,
    )
    .unwrap()
    .apply_decal(
        decal_img_spec.clone(),
        DecalPlacement::Direction(Direction::Front),
        [2.0, 2.0],
        [0.20, 0.20],
        0.0,
        DecalLayer::Print,
        None,
    )
    .unwrap();

    // Part 2: cylinder with cylindrical wrap decal (`on="around"`)
    let cyl_part = Part::new_lathe_ex(
        vec![(0.20, 0.0), (0.20, 0.50)],
        Some(16),
        false,
        None,
        None,
        vec![Color::parse("#ebe1c7").unwrap()],
        None,
        Some("tin_body".into()),
        PartKind::Cylinder,
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(1.0, 0.0, 0.0))
    .apply_decal(
        decal_img_spec,
        DecalPlacement::Around,
        [0.0, 0.04],
        [1.25, 0.30],
        0.0,
        DecalLayer::Print,
        None,
    )
    .unwrap();

    let asset = Asset::new(
        "img_decal_neutral".into(),
        vec![SceneNode::Part(box_part), SceneNode::Part(cyl_part)],
        Some(2000),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Neutral);

    // 1. In neutral: zero images/textures, exact average colour, image name in material extras,
    //    decals recorded in part node & mesh extras, and image/decal checks skipped!
    let art_n =
        build_asset_with_options(&asset, None, RenderMode::None, None, BuildOptions::default())
            .expect("build neutral");
    assert!(art_n.check.ok, "errors: {:?}", art_n.check.errors);
    assert_eq!(art_n.check.texture_bytes, 0);
    assert!(art_n.check.images.is_empty(), "neutral must not emit report.images");

    let n_codes: Vec<&str> = art_n
        .check
        .errors
        .iter()
        .chain(art_n.check.warnings.iter())
        .map(|i| i.code.as_str())
        .collect();
    for forbidden in [
        "image_seam",
        "image_lit",
        "image_blurry",
        "image_repeats",
        "image_missing",
        "decal_off_surface",
        "decal_stretched",
    ] {
        assert!(
            !n_codes.contains(&forbidden),
            "neutral must skip {forbidden}, got {n_codes:?}"
        );
    }

    let (jn, _bn) = parse_glb(art_n.glb.as_ref().unwrap());
    assert!(jn.get("images").is_none(), "neutral must export zero glTF images");
    assert!(jn.get("textures").is_none(), "neutral must export zero glTF textures");
    assert!(jn.get("samplers").is_none(), "neutral must export zero glTF samplers");
    assert!(jn.get("extensionsUsed").is_none());

    // Image material keeps image's average colour as baseColorFactor and records `"image": "plank_photo"`
    let img_mat = jn["materials"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["extras"]["meshwright"].get("image").and_then(|v| v.as_str()) == Some("plank_photo"))
        .expect("neutral material with extras.meshwright.image == 'plank_photo'");
    let bcf = img_mat["pbrMetallicRoughness"]["baseColorFactor"].as_array().unwrap();
    let got_hex = format!(
        "#{:02x}{:02x}{:02x}",
        linear_to_srgb_u8(bcf[0].as_f64().unwrap()),
        linear_to_srgb_u8(bcf[1].as_f64().unwrap()),
        linear_to_srgb_u8(bcf[2].as_f64().unwrap()),
    );
    assert_eq!(got_hex, want_avg_hex, "image material baseColorFactor must equal image average colour");
    assert_eq!(img_mat["extras"]["meshwright"]["tint"].as_str(), Some(want_avg_hex.as_str()));

    // Check planar decals recorded on BOTH chest_lid node and mesh extras
    let lid_node = jn["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "chest_lid")
        .expect("chest_lid node");
    let lid_mesh = jn["meshes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "chest_lid")
        .expect("chest_lid mesh");
    let lid_decals = lid_node["extras"]["meshwright"]["decals"]
        .as_array()
        .expect("chest_lid node extras.meshwright.decals");
    assert_eq!(lid_decals, lid_mesh["extras"]["meshwright"]["decals"].as_array().unwrap());
    assert_eq!(lid_decals.len(), 2);
    assert_eq!(lid_decals[0]["image"], "plank_photo");
    assert_eq!(lid_decals[0]["projection"], "top");
    assert_eq!(lid_decals[0]["size"], serde_json::json!([0.32, 0.24]));
    let pos0 = lid_decals[0]["position"].as_array().unwrap();
    // Box center is (0, 0.25, 0); on="top" has u=+X, v=-Z, so at=(0.10, -0.05) -> (0.10, 0.25, 0.05)
    assert!((pos0[0].as_f64().unwrap() - 0.10).abs() < 1e-3);
    assert!((pos0[1].as_f64().unwrap() - 0.25).abs() < 1e-3);
    assert!((pos0[2].as_f64().unwrap() - 0.05).abs() < 1e-3);

    // Check cylindrical wrap decal on tin_body node & mesh extras
    let tin_node = jn["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "tin_body")
        .expect("tin_body node");
    let tin_decals = tin_node["extras"]["meshwright"]["decals"]
        .as_array()
        .expect("tin_body node extras.meshwright.decals");
    assert_eq!(tin_decals.len(), 1);
    assert_eq!(tin_decals[0]["image"], "plank_photo");
    assert_eq!(tin_decals[0]["projection"], "around");
    assert_eq!(tin_decals[0]["size"], serde_json::json!([1.25, 0.3]));
    let pos_t = tin_decals[0]["position"].as_array().unwrap();
    // Cylinder center is (1.0, 0.25, 0.0); at=(0.0, 0.04) shifts along Y by +0.04 -> (1.0, 0.29, 0.0)
    assert!((pos_t[0].as_f64().unwrap() - 1.0).abs() < 1e-3);
    assert!((pos_t[1].as_f64().unwrap() - 0.29).abs() < 1e-3);
    assert!((pos_t[2].as_f64().unwrap() - 0.0).abs() < 1e-3);

    // 2. Verify that building the exact same asset in realistic DOES fire those image/decal checks!
    let art_r = build_asset_with_options(
        &asset,
        None,
        RenderMode::None,
        None,
        BuildOptions {
            style_override: Some(StyleKind::Realistic),
            quality: BakeQuality::default(),
            build_seed: 0,
        },
    )
    .expect("build realistic");
    let r_codes: Vec<&str> = art_r
        .check
        .warnings
        .iter()
        .map(|i| i.code.as_str())
        .collect();
    assert!(r_codes.contains(&"image_seam"), "realistic should fire image_seam: {r_codes:?}");
    assert!(r_codes.contains(&"image_blurry"), "realistic should fire image_blurry: {r_codes:?}");
    assert!(r_codes.contains(&"decal_off_surface"), "realistic should fire decal_off_surface: {r_codes:?}");
}
