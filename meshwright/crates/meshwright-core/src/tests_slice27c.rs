//! Slice 27c tests: one pipeline for every look, and the web session's findings.

use crate::style::BakeQuality;
use crate::look::LookConfig;
use crate::look_bake::{bake_look_texture_set, build_look_outlines, render_look_mode, scene_bounding_radius};
use crate::material::{BaseMaterial, MaterialSpec};
use crate::math::Color;
use crate::painted::rgb_to_hsv;
use crate::render::{RenderMode, SceneFrame, TileKind};
use crate::scene::{Asset, Part, SceneNode};

fn glass_box_asset(hex: &str) -> Asset {
    let tint = Color::parse(hex).unwrap();
    let glass = MaterialSpec::new_ex(BaseMaterial::Glass, Some(tint.clone()), None, None, 0.0, 0.0, 1.0, 0, None, None)
        .unwrap();
    let gem = Part::new_box(0.2, 0.3, 0.2, tint, None, Some("gem".into())).unwrap().apply_material(glass);
    Asset::new("gem".into(), vec![SceneNode::Part(gem)], None, None).unwrap()
}

/// Mean hue and saturation of the atlas texels of mesh `mi`.
fn chart_hue_sat(set: &crate::look_bake::LookTextureSet, mi: usize) -> (f32, f32) {
    let pbr = &set.pbr;
    let (mut hx, mut hy, mut s_sum, mut n) = (0.0_f32, 0.0_f32, 0.0_f32, 0_u32);
    for (t, id) in pbr.mask_chart_id.iter().enumerate() {
        if *id >= 0 && pbr.layout.charts[*id as usize].rep_mesh_idx == mi {
            let p = &pbr.base_color_rgb[t * 3..t * 3 + 3];
            let [h, s, _v] = rgb_to_hsv([p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0]);
            let a = h * std::f32::consts::TAU;
            hx += a.cos() * s;
            hy += a.sin() * s;
            s_sum += s;
            n += 1;
        }
    }
    assert!(n > 100, "the gem's chart has texels");
    let hue = (hy.atan2(hx) / std::f32::consts::TAU).rem_euclid(1.0);
    (hue, s_sum / n as f32)
}

#[test]
fn age_dulls_clear_glass_but_keeps_its_colour() {
    let asset = glass_box_asset("#7a3fb0");
    for preset in ["painted", "realistic", "toon"] {
        let mut young = LookConfig::from_preset_name(preset).unwrap();
        young.detail = young.detail.max(0.3);
        young.exact_legacy = None;
        let mut old = young.clone();
        old.weathering = 1.0;
        old.dust = 1.0;
        let (scene, _) = asset.build_scene_mesh_for_look(&young).unwrap();
        let (ys, _, _) = bake_look_texture_set(&scene, &young, BakeQuality::Draft, 0, false).unwrap();
        let (os, _, _) = bake_look_texture_set(&scene, &old, BakeQuality::Draft, 0, false).unwrap();
        let (yh, ysat) = chart_hue_sat(&ys, 0);
        let (oh, osat) = chart_hue_sat(&os, 0);
        let dh = (yh - oh).abs().min(1.0 - (yh - oh).abs());
        assert!(osat > 0.6 * ysat, "{preset}: aged glass keeps its colour (saturation {ysat:.3} -> {osat:.3})");
        assert!(dh < 0.05, "{preset}: aged glass keeps its hue ({yh:.3} -> {oh:.3})");
        assert!(osat < ysat, "{preset}: age still dulls the glass a little");
    }
}

fn chest_like_asset() -> Asset {
    let brown = Color::parse("#8a5a32").unwrap();
    let iron = Color::parse("#3c3c44").unwrap();
    let body = Part::new_box(0.6, 0.35, 0.4, brown, None, Some("body".into())).unwrap();
    let band = Part::new_box(0.62, 0.05, 0.42, iron, None, Some("band".into()))
        .unwrap()
        .move_by(0.0, 0.2, 0.0, 0.0, 0.0, 0.0);
    Asset::new("box".into(), vec![SceneNode::Part(body), SceneNode::Part(band)], None, None).unwrap()
}

