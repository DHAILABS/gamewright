//! Slice 9b: `--render "focus: <part>"` close-up framing of one part (or group) in the active
//! sheet style with its bounds in millimetres drawn in the caption.

use crate::math::Aabb;
use crate::render::{
    compose_side_by_side, draw_tile_label_scaled, render_front_left_tile, BesideConfig,
    RenderConfig, RenderedImage, SceneFrame,
};
use crate::scene::SceneMesh;
use crate::texture::TextureAtlas;

/// Locate `part_name` in `scene` (matching exact part name, or a group path segment) and return
/// its combined world AABB.
pub fn resolve_focus_bounds(scene: &SceneMesh, target_name: &str) -> Result<Aabb, String> {
    let trimmed = target_name.trim();
    if trimmed.is_empty() {
        return Err("render: focus target part name must not be empty".to_string());
    }
    let mut combined: Option<Aabb> = None;
    for pm in &scene.meshes {
        if pm.name == trimmed || pm.path.split('/').any(|seg| seg == trimmed) {
            combined = Some(match combined {
                None => pm.bounds,
                Some(prev) => prev.union(pm.bounds),
            });
        }
    }
    if let Some(b) = combined {
        return Ok(b);
    }
    // Slice 23b: scattered copies are listed once per scatter ("fungi (26 copies)").
    let names = crate::copy_groups::readable_part_names(scene);
    let available: Vec<&str> = names.iter().take(12).map(|m| m.as_str()).collect();
    let suffix = if names.len() > 12 {
        // Slice 35: on a big set, also the names nearest the one asked for.
        let mut all: Vec<String> = scene.meshes.iter().map(|m| m.name.clone()).collect();
        for pm in &scene.meshes {
            for seg in pm.path.split('/').filter(|s| !s.is_empty()) {
                if !all.iter().any(|n| n == seg) {
                    all.push(seg.to_string());
                }
            }
        }
        let near = crate::only::nearest_names(trimmed, &all, 8);
        format!(" (+{} more); nearest names: {}", names.len() - 12, near.join(", "))
    } else {
        String::new()
    };
    Err(format!(
        "render: focus part {trimmed:?} not found in asset '{}'; available parts: {}{}",
        scene.asset_name,
        available.join(", "),
        suffix
    ))
}

/// Format the focus caption showing the part name and its exact width x height x depth in mm.
pub fn format_focus_caption(target_name: &str, bounds: Aabb) -> String {
    let (w, h, d) = bounds.size();
    let fmt_mm = |m: f64| -> String {
        let mm = m * 1000.0;
        if mm < 10.0 {
            format!("{mm:.1}")
        } else {
            format!("{mm:.0}")
        }
    };
    format!(
        "focus: {} ({} x {} x {} mm)",
        target_name.trim(),
        fmt_mm(w),
        fmt_mm(h),
        fmt_mm(d)
    )
}

/// Build a close-up `SceneFrame` tightly framing `bounds`.
pub fn focus_frame_for_bounds(bounds: Aabb) -> SceneFrame {
    let cfg = RenderConfig::default();
    SceneFrame::from_bounds(bounds, cfg.fov_y_deg, 1.25)
}

/// Apply the focus caption and optional `--beside` reference panel onto a `1024x1024` focus tile.
pub fn finalize_focus_image(
    img: RenderedImage,
    target_name: &str,
    bounds: Aabb,
    beside: Option<&BesideConfig>,
) -> RenderedImage {
    finalize_with_caption(img, &format_focus_caption(target_name, bounds), beside)
}

/// Draw `caption` on a focus tile and add the optional `--beside` panel.
pub(crate) fn finalize_with_caption(
    mut img: RenderedImage,
    caption: &str,
    beside: Option<&BesideConfig>,
) -> RenderedImage {
    draw_tile_label_scaled(
        &mut img.rgb,
        img.width as usize,
        img.height as usize,
        0,
        0,
        caption,
        2,
    );
    if let Some(b) = beside {
        let mut ref_tile = b.fit_to_tile(img.width, img.height);
        draw_tile_label_scaled(
            &mut ref_tile.rgb,
            img.width as usize,
            img.height as usize,
            0,
            0,
            "reference",
            2,
        );
        compose_side_by_side(&ref_tile, &img)
    } else {
        img
    }
}

/// Render a `1024x1024` flat-style focus view for `target_name`.
pub fn render_flat_focus_tile(
    scene: &SceneMesh,
    target_name: &str,
    atlas: Option<&TextureAtlas>,
    beside: Option<&BesideConfig>,
) -> Result<RenderedImage, String> {
    let fv = crate::focus_view::resolve_focus_view(scene, target_name)?;
    let img = fv.with(|| render_front_left_tile(scene, fv.frame, 1024, atlas));
    Ok(fv.finish(img, beside))
}
