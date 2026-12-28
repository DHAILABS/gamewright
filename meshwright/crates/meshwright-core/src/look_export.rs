//! Slice 27c: one pipeline for every look. The dial pipeline draws every look; this module
//! decides which glTF family it writes, at declared switch points of the dials:
//!
//! - **flat** (`detail` 0, no `strokes`, `edges`, `posterize`, `inner_lines`, no cover drawn per
//!   texel, `light` under 0.85, `bands` under 2.5): vertex colours (`COLOR_0`), one glTF
//!   material per palette colour, no atlas, as `style="flat"` always exported;
//! - **toon** (the same, with `bands` from 2.5): the `extras.meshwright.toon` material contract
//!   and outline shells that `toon.rs` writes, as `style="toon"` always exported;
//! - **atlas** (everything else): the dial pipeline's baked atlas (unlit painted from `light`
//!   0.85, PBR below), with the toon contract on its materials from `bands` 2.5.
//!
//! The colour dials (`saturation`, `contrast`, `value`, `harmony`) grade the vertex colours of
//! the flat and toon families as they grade the atlas, so a look keeps its colours in every
//! family.

use crate::decal::{bake_simple_color_atlas, scene_has_decals, scene_has_image_materials};
use crate::deposits::{apply_flat_deposits_to_scene, apply_toon_deposits_to_scene};
use crate::gltf::GltfGameExtras;
use crate::look::LookConfig;
use crate::look_bake::apply_color_grade_srgb;
use crate::math::{linear_to_srgb, srgb_to_linear, Color};
use crate::outline::OutlineMesh;
use crate::painted::{hsv_to_rgb, rgb_to_hsv, shift_hue_safe};
use crate::scene::SceneMesh;
use crate::style::BakeQuality;
use crate::texture::TextureAtlas;
use crate::toon::ToonConfig;

/// The glTF family a look exports as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookExport {
    Flat,
    Toon,
    Atlas,
}

/// `bands` from which the toon family (and the toon contract) applies.
pub const TOON_EXPORT_BANDS: f64 = 2.5;

/// Which family `look` exports as (the declared switch points above).
pub fn look_export(look: &LookConfig) -> LookExport {
    let zero = |v: f64| v.abs() <= 1e-9;
    let vertex_colours = zero(look.detail)
        && zero(look.strokes)
        && zero(look.edges)
        && zero(look.posterize)
        && zero(look.inner_lines)
        && zero(look.weathering)
        && zero(look.wetness)
        && zero(look.snow)
        && zero(look.moss)
        && zero(look.dust)
        && !look.exports_unlit()
        && !look.painted_lit;
    if !vertex_colours {
        LookExport::Atlas
    } else if look.bands >= TOON_EXPORT_BANDS {
        LookExport::Toon
    } else {
        LookExport::Flat
    }
}

fn grade_is_identity(look: &LookConfig) -> bool {
    (look.saturation - 0.5).abs() <= 1e-4
        && (look.contrast - 0.5).abs() <= 1e-4
        && (look.value - 0.5).abs() <= 1e-4
        && look.harmony <= 1e-4
}

/// The look's colour grade on one sRGB colour (0..1), with the contrast pivot `pivot`.
fn grade_srgb(look: &LookConfig, key: [f32; 3], pivot: f32, mut c: [f32; 3]) -> [f32; 3] {
    let harmony = look.harmony as f32;
    if harmony > 1e-4 {
        let [h_c, s_c, v_c] = rgb_to_hsv(c);
        let [h_k, s_k, _] = rgb_to_hsv(key);
        let new_h = if s_c > 0.04 { shift_hue_safe(h_c, h_k, harmony.clamp(0.0, 1.0)) } else { h_k };
        let target_s = (s_c * 0.45 + s_k * 0.65).clamp(0.24, 0.92);
        let new_s = s_c + (target_s - s_c) * (harmony * 0.95);
        c = hsv_to_rgb([new_h, new_s.clamp(0.0, 0.96), v_c]);
    }
    c = apply_color_grade_srgb(c, look.saturation as f32, 0.5, 0.5);
    let con = look.contrast as f32;
    if (con - 0.5).abs() > 1e-4 {
        let gain = 0.25 + 1.50 * con;
        let y = (0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]).max(1e-4);
        let new_y = ((y - pivot) * gain + pivot).clamp(0.015, 0.985);
        let sc = new_y / y;
        for v in &mut c {
            *v = (*v * sc).clamp(0.0, 1.0);
        }
    }
    let val = look.value as f32;
    if (val - 0.5).abs() > 1e-4 {
        c = apply_color_grade_srgb(c, 0.5, 0.5, val);
    }
    c
}