#[test]
fn the_parts_tile_is_labelled_once_in_every_look() {
    let asset = chest_like_asset();
    let mut look = LookConfig::from_preset_name("toon").unwrap();
    look.outline = 0.6;
    look.exact_legacy = None;
    let (scene, _) = asset.build_scene_mesh_for_look(&look).unwrap();
    let (set, _, _) = bake_look_texture_set(&scene, &look, BakeQuality::Draft, 0, false).unwrap();
    let outlines = build_look_outlines(&scene, &look, scene_bounding_radius(&scene), 0);
    let frame = SceneFrame::from_scenes(&scene, None, 30.0, 1.12);
    // The single parts tile is exactly the parts renderer's tile, with its own label only.
    let (tile, _) =
        render_look_mode(&scene, None, None, None, &set, &outlines, RenderMode::Tile(TileKind::Parts), None).unwrap();
    let (own, _) = crate::render::render_parts_tile(&scene, frame, 1024, 1024, 2);
    assert_eq!(tile.view.unwrap().rgb, own.rgb, "parts tile: one label");
    // The sheet's parts tile likewise.
    let (sheet, _) = render_look_mode(&scene, None, None, None, &set, &outlines, RenderMode::Sheet, None).unwrap();
    let sheet = sheet.sheet.unwrap();
    let (own512, _) = crate::render::render_parts_tile(&scene, frame, 512, 512, 2);
    let sw = sheet.width as usize;
    for y in 0..512_usize {
        for x in 1..512_usize {
            // Skip column 0 of the tile (the divider line drawn over the tile edge).
            let s = ((512 + y) * sw + 1024 + x) * 3;
            let o = (y * 512 + x) * 3;
            if y == 0 {
                continue;
            }
            assert_eq!(&sheet.rgb[s..s + 3], &own512.rgb[o..o + 3], "sheet parts tile at ({x},{y})");
        }
    }
}

#[test]
fn look_measured_reads_the_look_without_a_picture() {
    let asset = chest_like_asset();
    let mut look = LookConfig::from_preset_name("painted").unwrap();
    look.outline = 0.5;
    look.saturation = 0.3;
    look.exact_legacy = None;
    let (scene, _) = asset.build_scene_mesh_for_look(&look).unwrap();
    let (set, _, _) = bake_look_texture_set(&scene, &look, BakeQuality::Draft, 0, false).unwrap();
    let outlines = build_look_outlines(&scene, &look, scene_bounding_radius(&scene), 0);
    let (_, none) = render_look_mode(&scene, None, None, None, &set, &outlines, RenderMode::None, None).unwrap();
    let (_, view) = render_look_mode(&scene, None, None, None, &set, &outlines, RenderMode::View, None).unwrap();
    let (_, parts) =
        render_look_mode(&scene, None, None, None, &set, &outlines, RenderMode::Tile(TileKind::Parts), None).unwrap();
    assert!(none.mean_saturation > 0.05 && none.value_contrast > 0.05, "{none:?}");
    assert!((none.mean_saturation - view.mean_saturation).abs() < 0.04, "{none:?} vs {view:?}");
    assert!((none.value_contrast - view.value_contrast).abs() < 0.08, "{none:?} vs {view:?}");
    assert_eq!(parts, none, "the parts tile measures the look, not the part colours");
}

/// The park bench's finding: a mirrored copy kept the left part's copy signature after the
/// wobble warped the two differently, so it shared the left part's atlas charts (stretch in the
/// thousands, `uv_stretch` and `atlas_seam` on every right-hand part).
#[test]
fn wobble_gives_mirrored_copies_their_own_charts() {
    use crate::math::{Direction, Vec3};
    use crate::scene::Group;
    let iron = Color::parse("#303030").unwrap();
    let rod = Part::new_rod(Vec3::new(0.7, 0.16, 0.2), Vec3::new(0.7, 0.16, -0.21), 0.014, 12, iron.clone(), Some("tie_left".into()))
        .unwrap();
    let post = Part::new_box(0.05, 0.6, 0.05, iron.clone(), None, Some("post_left".into()))
        .unwrap()
        .move_by(0.7, 0.0, 0.2, 0.0, 0.0, 0.0);
    let slat = Part::new_box(1.5, 0.03, 0.08, iron, None, Some("slat".into()))
        .unwrap()
        .move_by(0.0, 0.6, 0.0, 0.0, 0.0, 0.0);
    let g = Group::new("end_left".into(), vec![SceneNode::Part(rod), SceneNode::Part(post)]).unwrap();
    let gr = g.mirrored(Direction::parse("left").unwrap(), Vec3::ZERO, Some("end_right".into())).unwrap();
    let asset =
        Asset::new("b".into(), vec![SceneNode::Group(g), SceneNode::Group(gr), SceneNode::Part(slat)], None, None).unwrap();
    // Unshaped, the mirrored pair shares charts (a copy group), as before.
    let plain = asset.build_scene_mesh_for_look(&LookConfig::from_preset_name("realistic").unwrap()).unwrap().0;
    assert_ne!(plain.meshes[0].copy_signature, 0);
    assert_eq!(plain.meshes[0].copy_signature, plain.meshes[2].copy_signature);
    for wobble in [0.5, 1.0] {
        let mut look = LookConfig::from_preset_name("realistic").unwrap();
        look.shape.wobble = wobble;
        let (shaped, _) = crate::shape_dials::shape_asset(&asset, &look.shape).unwrap().unwrap();
        let (scene, _) = shaped.build_scene_mesh_for_look(&look.without_shape()).unwrap();
        let layout = crate::atlas::build_atlas_layout(&scene, 1024, 4).unwrap();
        for pm in &layout.part_metrics {
            assert!(pm.max_stretch < 1.5, "wobble {wobble}: {} stretch {:.2}", pm.part_name, pm.max_stretch);
        }
    }
}