fn graded_color(look: &LookConfig, key: [f32; 3], pivot: f32, col: &Color) -> Color {
    let c = grade_srgb(look, key, pivot, [col.r as f32 / 255.0, col.g as f32 / 255.0, col.b as f32 / 255.0]);
    let to = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let (r, g, b) = (to(c[0]), to(c[1]), to(c[2]));
    if (r, g, b) == (col.r, col.g, col.b) {
        return col.clone();
    }
    Color {
        r,
        g,
        b,
        hex: format!("#{r:02x}{g:02x}{b:02x}"),
        name: col.name.clone(),
    }
}

/// Grade the colours the flat and toon families export (part colours and vertex colours).
pub fn grade_scene_colors(scene: &mut SceneMesh, look: &LookConfig) {
    if grade_is_identity(look) {
        return;
    }
    let key = Color::parse(&look.key)
        .map(|k| [k.r as f32 / 255.0, k.g as f32 / 255.0, k.b as f32 / 255.0])
        .unwrap_or([0.5, 0.5, 0.6]);
    // The atlas pivots contrast on the asset's mean luminance; here, by triangle.
    let (mut sum, mut n) = (0.0_f64, 0_u64);
    for pm in &scene.meshes {
        for t in &pm.triangles {
            if let Some(c) = pm.colors.get(t.color_idx) {
                sum += (0.2126 * c.r as f64 + 0.7152 * c.g as f64 + 0.0722 * c.b as f64) / 255.0;
                n += 1;
            }
        }
    }
    let pivot = if n > 0 { (sum / n as f64).clamp(0.16, 0.80) as f32 } else { 0.36 };
    for pm in &mut scene.meshes {
        for c in &mut pm.colors {
            *c = graded_color(look, key, pivot, c);
        }
        for t in &mut pm.triangles {
            if let Some(ref mut vc) = t.vertex_colors {
                for corner in vc.iter_mut() {
                    let s = [linear_to_srgb(corner[0]), linear_to_srgb(corner[1]), linear_to_srgb(corner[2])];
                    let g = grade_srgb(look, key, pivot, s);
                    *corner = [srgb_to_linear(g[0]), srgb_to_linear(g[1]), srgb_to_linear(g[2])];
                }
            }
        }
    }
}

/// The scene as the flat family exports it, with its procedural texture atlas.
pub fn flat_export_scene(
    scene: &SceneMesh,
    look: &LookConfig,
    quality: BakeQuality,
    build_seed: i64,
) -> Result<(SceneMesh, TextureAtlas), String> {
    let mut sc = scene.clone();
    grade_scene_colors(&mut sc, look);
    apply_flat_deposits_to_scene(&mut sc);
    crate::stain::apply_flat_or_toon_stains_to_scene(&mut sc, false);
    crate::layers::apply_layers_to_scene(&mut sc, false);
    let (mut atlas, _) = TextureAtlas::bake_for_scenes(&[&sc])?;
    if scene_has_decals(&sc) {
        atlas.simple_atlas = Some(bake_simple_color_atlas(&sc, false, quality, build_seed)?);
    }
    Ok((sc, atlas))
}

/// Write the flat family: vertex colours and per-colour materials (and outline shells, if any).
pub fn export_flat(
    scene: &SceneMesh,
    atlas: &TextureAtlas,
    look: &LookConfig,
    outlines: &[OutlineMesh],
    extras: &GltfGameExtras<'_>,
) -> Vec<u8> {
    if outlines.is_empty() {
        crate::gltf::export_glb_with_atlas_and_extras(scene, atlas, extras)
    } else {
        let tcfg = look.to_toon_config(crate::look_bake::scene_bounding_radius(scene));
        crate::gltf::export_glb_with_atlas_outlines_and_extras(scene, atlas, extras, &tcfg, outlines)
    }
}

/// The scene as the toon family exports it, its toon config and colour atlas (decals, images).
pub fn toon_export_scene(
    scene: &SceneMesh,
    look: &LookConfig,
    quality: BakeQuality,
    build_seed: i64,
) -> Result<(SceneMesh, ToonConfig, Option<crate::decal::SimpleColorAtlas>), String> {
    let cfg = look.to_toon_config(crate::look_bake::scene_bounding_radius(scene));
    let mut sc = scene.clone();
    grade_scene_colors(&mut sc, look);
    apply_toon_deposits_to_scene(&mut sc);
    crate::stain::apply_flat_or_toon_stains_to_scene(&mut sc, true);
    crate::layers::apply_layers_to_scene(&mut sc, true);
    let atlas = if scene_has_decals(&sc) || scene_has_image_materials(&sc) {
        let sa = bake_simple_color_atlas(&sc, true, quality, build_seed)?;
        if sa.mesh_uses_atlas.iter().any(|&u| u) {
            Some(sa)
        } else {
            None
        }
    } else {
        None
    };
    Ok((sc, cfg, atlas))
}
