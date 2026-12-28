pub mod anim;
pub mod apparel_keys;
pub mod atlas;
pub mod bake;
pub mod bake_hi;
pub mod blob;
pub mod blocks;
pub mod building;
pub mod cards;
pub mod checks;
pub mod chip;
pub mod cloth;
pub mod collision;
pub mod cover;
pub mod curves;
pub mod decal;
pub mod delight;
pub mod deposits;
pub mod expect;
pub mod film;
pub mod film_keys;
pub mod grain;
pub mod loft_axes;
pub mod only;
pub mod fit;
pub mod focus;
pub mod focus_view;
pub mod pieces;
pub mod pinch;
pub mod plant;
pub mod gltf;
pub mod glow;
pub mod hide_mask;
pub mod house_style;
pub mod image;
pub mod instancing;
pub mod lightmap;
pub mod lod;
pub mod look;
pub mod look_bake;
pub mod look_cache;
pub mod look_export;
pub mod look_glass;
pub mod look_lab;
pub mod material;
pub mod principled;
pub mod layers;
pub mod math;
pub mod model_import;
pub mod model_reference;
pub mod morph;
pub mod morph_sparse;
pub mod near_clip;
pub mod neutral;
pub mod outline;
pub mod painted;
pub mod pbr;
pub mod reduce;
pub mod remesh;
pub mod render;
pub mod rig;
pub mod rig_report;
pub mod rock;
pub mod rock_gen;
pub mod scene;
pub mod settle;
pub mod shade;
pub mod edit;
pub mod edit_ops;
pub mod edit_bevel;
pub mod smooth;
pub mod soft_schedule;
pub mod stain;
pub mod stuffed;
pub mod style;
pub mod subdiv;
pub mod texture;
pub mod tiling;
pub mod toon;
pub mod transparent;
pub mod unwrap;
pub mod uv;
pub mod uv_visible;
// Slice 28: moves on any bone, part scaling, welded and packed glbs.
pub mod anim_moves;
pub mod glb_pack;
pub mod part_scale;
// Slice 27b: shape dials (wobble, chunkiness, softness, faceting, detail_scale).
pub mod shape_dials;
// Slice 23: scattering copies over a surface, its checks and report.
pub mod scatter;
pub mod scatter_checks;
pub mod copy_groups;
pub mod lathe_profile;
pub mod outline_small;
pub mod liquid_tint;
pub mod cliff_plan;
pub mod scatter_short;
// Slice 23c: scatter and terrain findings from the carousel and the film.
pub mod scatter_items;
pub mod copy_warnings;
pub mod scatter_place;
pub mod scatter_pile;
pub mod cliff_clip;
pub mod carve_cross;
pub mod terrain_shape;
pub mod foot;
pub mod cards_regions;
pub mod cards_deform;
pub mod cards_tufts;
pub mod toon_copies;
/// Slice 30: notes on a model (locate clicked points, place marks).
pub mod locate;
pub mod marks;
/// Slice 30: the bindings read and write notes as JSON.
pub use serde_json;
pub mod ground_under;
pub mod splat_palette;
pub mod layer_masks;
// Slice 11b (oil-lamp and shrine-lantern findings).
pub mod atlas_seam_blend;
pub mod atlas_slivers;
pub mod cel;
pub mod coat;
pub mod contact_lines;
pub mod curved_roof;
pub mod fill;
pub mod oit;
pub mod toon_bands;
pub mod toon_detail;
pub mod deform;
// Slice 26: terrain tiles, splat layers, carving and cliffs.
pub mod cliff;
pub mod terrain;
// Slice 33: standard rigs: automatic skinning, binding, motion checks.
pub mod auto_skin;
pub mod motion_checks;
pub mod rig_bind;
pub mod rig_ground;
// Slice 61: people by script.
pub mod person_data;
pub mod person_rules;
pub mod person_bust;
pub mod person_face;
pub mod person_head;
pub mod person_expr;
pub mod person_keys;
pub mod person;
// Slice 63: apparel fit report and garment layering.
pub mod apparel_fit;
#[cfg(test)]
mod tests_slice63;
#[cfg(test)]
mod tests_slice68;
#[cfg(test)]
mod tests_slice69;
#[cfg(test)]
mod tests_slice71;
#[cfg(test)]
mod tests_slice74;

#[cfg(test)]
mod tests_slice7;
#[cfg(test)]
mod tests_slice8;
#[cfg(test)]
mod tests_slice8b;
#[cfg(test)]
mod tests_slice8c;
#[cfg(test)]
mod tests_slice9;
#[cfg(test)]
mod tests_slice9b;
#[cfg(test)]
mod tests_slice10;
#[cfg(test)]
mod tests_slice11;
#[cfg(test)]
mod tests_slice12;
#[cfg(test)]
mod tests_slice12b;
#[cfg(test)]
mod tests_slice12c;
#[cfg(test)]
mod tests_slice12c_web;
#[cfg(test)]
mod tests_slice15;
#[cfg(test)]
mod tests_slice18;
#[cfg(test)]
mod tests_slice19;
#[cfg(test)]
mod tests_slice20;
#[cfg(test)]
mod tests_slice9c;
#[cfg(test)]
mod tests_slice21;
#[cfg(test)]
mod tests_slice27;
#[cfg(test)]
mod tests_slice27b;
#[cfg(test)]
mod tests_slice27c;
#[cfg(test)]
mod tests_slice28;
#[cfg(test)]
mod tests_slice23;
#[cfg(test)]
mod tests_slice11b;
#[cfg(test)]
mod tests_slice32;
#[cfg(test)]
mod tests_slice22;
#[cfg(test)]
mod tests_slice26;
#[cfg(test)]
mod tests_slice23b;
#[cfg(test)]
mod tests_slice23c;
#[cfg(test)]
mod tests_slice24;
#[cfg(test)]
mod tests_slice24b;
// Slice 32b: findings from materials.
pub mod apart;
pub mod gltf_normals;
pub mod studio_reflect;
pub mod texel_filter;
pub mod cutout_density;
pub mod mask_noise;
// Slice 35: large sets, rooms and castles.
pub mod texels;
pub(crate) mod texels_charts;
pub(crate) mod texels_hidden;
// Slice 34: text on things (a built-in stroke font).
pub mod text;
pub(crate) mod texels_bevel;
pub(crate) mod texels_planar;
#[cfg(test)]
mod tests_slice35;
#[cfg(test)]
mod tests_slice38;
#[cfg(test)]
mod tests_slice32b;
#[cfg(test)]
mod tests_slice33;
// Slice 29: printing (3MF, STL and OBJ for print services).
pub mod print;
pub mod print_checks;
pub mod print_crease;
pub mod print_grid;
pub mod print_render;
pub mod print_solid;
pub mod print_spec;
pub mod print_extra;
pub mod print_preview;
pub mod print_edit;
pub mod print_relief;
pub mod print_support;
pub mod print_write;
pub mod nest;
#[cfg(test)]
mod tests_slice29;
// Slice 29d: print findings (true thinnest, exact path, deviation, threads).
pub mod print_deviation;
pub mod print_exact;
/// Slice 29d, round 2: where a print warning is on the model, and whose fault it is.
pub mod print_source;
pub mod print_thin;
pub mod print_threads;
#[cfg(test)]
mod tests_slice29d;
#[cfg(test)]
mod tests_slice29d_r2;
// Slice 29c: cuts, holes and lettering as geometry (booleans between closed parts).
pub mod bool_bvh;
pub mod bool_clean;
pub mod bool_tri;
pub mod boolean;
pub mod cuts;
pub mod shape2d;
#[cfg(test)]
mod tests_slice29c;
#[cfg(test)]
mod tests_slice39b;
// Slice 73: tiling materials for large painted and realistic models.
pub mod tiled;
pub mod tiled_render;
#[cfg(test)]
mod tests_slice73;
#[cfg(test)]
mod tests_slice60;
#[cfg(test)]
mod tests_slice61;

use std::time::Instant;

use bake::{bake_pbr_texture_set, bake_pbr_texture_set_with_timings};
use checks::{
    apply_far_checks, apply_glow_unlit_check, apply_outline_budget_check, apply_pbr_checks,
    apply_toon_metadata_and_budget, apply_toon_view_checks, apply_visibility_for_scene, run_checks,
    CheckOutput,
};
use decal::{
    apply_image_and_decal_checks, bake_simple_color_atlas, scene_has_decals,
    scene_has_image_materials,
};
use deposits::{apply_flat_deposits_to_scene, apply_toon_deposits_to_scene};
use gltf::{
    export_glb_neutral_and_extras, export_glb_with_atlas_and_extras,
    export_glb_with_look_and_extras, export_glb_with_painted_and_extras,
    export_glb_with_pbr_and_extras, export_glb_with_tiled_and_extras,
    export_glb_with_toon_atlas_and_extras, GltfGameExtras,
};
use look::LookConfig;
use look_bake::{
    bake_look_texture_set, build_look_outlines, measure_look_from_rendered_image,
    render_dial_strip, render_look_mode, render_looks_strip, scene_bounding_radius,
};
use neutral::{collect_neutral_materials, render_neutral_mode};
use outline::build_outline_scene;
use painted::{
    apply_painted_checks, bake_painted_texture_set, bake_painted_texture_set_with_timings,
    render_painted_mode_with_optical_stats,
};
use pbr::render_pbr_mode_with_optical_stats;
use render::{compute_far_metrics_with_atlas, BesideConfig, RenderMode, SoftwareRenderer};
use scene::Asset;
use style::{BakeQuality, StyleKind};
use texture::TextureAtlas;
use toon::render_toon_mode_with_atlas;
use transparent::{
    apply_cutout_fringe_check, apply_cutout_fringe_check_raw, apply_glass_thin_check,
    apply_transparent_inside_check,
};

/// Build-time overrides for style, baking quality, and seed.
#[derive(Debug, Clone, Copy, Default)]
pub struct BuildOptions {
    pub style_override: Option<StyleKind>,
    pub quality: BakeQuality,
    pub build_seed: i64,
}

pub struct BuildArtifacts {
    pub check: CheckOutput,
    pub glb: Option<Vec<u8>>,
    pub far_glb: Option<Vec<u8>>,
    /// Additional intermediate LOD GLBs `(suffix, glb_bytes)`, e.g. `("_lod1", ...)`, `("_lod2", ...)`.
    pub lod_glbs: Vec<(String, Vec<u8>)>,
    pub png: Option<Vec<u8>>,
    pub sheet_png: Option<Vec<u8>>,
    pub filmstrips: Vec<(String, Vec<u8>)>,
    pub mesh_ms: f64,
    pub bake_ms: f64,
    pub bake_stages_ms: Vec<(String, f64)>,
    pub render_ms: f64,
    pub encode_ms: f64,
    pub render_tiles_ms: Vec<(String, f64)>,
    pub export_ms: f64,
}

struct GameBuildBundle {
    colliders: Vec<collision::ResolvedCollider>,
    instancing: instancing::InstancingPlan,
    lightmap_uv: Option<lightmap::LightmapUvLayout>,
    lod_levels: Vec<lod::GeneratedLodLevel>,
}

impl GameBuildBundle {
    fn prepare(
        asset: &Asset,
        scene: &scene::SceneMesh,
        explicit_far: Option<&scene::SceneMesh>,
        is_flat_textured: bool,
        check: &mut CheckOutput,
    ) -> Result<Self, String> {
        let colliders = collision::resolve_scene_colliders(scene);
        collision::run_collision_checks(scene, &colliders, &mut check.warnings);
        let col_active = !colliders.is_empty()
            || !matches!(scene.collision_mode, collision::CollisionMode::None);
        if col_active {
            let mode_str = match scene.collision_mode {
                collision::CollisionMode::Auto { .. } => "auto",
                collision::CollisionMode::None => "explicit",
            };
            let over_max = match scene.collision_mode {
                collision::CollisionMode::Auto { max_shapes } if colliders.len() > max_shapes.max(1) => Some(format!(
                    "{} shapes for max_colliders={}: every merge left would make a box much larger than the \
                     parts it covers, so they stay apart (raise max_colliders, or cover a cluster with mw.collider)",
                    colliders.len(),
                    max_shapes.max(1)
                )),
                _ => None,
            };
            check.collision = Some(collision::CollisionReport {
                mode: mode_str.to_string(),
                shapes: colliders.iter().map(|c| c.to_report()).collect(),
                over_max,
            });
        }

        let instancing = instancing::build_instancing_plan(scene, is_flat_textured);
        if instancing.meshes_saved > 0 {
            check.instancing = Some(instancing.to_report());
        }

        let lightmap_uv = if scene.lightmap_uv {
            let lm = lightmap::build_lightmap_uv_layout(scene, Some(&instancing))?;
            lightmap::apply_lightmap_uv_checks(&lm, &mut check.warnings);
            check.lightmap_uv = Some(lm.to_report());
            Some(lm)
        } else {
            None
        };

        if morph::scene_has_morphs(scene) {
            check.morphs = Some(morph::collect_morph_reports(scene));
        }

        let lod_levels = if let Some(ref lod_cfg) = scene.lod {
            let levels = lod::build_lod_chain(scene, lod_cfg, explicit_far);
            check.lod = Some(
                levels
                    .iter()
                    .map(|lv| lod::LodLevelReport {
                        level: lv.level,
                        ratio: lv.ratio,
                        triangles: lv.triangles,
                        switch_distance_m: lv.switch_distance_m,
                        file: Some(format!("{}{}.glb", asset.name, lv.suffix)),
                    })
                    .collect(),
            );
            levels
        } else {
            Vec::new()
        };

        Ok(Self {
            colliders,
            instancing,
            lightmap_uv,
            lod_levels,
        })
    }

    fn extras(&self) -> GltfGameExtras<'_> {
        GltfGameExtras {
            colliders: &self.colliders,
            lightmap_uv: self.lightmap_uv.as_ref(),
            instancing: Some(&self.instancing),
            lod_levels: &self.lod_levels,
            dense_morphs: false,
        }
    }

    fn lod_far_scene(&self) -> Option<&scene::SceneMesh> {
        if self.lod_levels.len() >= 2 {
            self.lod_levels.last().map(|lv| &lv.scene)
        } else {
            None
        }
    }
}

fn compose_sheet_column(
    top: &render::RenderedImage,
    bottom: &render::RenderedImage,
) -> render::RenderedImage {
    let w = top.width;
    let h = top.height + bottom.height;
    let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
    rgb.extend_from_slice(&top.rgb);
    rgb.extend_from_slice(&bottom.rgb);
    render::RenderedImage {
        width: w,
        height: h,
        rgb,
    }
}

fn append_game_sheet_columns(
    sheet: &mut Option<render::RenderedImage>,
    scene: &scene::SceneMesh,
    bundle: &GameBuildBundle,
) {
    let Some(base_sheet) = sheet.take() else {
        return;
    };
    let has_col = !bundle.colliders.is_empty();
    let has_lod = bundle.lod_levels.len() >= 2;
    let has_morphs = morph::scene_has_morphs(scene);
    if !has_col && !has_lod && !has_morphs {
        *sheet = Some(base_sheet);
        return;
    }

    const TILE: u32 = 512;
    let mut combined = base_sheet;
    let active_count = usize::from(has_col) + usize::from(has_lod) + usize::from(has_morphs);

    if active_count == 3 {
        let col_fl = collision::render_collision_tile(scene, &bundle.colliders, TILE, false);
        let col_top = collision::render_collision_tile(scene, &bundle.colliders, TILE, true);
        combined = render::compose_side_by_side(&combined, &compose_sheet_column(&col_fl, &col_top));
        let lod_t = lod::render_lod_tile(&bundle.lod_levels, TILE);
        let morph_t = morph::render_morphs_tile(scene, TILE, false);
        combined = render::compose_side_by_side(&combined, &compose_sheet_column(&lod_t, &morph_t));
    } else if active_count == 2 {
        let mut tiles = Vec::with_capacity(2);
        if has_col {
            tiles.push(collision::render_collision_tile(scene, &bundle.colliders, TILE, false));
        }
        if has_lod {
            tiles.push(lod::render_lod_tile(&bundle.lod_levels, TILE));
        }
        if has_morphs {
            tiles.push(morph::render_morphs_tile(scene, TILE, false));
        }
        combined = render::compose_side_by_side(&combined, &compose_sheet_column(&tiles[0], &tiles[1]));
    } else if has_col {
        let col_fl = collision::render_collision_tile(scene, &bundle.colliders, TILE, false);
        let col_top = collision::render_collision_tile(scene, &bundle.colliders, TILE, true);
        combined = render::compose_side_by_side(&combined, &compose_sheet_column(&col_fl, &col_top));
    } else if has_morphs {
        let m_fl = morph::render_morphs_tile(scene, TILE, false);
        let m_left = morph::render_morphs_tile(scene, TILE, true);
        combined = render::compose_side_by_side(&combined, &compose_sheet_column(&m_fl, &m_left));
    } else if has_lod {
        let lod_t = lod::render_lod_tile(&bundle.lod_levels, TILE);
        let mut blank = render::RenderedImage {
            width: TILE,
            height: TILE,
            rgb: vec![226_u8; (TILE as usize) * (TILE as usize) * 3],
        };
        for px in blank.rgb.chunks_exact_mut(3) {
            px.copy_from_slice(&[226, 229, 234]);
        }
        combined = render::compose_side_by_side(&combined, &compose_sheet_column(&lod_t, &blank));
    }

    *sheet = Some(combined);
}

fn export_lod_scene_glb(
    lv_scene: &scene::SceneMesh,
    style: StyleKind,
    toon_cfg: Option<&toon::ToonConfig>,
    edge_rounding_m: f64,
    build_seed: i64,
    flat_atlas: Option<&TextureAtlas>,
) -> Result<Vec<u8>, String> {
    let lm_opt = if lv_scene.lightmap_uv {
        Some(lightmap::build_lightmap_uv_layout(lv_scene, None)?)
    } else {
        None
    };
    let extras = GltfGameExtras {
        colliders: &[],
        lightmap_uv: lm_opt.as_ref(),
        instancing: None,
        lod_levels: &[],
        dense_morphs: lv_scene.dense_morphs,
    };
    match style {
        StyleKind::Neutral => Ok(export_glb_neutral_and_extras(lv_scene, &extras)),
        StyleKind::Painted => {
            if lv_scene.materials == tiled::MaterialMode::Tiled {
                let (ts, _, _) = tiled::bake_tiled_texture_set(
                    lv_scene,
                    true,
                    lv_scene.painted.lit,
                    &lv_scene.painted,
                    BakeQuality::Draft,
                    build_seed,
                )?;
                return Ok(export_glb_with_tiled_and_extras(
                    lv_scene,
                    &ts,
                    &[],
                    &extras,
                    None,
                ));
            }
            let (ps, _) = bake_painted_texture_set(
                lv_scene,
                BakeQuality::Draft,
                edge_rounding_m,
                build_seed,
            )?;
            Ok(export_glb_with_painted_and_extras(lv_scene, &ps, &extras))
        }
        StyleKind::Realistic => {
            if lv_scene.materials == tiled::MaterialMode::Tiled {
                let (ts, _, _) = tiled::bake_tiled_texture_set(
                    lv_scene,
                    false,
                    true,
                    &lv_scene.painted,
                    BakeQuality::Draft,
                    build_seed,
                )?;
                return Ok(export_glb_with_tiled_and_extras(
                    lv_scene,
                    &ts,
                    &[],
                    &extras,
                    None,
                ));
            }
            let (ps, _) = bake_pbr_texture_set(
                lv_scene,
                BakeQuality::Draft,
                edge_rounding_m,
                build_seed,
            )?;
            Ok(export_glb_with_pbr_and_extras(lv_scene, &ps, &extras))
        }
        StyleKind::Toon => {
            let cfg = toon_cfg.cloned().unwrap_or_default().resolved_for_scene(lv_scene);
            // Slice 11b: levels of detail keep their hulls only (no contact lines).
            let outs = outline::build_outline_scene_opts(lv_scene, &cfg, false);
            Ok(export_glb_with_toon_atlas_and_extras(
                lv_scene,
                &cfg,
                &outs,
                None,
                &extras,
            ))
        }
        StyleKind::Flat => {
            let empty = TextureAtlas::empty();
            let a = flat_atlas.unwrap_or(&empty);
            Ok(export_glb_with_atlas_and_extras(lv_scene, a, &extras))
        }
    }
}

impl BuildArtifacts {
    pub fn check_json(&self) -> Result<String, String> {
        serde_json::to_string(&self.check)
            .map_err(|e| format!("Failed to serialize check report: {e}"))
    }
}

/// Build meshes, run checks, and (if ok) render requested views, filmstrips, and export GLB.
pub fn build_asset(asset: &Asset, render_mode: RenderMode) -> Result<BuildArtifacts, String> {
    build_asset_with_far_and_beside(asset, None, render_mode, None)
}

/// Build meshes, run checks, and (if ok) render requested views (with optional reference picture) and export GLB.
pub fn build_asset_with_beside(
    asset: &Asset,
    render_mode: RenderMode,
    beside: Option<&BesideConfig>,
) -> Result<BuildArtifacts, String> {
    build_asset_with_far_and_beside(asset, None, render_mode, beside)
}

/// Build near (and optional far) meshes, run checks, and (if ok) render requested views and export GLB(s).
pub fn build_asset_with_far(
    asset: &Asset,
    far_asset: Option<&Asset>,
    render_mode: RenderMode,
) -> Result<BuildArtifacts, String> {
    build_asset_with_far_and_beside(asset, far_asset, render_mode, None)
}

/// Build near (and optional far) meshes, run checks, and (if ok) render requested views (with optional reference picture) and export GLB(s).
pub fn build_asset_with_far_and_beside(
    asset: &Asset,
    far_asset: Option<&Asset>,
    render_mode: RenderMode,
    beside: Option<&BesideConfig>,
) -> Result<BuildArtifacts, String> {
    build_asset_with_options(
        asset,
        far_asset,
        render_mode,
        beside,
        BuildOptions::default(),
    )
}

/// Build near (and optional far) meshes with explicit style/quality overrides.
pub fn build_asset_with_options(
    asset: &Asset,
    far_asset: Option<&Asset>,
    render_mode: RenderMode,
    beside: Option<&BesideConfig>,
    options: BuildOptions,
) -> Result<BuildArtifacts, String> {
    build_asset_with_look(asset, far_asset, render_mode, beside, options, None)
}

/// Build near (and optional far) meshes with explicit style/quality/look overrides.
pub fn build_asset_with_look(
    asset: &Asset,
    far_asset: Option<&Asset>,
    render_mode: RenderMode,
    beside: Option<&BesideConfig>,
    options: BuildOptions,
    look_override: Option<&LookConfig>,
) -> Result<BuildArtifacts, String> {
    // A build-time `look` override replaces the asset's own style (as `--style` does), so an
    // asset written with `style="neutral"` can still be built in any look; only a script that
    // sets both `style="neutral"` and `look=` itself, or `--style neutral` with `--look`, errors.
    let is_neutral = match options.style_override {
        Some(StyleKind::Neutral) => true,
        Some(_) => false,
        None => look_override.is_none() && asset.style == StyleKind::Neutral,
    };
    if is_neutral {
        // Slice 27c: `--style neutral` (an export mode for games that shade their own look) on a
        // script that sets `look=` sets the script's look aside and says so in the report. A look
        // given with it on the command line, or a script that sets both itself, is still an error.
        let set_aside = options.style_override == Some(StyleKind::Neutral)
            && look_override.is_none()
            && asset.style != StyleKind::Neutral
            && asset.look.is_some();
        if look_override.is_some() || (asset.look.is_some() && !set_aside) {
            return Err(
                "look: cannot combine look= with style='neutral'; 'neutral' is an export mode, not a look"
                    .to_string(),
            );
        }
        if set_aside {
            let mut plain = asset.clone();
            plain.look = None;
            let mut art = build_asset_legacy(&plain, far_asset, render_mode, beside, options, None)?;
            art.check.look_set_aside = asset.look.as_ref().map(|l| l.preset.clone());
            return Ok(art);
        }
        return build_asset_legacy(asset, far_asset, render_mode, beside, options, None);
    }

    let effective_look = if let Some(lo) = look_override {
        lo.validate()?;
        lo.clone()
    } else if let Some(st) = options.style_override {
        LookConfig::from_legacy(st, &asset.painted, asset.toon.as_ref())
    } else if let Some(ref al) = asset.look {
        al.validate()?;
        al.clone()
    } else {
        LookConfig::from_legacy(asset.style, &asset.painted, asset.toon.as_ref())
    };

    // Slice 27b: shape dials change the asset itself; every pipeline below then builds the
    // shaped asset with the look's other dials. The strips shape each of their tiles.
    if effective_look.shape.any() && !matches!(render_mode, RenderMode::Dial(_) | RenderMode::Looks) {
        let inner = effective_look.without_shape();
        if let Some((shaped, summary)) = shape_dials::shape_asset_for_look(asset, &effective_look.shape, &inner)? {
            let far_shaped = far_asset.and_then(|f| shape_dials::shape_far(f, &summary));
            let far_eff = far_shaped.as_ref().or(far_asset);
            let mut art =
                build_asset_with_look(&shaped, far_eff, render_mode, beside, options, Some(&inner))?;
            art.check.look = Some(effective_look.to_report());
            art.check.shape = Some(summary.to_report(&effective_look.shape));
            return Ok(art);
        }
    }

    // Handle `--render "dial: <name>"` and `--render "looks"` strip views.
    if let RenderMode::Dial(ref dial_name) = render_mode {
        let t_mesh = Instant::now();
        let (scene_mesh, _) = asset.build_scene_mesh_for_look(&effective_look)?;
        let mut check = run_checks(asset, &scene_mesh, None);
        check.style = Some(effective_look.preset.clone());
        check.look = Some(effective_look.to_report());
        let mesh_ms = t_mesh.elapsed().as_secs_f64() * 1000.0;
        if !check.ok {
            return Ok(BuildArtifacts {
                check,
                glb: None,
                far_glb: None,
                lod_glbs: Vec::new(),
                png: None,
                sheet_png: None,
                filmstrips: Vec::new(),
                mesh_ms,
                bake_ms: 0.0,
                bake_stages_ms: Vec::new(),
                render_ms: 0.0,
                encode_ms: 0.0,
                render_tiles_ms: Vec::new(),
                export_ms: 0.0,
            });
        }
        let t_render = Instant::now();
        let strip = render_dial_strip(
            asset,
            &effective_look,
            dial_name,
            options.quality,
            options.build_seed,
        )?;
        let render_ms = t_render.elapsed().as_secs_f64() * 1000.0;
        let t_enc = Instant::now();
        let png = Some(strip.encode_png()?);
        let encode_ms = t_enc.elapsed().as_secs_f64() * 1000.0;
        // Also export GLB using the asset's effective look (render_mode = None)
        let glb_art = build_asset_with_look(
            asset,
            far_asset,
            RenderMode::None,
            None,
            options,
            Some(&effective_look),
        )?;
        return Ok(BuildArtifacts {
            check: glb_art.check,
            glb: glb_art.glb,
            far_glb: glb_art.far_glb,
            lod_glbs: glb_art.lod_glbs,
            png,
            sheet_png: None,
            filmstrips: Vec::new(),
            mesh_ms,
            bake_ms: glb_art.bake_ms,
            bake_stages_ms: glb_art.bake_stages_ms,
            render_ms,
            encode_ms,
            render_tiles_ms: vec![(format!("dial: {dial_name}"), render_ms)],
            export_ms: glb_art.export_ms,
        });
    }

    if render_mode == RenderMode::Looks {
        let t_mesh = Instant::now();
        let (scene_mesh, _) = asset.build_scene_mesh_for_look(&effective_look)?;
        let mut check = run_checks(asset, &scene_mesh, None);
        check.style = Some(effective_look.preset.clone());
        check.look = Some(effective_look.to_report());
        let mesh_ms = t_mesh.elapsed().as_secs_f64() * 1000.0;
        if !check.ok {
            return Ok(BuildArtifacts {
                check,
                glb: None,
                far_glb: None,
                lod_glbs: Vec::new(),
                png: None,
                sheet_png: None,
                filmstrips: Vec::new(),
                mesh_ms,
                bake_ms: 0.0,
                bake_stages_ms: Vec::new(),
                render_ms: 0.0,
                encode_ms: 0.0,
                render_tiles_ms: Vec::new(),
                export_ms: 0.0,
            });
        }
        let t_render = Instant::now();
        let strip = render_looks_strip(asset, &effective_look, options.quality, options.build_seed)?;
        let render_ms = t_render.elapsed().as_secs_f64() * 1000.0;
        let t_enc = Instant::now();
        let png = Some(strip.encode_png()?);
        let encode_ms = t_enc.elapsed().as_secs_f64() * 1000.0;
        let glb_art = build_asset_with_look(
            asset,
            far_asset,
            RenderMode::None,
            None,
            options,
            Some(&effective_look),
        )?;
        return Ok(BuildArtifacts {
            check: glb_art.check,
            glb: glb_art.glb,
            far_glb: glb_art.far_glb,
            lod_glbs: glb_art.lod_glbs,
            png,
            sheet_png: None,
            filmstrips: Vec::new(),
            mesh_ms,
            bake_ms: glb_art.bake_ms,
            bake_stages_ms: glb_art.bake_stages_ms,
            render_ms,
            encode_ms,
            render_tiles_ms: vec![("looks".to_string(), render_ms)],
            export_ms: glb_art.export_ms,
        });
    }

    // Exact match to one of the four presets (without `pipeline="dials"`): the style pipeline,
    // byte-identical to `style=`. Slice 27c's first half keeps this route while the dial pipeline
    // takes over each export family (`look_export.rs`: flat, toon or atlas by declared switch
    // points); deleting it is the second half .
    if let Some(legacy_kind) = effective_look.exact_legacy {
        let mut leg_opts = options;
        leg_opts.style_override = Some(legacy_kind);
        let mut art = build_asset_legacy(
            asset,
            far_asset,
            render_mode,
            beside,
            leg_opts,
            Some(&effective_look),
        )?;
        if (look_override.is_some() || asset.look.is_some()) && art.check.style.is_none() {
            art.check.style = Some(effective_look.preset.clone());
        }
        return Ok(art);
    }

    // The dial pipeline, for any turned dial, mix, custom look or `pipeline="dials"`.
    build_asset_unified_look(
        asset,
        far_asset,
        render_mode,
        beside,
        options,
        &effective_look,
    )
}

#[allow(clippy::too_many_arguments)]
fn finish_tiled_build(
    asset: &Asset,
    scene_mesh: &scene::SceneMesh,
    moved_scene: Option<&scene::SceneMesh>,
    eff_far_asset: Option<&Asset>,
    eff_far_scene_ref: Option<&scene::SceneMesh>,
    game_bundle: &GameBuildBundle,
    mut check: CheckOutput,
    is_painted: bool,
    lit: bool,
    painted_cfg: &painted::PaintedConfig,
    lod_style: StyleKind,
    edge_rounding_m: f64,
    options: BuildOptions,
    render_mode: RenderMode,
    beside: Option<&BesideConfig>,
    look_for_report: Option<&LookConfig>,
    mesh_ms: f64,
) -> Result<BuildArtifacts, String> {
    let (tiled_set, bake_ms, bake_stages_ms) = tiled::bake_tiled_texture_set(
        scene_mesh,
        is_painted,
        lit,
        painted_cfg,
        options.quality,
        options.build_seed,
    )?;

    tiled::apply_tiled_checks(&mut check, scene_mesh, &tiled_set, options.quality);

    let far_metrics = match (eff_far_asset, eff_far_scene_ref) {
        (Some(fa), Some(fs)) => {
            let m = compute_far_metrics_with_atlas(scene_mesh, fs, None);
            apply_far_checks(&mut check, fa, fs, m);
            Some(m)
        }
        (None, Some(fs)) => {
            let m = compute_far_metrics_with_atlas(scene_mesh, fs, None);
            apply_far_checks(&mut check, asset, fs, m);
            Some(m)
        }
        _ => None,
    };

    if !check.ok {
        expect::finalize_check_output(&mut check, asset);
        return Ok(BuildArtifacts {
            check,
            glb: None,
            far_glb: None,
            lod_glbs: Vec::new(),
            png: None,
            sheet_png: None,
            filmstrips: Vec::new(),
            mesh_ms,
            bake_ms,
            bake_stages_ms,
            render_ms: 0.0,
            encode_ms: 0.0,
            render_tiles_ms: Vec::new(),
            export_ms: 0.0,
        });
    }

    let t_render = Instant::now();
    let mut render_out = tiled_render::render_tiled_mode(
        scene_mesh,
        moved_scene,
        eff_far_scene_ref,
        far_metrics,
        &tiled_set,
        render_mode.clone(),
        beside,
    )?;
    append_game_sheet_columns(&mut render_out.sheet, scene_mesh, game_bundle);
    if let Some(ref vis) = render_out.visible_parts {
        apply_visibility_for_scene(&mut check, scene_mesh, vis);
        apply_glow_unlit_check(&mut check, scene_mesh, vis);
    }

    let target_clips: Vec<&anim::Clip> = scene_mesh
        .clips
        .iter()
        .filter(|c| render_mode.wants_clip(&c.name))
        .collect();
    let mut tile_timings_ms = render_out.tile_timings_ms;
    let film_images: Vec<(String, render::RenderedImage)> = if target_clips.is_empty() {
        Vec::new()
    } else {
        let rendered: Vec<(String, render::RenderedImage, f64)> = target_clips
            .iter()
            .map(|clip| {
                let (mut img, ms) =
                    film_keys::render_clip_filmstrip_for(scene_mesh, clip, None, &render_mode);
                if render_mode.is_film() {
                    if let Some(b) = beside {
                        img = b.prepend_beside(&img);
                    }
                }
                (clip.name.clone(), img, ms)
            })
            .collect();
        let mut imgs = Vec::with_capacity(rendered.len());
        for (cname, img, ms) in rendered {
            tile_timings_ms.push((format!("film {cname}"), ms));
            imgs.push((cname, img));
        }
        imgs
    };

    let t_encode = Instant::now();
    let (png_res, sheet_res, film_res) = std::thread::scope(|s| {
        let view_ref = render_out.view.as_ref();
        let sheet_ref = render_out.sheet.as_ref();
        let h_view = s.spawn(move || view_ref.map(|img| img.encode_png()).transpose());
        let h_sheet = s.spawn(move || sheet_ref.map(|img| img.encode_png()).transpose());
        let film_handles: Vec<_> = film_images
            .iter()
            .map(|(cname, img)| {
                s.spawn(move || img.encode_png().map(|bytes| (cname.clone(), bytes)))
            })
            .collect();
        let films: Result<Vec<(String, Vec<u8>)>, String> = film_handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect();
        (h_view.join().unwrap(), h_sheet.join().unwrap(), films)
    });
    let png = png_res?;
    let sheet_png = sheet_res?;
    let filmstrips = film_res?;
    let encode_ms = t_encode.elapsed().as_secs_f64() * 1000.0;
    let render_ms = t_render.elapsed().as_secs_f64() * 1000.0;
    if let Some(lk) = look_for_report {
        check.look = Some(lk.to_report());
        if let Some(ref vimg) = render_out.view {
            check.look_measured =
                Some(measure_look_from_rendered_image(vimg, scene_mesh, lk, 0.0));
        }
    }

    let t_export = Instant::now();
    let glb = export_glb_with_tiled_and_extras(
        scene_mesh,
        &tiled_set,
        &[],
        &game_bundle.extras(),
        look_for_report,
    );
    let far_glb = match eff_far_scene_ref {
        Some(fs) => Some(export_lod_scene_glb(
            fs,
            lod_style,
            None,
            edge_rounding_m,
            options.build_seed,
            None,
        )?),
        None => None,
    };
    let mut lod_glbs = Vec::new();
    if game_bundle.lod_levels.len() > 2 {
        for lv in &game_bundle.lod_levels[1..(game_bundle.lod_levels.len() - 1)] {
            let bytes = export_lod_scene_glb(
                &lv.scene,
                lod_style,
                None,
                edge_rounding_m,
                options.build_seed,
                None,
            )?;
            lod_glbs.push((lv.suffix.clone(), bytes));
        }
    }
    let export_ms = t_export.elapsed().as_secs_f64() * 1000.0;
    expect::finalize_check_output(&mut check, asset);

    Ok(BuildArtifacts {
        check,
        glb: Some(glb),
        far_glb,
        lod_glbs,
        png,
        sheet_png,
        filmstrips,
        mesh_ms,
        bake_ms,
        bake_stages_ms,
        render_ms,
        encode_ms,
        render_tiles_ms: tile_timings_ms,
        export_ms,
    })
}

fn build_asset_unified_look(
    asset: &Asset,
    far_asset: Option<&Asset>,
    render_mode: RenderMode,
    beside: Option<&BesideConfig>,
    options: BuildOptions,
    look: &LookConfig,
) -> Result<BuildArtifacts, String> {
    let t_mesh = Instant::now();
    let (mut scene_mesh, omitted_parts) = asset.build_scene_mesh_for_look(look)?;
    if options.quality == BakeQuality::Final {
        settle::upgrade_final_quality_ropes(&mut scene_mesh);
    }
    let moved_scene = if scene_mesh.has_joints() {
        Some(asset.build_moved_scene_mesh_for_look(look)?)
    } else {
        None
    };
    // Slice 9c: a film spec may carry a sampling ("strike: keys"); check the clip name only.
    render_mode.check_clips(&scene_mesh.asset_name, &scene_mesh.clips)?;
    let auto_far_owned = if far_asset.is_none() && asset.far_auto {
        let fb = asset.far_budget.unwrap_or(150);
        Some(reduce::generate_auto_far_asset(asset, &scene_mesh, fb)?)
    } else {
        None
    };
    let eff_far_asset = far_asset.or(auto_far_owned.as_ref());
    let far_scene = match eff_far_asset {
        Some(fa) => Some(fa.build_scene_mesh_for_look(look)?.0),
        None => None,
    };

    let radius = scene_bounding_radius(&scene_mesh);
    let outlines = build_look_outlines(&scene_mesh, look, radius, options.build_seed);
    let outline_tris = outline::total_outline_triangles(&outlines);

    let mut check = run_checks(asset, &scene_mesh, moved_scene.as_ref());
    apply_glass_thin_check(&mut check, &scene_mesh);
    apply_image_and_decal_checks(&mut check, &scene_mesh, options.quality);
    apply_outline_budget_check(&mut check, asset, outline_tris);
    check.style = Some(look.preset.clone());
    check.look = Some(look.to_report());
    check.omitted_parts = omitted_parts;

    // Slice 27c: which glTF family this look writes (flat, toon or atlas).
    let family = look_export::look_export(look);
    let game_bundle = GameBuildBundle::prepare(
        asset,
        &scene_mesh,
        far_scene.as_ref(),
        family == look_export::LookExport::Flat,
        &mut check,
    )?;
    let eff_far_scene_ref = far_scene.as_ref().or_else(|| game_bundle.lod_far_scene());
    let flat_family = if family == look_export::LookExport::Flat {
        let (sc, atlas) = look_export::flat_export_scene(&scene_mesh, look, options.quality, options.build_seed)?;
        check.textures = atlas.reports();
        check.texture_bytes = atlas.total_bytes();
        Some((sc, atlas))
    } else {
        None
    };
    let toon_family = if family == look_export::LookExport::Toon {
        let fam = look_export::toon_export_scene(&scene_mesh, look, options.quality, options.build_seed)?;
        check.toon = Some(toon::ToonReport::from_config(&fam.1, outline_tris));
        Some(fam)
    } else {
        None
    };
    let mesh_ms = t_mesh.elapsed().as_secs_f64() * 1000.0;

    if family == look_export::LookExport::Atlas
        && scene_mesh.materials == tiled::MaterialMode::Tiled
    {
        let is_painted = look.exports_unlit()
            || look.painted_lit
            || look.strokes >= 0.25
            || look.preset == "painted";
        let lit = if is_painted {
            look.painted_lit || !look.exports_unlit()
        } else {
            true
        };
        let mut pcfg = scene_mesh.painted.clone();
        pcfg.lit = lit;
        pcfg.strokes = look.strokes.max(0.0);
        pcfg.edges = look.edges.max(0.0);
        pcfg.warmth = look.warmth.max(0.0);
        let lod_style = if is_painted {
            StyleKind::Painted
        } else {
            StyleKind::Realistic
        };
        return finish_tiled_build(
            asset,
            &scene_mesh,
            moved_scene.as_ref(),
            eff_far_asset,
            eff_far_scene_ref,
            &game_bundle,
            check,
            is_painted,
            lit,
            &pcfg,
            lod_style,
            look.rounding,
            options,
            render_mode,
            beside,
            Some(look),
            mesh_ms,
        );
    }

    let requested_size = crate::texels::atlas_dims(&scene_mesh, options.quality).0;
    let (tex_set, bake_ms, bake_stages_ms) =
        bake_look_texture_set(&scene_mesh, look, options.quality, options.build_seed, true)?;
    if family == look_export::LookExport::Atlas {
        apply_pbr_checks(&mut check, asset, &tex_set.pbr, requested_size);
        crate::texels::apply_large_set_checks(&mut check, &scene_mesh, &tex_set.pbr.layout, options.quality);
        apply_cutout_fringe_check(&mut check, &scene_mesh, &tex_set.pbr);
        crate::cutout_density::apply_cutout_density_check(&mut check, &scene_mesh, &tex_set.pbr.layout);
    }

    let far_metrics = match (eff_far_asset, eff_far_scene_ref) {
        (Some(fa), Some(fs)) => {
            let m = compute_far_metrics_with_atlas(&scene_mesh, fs, None);
            apply_far_checks(&mut check, fa, fs, m);
            Some(m)
        }
        (None, Some(fs)) => {
            let m = compute_far_metrics_with_atlas(&scene_mesh, fs, None);
            apply_far_checks(&mut check, asset, fs, m);
            Some(m)
        }
        _ => None,
    };

    if !check.ok {
        expect::finalize_check_output(&mut check, asset);
        return Ok(BuildArtifacts {
            check,
            glb: None,
            far_glb: None,
            lod_glbs: Vec::new(),
            png: None,
            sheet_png: None,
            filmstrips: Vec::new(),
            mesh_ms,
            bake_ms,
            bake_stages_ms,
            render_ms: 0.0,
            encode_ms: 0.0,
            render_tiles_ms: Vec::new(),
            export_ms: 0.0,
        });
    }

    // The toon family keeps the toon sheet's checks (`toon_banding`, `outline_gap`).
    if let (Some((tsc, tcfg, tatlas)), true) = (toon_family.as_ref(), render_mode == RenderMode::Sheet) {
        let frame = render::SceneFrame::from_scenes(&scene_mesh, moved_scene.as_ref(), 30.0, 1.12);
        let diag = toon::toon_sheet_diagnostics(tsc, tcfg, &outlines, frame, tatlas.as_ref());
        apply_toon_view_checks(&mut check, &scene_mesh, &diag);
    }

    let t_render = Instant::now();
    let (mut render_out, look_measured) = render_look_mode(
        &scene_mesh,
        moved_scene.as_ref(),
        eff_far_scene_ref,
        far_metrics,
        &tex_set,
        &outlines,
        render_mode.clone(),
        beside,
    )?;
    check.look_measured = Some(look_measured);
    append_game_sheet_columns(&mut render_out.sheet, &scene_mesh, &game_bundle);
    if let Some(ref vis) = render_out.visible_parts {
        apply_visibility_for_scene(&mut check, &scene_mesh, vis);
        apply_glow_unlit_check(&mut check, &scene_mesh, vis);
    }
    // Slice 27c: glass hidden inside other parts (`transparent_inside`), as the painted and PBR
    // pipelines check it, from five small views.
    if family == look_export::LookExport::Atlas {
        let trans_stats =
            pbr::measure_transparent_inside_views(&scene_mesh, moved_scene.as_ref(), &tex_set.pbr);
        if !trans_stats.is_empty() {
            apply_transparent_inside_check(&mut check, &scene_mesh, &trans_stats);
        }
    }

    // As the style pipelines do (slice 9c): film specs may sample key times ("strike: keys").
    let target_clips: Vec<&anim::Clip> = scene_mesh
        .clips
        .iter()
        .filter(|c| render_mode.wants_clip(&c.name))
        .collect();
    let mut tile_timings_ms = render_out.tile_timings_ms;
    let film_images: Vec<(String, render::RenderedImage)> = if target_clips.is_empty() {
        Vec::new()
    } else {
        let rendered: Vec<(String, render::RenderedImage, f64)> = target_clips
            .iter()
            .map(|clip| {
                let (mut img, ms) =
                    film_keys::render_clip_filmstrip_for(&scene_mesh, clip, None, &render_mode);
                if render_mode.is_film() {
                    if let Some(b) = beside {
                        img = b.prepend_beside(&img);
                    }
                }
                (clip.name.clone(), img, ms)
            })
            .collect();
        let mut imgs = Vec::with_capacity(rendered.len());
        for (cname, img, ms) in rendered {
            tile_timings_ms.push((format!("film {cname}"), ms));
            imgs.push((cname, img));
        }
        imgs
    };

    let t_encode = Instant::now();
    let (png_res, sheet_res, film_res) = std::thread::scope(|s| {
        let view_ref = render_out.view.as_ref();
        let sheet_ref = render_out.sheet.as_ref();
        let h_view = s.spawn(move || view_ref.map(|img| img.encode_png()).transpose());
        let h_sheet = s.spawn(move || sheet_ref.map(|img| img.encode_png()).transpose());
        let film_handles: Vec<_> = film_images
            .iter()
            .map(|(cname, img)| {
                s.spawn(move || img.encode_png().map(|bytes| (cname.clone(), bytes)))
            })
            .collect();
        let films: Result<Vec<(String, Vec<u8>)>, String> = film_handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect();
        (h_view.join().unwrap(), h_sheet.join().unwrap(), films)
    });
    let png = png_res?;
    let sheet_png = sheet_res?;
    let filmstrips = film_res?;
    let encode_ms = t_encode.elapsed().as_secs_f64() * 1000.0;
    let render_ms = t_render.elapsed().as_secs_f64() * 1000.0;

    let t_export = Instant::now();
    let glb = match (&flat_family, &toon_family) {
        (Some((sc, atlas)), _) => look_export::export_flat(sc, atlas, look, &outlines, &game_bundle.extras()),
        (_, Some((sc, cfg, tatlas))) => {
            export_glb_with_toon_atlas_and_extras(sc, cfg, &outlines, tatlas.as_ref(), &game_bundle.extras())
        }
        _ => export_glb_with_look_and_extras(&scene_mesh, &tex_set, &outlines, &game_bundle.extras()),
    };
    morph_sparse::populate_glb_morph_reports(&glb, &scene_mesh, &mut check);
    let family_style = match family {
        look_export::LookExport::Flat => Some(StyleKind::Flat),
        look_export::LookExport::Toon => Some(StyleKind::Toon),
        look_export::LookExport::Atlas => None,
    };
    let family_toon = toon_family.as_ref().map(|f| &f.1);
    let far_glb = match eff_far_scene_ref {
        Some(fs) if family_style.is_some() => Some(export_lod_scene_glb(
            fs,
            family_style.unwrap(),
            family_toon,
            look.rounding,
            options.build_seed,
            None,
        )?),
        Some(fs) => {
            let (f_tex, _, _) =
                bake_look_texture_set(fs, look, BakeQuality::Draft, options.build_seed, true)?;
            let fr = scene_bounding_radius(fs);
            let f_out = build_look_outlines(fs, look, fr, options.build_seed);
            Some(export_glb_with_look_and_extras(
                fs,
                &f_tex,
                &f_out,
                &GltfGameExtras::default(),
            ))
        }
        None => None,
    };
    let mut lod_glbs = Vec::new();
    if game_bundle.lod_levels.len() > 2 && family_style.is_some() {
        for lv in &game_bundle.lod_levels[1..(game_bundle.lod_levels.len() - 1)] {
            let bytes = export_lod_scene_glb(
                &lv.scene,
                family_style.unwrap(),
                family_toon,
                look.rounding,
                options.build_seed,
                None,
            )?;
            lod_glbs.push((lv.suffix.clone(), bytes));
        }
    } else if game_bundle.lod_levels.len() > 2 {
        for lv in &game_bundle.lod_levels[1..(game_bundle.lod_levels.len() - 1)] {
            let (l_tex, _, _) = bake_look_texture_set(
                &lv.scene,
                look,
                BakeQuality::Draft,
                options.build_seed,
                true,
            )?;
            let lr = scene_bounding_radius(&lv.scene);
            let l_out = build_look_outlines(&lv.scene, look, lr, options.build_seed);
            let bytes = export_glb_with_look_and_extras(
                &lv.scene,
                &l_tex,
                &l_out,
                &GltfGameExtras::default(),
            );
            lod_glbs.push((lv.suffix.clone(), bytes));
        }
    }
    let export_ms = t_export.elapsed().as_secs_f64() * 1000.0;
    expect::finalize_check_output(&mut check, asset);

    Ok(BuildArtifacts {
        check,
        glb: Some(glb),
        far_glb,
        lod_glbs,
        png,
        sheet_png,
        filmstrips,
        mesh_ms,
        bake_ms,
        bake_stages_ms,
        render_ms,
        encode_ms,
        render_tiles_ms: tile_timings_ms,
        export_ms,
    })
}

fn build_asset_legacy(
    asset: &Asset,
    far_asset: Option<&Asset>,
    render_mode: RenderMode,
    beside: Option<&BesideConfig>,
    options: BuildOptions,
    look_for_report: Option<&LookConfig>,
) -> Result<BuildArtifacts, String> {
    let t_mesh = Instant::now();
    let effective_style = options.style_override.unwrap_or(asset.style);
    let profile = effective_style.profile();

    // Handle `style="toon"` via the unified `StyleProfile::use_cel_ramp` flag.
    if profile.use_cel_ramp {
        let (mut scene_mesh, omitted_parts) = asset.build_scene_mesh_for_style(StyleKind::Toon)?;
        let toon_cfg = asset
            .toon
            .clone()
            .unwrap_or_default()
            .resolved_for_scene(&scene_mesh);
        let mut moved_scene = if scene_mesh.has_joints() {
            Some(asset.build_moved_scene_mesh_for_style(StyleKind::Toon)?)
        } else {
            None
        };
        render_mode.check_clips(&scene_mesh.asset_name, &scene_mesh.clips)?;
        let auto_far_owned = if far_asset.is_none() && asset.far_auto {
            let fb = asset.far_budget.unwrap_or(150);
            Some(reduce::generate_auto_far_asset(asset, &scene_mesh, fb)?)
        } else {
            None
        };
        let eff_far_asset = far_asset.or(auto_far_owned.as_ref());
        let mut far_scene = match eff_far_asset {
            Some(fa) => Some(fa.build_scene_mesh_for_style(StyleKind::Toon)?.0),
            None => None,
        };
        let mut outlines = build_outline_scene(&scene_mesh, &toon_cfg);
        let mut check = run_checks(asset, &scene_mesh, moved_scene.as_ref());
        // Slice 11b: contact lines never take an asset over its budget; the hulls alone remain.
        let mut contact_left_out: Option<usize> = None;
        if let Some(budget) = asset.budget {
            let with_lines = outline::total_outline_triangles(&outlines);
            if check.triangles + with_lines > budget {
                let hulls = outline::build_outline_scene_opts(&scene_mesh, &toon_cfg, false);
                let left_out = with_lines.saturating_sub(outline::total_outline_triangles(&hulls));
                if left_out > 0 {
                    contact_left_out = Some(left_out);
                }
                outlines = hulls;
            }
        }
        apply_glass_thin_check(&mut check, &scene_mesh);
        apply_image_and_decal_checks(&mut check, &scene_mesh, options.quality);
        apply_toon_metadata_and_budget(&mut check, asset, &toon_cfg, &outlines, omitted_parts);
        if let Some(t) = check.toon.as_mut() {
            t.contact_lines_left_out = contact_left_out;
        }
        let game_bundle = GameBuildBundle::prepare(
            asset,
            &scene_mesh,
            far_scene.as_ref(),
            false,
            &mut check,
        )?;
        // Apply localized `mw.near` deposits as crisp cartoon colour bands AFTER building
        // watertight outlines so hulls remain crack-free with zero extra outline triangles.
        apply_toon_deposits_to_scene(&mut scene_mesh);
        crate::stain::apply_flat_or_toon_stains_to_scene(&mut scene_mesh, true);
        crate::layers::apply_layers_to_scene(&mut scene_mesh, true);
        if let Some(ref mut ms) = moved_scene {
            apply_toon_deposits_to_scene(ms);
            crate::stain::apply_flat_or_toon_stains_to_scene(ms, true);
            crate::layers::apply_layers_to_scene(ms, true);
        }
        if let Some(ref mut fs) = far_scene {
            apply_toon_deposits_to_scene(fs);
            crate::stain::apply_flat_or_toon_stains_to_scene(fs, true);
            crate::layers::apply_layers_to_scene(fs, true);
        }
        let eff_far_scene_ref = far_scene.as_ref().or_else(|| game_bundle.lod_far_scene());
        let mesh_ms = t_mesh.elapsed().as_secs_f64() * 1000.0;

        let far_metrics = match (eff_far_asset, eff_far_scene_ref) {
            (Some(fa), Some(fs)) => {
                let m = compute_far_metrics_with_atlas(&scene_mesh, fs, None);
                apply_far_checks(&mut check, fa, fs, m);
                Some(m)
            }
            (None, Some(fs)) => {
                let m = compute_far_metrics_with_atlas(&scene_mesh, fs, None);
                apply_far_checks(&mut check, asset, fs, m);
                Some(m)
            }
            _ => None,
        };

        if !check.ok {
            expect::finalize_check_output(&mut check, asset);
            return Ok(BuildArtifacts {
                check,
                glb: None,
                far_glb: None,
                lod_glbs: Vec::new(),
                png: None,
                sheet_png: None,
                filmstrips: Vec::new(),
                mesh_ms,
                bake_ms: 0.0,
                bake_stages_ms: Vec::new(),
                render_ms: 0.0,
                encode_ms: 0.0,
                render_tiles_ms: Vec::new(),
                export_ms: 0.0,
            });
        }

        let (toon_atlas, toon_bake_ms) =
            if scene_has_decals(&scene_mesh) || scene_has_image_materials(&scene_mesh) {
                let tb = Instant::now();
                let sa = bake_simple_color_atlas(&scene_mesh, true, options.quality, options.build_seed)?;
                crate::texels::apply_text_readability_check(&mut check, &scene_mesh, &sa.layout, options.quality);
                let ms = tb.elapsed().as_secs_f64() * 1000.0;
                if sa.mesh_uses_atlas.iter().any(|&u| u) {
                    (Some(sa), ms)
                } else {
                    (None, 0.0)
                }
            } else {
                (None, 0.0)
            };

        let t_render = Instant::now();
        let toon_render = render_toon_mode_with_atlas(
            &scene_mesh,
            moved_scene.as_ref(),
            eff_far_scene_ref,
            far_metrics,
            &toon_cfg,
            &outlines,
            render_mode.clone(),
            beside,
            toon_atlas.as_ref(),
        )?;
        let mut render_out = toon_render.render;
        append_game_sheet_columns(&mut render_out.sheet, &scene_mesh, &game_bundle);
        if let Some(ref vis) = render_out.visible_parts {
            apply_visibility_for_scene(&mut check, &scene_mesh, vis);
            apply_glow_unlit_check(&mut check, &scene_mesh, vis);
        }
        if let Some(ref diag) = toon_render.diagnostics {
            apply_toon_view_checks(&mut check, &scene_mesh, diag);
        }

        let target_clips: Vec<&anim::Clip> = scene_mesh
            .clips
            .iter()
            .filter(|c| render_mode.wants_clip(&c.name))
            .collect();
        let mut tile_timings_ms = render_out.tile_timings_ms;
        let film_images: Vec<(String, render::RenderedImage)> = if target_clips.is_empty() {
            Vec::new()
        } else {
            let rendered: Vec<(String, render::RenderedImage, f64)> = target_clips
                .iter()
                .map(|clip| {
                    let (mut img, ms) =
                        film_keys::render_clip_filmstrip_for(&scene_mesh, clip, None, &render_mode);
                    if render_mode.is_film() {
                        if let Some(b) = beside {
                            img = b.prepend_beside(&img);
                        }
                    }
                    (clip.name.clone(), img, ms)
                })
                .collect();
            let mut imgs = Vec::with_capacity(rendered.len());
            for (cname, img, ms) in rendered {
                tile_timings_ms.push((format!("film {cname}"), ms));
                imgs.push((cname, img));
            }
            imgs
        };

        let t_encode = Instant::now();
        let (png_res, sheet_res, film_res) = std::thread::scope(|s| {
            let view_ref = render_out.view.as_ref();
            let sheet_ref = render_out.sheet.as_ref();
            let h_view = s.spawn(move || view_ref.map(|img| img.encode_png()).transpose());
            let h_sheet = s.spawn(move || sheet_ref.map(|img| img.encode_png()).transpose());
            let film_handles: Vec<_> = film_images
                .iter()
                .map(|(cname, img)| {
                    s.spawn(move || img.encode_png().map(|bytes| (cname.clone(), bytes)))
                })
                .collect();
            let films: Result<Vec<(String, Vec<u8>)>, String> = film_handles
                .into_iter()
                .map(|h| h.join().unwrap())
                .collect();
            (h_view.join().unwrap(), h_sheet.join().unwrap(), films)
        });
        let png = png_res?;
        let sheet_png = sheet_res?;
        let filmstrips = film_res?;
        let encode_ms = t_encode.elapsed().as_secs_f64() * 1000.0;
        let render_ms = t_render.elapsed().as_secs_f64() * 1000.0;
        if let Some(lk) = look_for_report {
            check.look = Some(lk.to_report());
            if let Some(ref vimg) = render_out.view {
                check.look_measured = Some(measure_look_from_rendered_image(
                    vimg,
                    &scene_mesh,
                    lk,
                    toon_cfg.outline,
                ));
            }
        }

        let t_export = Instant::now();
        let glb = export_glb_with_toon_atlas_and_extras(
            &scene_mesh,
            &toon_cfg,
            &outlines,
            toon_atlas.as_ref(),
            &game_bundle.extras(),
        );
        morph_sparse::populate_glb_morph_reports(&glb, &scene_mesh, &mut check);
        let far_glb = match eff_far_scene_ref {
            Some(fs) => Some(export_lod_scene_glb(
                fs,
                StyleKind::Toon,
                Some(&toon_cfg),
                profile.edge_rounding_m,
                options.build_seed,
                None,
            )?),
            None => None,
        };
        let mut lod_glbs = Vec::new();
        if game_bundle.lod_levels.len() > 2 {
            for lv in &game_bundle.lod_levels[1..(game_bundle.lod_levels.len() - 1)] {
                let bytes = export_lod_scene_glb(
                    &lv.scene,
                    StyleKind::Toon,
                    Some(&toon_cfg),
                    profile.edge_rounding_m,
                    options.build_seed,
                    None,
                )?;
                lod_glbs.push((lv.suffix.clone(), bytes));
            }
        }
        let export_ms = t_export.elapsed().as_secs_f64() * 1000.0;
        expect::finalize_check_output(&mut check, asset);

        return Ok(BuildArtifacts {
            check,
            glb: Some(glb),
            far_glb,
            lod_glbs,
            png,
            sheet_png,
            filmstrips,
            mesh_ms,
            bake_ms: toon_bake_ms,
            bake_stages_ms: Vec::new(),
            render_ms,
            encode_ms,
            render_tiles_ms: tile_timings_ms,
            export_ms,
        });
    }

    let (mut scene_mesh, _) = asset.build_scene_mesh_for_style(effective_style)?;
    scene_mesh.style = effective_style;
    if options.quality == BakeQuality::Final {
        settle::upgrade_final_quality_ropes(&mut scene_mesh);
    }
    let moved_scene = if scene_mesh.has_joints() {
        let mut ms = asset.build_moved_scene_mesh_for_style(effective_style)?;
        ms.style = effective_style;
        Some(ms)
    } else {
        None
    };
    render_mode.check_clips(&scene_mesh.asset_name, &scene_mesh.clips)?;
    let auto_far_owned = if far_asset.is_none() && asset.far_auto {
        let fb = asset.far_budget.unwrap_or(150);
        Some(reduce::generate_auto_far_asset(asset, &scene_mesh, fb)?)
    } else {
        None
    };
    let eff_far_asset = far_asset.or(auto_far_owned.as_ref());
    let mut far_scene = match eff_far_asset {
        Some(fa) => {
            let mut fs = fa.build_scene_mesh_for_style(effective_style)?.0;
            fs.style = effective_style;
            Some(fs)
        }
        None => None,
    };
    let mut check = run_checks(asset, &scene_mesh, moved_scene.as_ref());
    if !profile.neutral_export {
        apply_glass_thin_check(&mut check, &scene_mesh);
        apply_image_and_decal_checks(&mut check, &scene_mesh, options.quality);
    }
    let is_flat_textured = !profile.neutral_export && !profile.unlit_painted && !profile.bake_pbr_atlas;
    let game_bundle = GameBuildBundle::prepare(
        asset,
        &scene_mesh,
        far_scene.as_ref(),
        is_flat_textured,
        &mut check,
    )?;
    let eff_far_scene_ref = far_scene.as_ref().or_else(|| game_bundle.lod_far_scene());
    let mesh_ms = t_mesh.elapsed().as_secs_f64() * 1000.0;

    if profile.neutral_export {
        check.style = Some(effective_style.as_str().to_string());
        let neutral_mats = collect_neutral_materials(&scene_mesh);
        check.materials = Some(neutral_mats.iter().map(|m| m.to_report()).collect());
        if !scene_mesh.masks.is_empty() {
            check.masks = Some(
                scene_mesh
                    .masks
                    .iter()
                    .map(|m| m.as_str().to_string())
                    .collect(),
            );
        }

        let far_metrics = match (eff_far_asset, eff_far_scene_ref) {
            (Some(fa), Some(fs)) => {
                let n_near = neutral::build_neutral_render_scene(&scene_mesh);
                let n_far = neutral::build_neutral_render_scene(fs);
                let m = compute_far_metrics_with_atlas(&n_near, &n_far, None);
                apply_far_checks(&mut check, fa, fs, m);
                Some(m)
            }
            (None, Some(fs)) => {
                let n_near = neutral::build_neutral_render_scene(&scene_mesh);
                let n_far = neutral::build_neutral_render_scene(fs);
                let m = compute_far_metrics_with_atlas(&n_near, &n_far, None);
                apply_far_checks(&mut check, asset, fs, m);
                Some(m)
            }
            _ => None,
        };

        if !check.ok {
            expect::finalize_check_output(&mut check, asset);
            return Ok(BuildArtifacts {
                check,
                glb: None,
                far_glb: None,
                lod_glbs: Vec::new(),
                png: None,
                sheet_png: None,
                filmstrips: Vec::new(),
                mesh_ms,
                bake_ms: 0.0,
                bake_stages_ms: Vec::new(),
                render_ms: 0.0,
                encode_ms: 0.0,
                render_tiles_ms: Vec::new(),
                export_ms: 0.0,
            });
        }

        let t_render = Instant::now();
        let mut render_out = render_neutral_mode(
            &scene_mesh,
            moved_scene.as_ref(),
            eff_far_scene_ref,
            far_metrics,
            render_mode.clone(),
            beside,
        )?;
        append_game_sheet_columns(&mut render_out.sheet, &scene_mesh, &game_bundle);
        if let Some(ref vis) = render_out.visible_parts {
            apply_visibility_for_scene(&mut check, &scene_mesh, vis);
            apply_glow_unlit_check(&mut check, &scene_mesh, vis);
        }

        let target_clips: Vec<&anim::Clip> = scene_mesh
            .clips
            .iter()
            .filter(|c| render_mode.wants_clip(&c.name))
            .collect();
        let mut tile_timings_ms = render_out.tile_timings_ms;
        let film_images: Vec<(String, render::RenderedImage)> = if target_clips.is_empty() {
            Vec::new()
        } else {
            let neutral_for_film = neutral::build_neutral_render_scene(&scene_mesh);
            let rendered: Vec<(String, render::RenderedImage, f64)> = target_clips
                .iter()
                .map(|clip| {
                    let (mut img, ms) =
                        film_keys::render_clip_filmstrip_for(&neutral_for_film, clip, None, &render_mode);
                    if render_mode.is_film() {
                        if let Some(b) = beside {
                            img = b.prepend_beside(&img);
                        }
                    }
                    (clip.name.clone(), img, ms)
                })
                .collect();
            let mut imgs = Vec::with_capacity(rendered.len());
            for (cname, img, ms) in rendered {
                tile_timings_ms.push((format!("film {cname}"), ms));
                imgs.push((cname, img));
            }
            imgs
        };

        let t_encode = Instant::now();
        let (png_res, sheet_res, film_res) = std::thread::scope(|s| {
            let view_ref = render_out.view.as_ref();
            let sheet_ref = render_out.sheet.as_ref();
            let h_view = s.spawn(move || view_ref.map(|img| img.encode_png()).transpose());
            let h_sheet = s.spawn(move || sheet_ref.map(|img| img.encode_png()).transpose());
            let film_handles: Vec<_> = film_images
                .iter()
                .map(|(cname, img)| {
                    s.spawn(move || img.encode_png().map(|bytes| (cname.clone(), bytes)))
                })
                .collect();
            let films: Result<Vec<(String, Vec<u8>)>, String> = film_handles
                .into_iter()
                .map(|h| h.join().unwrap())
                .collect();
            (h_view.join().unwrap(), h_sheet.join().unwrap(), films)
        });
        let png = png_res?;
        let sheet_png = sheet_res?;
        let filmstrips = film_res?;
        let encode_ms = t_encode.elapsed().as_secs_f64() * 1000.0;
        let render_ms = t_render.elapsed().as_secs_f64() * 1000.0;

        let t_export = Instant::now();
        let glb = export_glb_neutral_and_extras(&scene_mesh, &game_bundle.extras());
        morph_sparse::populate_glb_morph_reports(&glb, &scene_mesh, &mut check);
        let far_glb = match eff_far_scene_ref {
            Some(fs) => Some(export_lod_scene_glb(
                fs,
                StyleKind::Neutral,
                None,
                profile.edge_rounding_m,
                options.build_seed,
                None,
            )?),
            None => None,
        };
        let mut lod_glbs = Vec::new();
        if game_bundle.lod_levels.len() > 2 {
            for lv in &game_bundle.lod_levels[1..(game_bundle.lod_levels.len() - 1)] {
                let bytes = export_lod_scene_glb(
                    &lv.scene,
                    StyleKind::Neutral,
                    None,
                    profile.edge_rounding_m,
                    options.build_seed,
                    None,
                )?;
                lod_glbs.push((lv.suffix.clone(), bytes));
            }
        }
        let export_ms = t_export.elapsed().as_secs_f64() * 1000.0;
        expect::finalize_check_output(&mut check, asset);

        return Ok(BuildArtifacts {
            check,
            glb: Some(glb),
            far_glb,
            lod_glbs,
            png,
            sheet_png,
            filmstrips,
            mesh_ms,
            bake_ms: 0.0,
            bake_stages_ms: Vec::new(),
            render_ms,
            encode_ms,
            render_tiles_ms: tile_timings_ms,
            export_ms,
        });
    }

    let wants_pbr_inspection = matches!(render_mode, RenderMode::Tile(k) if k.is_pbr_inspection());

    if profile.unlit_painted {
        check.style = Some(effective_style.as_str().to_string());
        if scene_mesh.materials == tiled::MaterialMode::Tiled {
            let mut pcfg = scene_mesh.painted.clone();
            let lit = pcfg.lit || look_for_report.is_some_and(|l| l.painted_lit);
            pcfg.lit = lit;
            return finish_tiled_build(
                asset,
                &scene_mesh,
                moved_scene.as_ref(),
                eff_far_asset,
                eff_far_scene_ref,
                &game_bundle,
                check,
                true,
                lit,
                &pcfg,
                StyleKind::Painted,
                if profile.edge_rounding_m > 0.0 {
                    profile.edge_rounding_m
                } else {
                    0.003
                },
                options,
                render_mode,
                beside,
                look_for_report,
                mesh_ms,
            );
        }
        let requested_size = crate::texels::atlas_dims(&scene_mesh, options.quality).0;
        let (painted_set, bake_ms, bake_stages_ms) = bake_painted_texture_set_with_timings(
            &scene_mesh,
            options.quality,
            if profile.edge_rounding_m > 0.0 {
                profile.edge_rounding_m
            } else {
                0.003
            },
            options.build_seed,
        )?;
        apply_painted_checks(&mut check, asset, &scene_mesh, &painted_set, requested_size);
        crate::texels::apply_large_set_checks(&mut check, &scene_mesh, &painted_set.layout, options.quality);
        if let Some(ref alpha) = painted_set.base_color_alpha {
            apply_cutout_fringe_check_raw(
                &mut check,
                &scene_mesh,
                &painted_set.layout,
                painted_set.size as usize,
                &painted_set.mask_chart_id,
                &painted_set.base_color_rgb,
                alpha,
            );
        }

        let far_metrics = match (eff_far_asset, eff_far_scene_ref) {
            (Some(fa), Some(fs)) => {
                let m = compute_far_metrics_with_atlas(&scene_mesh, fs, None);
                apply_far_checks(&mut check, fa, fs, m);
                Some(m)
            }
            (None, Some(fs)) => {
                let m = compute_far_metrics_with_atlas(&scene_mesh, fs, None);
                apply_far_checks(&mut check, asset, fs, m);
                Some(m)
            }
            _ => None,
        };

        if !check.ok {
            expect::finalize_check_output(&mut check, asset);
            return Ok(BuildArtifacts {
                check,
                glb: None,
                far_glb: None,
                lod_glbs: Vec::new(),
                png: None,
                sheet_png: None,
                filmstrips: Vec::new(),
                mesh_ms,
                bake_ms,
                bake_stages_ms,
                render_ms: 0.0,
                encode_ms: 0.0,
                render_tiles_ms: Vec::new(),
                export_ms: 0.0,
            });
        }

        let t_render = Instant::now();
        let (mut render_out, trans_view_stats) = render_painted_mode_with_optical_stats(
            &scene_mesh,
            moved_scene.as_ref(),
            eff_far_scene_ref,
            far_metrics,
            &painted_set,
            render_mode.clone(),
            beside,
        )?;
        append_game_sheet_columns(&mut render_out.sheet, &scene_mesh, &game_bundle);
        if let Some(ref vis) = render_out.visible_parts {
            apply_visibility_for_scene(&mut check, &scene_mesh, vis);
            apply_glow_unlit_check(&mut check, &scene_mesh, vis);
        }
        if !trans_view_stats.is_empty() {
            apply_transparent_inside_check(&mut check, &scene_mesh, &trans_view_stats);
        }

        let target_clips: Vec<&anim::Clip> = scene_mesh
            .clips
            .iter()
            .filter(|c| render_mode.wants_clip(&c.name))
            .collect();
        let mut tile_timings_ms = render_out.tile_timings_ms;
        let film_images: Vec<(String, render::RenderedImage)> = if target_clips.is_empty() {
            Vec::new()
        } else {
            let rendered: Vec<(String, render::RenderedImage, f64)> = target_clips
                .iter()
                .map(|clip| {
                    let (mut img, ms) =
                        film_keys::render_clip_filmstrip_for(&scene_mesh, clip, None, &render_mode);
                    if render_mode.is_film() {
                        if let Some(b) = beside {
                            img = b.prepend_beside(&img);
                        }
                    }
                    (clip.name.clone(), img, ms)
                })
                .collect();
            let mut imgs = Vec::with_capacity(rendered.len());
            for (cname, img, ms) in rendered {
                tile_timings_ms.push((format!("film {cname}"), ms));
                imgs.push((cname, img));
            }
            imgs
        };

        let t_encode = Instant::now();
        let (png_res, sheet_res, film_res) = std::thread::scope(|s| {
            let view_ref = render_out.view.as_ref();
            let sheet_ref = render_out.sheet.as_ref();
            let h_view = s.spawn(move || view_ref.map(|img| img.encode_png()).transpose());
            let h_sheet = s.spawn(move || sheet_ref.map(|img| img.encode_png()).transpose());
            let film_handles: Vec<_> = film_images
                .iter()
                .map(|(cname, img)| {
                    s.spawn(move || img.encode_png().map(|bytes| (cname.clone(), bytes)))
                })
                .collect();
            let films: Result<Vec<(String, Vec<u8>)>, String> = film_handles
                .into_iter()
                .map(|h| h.join().unwrap())
                .collect();
            (h_view.join().unwrap(), h_sheet.join().unwrap(), films)
        });
        let png = png_res?;
        let sheet_png = sheet_res?;
        let filmstrips = film_res?;
        let encode_ms = t_encode.elapsed().as_secs_f64() * 1000.0;
        let render_ms = t_render.elapsed().as_secs_f64() * 1000.0;
        if let Some(lk) = look_for_report {
            check.look = Some(lk.to_report());
            if let Some(ref vimg) = render_out.view {
                check.look_measured =
                    Some(measure_look_from_rendered_image(vimg, &scene_mesh, lk, 0.0));
            }
        }

        let t_export = Instant::now();
        let glb = export_glb_with_painted_and_extras(&scene_mesh, &painted_set, &game_bundle.extras());
        morph_sparse::populate_glb_morph_reports(&glb, &scene_mesh, &mut check);
        let far_glb = match eff_far_scene_ref {
            Some(fs) => Some(export_lod_scene_glb(
                fs,
                StyleKind::Painted,
                None,
                profile.edge_rounding_m,
                options.build_seed,
                None,
            )?),
            None => None,
        };
        let mut lod_glbs = Vec::new();
        if game_bundle.lod_levels.len() > 2 {
            for lv in &game_bundle.lod_levels[1..(game_bundle.lod_levels.len() - 1)] {
                let bytes = export_lod_scene_glb(
                    &lv.scene,
                    StyleKind::Painted,
                    None,
                    profile.edge_rounding_m,
                    options.build_seed,
                    None,
                )?;
                lod_glbs.push((lv.suffix.clone(), bytes));
            }
        }
        let export_ms = t_export.elapsed().as_secs_f64() * 1000.0;
        expect::finalize_check_output(&mut check, asset);

        return Ok(BuildArtifacts {
            check,
            glb: Some(glb),
            far_glb,
            lod_glbs,
            png,
            sheet_png,
            filmstrips,
            mesh_ms,
            bake_ms,
            bake_stages_ms,
            render_ms,
            encode_ms,
            render_tiles_ms: tile_timings_ms,
            export_ms,
        });
    }

    if profile.bake_pbr_atlas || wants_pbr_inspection {
        if profile.bake_pbr_atlas {
            check.style = Some(effective_style.as_str().to_string());
            if scene_mesh.materials == tiled::MaterialMode::Tiled {
                return finish_tiled_build(
                    asset,
                    &scene_mesh,
                    moved_scene.as_ref(),
                    eff_far_asset,
                    eff_far_scene_ref,
                    &game_bundle,
                    check,
                    false,
                    true,
                    &scene_mesh.painted,
                    StyleKind::Realistic,
                    if profile.edge_rounding_m > 0.0 {
                        profile.edge_rounding_m
                    } else {
                        0.003
                    },
                    options,
                    render_mode,
                    beside,
                    look_for_report,
                    mesh_ms,
                );
            }
        }
        let requested_size = crate::texels::atlas_dims(&scene_mesh, options.quality).0;
        let (pbr_set, bake_ms, bake_stages_ms) = bake_pbr_texture_set_with_timings(
            &scene_mesh,
            options.quality,
            if profile.edge_rounding_m > 0.0 {
                profile.edge_rounding_m
            } else {
                0.003
            },
            options.build_seed,
        )?;
        apply_pbr_checks(&mut check, asset, &pbr_set, requested_size);
        crate::texels::apply_large_set_checks(&mut check, &scene_mesh, &pbr_set.layout, options.quality);
        apply_cutout_fringe_check(&mut check, &scene_mesh, &pbr_set);
        crate::cutout_density::apply_cutout_density_check(&mut check, &scene_mesh, &pbr_set.layout);

        let far_metrics = match (eff_far_asset, eff_far_scene_ref) {
            (Some(fa), Some(fs)) => {
                let m = compute_far_metrics_with_atlas(&scene_mesh, fs, None);
                apply_far_checks(&mut check, fa, fs, m);
                Some(m)
            }
            (None, Some(fs)) => {
                let m = compute_far_metrics_with_atlas(&scene_mesh, fs, None);
                apply_far_checks(&mut check, asset, fs, m);
                Some(m)
            }
            _ => None,
        };

        if !check.ok {
            expect::finalize_check_output(&mut check, asset);
            return Ok(BuildArtifacts {
                check,
                glb: None,
                far_glb: None,
                lod_glbs: Vec::new(),
                png: None,
                sheet_png: None,
                filmstrips: Vec::new(),
                mesh_ms,
                bake_ms,
                bake_stages_ms,
                render_ms: 0.0,
                encode_ms: 0.0,
                render_tiles_ms: Vec::new(),
                export_ms: 0.0,
            });
        }

        let t_render = Instant::now();
        let (mut render_out, trans_view_stats) = render_pbr_mode_with_optical_stats(
            &scene_mesh,
            moved_scene.as_ref(),
            eff_far_scene_ref,
            far_metrics,
            &pbr_set,
            render_mode.clone(),
            beside,
        )?;
        append_game_sheet_columns(&mut render_out.sheet, &scene_mesh, &game_bundle);
        if let Some(ref vis) = render_out.visible_parts {
            apply_visibility_for_scene(&mut check, &scene_mesh, vis);
            apply_glow_unlit_check(&mut check, &scene_mesh, vis);
        }
        apply_transparent_inside_check(&mut check, &scene_mesh, &trans_view_stats);

        let target_clips: Vec<&anim::Clip> = scene_mesh
            .clips
            .iter()
            .filter(|c| render_mode.wants_clip(&c.name))
            .collect();
        let mut tile_timings_ms = render_out.tile_timings_ms;
        let film_images: Vec<(String, render::RenderedImage)> = if target_clips.is_empty() {
            Vec::new()
        } else {
            let rendered: Vec<(String, render::RenderedImage, f64)> = target_clips
                .iter()
                .map(|clip| {
                    let (mut img, ms) =
                        film_keys::render_clip_filmstrip_for(&scene_mesh, clip, None, &render_mode);
                    if render_mode.is_film() {
                        if let Some(b) = beside {
                            img = b.prepend_beside(&img);
                        }
                    }
                    (clip.name.clone(), img, ms)
                })
                .collect();
            let mut imgs = Vec::with_capacity(rendered.len());
            for (cname, img, ms) in rendered {
                tile_timings_ms.push((format!("film {cname}"), ms));
                imgs.push((cname, img));
            }
            imgs
        };

        let t_encode = Instant::now();
        let (png_res, sheet_res, film_res) = std::thread::scope(|s| {
            let view_ref = render_out.view.as_ref();
            let sheet_ref = render_out.sheet.as_ref();
            let h_view = s.spawn(move || view_ref.map(|img| img.encode_png()).transpose());
            let h_sheet = s.spawn(move || sheet_ref.map(|img| img.encode_png()).transpose());
            let film_handles: Vec<_> = film_images
                .iter()
                .map(|(cname, img)| {
                    s.spawn(move || img.encode_png().map(|bytes| (cname.clone(), bytes)))
                })
                .collect();
            let films: Result<Vec<(String, Vec<u8>)>, String> = film_handles
                .into_iter()
                .map(|h| h.join().unwrap())
                .collect();
            (h_view.join().unwrap(), h_sheet.join().unwrap(), films)
        });
        let png = png_res?;
        let sheet_png = sheet_res?;
        let filmstrips = film_res?;
        let encode_ms = t_encode.elapsed().as_secs_f64() * 1000.0;
        let render_ms = t_render.elapsed().as_secs_f64() * 1000.0;
        if let Some(lk) = look_for_report {
            check.look = Some(lk.to_report());
            if let Some(ref vimg) = render_out.view {
                check.look_measured =
                    Some(measure_look_from_rendered_image(vimg, &scene_mesh, lk, 0.0));
            }
        }

        let t_export = Instant::now();
        let mut lod_glbs = Vec::new();
        let (glb, far_glb) = if profile.bake_pbr_atlas {
            let glb = export_glb_with_pbr_and_extras(&scene_mesh, &pbr_set, &game_bundle.extras());
            morph_sparse::populate_glb_morph_reports(&glb, &scene_mesh, &mut check);
            let far_glb = match eff_far_scene_ref {
                Some(fs) => Some(export_lod_scene_glb(
                    fs,
                    StyleKind::Realistic,
                    None,
                    profile.edge_rounding_m,
                    options.build_seed,
                    None,
                )?),
                None => None,
            };
            if game_bundle.lod_levels.len() > 2 {
                for lv in &game_bundle.lod_levels[1..(game_bundle.lod_levels.len() - 1)] {
                    let bytes = export_lod_scene_glb(
                        &lv.scene,
                        StyleKind::Realistic,
                        None,
                        profile.edge_rounding_m,
                        options.build_seed,
                        None,
                    )?;
                    lod_glbs.push((lv.suffix.clone(), bytes));
                }
            }
            (glb, far_glb)
        } else {
            let (atlas, _) = TextureAtlas::bake_for_scene(&scene_mesh)?;
            let glb = export_glb_with_atlas_and_extras(&scene_mesh, &atlas, &game_bundle.extras());
            morph_sparse::populate_glb_morph_reports(&glb, &scene_mesh, &mut check);
            let far_glb = match eff_far_scene_ref {
                Some(fs) => Some(export_lod_scene_glb(
                    fs,
                    StyleKind::Flat,
                    None,
                    profile.edge_rounding_m,
                    options.build_seed,
                    Some(&atlas),
                )?),
                None => None,
            };
            if game_bundle.lod_levels.len() > 2 {
                for lv in &game_bundle.lod_levels[1..(game_bundle.lod_levels.len() - 1)] {
                    let bytes = export_lod_scene_glb(
                        &lv.scene,
                        StyleKind::Flat,
                        None,
                        profile.edge_rounding_m,
                        options.build_seed,
                        Some(&atlas),
                    )?;
                    lod_glbs.push((lv.suffix.clone(), bytes));
                }
            }
            (glb, far_glb)
        };
        let export_ms = t_export.elapsed().as_secs_f64() * 1000.0;
        expect::finalize_check_output(&mut check, asset);

        return Ok(BuildArtifacts {
            check,
            glb: Some(glb),
            far_glb,
            lod_glbs,
            png,
            sheet_png,
            filmstrips,
            mesh_ms,
            bake_ms,
            bake_stages_ms,
            render_ms,
            encode_ms,
            render_tiles_ms: tile_timings_ms,
            export_ms,
        });
    }

    // Bake unique procedural textures once for this build (in parallel) so far checks, renderer,
    // and glTF export all share the exact same mipmapped images and PNG bytes.
    let mut scene_mesh = scene_mesh;
    let mut moved_scene = moved_scene;
    apply_flat_deposits_to_scene(&mut scene_mesh);
    crate::stain::apply_flat_or_toon_stains_to_scene(&mut scene_mesh, false);
    crate::layers::apply_layers_to_scene(&mut scene_mesh, false);
    if let Some(ref mut ms) = moved_scene {
        apply_flat_deposits_to_scene(ms);
        crate::stain::apply_flat_or_toon_stains_to_scene(ms, false);
        crate::layers::apply_layers_to_scene(ms, false);
    }
    if let Some(ref mut fs) = far_scene {
        apply_flat_deposits_to_scene(fs);
        crate::stain::apply_flat_or_toon_stains_to_scene(fs, false);
        crate::layers::apply_layers_to_scene(fs, false);
    }
    let eff_far_scene_ref = far_scene.as_ref().or_else(|| game_bundle.lod_far_scene());
    let mut bake_scenes = vec![&scene_mesh];
    if let Some(ref fs) = far_scene {
        bake_scenes.push(fs);
    }
    let (mut atlas, mut bake_ms) = TextureAtlas::bake_for_scenes(&bake_scenes)?;
    if scene_has_decals(&scene_mesh) {
        let tb = Instant::now();
        let sa = bake_simple_color_atlas(&scene_mesh, false, options.quality, options.build_seed)?;
        crate::texels::apply_text_readability_check(&mut check, &scene_mesh, &sa.layout, options.quality);
        bake_ms += tb.elapsed().as_secs_f64() * 1000.0;
        atlas.simple_atlas = Some(sa);
    }
    let atlas_opt = if atlas.is_empty() { None } else { Some(&atlas) };
    check.textures = atlas.reports();
    check.texture_bytes = atlas.total_bytes();

    let far_metrics = match (eff_far_asset, eff_far_scene_ref) {
        (Some(fa), Some(fs)) => {
            let m = compute_far_metrics_with_atlas(&scene_mesh, fs, atlas_opt);
            apply_far_checks(&mut check, fa, fs, m);
            Some(m)
        }
        (None, Some(fs)) => {
            let m = compute_far_metrics_with_atlas(&scene_mesh, fs, atlas_opt);
            apply_far_checks(&mut check, asset, fs, m);
            Some(m)
        }
        _ => None,
    };

    if !check.ok {
        expect::finalize_check_output(&mut check, asset);
        return Ok(BuildArtifacts {
            check,
            glb: None,
            far_glb: None,
            lod_glbs: Vec::new(),
            png: None,
            sheet_png: None,
            filmstrips: Vec::new(),
            mesh_ms,
            bake_ms,
            bake_stages_ms: Vec::new(),
            render_ms: 0.0,
            encode_ms: 0.0,
            render_tiles_ms: Vec::new(),
            export_ms: 0.0,
        });
    }

    let t_render = Instant::now();
    let renderer = SoftwareRenderer;
    let mut render_out = renderer.render_mode_with_far_atlas_and_beside(
        &scene_mesh,
        moved_scene.as_ref(),
        eff_far_scene_ref,
        far_metrics,
        atlas_opt,
        render_mode.clone(),
        beside,
    )?;
    append_game_sheet_columns(&mut render_out.sheet, &scene_mesh, &game_bundle);
    if let Some(ref vis) = render_out.visible_parts {
        apply_visibility_for_scene(&mut check, &scene_mesh, vis);
        apply_glow_unlit_check(&mut check, &scene_mesh, vis);
    }

    // Render clip filmstrips for `sheet` (all clips) or `film <clip>` (that single clip).
    let target_clips: Vec<&anim::Clip> = scene_mesh
        .clips
        .iter()
        .filter(|c| render_mode.wants_clip(&c.name))
        .collect();

    let mut tile_timings_ms = render_out.tile_timings_ms;
    let film_images: Vec<(String, render::RenderedImage)> = if target_clips.is_empty() {
        Vec::new()
    } else {
        let rendered: Vec<(String, render::RenderedImage, f64)> = target_clips
            .iter()
            .map(|clip| {
                let (mut img, ms) =
                    film_keys::render_clip_filmstrip_for(&scene_mesh, clip, atlas_opt, &render_mode);
                if render_mode.is_film() {
                    if let Some(b) = beside {
                        img = b.prepend_beside(&img);
                    }
                }
                (clip.name.clone(), img, ms)
            })
            .collect();
        let mut imgs = Vec::with_capacity(rendered.len());
        for (cname, img, ms) in rendered {
            tile_timings_ms.push((format!("film {cname}"), ms));
            imgs.push((cname, img));
        }
        imgs
    };

    let t_encode = Instant::now();
    let (png_res, sheet_res, film_res) = std::thread::scope(|s| {
        let view_ref = render_out.view.as_ref();
        let sheet_ref = render_out.sheet.as_ref();
        let h_view = s.spawn(move || view_ref.map(|img| img.encode_png()).transpose());
        let h_sheet = s.spawn(move || sheet_ref.map(|img| img.encode_png()).transpose());
        let film_handles: Vec<_> = film_images
            .iter()
            .map(|(cname, img)| {
                s.spawn(move || img.encode_png().map(|bytes| (cname.clone(), bytes)))
            })
            .collect();
        let films: Result<Vec<(String, Vec<u8>)>, String> = film_handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect();
        (h_view.join().unwrap(), h_sheet.join().unwrap(), films)
    });
    let png = png_res?;
    let sheet_png = sheet_res?;
    let filmstrips = film_res?;
    let encode_ms = t_encode.elapsed().as_secs_f64() * 1000.0;
    let render_ms = t_render.elapsed().as_secs_f64() * 1000.0;
    if let Some(lk) = look_for_report {
        check.look = Some(lk.to_report());
        if let Some(ref vimg) = render_out.view {
            check.look_measured =
                Some(measure_look_from_rendered_image(vimg, &scene_mesh, lk, 0.0));
        }
    }

    let t_export = Instant::now();
    let glb = export_glb_with_atlas_and_extras(&scene_mesh, &atlas, &game_bundle.extras());
    morph_sparse::populate_glb_morph_reports(&glb, &scene_mesh, &mut check);
    let far_glb = match eff_far_scene_ref {
        Some(fs) => Some(export_lod_scene_glb(
            fs,
            StyleKind::Flat,
            None,
            profile.edge_rounding_m,
            options.build_seed,
            Some(&atlas),
        )?),
        None => None,
    };
    let mut lod_glbs = Vec::new();
    if game_bundle.lod_levels.len() > 2 {
        for lv in &game_bundle.lod_levels[1..(game_bundle.lod_levels.len() - 1)] {
            let bytes = export_lod_scene_glb(
                &lv.scene,
                StyleKind::Flat,
                None,
                profile.edge_rounding_m,
                options.build_seed,
                Some(&atlas),
            )?;
            lod_glbs.push((lv.suffix.clone(), bytes));
        }
    }
    let export_ms = t_export.elapsed().as_secs_f64() * 1000.0;
    expect::finalize_check_output(&mut check, asset);

    Ok(BuildArtifacts {
        check,
        glb: Some(glb),
        far_glb,
        lod_glbs,
        png,
        sheet_png,
        filmstrips,
        mesh_ms,
        bake_ms,
        bake_stages_ms: Vec::new(),
        render_ms,
        encode_ms,
        render_tiles_ms: tile_timings_ms,
        export_ms,
    })
}

#[cfg(test)]
mod findings_7b_tests;

#[cfg(test)]
mod rig_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::find_contact_clusters;
    use crate::gltf::{export_glb, parse_glb};
    use crate::math::{Anchor, Color, Direction, Palette, Vec3};
    use crate::render::{RenderConfig, Renderer, SceneFrame, TileKind};
    use crate::scene::{Group, Part, SceneNode, Socket};

    fn assert_vec_close(a: Vec3, b: Vec3, eps: f64) {
        assert!(
            (a.x - b.x).abs() <= eps && (a.y - b.y).abs() <= eps && (a.z - b.z).abs() <= eps,
            "expected ({}, {}, {}), got ({}, {}, {})",
            b.x,
            b.y,
            b.z,
            a.x,
            a.y,
            a.z
        );
    }

    #[test]
    fn box_mesh_has_12_triangles_and_outward_ccw_normals() {
        let color = Color::parse("#7a5230").unwrap();
        let part = Part::new_box(0.8, 1.2, 0.4, color, None, Some("crate".into())).unwrap();
        let rotated = part
            .turn(37.0, Direction::Up, None)
            .turn(22.0, Direction::Left, None)
            .move_by(0.5, 0.0, 0.3, 0.0, -0.2, 0.0);

        let mesh = rotated.build_mesh("crate".into(), "test/crate".into());
        assert_eq!(mesh.triangles.len(), 12);

        let center = rotated.bounds().center();
        for (i, tri) in mesh.triangles.iter().enumerate() {
            let e1 = tri.v[1].sub(tri.v[0]);
            let e2 = tri.v[2].sub(tri.v[0]);
            let cross = e1.cross(e2);
            assert!(cross.dot(tri.normal) > 0.0, "triangle {i} bad winding");
            assert!((tri.normal.length() - 1.0).abs() < 1e-9);
            let centroid = tri.v[0].add(tri.v[1]).add(tri.v[2]).scale(1.0 / 3.0);
            assert!(centroid.sub(center).dot(tri.normal) > 0.0);
        }
    }

    #[test]
    fn box_taper_scales_top_face_and_tilts_normals() {
        let c = Color::parse("#886644").unwrap();
        let frustum =
            Part::new_box(2.0, 2.0, 1.0, c, Some((0.5, 0.5)), Some("plinth".into())).unwrap();
        let b = frustum.bounds();
        assert_vec_close(b.center(), Vec3::ZERO, 1e-12);
        assert_eq!(frustum.size(), (2.0, 2.0, 1.0));

        let mesh = frustum.build_mesh("plinth".into(), "test/plinth".into());
        assert_eq!(mesh.triangles.len(), 12);
        // Front face (triangles 0, 1) should tilt upward (normal.y > 0 and normal.z > 0)
        assert!(mesh.triangles[0].normal.z > 0.8);
        assert!(mesh.triangles[0].normal.y > 0.1);
        // Top cap vertices should span [-0.5, +0.5] in X and [-0.25, +0.25] in Z
        let top_tri = &mesh.triangles[8];
        for v in &top_tri.v {
            assert!((v.y - 1.0).abs() < 1e-12);
            assert!(v.x.abs() <= 0.5 + 1e-12);
            assert!(v.z.abs() <= 0.25 + 1e-12);
        }
    }

    #[test]
    fn lathe_triangles_flat_front_caps_cone_tip_centering_and_color_order() {
        let c0 = Color::parse("#ff0000").unwrap();
        let c1 = Color::parse("#00ff00").unwrap();
        let c2 = Color::parse("#0000ff").unwrap();
        let cap_c = Color::parse("#ffff00").unwrap();

        for sides in [3_usize, 4, 5, 6, 8, 12] {
            let cyl = Part::new_cylinder(
                0.5,
                1.0,
                sides,
                vec![c0.clone(), c1.clone(), c2.clone()],
                Some(cap_c.clone()),
                None,
            )
            .unwrap();
            assert_vec_close(cyl.bounds().center(), Vec3::ZERO, 1e-12);
            if sides % 4 == 0 {
                let (w, h, d) = cyl.size();
                assert!((w - 1.0).abs() < 1e-12, "sides={sides} width={w}");
                assert!((h - 1.0).abs() < 1e-12, "sides={sides} height={h}");
                assert!((d - 1.0).abs() < 1e-12, "sides={sides} depth={d}");
            }
            assert_eq!(cyl.triangle_count(), 2 * sides + 2 * (sides - 2));
            let mesh = cyl.build_mesh("cyl".into(), "t/cyl".into());
            assert_eq!(mesh.triangles.len(), cyl.triangle_count());
            assert_vec_close(mesh.triangles[0].normal, Vec3::new(0.0, 0.0, 1.0), 1e-12);
            assert_eq!(mesh.colors[mesh.triangles[0].color_idx], c0);
            assert!(mesh.triangles[2].normal.x > 0.0);
            assert_eq!(mesh.colors[mesh.triangles[2].color_idx], c1);
            assert_eq!(mesh.colors[mesh.triangles[4].color_idx], c2);
        }

        // Cone with top tip (r=0) and flat bottom cap: s side tris + (s-2) bottom cap tris
        let cone = Part::new_lathe(
            vec![(0.4, 2.0), (0.0, 3.0)],
            8,
            vec![c0.clone()],
            Some(cap_c.clone()),
            Some("cone".into()),
        )
        .unwrap();
        assert_vec_close(cone.bounds().center(), Vec3::ZERO, 1e-12);
        assert_eq!(cone.triangle_count(), 8 + (8 - 2));
        let cone_mesh = cone.build_mesh("cone".into(), "t/cone".into());
        assert_eq!(cone_mesh.triangles.len(), 14);
        for tri in &cone_mesh.triangles {
            let e1 = tri.v[1].sub(tri.v[0]);
            let e2 = tri.v[2].sub(tri.v[0]);
            assert!(e1.cross(e2).dot(tri.normal) > 0.0);
        }
    }

    #[test]
    fn band_follows_bulging_profile_and_moved_turned_lathe() {
        let wood = Color::parse("#7a5230").unwrap();
        let iron = Color::parse("#2e2e30").unwrap();

        let barrel = Part::new_lathe(
            vec![(0.24, 0.0), (0.32, 0.4), (0.24, 0.8)],
            8,
            vec![wood],
            None,
            Some("barrel".into()),
        )
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(1.0, 0.0, -0.5))
        .turn(30.0, Direction::Left, None);

        let hoop = barrel
            .band(0.30, 0.50, 0.02, iron.clone(), Some("hoop".into()))
            .unwrap();

        assert_eq!(hoop.triangle_count(), 2 * 8 * 2 + 2 * 6);
        assert_eq!(hoop.transform.rot, barrel.transform.rot);
        assert!(hoop.bounds().touches(barrel.bounds(), 0.001));

        let cyl = Part::new_cylinder(0.5, 1.0, 8, vec![iron.clone()], None, None)
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let ring = cyl.band(0.2, 0.3, 0.025, iron.clone(), None).unwrap();
        let (cw, _, cd) = cyl.size();
        let (rw, rh, rd) = ring.size();
        assert!((rw - (cw + 0.05)).abs() < 1e-9);
        assert!((rd - (cd + 0.05)).abs() < 1e-9);
        assert!((rh - 0.1).abs() < 1e-9);
        assert!((ring.bounds().min.y - 0.2).abs() < 1e-9);
        assert!((ring.bounds().max.y - 0.3).abs() < 1e-9);

        let b = Part::new_box(1.0, 1.0, 1.0, iron.clone(), None, None).unwrap();
        assert!(matches!(
            b.band(0.1, 0.2, 0.01, iron, None),
            Err(crate::scene::BandError::WrongPartType(_))
        ));
    }

    #[test]
    fn rod_endpoints_flat_side_up_and_square_stick() {
        let c = Color::parse("#885533").unwrap();
        let start = Vec3::new(0.0, 0.2, 0.0);
        let end = Vec3::new(1.0, 1.2, 0.0);

        let stick = Part::new_rod(start, end, 0.04, 4, c.clone(), Some("stick".into())).unwrap();
        assert_eq!(stick.triangle_count(), 2 * 4 + 2 * 2);

        let mesh = stick.build_mesh("stick".into(), "t/stick".into());
        let axis = end.sub(start).normalize();
        let n0 = mesh.triangles[0].normal;
        assert!(n0.dot(axis).abs() < 1e-9);
        let expected_up_perp = Vec3::new(0.0, 1.0, 0.0)
            .sub(axis.scale(axis.y))
            .normalize();
        assert_vec_close(n0, expected_up_perp, 1e-9);

        let bcap_tris = &mesh.triangles[8..10];
        let tcap_tris = &mesh.triangles[10..12];
        assert!(bcap_tris[0].normal.dot(axis) < -0.999);
        assert!(tcap_tris[0].normal.dot(axis) > 0.999);
        for v in &bcap_tris[0].v {
            assert!(v.sub(start).dot(axis).abs() < 1e-9);
        }
        for v in &tcap_tris[0].v {
            assert!(v.sub(end).dot(axis).abs() < 1e-9);
        }

        let vrod = Part::new_rod(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            0.05,
            8,
            c,
            None,
        )
        .unwrap();
        let vmesh = vrod.build_mesh("vrod".into(), "t/vrod".into());
        assert_vec_close(vmesh.triangles[0].normal, Vec3::new(0.0, 0.0, 1.0), 1e-9);
    }

    #[test]
    fn palette_materials_and_off_palette_warning() {
        let pal = Palette::from_json_str(
            r##"{"name": "workshop", "colors": {"oak": "#7a5a3a", "iron": "#2e2e30"}}"##,
            "palette.json",
        )
        .unwrap();
        assert_eq!(pal.name.as_deref(), Some("workshop"));
        let oak = pal.get("oak").unwrap().clone();
        assert_eq!(oak.name.as_deref(), Some("oak"));
        assert_eq!(oak.material_name(), "oak");

        let err = pal.get("iro").unwrap_err();
        assert!(err.contains("did you mean 'iron'?"), "err: {err}");

        let rogue = Color::parse("#ff00ff").unwrap();
        let a = Part::new_box(0.5, 0.5, 0.5, oak, None, Some("base".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let b = Part::new_box(0.3, 0.3, 0.3, rogue, None, Some("top".into()))
            .unwrap()
            .place(
                Anchor::parse("bottom").unwrap(),
                a.at(Anchor::parse("top").unwrap()),
            );

        let asset = Asset::new(
            "pal_test".into(),
            vec![SceneNode::Part(a), SceneNode::Part(b)],
            None,
            Some(pal),
        )
        .unwrap();
        let artifacts = build_asset(&asset, RenderMode::None).unwrap();
        assert!(artifacts.check.ok);
        assert!(artifacts.check.parts[0].visible.is_none());
        assert_eq!(artifacts.check.parts[0].color.name.as_deref(), Some("oak"));
        assert_eq!(artifacts.check.parts[1].color.name, None);
        assert!(artifacts
            .check
            .warnings
            .iter()
            .any(|w| w.code == "off_palette"));

        let (json, _) = parse_glb(artifacts.glb.as_ref().unwrap()).unwrap();
        let mat_names: Vec<&str> = json["materials"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["name"].as_str().unwrap())
            .collect();
        assert_eq!(mat_names, vec!["oak", "color_ff00ff"]);
    }

    #[test]
    fn sheet_dimensions_determinism_shared_scale_and_hidden_parts() {
        let outer_c = Color::parse("#4477aa").unwrap();
        let inner_c = Color::parse("#dd4422").unwrap();
        let outer = Part::new_box(1.0, 1.0, 1.0, outer_c, None, Some("outer".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let hidden = Part::new_box(0.2, 0.2, 0.2, inner_c, None, Some("secret".into()))
            .unwrap()
            .place(Anchor::CENTER, outer.at(Anchor::CENTER));

        let asset = Asset::new(
            "nested".into(),
            vec![SceneNode::Part(outer), SceneNode::Part(hidden)],
            None,
            None,
        )
        .unwrap();

        let a1 = build_asset(&asset, RenderMode::Sheet).unwrap();
        let a2 = build_asset(&asset, RenderMode::Sheet).unwrap();
        assert!(a1.check.ok);
        assert_eq!(a1.png, a2.png);
        assert_eq!(a1.sheet_png, a2.sheet_png);

        assert_eq!(a1.check.parts[0].visible, Some(true));
        assert_eq!(a1.check.parts[1].visible, Some(false));
        let hw = a1
            .check
            .warnings
            .iter()
            .find(|w| w.code == "hidden_parts")
            .expect("expected hidden_parts warning");
        assert_eq!(hw.parts.as_deref(), Some(&["secret".to_string()][..]));

        let av = build_asset(&asset, RenderMode::View).unwrap();
        assert!(av.sheet_png.is_none());
        assert!(av.png.is_some());
        assert_eq!(av.check.parts[0].visible, Some(true));
        assert_eq!(av.check.parts[1].visible, Some(false));

        let decoder = png::Decoder::new(a1.sheet_png.as_ref().unwrap().as_slice());
        let reader = decoder.read_info().unwrap();
        assert_eq!(reader.info().width, 1536);
        assert_eq!(reader.info().height, 1024);

        let scene = asset.build_scene_mesh();
        let frame = SceneFrame::from_scene(&scene, 30.0, 1.12);
        assert!((frame.ortho_half_extent - frame.distance * frame.tan_half_fov).abs() < 1e-12);
    }

    #[test]
    fn bounds_and_every_anchor_form() {
        let color = Color::parse("#abc").unwrap();
        let part = Part::new_box(2.0, 4.0, 6.0, color, None, None).unwrap();
        let b = part.bounds();
        assert_vec_close(b.min, Vec3::new(-1.0, -2.0, -3.0), 1e-12);
        assert_vec_close(b.max, Vec3::new(1.0, 2.0, 3.0), 1e-12);
        assert_eq!(part.size(), (2.0, 4.0, 6.0));
        assert_vec_close(part.at(Anchor::parse("center").unwrap()), Vec3::ZERO, 1e-12);
        assert_vec_close(part.at(Anchor::parse("centre").unwrap()), Vec3::ZERO, 1e-12);
        assert_vec_close(
            part.at(Anchor::parse("bottom_front_left").unwrap()),
            part.at(Anchor::parse("front_left_bottom").unwrap()),
            1e-12,
        );
    }

    #[test]
    fn move_place_and_turn_axes() {
        let c = Color::parse("#445566").unwrap();
        let p = Part::new_box(0.2, 0.2, 0.2, c, None, None)
            .unwrap()
            .move_by(0.0, 0.0, 0.0, 0.0, 1.0, 0.0);
        assert_vec_close(
            p.turn(90.0, Direction::Up, Some(Vec3::ZERO)).at(Anchor::CENTER),
            Vec3::new(1.0, 0.0, 0.0),
            1e-12,
        );
        assert_vec_close(
            p.turn(90.0, Direction::Left, Some(Vec3::ZERO)).at(Anchor::CENTER),
            Vec3::new(0.0, -1.0, 0.0),
            1e-12,
        );
    }

    #[test]
    fn contact_clusters_and_gltf_read_back() {
        let c = Color::parse("#888888").unwrap();
        let a = Part::new_box(1.0, 0.2, 1.0, c.clone(), None, Some("base".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let b = Part::new_box(0.2, 0.2, 0.2, c, None, Some("floater".into()))
            .unwrap()
            .place(
                Anchor::parse("bottom").unwrap(),
                a.at(Anchor::parse("top").unwrap())
                    .move_directions(0.5, 0.0, 0.0, 0.0, 0.0, 0.0),
            );
        let grp = Group::new("upper".into(), vec![SceneNode::Part(b)]).unwrap();
        let asset = Asset::new(
            "pedestal".into(),
            vec![SceneNode::Part(a), SceneNode::Group(grp)],
            None,
            None,
        )
        .unwrap();
        let scene = asset.build_scene_mesh();
        let clusters = find_contact_clusters(&scene);
        assert_eq!(clusters.len(), 2);
        assert_eq!(clusters[0].parts, vec!["base"]);

        let glb = export_glb(&scene);
        let (json, bin) = parse_glb(&glb).unwrap();
        assert_eq!(
            json["buffers"][0]["byteLength"].as_u64().unwrap() as usize,
            bin.len()
        );
        assert_eq!(json["nodes"].as_array().unwrap().len(), 4);
    }

    #[test]
    fn renderer_single_view_determinism() {
        let c = Color::parse("#cc4422").unwrap();
        let b = Part::new_box(1.0, 1.0, 1.0, c, None, Some("cube".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let asset = Asset::new("red_cube".into(), vec![SceneNode::Part(b)], None, None).unwrap();
        let scene = asset.build_scene_mesh();
        let renderer = SoftwareRenderer;
        let cfg = RenderConfig::default();
        let img1 = renderer.render(&scene, &cfg).unwrap();
        let img2 = renderer.render(&scene, &cfg).unwrap();
        assert_eq!(img1.rgb, img2.rgb);
    }

    #[test]
    fn extrude_convex_concave_either_winding_and_self_intersection() {
        let c = Color::parse("#6688aa").unwrap();

        // Concave L-shape in CCW order (6 points -> 2*(6-2) + 2*6 = 20 triangles)
        let l_ccw = [
            (0.0, 0.0),
            (0.6, 0.0),
            (0.6, 0.2),
            (0.2, 0.2),
            (0.2, 0.8),
            (0.0, 0.8),
        ];
        let p_ccw = Part::new_extrude(&l_ccw, 0.1, c.clone(), Some("bracket_ccw".into())).unwrap();
        assert_eq!(p_ccw.triangle_count(), 20);
        assert_vec_close(p_ccw.bounds().center(), Vec3::ZERO, 1e-12);
        let (w, h, d) = p_ccw.size();
        assert!((w - 0.6).abs() < 1e-12 && (h - 0.8).abs() < 1e-12 && (d - 0.1).abs() < 1e-12);

        // Same L-shape reversed (CW winding) -> same triangle count & outward normals
        let l_cw: Vec<(f64, f64)> = l_ccw.iter().rev().copied().collect();
        let p_cw = Part::new_extrude(&l_cw, 0.1, c.clone(), Some("bracket_cw".into())).unwrap();
        assert_eq!(p_cw.triangle_count(), 20);
        let mesh = p_cw.build_mesh("bracket_cw".into(), "t/bracket_cw".into());
        assert_eq!(mesh.triangles.len(), 20);
        for tri in &mesh.triangles {
            let e1 = tri.v[1].sub(tri.v[0]);
            let e2 = tri.v[2].sub(tri.v[0]);
            assert!(e1.cross(e2).dot(tri.normal) > 0.0);
        }

        // Self-intersecting bowtie -> error names the crossing edges (edge 0 and edge 2)
        let bowtie = [(0.0, 0.0), (1.0, 1.0), (1.0, 0.0), (0.0, 1.0)];
        let err = Part::new_extrude(&bowtie, 0.1, c, None).unwrap_err();
        assert!(err.contains("edge 0") && err.contains("edge 2"), "err: {err}");
    }

    #[test]
    fn real_geometry_contact_detects_sloping_rod_with_overlapping_aabb() {
        let c = Color::parse("#997755").unwrap();
        // Block sitting at x in [0.0, 0.4], y in [0.0, 0.4], z in [-0.2, 0.2]
        let block = Part::new_box(0.4, 0.4, 0.4, c.clone(), None, Some("block".into()))
            .unwrap()
            .place(Anchor::parse("bottom_right").unwrap(), Vec3::ZERO);
        // Sloping rod passing strictly above-left of the block, whose AABB overlaps the block's AABB!
        // Block top-left corner is at (0.4, 0.4, 0). Rod runs from (0.0, 0.55, 0) to (0.6, 0.05, 0)
        // Wait: line through (0.0, 0.65) and (0.65, 0.0) has y + x = 0.65; at (0.4, 0.4), x+y=0.80 -> passes below?
        // Put rod above-left: from (0.1, 0.7, 0) to (0.7, 0.1, 0) -> x+y = 0.8 -> passes through (0.4, 0.4)!
        // Shift +0.15 in both X and Y: (0.25, 0.85, 0) to (0.85, 0.25, 0):
        //   Rod AABB: x in ~[0.22, 0.88], y in ~[0.22, 0.88] -> OVERLAPS block [0.0, 0.4] x [0.0, 0.4]!
        //   Distance from (0.4, 0.4) to line x+y=1.10 is (1.10 - 0.80)/sqrt(2) = 0.212 m >> radius 0.02 m!
        let rod = Part::new_rod(
            Vec3::new(0.25, 0.85, 0.0),
            Vec3::new(0.85, 0.25, 0.0),
            0.02,
            6,
            c,
            Some("sloping_rod".into()),
        )
        .unwrap();

        // Confirm their AABBs DO overlap!
        assert!(block.bounds().touches(rod.bounds(), 0.001));

        // Yet real triangle-geometry contact MUST find 2 separate clusters with gap ~ 0.19 m!
        let asset = Asset::new(
            "contact_test".into(),
            vec![SceneNode::Part(block), SceneNode::Part(rod)],
            None,
            None,
        )
        .unwrap();
        let scene = asset.build_scene_mesh();
        let clusters = find_contact_clusters(&scene);
        assert_eq!(clusters.len(), 2, "expected 2 clusters despite AABB overlap");
        assert!(
            clusters[0].nearest_cluster_distance_m > 0.15,
            "expected > 0.15 m true gap, got {}",
            clusters[0].nearest_cluster_distance_m
        );
    }

    #[test]
    fn pivoted_nodes_joints_animations_sockets_and_new_checks() {
        let c = Color::parse("#7a5a3a").unwrap();
        let body = Part::new_box(0.6, 0.6, 0.3, c.clone(), None, Some("frame".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);

        // Door hinged on front_left edge, carried through a move + turn!
        let door_raw = Part::new_box(0.6, 0.6, 0.02, c.clone(), None, Some("door".into()))
            .unwrap()
            .place(
                Anchor::parse("bottom_back").unwrap(),
                body.at(Anchor::parse("bottom_front").unwrap()),
            );
        let door = door_raw
            .hinge(
                door_raw.at(Anchor::parse("front_left").unwrap()),
                Direction::Up,
                0.0,
                90.0,
            )
            .unwrap();

        let drawer = Part::new_box(0.5, 0.15, 0.25, c, None, Some("drawer".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
            .slider(Direction::Front, 0.0, 0.20)
            .unwrap();

        let sock = Socket::new(
            "top_slot".into(),
            body.at(Anchor::parse("top").unwrap()),
            Direction::Front,
        )
        .unwrap();

        let asset = Asset::new(
            "unit".into(),
            vec![
                SceneNode::Part(body),
                SceneNode::Part(door),
                SceneNode::Part(drawer),
                SceneNode::Socket(sock),
            ],
            None,
            None,
        )
        .unwrap();

        let artifacts = build_asset(&asset, RenderMode::Sheet).unwrap();
        assert!(artifacts.check.ok);
        assert_eq!(artifacts.check.joints.len(), 2);
        assert_eq!(artifacts.check.sockets.len(), 1);
        assert_eq!(artifacts.check.sockets[0].facing, "front");

        // Sheet with joints must be 4 columns: 2048 x 1024
        let decoder = png::Decoder::new(artifacts.sheet_png.as_ref().unwrap().as_slice());
        let reader = decoder.read_info().unwrap();
        assert_eq!(reader.info().width, 2048);
        assert_eq!(reader.info().height, 1024);

        // Verify glTF node translations, extras, socket rotation, and animations
        let (json, bin) = parse_glb(artifacts.glb.as_ref().unwrap()).unwrap();
        let nodes = json["nodes"].as_array().unwrap();
        let door_node = nodes.iter().find(|n| n["name"] == "door").unwrap();
        assert!(door_node["translation"].is_array());
        assert_eq!(door_node["extras"]["meshwright"]["joint"]["type"], "hinge");
        assert_eq!(door_node["extras"]["meshwright"]["joint"]["max"], 90.0);

        let sock_node = nodes.iter().find(|n| n["name"] == "top_slot").unwrap();
        assert_eq!(sock_node["extras"]["meshwright"]["socket"], true);
        assert!(sock_node["rotation"].is_array());

        let anims = json["animations"].as_array().unwrap();
        assert_eq!(anims.len(), 2);
        assert_eq!(anims[0]["name"], "door_open");
        assert_eq!(anims[0]["channels"][0]["target"]["path"], "rotation");
        assert_eq!(anims[1]["name"], "drawer_open");
        assert_eq!(anims[1]["channels"][0]["target"]["path"], "translation");

        // Read back door_open animation sampler times & end quaternion from BIN chunk
        let in_acc = &json["accessors"][anims[0]["samplers"][0]["input"].as_u64().unwrap() as usize];
        assert_eq!(in_acc["min"][0], 0.0);
        assert_eq!(in_acc["max"][0], 1.0);
        let out_acc = &json["accessors"][anims[0]["samplers"][0]["output"].as_u64().unwrap() as usize];
        let out_bv = &json["bufferViews"][out_acc["bufferView"].as_u64().unwrap() as usize];
        let off = out_bv["byteOffset"].as_u64().unwrap() as usize;
        // Second quaternion (at t=1.0 -> 90 deg about +Y): [0, sin(45), 0, cos(45)]
        let q1_y = f32::from_le_bytes(bin[off + 20..off + 24].try_into().unwrap());
        let q1_w = f32::from_le_bytes(bin[off + 28..off + 32].try_into().unwrap());
        assert!((q1_y - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5);
        assert!((q1_w - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5);

        // Single-tile 1024x1024 render for moved tile
        let tile_art = build_asset(&asset, RenderMode::Tile(TileKind::MovedFrontLeft)).unwrap();
        let td = png::Decoder::new(tile_art.png.as_ref().unwrap().as_slice());
        let tr = td.read_info().unwrap();
        assert_eq!(tr.info().width, 1024);
        assert_eq!(tr.info().height, 1024);
        assert!(tile_art.sheet_png.is_none());
    }

    #[test]
    fn warnings_hinge_off_part_socket_outside_and_floating_when_moved() {
        let c = Color::parse("#887766").unwrap();
        let base = Part::new_box(0.4, 0.4, 0.4, c.clone(), None, Some("base".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        // Slider slides 1.0 m away -> separates from base -> floating_when_moved!
        let block = Part::new_box(0.2, 0.2, 0.2, c.clone(), None, Some("slider_block".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), base.at(Anchor::parse("top").unwrap()))
            .slider(Direction::Front, 0.0, 1.0)
            .unwrap();
        // Flap with hinge pivot 0.5 m away -> hinge_off_part!
        let flap = Part::new_box(0.2, 0.2, 0.02, c, None, Some("flap".into()))
            .unwrap()
            .place(Anchor::parse("back").unwrap(), base.at(Anchor::parse("front").unwrap()))
            .hinge(Vec3::new(0.0, 2.0, 0.0), Direction::Up, 0.0, 45.0)
            .unwrap();
        // Socket 0.5 m outside asset bounds -> socket_outside!
        let far_sock = Socket::new("far".into(), Vec3::new(0.0, 2.5, 0.0), Direction::Up).unwrap();

        let asset = Asset::new(
            "warn_j".into(),
            vec![
                SceneNode::Part(base),
                SceneNode::Part(block),
                SceneNode::Part(flap),
                SceneNode::Socket(far_sock),
            ],
            None,
            None,
        )
        .unwrap();
        let art = build_asset(&asset, RenderMode::None).unwrap();
        let codes: Vec<&str> = art.check.warnings.iter().map(|w| w.code.as_str()).collect();
        assert!(codes.contains(&"hinge_off_part"), "codes: {codes:?}");
        assert!(codes.contains(&"floating_when_moved"), "codes: {codes:?}");
        assert!(codes.contains(&"socket_outside"), "codes: {codes:?}");
    }

    #[test]
    fn palette_and_sheet_without_joints_stays_3_columns() {
        let pal = Palette::from_json_str(
            r##"{"name": "workshop", "colors": {"oak": "#7a5a3a"}}"##,
            "palette.json",
        )
        .unwrap();
        let oak = pal.get("oak").unwrap().clone();
        let b = Part::new_box(1.0, 1.0, 1.0, oak, None, Some("cube".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let asset = Asset::new("no_j".into(), vec![SceneNode::Part(b)], None, Some(pal)).unwrap();
        let art = build_asset(&asset, RenderMode::Sheet).unwrap();
        let decoder = png::Decoder::new(art.sheet_png.as_ref().unwrap().as_slice());
        let reader = decoder.read_info().unwrap();
        assert_eq!(reader.info().width, 1536);
        assert_eq!(reader.info().height, 1024);

        let scene = asset.build_scene_mesh();
        let frame = SceneFrame::from_scene(&scene, 30.0, 1.12);
        assert!((frame.ortho_half_extent - frame.distance * frame.tan_half_fov).abs() < 1e-12);
        let img = SoftwareRenderer.render(&scene, &RenderConfig::default()).unwrap();
        assert_eq!(img.width, 768);
    }

    #[test]
    fn group_turn_carries_child_joint_and_socket() {
        let c = Color::parse("#556677").unwrap();
        let door = Part::new_box(0.4, 0.5, 0.02, c, None, Some("door".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
            .hinge(Vec3::new(0.2, 0.25, 0.01), Direction::Up, 0.0, 90.0)
            .unwrap();
        let sock = Socket::new("mount".into(), Vec3::new(0.0, 0.5, 0.0), Direction::Front).unwrap();
        let g = Group::new(
            "unit".into(),
            vec![SceneNode::Part(door), SceneNode::Socket(sock)],
        )
        .unwrap()
        .turn(90.0, Direction::Up, Some(Vec3::ZERO));

        let asset = Asset::new("turned_unit".into(), vec![SceneNode::Group(g)], None, None).unwrap();
        let scene = asset.build_scene_mesh();
        // Turning +90 about Up maps front (+Z) -> left (+X), left (+X) -> back (-Z)
        assert_vec_close(scene.sockets[0].facing, Vec3::new(1.0, 0.0, 0.0), 1e-9);
        assert_vec_close(scene.joints[0].joint.pivot, Vec3::new(0.01, 0.25, -0.2), 1e-9);
    }

    #[test]
    fn wall_openings_reveals_end_opening_facing_and_validation() {
        use crate::building::Opening;

        let stone = Color::parse("#808488").unwrap();
        // Wall from right-front (-2, 0, 1) to left-front (+2, 0, 1) faces front (+Z)
        let door = Opening::new(2.0, 1.0, 2.0, 0.0, Some("door".into())).unwrap();
        let win = Opening::new(0.6, 0.5, 0.8, 1.2, None).unwrap();
        let w = Part::new_wall(
            Vec3::new(-2.0, 0.0, 1.0),
            Vec3::new(2.0, 0.0, 1.0),
            3.0,
            0.30,
            stone.clone(),
            vec![door, win],
            Some("front_wall".into()),
        )
        .unwrap();

        let mesh = w.build_mesh("front_wall".into(), "a/front_wall".into());
        assert_eq!(mesh.triangles.len(), w.triangle_count());
        // Verify front face normal points +Z, reveals exist, and all triangles have unit outward normals
        assert!(mesh.triangles.iter().any(|t| t.normal.z > 0.99));
        assert!(mesh.triangles.iter().any(|t| t.normal.z < -0.99));
        // Door jamb reveals face +X and -X inside the doorway
        let door_jamb_reveals = mesh
            .triangles
            .iter()
            .filter(|t| {
                t.normal.x.abs() > 0.99
                    && t.v[0].x.abs() < 1.0
                    && t.v.iter().all(|p| p.y <= 2.001)
            })
            .count();
        assert!(door_jamb_reveals >= 4, "expected door jamb reveal quads");

        // opening_point for named and auto-named ("opening_1") openings
        let door_bot_front = w
            .opening_point("door", Anchor::parse("bottom_front").unwrap())
            .unwrap();
        assert_vec_close(door_bot_front, Vec3::new(0.0, 0.0, 1.15), 1e-9);
        let win_center = w
            .opening_point("opening_1", Anchor::parse("center").unwrap())
            .unwrap();
        assert_vec_close(win_center, Vec3::new(-1.4, 1.6, 1.0), 1e-9);

        // Opening right at the start end of the wall (u_min == 0.0) succeeds cleanly
        let end_op = Opening::new(0.5, 1.0, 2.0, 0.0, Some("end_door".into())).unwrap();
        let w_end = Part::new_wall(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(3.0, 0.0, 0.0),
            3.0,
            0.25,
            stone.clone(),
            vec![end_op],
            Some("end_wall".into()),
        )
        .unwrap();
        assert!(w_end.triangle_count() > 12);

        // Overlapping openings rejected naming both openings and the wall
        let op_a = Opening::new(1.0, 0.8, 1.0, 0.5, Some("win_a".into())).unwrap();
        let op_b = Opening::new(1.3, 0.8, 1.0, 0.5, Some("win_b".into())).unwrap();
        let err_ov = Part::new_wall(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(3.0, 0.0, 0.0),
            3.0,
            0.25,
            stone.clone(),
            vec![op_a, op_b],
            Some("north_wall".into()),
        )
        .unwrap_err();
        assert!(err_ov.contains("win_a") && err_ov.contains("win_b") && err_ov.contains("north_wall"));

        // Out-of-bounds opening rejected naming opening and wall
        let op_oob = Opening::new(2.8, 1.0, 1.0, 0.5, Some("bad_win".into())).unwrap();
        let err_oob = Part::new_wall(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(3.0, 0.0, 0.0),
            3.0,
            0.25,
            stone,
            vec![op_oob],
            Some("south_wall".into()),
        )
        .unwrap_err();
        assert!(err_oob.contains("bad_win") && err_oob.contains("south_wall"));
    }

    #[test]
    fn boards_openings_color_neighbors_run_both_ways_and_seed_determinism() {
        use crate::building::{build_boards_group, BoardRun, Opening};
        use crate::math::DetRng;

        let cols = vec![
            Color::parse("#7a5a3a").unwrap(),
            Color::parse("#6b4e33").unwrap(),
            Color::parse("#8a6a45").unwrap(),
        ];
        let win = Opening::new(1.5, 0.6, 0.8, 0.9, Some("win".into())).unwrap();

        let s_up = DetRng::derive_seed(42, "clad_up");
        let g_up = build_boards_group(
            Vec3::new(-1.5, 0.0, 0.0),
            Vec3::new(1.5, 0.0, 0.0),
            2.4,
            0.03,
            0.20,
            cols.clone(),
            BoardRun::Up,
            0.01,
            &[win.clone()],
            0.012,
            0.0,
            s_up,
            "clad_up".into(),
        )
        .unwrap();
        let g_up_2 = build_boards_group(
            Vec3::new(-1.5, 0.0, 0.0),
            Vec3::new(1.5, 0.0, 0.0),
            2.4,
            0.03,
            0.20,
            cols.clone(),
            BoardRun::Up,
            0.01,
            &[win.clone()],
            0.012,
            0.0,
            s_up,
            "clad_up".into(),
        )
        .unwrap();
        assert_eq!(g_up, g_up_2);
        // jitter never changes board tops; max.y must be exact height (2.4)
        assert!((g_up.bounds().max.y - 2.4).abs() < 1e-9);

        // No board may enter the interior of the window opening [x in -0.3..0.3, y in 0.9..1.7]
        for child in &g_up.children {
            let b = child.bounds();
            let overlaps_x = b.min.x < 0.3 - 1e-4 && b.max.x > -0.3 + 1e-4;
            let overlaps_y = b.min.y < 1.7 - 1e-4 && b.max.y > 0.9 + 1e-4;
            assert!(!(overlaps_x && overlaps_y), "board entered window: {b:?}");
        }

        // Neighbouring full-strip boards without openings never share a colour
        let g_plain = build_boards_group(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            2.0,
            0.03,
            0.20,
            cols.clone(),
            BoardRun::Up,
            0.0,
            &[],
            0.0,
            0.0,
            DetRng::derive_seed(7, "plain"),
            "plain".into(),
        )
        .unwrap();
        for pair in g_plain.children.windows(2) {
            if let (SceneNode::Part(a), SceneNode::Part(b)) = (&pair[0], &pair[1]) {
                assert_ne!(a.color, b.color);
            }
        }

        // run="along" builds horizontal boards stacked bottom-to-top
        let g_along = build_boards_group(
            Vec3::new(-1.5, 0.0, 0.0),
            Vec3::new(1.5, 0.0, 0.0),
            2.4,
            0.03,
            0.24,
            cols,
            BoardRun::Along,
            0.0,
            &[win],
            0.0,
            0.0,
            DetRng::derive_seed(42, "clad_along"),
            "clad_along".into(),
        )
        .unwrap();
        assert!(g_along.children.len() > 10);
        for child in &g_along.children {
            let b = child.bounds();
            let overlaps_x = b.min.x < 0.3 - 1e-4 && b.max.x > -0.3 + 1e-4;
            let overlaps_y = b.min.y < 1.7 - 1e-4 && b.max.y > 0.9 + 1e-4;
            assert!(!(overlaps_x && overlaps_y), "along board entered window: {b:?}");
        }
    }

    #[test]
    fn roof_gable_shed_pitch_overhang_courses_gables_and_ridge_point() {
        use crate::building::{build_roof_group, RoofKind};

        let body = Part::new_box(
            4.0,
            3.0,
            3.0,
            Color::parse("#888888").unwrap(),
            None,
            Some("walls".into()),
        )
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);

        let roof_c = Color::parse("#4a382c").unwrap();
        let gable_c = Color::parse("#7a5a3a").unwrap();
        let r = build_roof_group(
            body.bounds(),
            35.0,
            0.12,
            roof_c.clone(),
            0.30,
            Some(0.40),
            Direction::Left,
            RoofKind::Gable,
            Direction::Back,
            0,
            None,
            0.0,
            Some(gable_c),
            0,
            "roof".into(),
        )
        .unwrap();

        let rb = r.bounds();
        // Length along ridge (X): 4.0 + 2 * 0.30 = 4.60
        assert!((rb.size().0 - 4.60).abs() < 1e-6, "got width {}", rb.size().0);
        // Span across eaves (Z): 3.0 + 2 * 0.40 = 3.80
        assert!((rb.size().2 - 3.80).abs() < 1e-6, "got depth {}", rb.size().2);
        // Ridge top height: 3.0 + 1.5 * tan(35°) + 0.12 / cos(35°)
        let expected_top = 3.0 + 1.5 * 35.0_f64.to_radians().tan() + 0.12 / 35.0_f64.to_radians().cos();
        assert!((rb.max.y - expected_top).abs() < 1e-6);

        // ridge_point center, left, right
        assert_vec_close(r.ridge_point("center").unwrap(), Vec3::new(0.0, expected_top, 0.0), 1e-6);
        assert_vec_close(r.ridge_point("left").unwrap(), Vec3::new(2.3, expected_top, 0.0), 1e-6);
        assert_vec_close(r.ridge_point("right").unwrap(), Vec3::new(-2.3, expected_top, 0.0), 1e-6);
        assert!(r.ridge_point("front").is_err());

        // Roof + body should connect cleanly (1 contact cluster, 0 warnings)
        let asset = Asset::new(
            "gable_test".into(),
            vec![SceneNode::Part(body.clone()), SceneNode::Group(r)],
            None,
            None,
        )
        .unwrap();
        let art = build_asset(&asset, RenderMode::None).unwrap();
        assert!(art.check.warnings.is_empty(), "{:?}", art.check.warnings);

        // Shed roof with shingle courses and gables builds cleanly too
        let shed = build_roof_group(
            body.bounds(),
            15.0,
            0.08,
            roof_c.clone(),
            0.20,
            Some(0.25),
            Direction::Left,
            RoofKind::Shed,
            Direction::Back,
            5,
            Some(vec![roof_c, Color::parse("#3a2c22").unwrap()]),
            0.01,
            Some(Color::parse("#777777").unwrap()),
            99,
            "shed_roof".into(),
        )
        .unwrap();
        let shed_asset = Asset::new(
            "shed_test".into(),
            vec![SceneNode::Part(body), SceneNode::Group(shed)],
            None,
            None,
        )
        .unwrap();
        let shed_art = build_asset(&shed_asset, RenderMode::None).unwrap();
        assert!(shed_art.check.warnings.is_empty(), "{:?}", shed_art.check.warnings);
    }

    #[test]
    fn mirrored_windings_names_and_hinge_sign_flip() {
        let c = Color::parse("#8a6a45").unwrap();
        let leaf = Part::new_box(0.6, 1.2, 0.04, c, None, Some("gate_left".into()))
            .unwrap()
            .place(Anchor::parse("bottom_left").unwrap(), Vec3::new(0.65, 0.0, 0.0))
            .hinge(Vec3::new(0.65, 0.6, 0.02), Direction::Up, 0.0, 90.0)
            .unwrap();
        let right = leaf.mirrored(Direction::Left, Vec3::ZERO, None).unwrap();
        assert_eq!(right.name.as_deref(), Some("gate_right"));

        // Verify mirrored hinge flipped axis from Up (+Y) to Down (-Y) so +90° still swings outward (+Z)
        let j = right.joint.as_ref().unwrap();
        assert_vec_close(j.pivot, Vec3::new(-0.65, 0.6, 0.02), 1e-9);
        assert_vec_close(j.axis, Vec3::new(0.0, -1.0, 0.0), 1e-9);

        // Verify all triangles on mirrored mesh still have outward CCW normals
        let mesh = right.build_mesh("gate_right".into(), "t/gate_right".into());
        let center = right.bounds().center();
        for (i, tri) in mesh.triangles.iter().enumerate() {
            let cross = tri.v[1].sub(tri.v[0]).cross(tri.v[2].sub(tri.v[0]));
            assert!(cross.dot(tri.normal) > 0.0, "mirrored tri {i} bad winding");
            let centroid = tri.v[0].add(tri.v[1]).add(tri.v[2]).scale(1.0 / 3.0);
            assert!(centroid.sub(center).dot(tri.normal) > 0.0, "mirrored tri {i} inward normal");
        }
    }

    #[test]
    fn repeat_parts_and_groups() {
        let c = Color::parse("#777777").unwrap();
        let post = Part::new_box(0.1, 1.0, 0.1, c, None, Some("post".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let row = post.repeat(4, Direction::Left, 0.5, None).unwrap();
        assert_eq!(row.name, "post_row");
        assert_eq!(row.children.len(), 4);
        assert!((row.bounds().size().0 - 1.6).abs() < 1e-9);
        for (i, child) in row.children.iter().enumerate() {
            if let SceneNode::Part(p) = child {
                assert_eq!(p.name.as_deref(), Some(format!("post_{}", i + 1).as_str()));
            } else {
                panic!("expected Part");
            }
        }
    }

    #[test]
    fn cutaway_tiles_dark_backfaces_and_hidden_parts_visibility() {
        let wall_c = Color::parse("#cccccc").unwrap();
        let inner_c = Color::parse("#cc3322").unwrap();
        // Enclosed 4-wall room + roof hiding an interior box at rest, revealed at cutaway=1.5
        let floor = Part::new_box(3.0, 0.2, 3.0, wall_c.clone(), None, Some("floor".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let w_f = Part::new_wall(
            Vec3::new(-1.5, 0.2, 1.35),
            Vec3::new(1.5, 0.2, 1.35),
            2.6,
            0.30,
            wall_c.clone(),
            vec![],
            Some("w_f".into()),
        )
        .unwrap();
        let w_b = w_f.mirrored(Direction::Front, Vec3::ZERO, Some("w_b".into())).unwrap();
        let w_l = Part::new_wall(
            Vec3::new(1.35, 0.2, 1.2),
            Vec3::new(1.35, 0.2, -1.2),
            2.6,
            0.30,
            wall_c.clone(),
            vec![],
            Some("w_l".into()),
        )
        .unwrap();
        let w_r = w_l.mirrored(Direction::Left, Vec3::ZERO, Some("w_r".into())).unwrap();
        let cap = Part::new_box(3.0, 0.2, 3.0, wall_c, None, Some("cap".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 2.8, 0.0));
        let interior_crate = Part::new_box(0.8, 0.8, 0.8, inner_c, None, Some("inner_crate".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.2, 0.0));

        // Without cutaway -> inner_crate is hidden
        let no_cut = Asset::new(
            "room_no_cut".into(),
            vec![
                SceneNode::Part(floor.clone()),
                SceneNode::Part(w_f.clone()),
                SceneNode::Part(w_b.clone()),
                SceneNode::Part(w_l.clone()),
                SceneNode::Part(w_r.clone()),
                SceneNode::Part(cap.clone()),
                SceneNode::Part(interior_crate.clone()),
            ],
            None,
            None,
        )
        .unwrap();
        let art_no_cut = build_asset(&no_cut, RenderMode::Sheet).unwrap();
        assert!(art_no_cut
            .check
            .warnings
            .iter()
            .any(|w| w.code == "hidden_parts"));

        // With cutaway=1.6 -> 4-column sheet (2048x1024), inner_crate becomes visible!
        let with_cut = no_cut.with_cutaway(Some(1.6)).unwrap();
        let art_cut = build_asset(&with_cut, RenderMode::Sheet).unwrap();
        assert!(
            !art_cut
                .check
                .warnings
                .iter()
                .any(|w| w.code == "hidden_parts"),
            "unexpected hidden_parts: {:?}",
            art_cut.check.warnings
        );
        let dec = png::Decoder::new(art_cut.sheet_png.as_ref().unwrap().as_slice());
        let info = dec.read_info().unwrap();
        assert_eq!(info.info().width, 2048);
        assert_eq!(info.info().height, 1024);

        // Single-tile cut_top shows exposed dark back-faces (darker than normal top grey)
        let art_cut_top = build_asset(&with_cut, RenderMode::parse("cut top").unwrap()).unwrap();
        let dec2 = png::Decoder::new(art_cut_top.png.as_ref().unwrap().as_slice());
        let mut reader = dec2.read_info().unwrap();
        let mut buf = vec![0_u8; reader.output_buffer_size()];
        reader.next_frame(&mut buf).unwrap();
        // Count dark wall-band pixels (low luminance grey < 110, neutral R≈G≈B)
        let dark_band_pixels = buf
            .chunks_exact(3)
            .filter(|px| {
                let (r, g, b) = (px[0], px[1], px[2]);
                r > 20 && r < 115 && (r as i32 - g as i32).abs() <= 5 && (g as i32 - b as i32).abs() <= 5
            })
            .count();
        assert!(
            dark_band_pixels > 500,
            "expected exposed dark back-face wall band in cut: top (found {dark_band_pixels} px)"
        );
    }

    #[test]
    fn scale_500_parts_10000_triangles_speed_and_determinism() {
        let slab = Part::new_box(9.0, 0.2, 7.0, Color::parse("#666a6e").unwrap(), None, Some("slab".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let c1 = Color::parse("#8a6a45").unwrap();
        let c2 = Color::parse("#6e4b2c").unwrap();
        let mut nodes = vec![SceneNode::Part(slab)];
        let mut idx = 0_usize;
        for ix in 0..25 {
            for iz in 0..20 {
                if idx >= 499 {
                    break;
                }
                let x = -4.2 + (ix as f64) * 0.35;
                let z = -3.2 + (iz as f64) * 0.33;
                let col = if (ix + iz) % 2 == 0 { c1.clone() } else { c2.clone() };
                let p = Part::new_cylinder(0.11, 1.8, 6, vec![col], None, Some(format!("p_{idx}")))
                    .unwrap()
                    .place(Anchor::parse("bottom").unwrap(), Vec3::new(x, 0.2, z));
                nodes.push(SceneNode::Part(p));
                idx += 1;
            }
        }
        let asset = Asset::new("big_rust".into(), nodes, Some(12000), None)
            .unwrap()
            .with_cutaway(Some(1.2))
            .unwrap();
        assert_eq!(asset.parts.len(), 500);
        assert!(asset.triangles >= 9900);

        let a1 = build_asset(&asset, RenderMode::Sheet).unwrap();
        let a2 = build_asset(&asset, RenderMode::Sheet).unwrap();
        assert!(a1.check.ok);
        assert!(a1.check.warnings.is_empty(), "{:?}", a1.check.warnings);
        // Parallel sheet rendering must remain byte-identical across runs
        assert_eq!(a1.sheet_png, a2.sheet_png);
        assert_eq!(a1.png, a2.png);
        assert_eq!(a1.glb, a2.glb);
    }

    #[test]
    fn roof_on_jittered_board_wall_has_no_floating_parts_and_ragged_lowers_only() {
        use crate::building::{build_boards_group, build_roof_group, BoardRun, RoofKind};
        use crate::math::DetRng;

        let cols = vec![
            Color::parse("#7a5a3a").unwrap(),
            Color::parse("#6b4e33").unwrap(),
            Color::parse("#8a6a45").unwrap(),
        ];
        let h = 2.25;
        let back_wall = Part::new_wall(
            Vec3::new(1.5, 0.0, -1.0),
            Vec3::new(-1.5, 0.0, -1.0),
            h,
            0.20,
            cols[0].clone(),
            vec![],
            Some("back_wall".into()),
        )
        .unwrap();
        let front_boards = build_boards_group(
            Vec3::new(-1.5, 0.0, 1.0),
            Vec3::new(1.5, 0.0, 1.0),
            h,
            0.04,
            0.20,
            cols.clone(),
            BoardRun::Up,
            0.0,
            &[],
            0.015,
            0.0,
            DetRng::derive_seed(3, "front_boards"),
            "front_boards".into(),
        )
        .unwrap();
        // Every board top is exact h = 2.25 even with jitter = 0.015
        for c in &front_boards.children {
            assert!((c.bounds().max.y - h).abs() < 1e-9);
        }
        // Depth protrusion actually varies across boards
        let z_mins: Vec<f64> = front_boards.children.iter().map(|c| c.bounds().min.z).collect();
        let z_spread = z_mins.iter().cloned().fold(f64::NEG_INFINITY, f64::max)
            - z_mins.iter().cloned().fold(f64::INFINITY, f64::min);
        assert!(z_spread > 0.005);

        let left_wall = Part::new_wall(
            Vec3::new(1.4, 0.0, 0.9),
            Vec3::new(1.4, 0.0, -0.9),
            h,
            0.20,
            cols[0].clone(),
            vec![],
            Some("left_wall".into()),
        )
        .unwrap();
        let right_wall = Part::new_wall(
            Vec3::new(-1.4, 0.0, -0.9),
            Vec3::new(-1.4, 0.0, 0.9),
            h,
            0.20,
            cols[0].clone(),
            vec![],
            Some("right_wall".into()),
        )
        .unwrap();
        let walls = Group::new(
            "walls".into(),
            vec![
                SceneNode::Part(back_wall),
                SceneNode::Group(front_boards),
                SceneNode::Part(left_wall),
                SceneNode::Part(right_wall),
            ],
        )
        .unwrap();
        assert!((walls.bounds().max.y - h).abs() < 1e-9);

        let r = build_roof_group(
            walls.bounds(),
            20.0,
            0.10,
            Color::parse("#4d5662").unwrap(),
            0.20,
            Some(0.20),
            Direction::Left,
            RoofKind::Shed,
            Direction::Back,
            0,
            None,
            0.0,
            Some(cols[1].clone()),
            0,
            "roof".into(),
        )
        .unwrap();

        let asset = Asset::new(
            "board_enclosure".into(),
            vec![SceneNode::Group(walls), SceneNode::Group(r)],
            None,
            None,
        )
        .unwrap();
        let art = build_asset(&asset, RenderMode::None).unwrap();
        assert!(
            art.check.warnings.is_empty(),
            "expected no floating_parts or other warnings, got: {:?}",
            art.check.warnings
        );

        // ragged lowers board tops in [0, ragged] and never raises above h
        let ragged_boards = build_boards_group(
            Vec3::new(-1.5, 0.0, 0.0),
            Vec3::new(1.5, 0.0, 0.0),
            h,
            0.04,
            0.20,
            cols,
            BoardRun::Up,
            0.01,
            &[],
            0.01,
            0.05,
            DetRng::derive_seed(9, "ragged_fence"),
            "ragged_fence".into(),
        )
        .unwrap();
        let mut min_top = f64::INFINITY;
        let mut max_top = f64::NEG_INFINITY;
        for c in &ragged_boards.children {
            let top = c.bounds().max.y;
            assert!(top <= h + 1e-9, "ragged raised board top to {top} > {h}");
            assert!(top >= h - 0.05 - 1e-9, "ragged lowered board top too far: {top}");
            min_top = min_top.min(top);
            max_top = max_top.max(top);
        }
        assert!(max_top - min_top > 0.01, "expected ragged tops to vary");
    }

    #[test]
    fn curves_paths_arc_ring_helix_hang_then_and_direction() {
        use crate::curves::CurvePath;

        // Smooth path passes through control points
        let p = CurvePath::from_points(
            vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(0.5, 0.4, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
            ],
            true,
            false,
        )
        .unwrap();
        assert_vec_close(p.at(0.0).unwrap(), Vec3::new(0.0, 0.0, 0.0), 1e-6);
        assert_vec_close(p.at(1.0).unwrap(), Vec3::new(1.0, 0.0, 0.0), 1e-6);
        assert!(p.length() > 1.0);
        assert!((p.direction(0.5).unwrap().length() - 1.0).abs() < 1e-6);

        // Semicircular arc through (1,0,0), (0,1,0), (-1,0,0) -> radius 1, length pi
        let a = CurvePath::new_arc(
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(-1.0, 0.0, 0.0),
        )
        .unwrap();
        assert!((a.length() - std::f64::consts::PI).abs() < 1e-3);
        assert_vec_close(a.at(0.5).unwrap(), Vec3::new(0.0, 1.0, 0.0), 1e-4);
        assert_vec_close(a.direction(0.5).unwrap(), Vec3::new(-1.0, 0.0, 0.0), 1e-4);

        // Ring length = 2*pi*r, closed
        let r = CurvePath::new_ring(Vec3::new(0.0, 0.5, 0.0), 0.3, Direction::Up).unwrap();
        assert!(r.closed);
        assert!((r.length() - 2.0 * std::f64::consts::PI * 0.3).abs() < 1e-3);
        assert_vec_close(r.at(0.0).unwrap(), r.at(1.0).unwrap(), 1e-6);

        // Helix rises exact height over turns revolutions
        let h = CurvePath::new_helix(Vec3::ZERO, 0.2, 1.0, 2.0, Direction::Up).unwrap();
        let expected_len = ((2.0 * std::f64::consts::PI * 0.2 * 2.0).powi(2) + 1.0_f64.powi(2)).sqrt();
        assert!((h.length() - expected_len).abs() < 5e-3);
        assert!((h.at(0.0).unwrap().y - 0.0).abs() < 1e-6);
        assert!((h.at(1.0).unwrap().y - 1.0).abs() < 1e-6);

        // Catenary hang: exact sag and symmetry for level endpoints
        let sag = 0.25;
        let rope = CurvePath::new_hang(
            Vec3::new(-1.0, 1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            sag,
        )
        .unwrap();
        let mid = rope.at(0.5).unwrap();
        assert!((mid.y - (1.0 - sag)).abs() < 1e-4, "mid.y = {}", mid.y);
        assert!(mid.x.abs() < 1e-4);
        let q1 = rope.at(0.25).unwrap();
        let q3 = rope.at(0.75).unwrap();
        assert!((q1.y - q3.y).abs() < 1e-4, "hang not symmetric: {} vs {}", q1.y, q3.y);
        assert!((q1.x + q3.x).abs() < 1e-4);

        // Path.then joins end-to-start and rejects gap > 1 mm
        let s1 = CurvePath::from_points(vec![Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0)], false, false).unwrap();
        let s2 = CurvePath::from_points(vec![Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 1.0, 0.0)], false, false).unwrap();
        let joined = s1.then(&s2).unwrap();
        assert!((joined.length() - 2.0).abs() < 1e-6);
        let far = CurvePath::from_points(vec![Vec3::new(1.01, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0)], false, false).unwrap();
        assert!(s1.then(&far).is_err());
    }

    #[test]
    fn tubes_sweeps_hollow_bends_twists_bevels_are_closed_and_valid() {
        use crate::curves::{is_mesh_closed, rect_outline, CurvePath, DetailLevel, OpenFace, ShadingMode};

        let c = Color::parse("#668899").unwrap();

        // 3D helical tube & closed ring tube
        let h_path = CurvePath::new_helix(Vec3::ZERO, 0.2, 0.8, 1.5, Direction::Up).unwrap();
        let h_tube = Part::new_tube(h_path, 0.03, Some(0.01), None, None, c.clone(), true, Some("coil".into())).unwrap();
        let h_mesh = h_tube.build_mesh("coil".into(), "t/coil".into());
        assert!(is_mesh_closed(&h_mesh), "tapered helical tube must be closed");
        assert!(h_mesh.pinch_points.is_empty());

        let r_path = CurvePath::new_ring(Vec3::ZERO, 0.3, Direction::Up).unwrap();
        let r_tube = Part::new_tube(r_path.clone(), 0.03, None, None, None, c.clone(), true, Some("torus".into())).unwrap();
        let r_mesh = r_tube.build_mesh("torus".into(), "t/torus".into());
        assert!(is_mesh_closed(&r_mesh), "ring tube must be closed");

        // 3D sweep with parallel transport (no flip on 3D curve)
        let s_path = CurvePath::from_points(
            vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(0.0, 0.4, 0.4),
                Vec3::new(0.4, 0.8, 0.4),
                Vec3::new(0.4, 1.2, 0.0),
            ],
            true,
            false,
        )
        .unwrap();
        let rect = rect_outline(0.04, 0.06, 0.008).unwrap();
        let sw = Part::new_sweep(&rect, s_path, 45.0, c.clone(), true, Some("rail".into())).unwrap();
        let sw_mesh = sw.build_mesh("rail".into(), "t/rail".into());
        assert!(is_mesh_closed(&sw_mesh), "3D sweep must be closed");
        assert!(sw_mesh.pinch_points.is_empty());

        // Hollow smooth lathe (pot open at top, bell open at bottom): closed + inward inner normals
        let pot = Part::new_lathe_ex(
            vec![(0.08, 0.0), (0.14, 0.10), (0.10, 0.22)],
            None,
            true,
            None,
            Some(0.012),
            vec![c.clone()],
            None,
            Some("pot".into()),
            crate::scene::PartKind::Lathe,
        )
        .unwrap();
        let pot_mesh = pot.build_mesh("pot".into(), "t/pot".into());
        assert!(is_mesh_closed(&pot_mesh), "hollow pot lathe must be closed");
        // Check some inner cavity triangles have normals pointing inward toward axis
        let has_inward = pot_mesh.triangles.iter().any(|t| {
            let cen = t.v[0].add(t.v[1]).add(t.v[2]).scale(1.0 / 3.0);
            let radial = Vec3::new(cen.x, 0.0, cen.z);
            radial.length() > 0.02 && radial.dot(t.normal) < -0.01
        });
        assert!(has_inward, "hollow pot must have inward-pointing interior normals");

        let bell = Part::new_lathe_ex(
            vec![(0.14, 0.0), (0.09, 0.14), (0.0, 0.22)],
            None,
            true,
            None,
            Some(0.012),
            vec![c.clone()],
            None,
            Some("bell".into()),
            crate::scene::PartKind::Lathe,
        )
        .unwrap();
        assert!(
            is_mesh_closed(&bell.build_mesh("bell".into(), "t/bell".into())),
            "hollow bell lathe must be closed"
        );

        // Hollow box & hollow extrude
        let tray = Part::new_box_ex(0.4, 0.12, 0.3, c.clone(), None, None, false, Some(0.02), Some(OpenFace::Top), Some("tray".into())).unwrap();
        assert!(is_mesh_closed(&tray.build_mesh("tray".into(), "t/tray".into())));

        let hex = crate::curves::circle_outline(0.15, 6).unwrap();
        let h_ext = Part::new_extrude_ex(&hex, 0.2, c.clone(), None, false, Some(0.02), Some(OpenFace::Front), Some("cup".into())).unwrap();
        assert!(is_mesh_closed(&h_ext.build_mesh("cup".into(), "t/cup".into())));

        // Beveled box (chamfer = 44 tris, rounded scales with detail) and beveled extrude
        let ch = Part::new_box_ex(0.5, 0.4, 0.3, c.clone(), None, Some(0.04), false, None, None, Some("ch".into())).unwrap();
        let ch_mesh = ch.build_mesh("ch".into(), "t/ch".into());
        assert_eq!(ch_mesh.triangles.len(), 44);
        assert!(is_mesh_closed(&ch_mesh));

        let rd = Part::new_box_ex(0.5, 0.4, 0.3, c.clone(), None, Some(0.04), true, None, None, Some("rd".into())).unwrap();
        let rd_low = rd.build_mesh_with_options("rd".into(), "t/rd".into(), Some(DetailLevel::Low), ShadingMode::Flat);
        let rd_med = rd.build_mesh_with_options("rd".into(), "t/rd".into(), Some(DetailLevel::Medium), ShadingMode::Flat);
        let rd_hi = rd.build_mesh_with_options("rd".into(), "t/rd".into(), Some(DetailLevel::High), ShadingMode::Flat);
        assert!(is_mesh_closed(&rd_med));
        assert!(rd_low.triangles.len() < rd_med.triangles.len());
        assert!(rd_med.triangles.len() < rd_hi.triangles.len());

        let bext = Part::new_extrude_ex(&hex, 0.2, c.clone(), Some(0.02), true, None, None, Some("bext".into())).unwrap();
        assert!(is_mesh_closed(&bext.build_mesh("bext".into(), "t/bext".into())));

        // Bend & twist keep shapes closed and preserve fixed end
        let bar = Part::new_box(0.06, 0.06, 1.0, c.clone(), None, Some("bar".into()))
            .unwrap()
            .place(Anchor::parse("back").unwrap(), Vec3::ZERO);
        let bent = bar.bend(60.0, Direction::Front, Direction::Up, None).unwrap();
        let bent_mesh = bent.build_mesh("bar".into(), "t/bar".into());
        assert!(is_mesh_closed(&bent_mesh), "bent box must stay closed");
        assert!(bent_mesh.bounds.min.z.abs() < 1e-4, "fixed back end must stay near z=0");
        assert!(bent_mesh.bounds.max.y > 0.25, "bent front end must rise toward +Y");

        let twisted = bar.twist(90.0, Direction::Front).unwrap();
        assert!(is_mesh_closed(&twisted.build_mesh("bar".into(), "t/bar".into())));
    }

    #[test]
    fn arched_wall_spin_joint_smooth_normals_and_new_checks() {
        use crate::building::{Opening, OpeningTop};
        use crate::curves::{is_mesh_closed, CurvePath, DetailLevel, ShadingMode};
        use crate::render::{BesideConfig, TileKind};

        let c = Color::parse("#887766").unwrap();

        // Wall with round + pointed + segment arched openings is closed & crown matches opening_point("top")
        let o_round = Opening::new_with_top(1.0, 0.8, 1.6, 0.0, OpeningTop::Round, None, Some("arch".into())).unwrap();
        let o_point = Opening::new_with_top(2.4, 0.6, 1.0, 0.7, OpeningTop::Pointed, None, Some("lancet".into())).unwrap();
        let o_seg = Opening::new_with_top(3.5, 0.7, 0.8, 0.8, OpeningTop::Segment, Some(0.15), Some("seg".into())).unwrap();
        let wall = Part::new_wall(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(4.4, 0.0, 0.0),
            2.2,
            0.30,
            c.clone(),
            vec![o_round, o_point, o_seg],
            Some("arch_wall".into()),
        )
        .unwrap();
        let wmesh = wall.build_mesh("arch_wall".into(), "t/arch_wall".into());
        assert!(is_mesh_closed(&wmesh), "arched wall must be closed manifold");
        assert_vec_close(
            wall.opening_point("arch", Anchor::parse("top").unwrap()).unwrap(),
            Vec3::new(1.0, 1.6, 0.0),
            1e-9,
        );

        // Smooth normals split at 90-deg cap crease on a cylinder while smoothing sides
        let cyl = Part::new_cylinder_ex(0.25, 0.8, None, vec![c.clone()], None, Some("drum".into()))
            .unwrap()
            .smooth(40.0)
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let cmesh = cyl.build_mesh_with_options("drum".into(), "t/drum".into(), Some(DetailLevel::Medium), ShadingMode::Flat);
        assert!(cmesh.is_smooth);
        // Side triangles should have vertex normals that differ from flat face normal (smoothed around ring)
        let smoothed_side = cmesh.triangles.iter().any(|t| {
            t.normal.y.abs() < 0.1 && t.v_normals[0].dot(t.normal) < 0.9999
        });
        assert!(smoothed_side, "side normals should be smoothly interpolated around cylinder");
        // Cap triangles should stay strictly vertical (hard crease split at 90 deg > 40 deg)
        for t in cmesh.triangles.iter().filter(|t| t.normal.y.abs() > 0.99) {
            for vn in &t.v_normals {
                assert!(vn.y.abs() > 0.999, "cap normal leaked across 90-deg crease: {vn:?}");
            }
        }

        // faceted_curve fires on coarse (6-sided) smooth cylinder with radius > 5% height
        let coarse = Part::new_cylinder(0.25, 0.8, 6, vec![c.clone()], None, Some("coarse".into()))
            .unwrap()
            .smooth(70.0)
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let fc_asset = Asset::new("fc".into(), vec![SceneNode::Part(coarse)], None, None).unwrap();
        let fc_art = build_asset(&fc_asset, RenderMode::None).unwrap();
        assert!(
            fc_art.check.warnings.iter().any(|w| w.code == "faceted_curve"),
            "expected faceted_curve warning, got {:?}",
            fc_art.check.warnings
        );

        // sweep_pinch fires on tube bending tighter than its own radius and reports point_m
        let tight_arc = CurvePath::new_arc(
            Vec3::new(0.05, 0.0, 0.0),
            Vec3::new(0.0, 0.05, 0.0),
            Vec3::new(-0.05, 0.0, 0.0),
        )
        .unwrap();
        let pinched = Part::new_tube(tight_arc, 0.09, None, None, None, c.clone(), true, Some("kink".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let sp_asset = Asset::new("sp".into(), vec![SceneNode::Part(pinched)], None, None).unwrap();
        let sp_art = build_asset(&sp_asset, RenderMode::None).unwrap();
        let sp_warn = sp_art
            .check
            .warnings
            .iter()
            .find(|w| w.code == "sweep_pinch")
            .expect("expected sweep_pinch warning");
        assert!(sp_warn.point_m.is_some());

        // Spin joint exports `<node>_spin` animation + loop=true extras + 4-col sheet + beside column
        let mast = Part::new_box(0.1, 1.0, 0.1, c.clone(), None, Some("mast".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let hub = Part::new_cylinder(0.08, 0.1, 12, vec![c.clone()], None, Some("hub".into()))
            .unwrap()
            .turn(90.0, Direction::Left, None)
            .place(Anchor::parse("back").unwrap(), mast.at(Anchor::parse("top_front").unwrap()).move_directions(0.0, 0.1, 0.0, 0.0, 0.0, 0.0));
        let sail = Part::new_box(0.8, 0.08, 0.02, c, None, Some("sail".into()))
            .unwrap()
            .place(Anchor::parse("back").unwrap(), hub.at(Anchor::parse("front").unwrap()));
        let spinner = Group::new("spinner".into(), vec![SceneNode::Part(hub), SceneNode::Part(sail)])
            .unwrap()
            .spin(mast.at(Anchor::parse("top_front").unwrap()).move_directions(0.0, 0.1, 0.0, 0.0, 0.0, 0.0), Direction::Front)
            .unwrap();
        let mill = Asset::new("windmill".into(), vec![SceneNode::Part(mast), SceneNode::Group(spinner)], None, None).unwrap();
        let mill_art = build_asset(&mill, RenderMode::Sheet).unwrap();
        assert!(mill_art.check.ok);
        assert!(mill_art.check.warnings.is_empty(), "warnings: {:?}", mill_art.check.warnings);
        let (json, _) = parse_glb(mill_art.glb.as_ref().unwrap()).unwrap();
        let anims = json["animations"].as_array().unwrap();
        assert_eq!(anims[0]["name"], "spinner_spin");
        let spinner_node = json["nodes"].as_array().unwrap().iter().find(|n| n["name"] == "spinner").unwrap();
        assert_eq!(spinner_node["extras"]["meshwright"]["joint"]["type"], "spin");
        assert_eq!(spinner_node["extras"]["meshwright"]["joint"]["loop"], true);

        // Beside adds +512 width column to sheet (PNG and JPEG)
        let beside = BesideConfig::from_image_bytes(mill_art.png.as_ref().unwrap(), TileKind::FrontLeft).unwrap();
        let beside_art = build_asset_with_beside(&mill, RenderMode::Sheet, Some(&beside)).unwrap();
        let dec = png::Decoder::new(beside_art.sheet_png.as_ref().unwrap().as_slice());
        let info = dec.read_info().unwrap();
        assert_eq!(info.info().width, 2560); // 3 base + 1 moved + 1 beside = 5 cols
        assert_eq!(info.info().height, 1024);

        // Minimal valid 1x1 3-component baseline JPEG (YCbCr -> RGB24 mid-gray 128,128,128)
        let mut tiny_jpg: Vec<u8> = Vec::new();
        tiny_jpg.extend_from_slice(&[0xff, 0xd8]); // SOI
        tiny_jpg.extend_from_slice(&[0xff, 0xdb, 0x00, 0x43, 0x00]); // DQT table 0
        tiny_jpg.extend_from_slice(&[1_u8; 64]);
        tiny_jpg.extend_from_slice(&[
            0xff, 0xc0, 0x00, 0x11, 0x08, 0x00, 0x01, 0x00, 0x01, 0x03,
            0x01, 0x11, 0x00, 0x02, 0x11, 0x00, 0x03, 0x11, 0x00,
        ]); // SOF0 1x1 3-comp
        tiny_jpg.extend_from_slice(&[
            0xff, 0xc4, 0x00, 0x14, 0x00,
            1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0x00,
        ]); // DHT DC 0
        tiny_jpg.extend_from_slice(&[
            0xff, 0xc4, 0x00, 0x14, 0x10,
            1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0x00,
        ]); // DHT AC 0
        tiny_jpg.extend_from_slice(&[
            0xff, 0xda, 0x00, 0x0c, 0x03,
            0x01, 0x00, 0x02, 0x00, 0x03, 0x00,
            0x00, 0x3f, 0x00,
        ]); // SOS
        tiny_jpg.push(0x03); // 3x (DC=0, AC=EOB) + 2 pad bits
        tiny_jpg.extend_from_slice(&[0xff, 0xd9]); // EOI

        let beside_jpg = BesideConfig::from_image_bytes(&tiny_jpg, TileKind::Front).unwrap();
        assert_eq!((beside_jpg.width, beside_jpg.height), (1, 1));
        assert_eq!(beside_jpg.rgb.len(), 3);
        let beside_jpg_art = build_asset_with_beside(&mill, RenderMode::Sheet, Some(&beside_jpg)).unwrap();
        let dec_j = png::Decoder::new(beside_jpg_art.sheet_png.as_ref().unwrap().as_slice());
        let info_j = dec_j.read_info().unwrap();
        assert_eq!(info_j.info().width, 2560);
        assert_eq!(info_j.info().height, 1024);

        // Default (detail=None): sides from the part's size (slice 39c round 2, `default_round_sides`):
        // a 0.2 m cylinder 20, a 0.05 m rod 12; explicit detail="medium" uses 24 sides
        let c_def = Part::new_cylinder_ex(0.2, 0.5, None, vec![Color::parse("#556677").unwrap()], None, Some("c".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let r_def = Part::new_rod_ex(Vec3::ZERO, Vec3::new(0.0, 0.5, 0.0), 0.05, None, Color::parse("#556677").unwrap(), Some("r".into())).unwrap();
        let a_default = Asset::new("legacy_def".into(), vec![SceneNode::Part(c_def.clone()), SceneNode::Part(r_def.clone())], None, None).unwrap();
        assert_eq!(a_default.triangles, 76 + 44); // 2*20 + 2*(20-2) = 76; 2*12 + 2*(12-2) = 44
        let a_medium = Asset::new("med_def".into(), vec![SceneNode::Part(c_def), SceneNode::Part(r_def)], None, None)
            .unwrap()
            .with_detail(DetailLevel::Medium);
        assert_eq!(a_medium.triangles, 92 + 92); // 24 sides each: 2*24 + 2*(24-2) = 92
    }

    #[test]
    fn around_angles_names_and_turned_axis() {
        let c = Color::parse("#aa6633").unwrap();
        let blade = Part::new_box(0.2, 1.0, 0.05, c.clone(), None, Some("blade".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.2, 0.0));

        // 4 copies about front (+Z) starting at 15 degrees -> angles 15, 105, 195, 285
        let ring = blade
            .around(4, Direction::Front, Vec3::ZERO, 15.0, None)
            .unwrap();
        assert_eq!(ring.name, "blade_ring");
        assert_eq!(ring.children.len(), 4);
        let expected_names = ["blade_1", "blade_2", "blade_3", "blade_4"];
        for (i, child) in ring.children.iter().enumerate() {
            let SceneNode::Part(p) = child else {
                panic!("expected Part");
            };
            assert_eq!(p.name.as_deref(), Some(expected_names[i]));
            let ang = (15.0 + 90.0 * i as f64).to_radians();
            // Center of original blade was (0, 0.7, 0); rotated CCW about +Z by ang gives (-0.7 sin, 0.7 cos, 0)
            let exp = Vec3::new(-0.7 * ang.sin(), 0.7 * ang.cos(), 0.0);
            assert_vec_close(p.bounds().center(), exp, 1e-9);
        }

        // Group.around about up through non-origin pivot
        let g = Group::new("vane".into(), vec![SceneNode::Part(blade.place(Anchor::CENTER, Vec3::new(1.0, 2.0, 0.0)))])
            .unwrap();
        let gring = g
            .around(3, Direction::Up, Vec3::new(0.0, 2.0, 0.0), 0.0, Some("wheel".into()))
            .unwrap();
        assert_eq!(gring.name, "wheel");
        assert_eq!(gring.children.len(), 3);
        let SceneNode::Group(g2) = &gring.children[1] else {
            panic!("expected Group");
        };
        assert_eq!(g2.name, "vane_2");
        let ang120 = 120.0_f64.to_radians();
        assert_vec_close(
            g2.bounds().center(),
            Vec3::new(ang120.cos(), 2.0, -ang120.sin()),
            1e-9,
        );
    }

    #[test]
    fn merge_one_node_one_primitive_per_material_and_refuses_joints_and_sockets() {
        let wood = Color::parse_named("wood".into(), "#7a5230").unwrap();
        let cloth = Color::parse_named("cloth".into(), "#d8cdb8").unwrap();
        let a = Part::new_box(0.4, 0.4, 0.4, wood.clone(), None, Some("a".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let b = Part::new_box(0.4, 0.4, 0.4, cloth.clone(), None, Some("b".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), a.at(Anchor::parse("top").unwrap()));
        let c = Part::new_box(0.2, 0.2, 0.2, wood.clone(), None, Some("c".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), b.at(Anchor::parse("top").unwrap()));

        let merged = Part::merge(
            "stack".into(),
            vec![
                SceneNode::Part(a.clone()),
                SceneNode::Group(
                    Group::new("upper".into(), vec![SceneNode::Part(b.clone()), SceneNode::Part(c)])
                        .unwrap(),
                ),
            ],
        )
        .unwrap();
        assert_eq!(merged.triangle_count(), 36);

        let asset = Asset::new("merged_test".into(), vec![SceneNode::Part(merged)], None, None).unwrap();
        let art = build_asset(&asset, RenderMode::None).unwrap();
        assert!(art.check.ok);
        assert_eq!(art.check.parts.len(), 1);
        assert_eq!(art.check.parts[0].name, "stack");

        let (gltf_json, _) = parse_glb(art.glb.as_ref().unwrap()).unwrap();
        let meshes = gltf_json["meshes"].as_array().unwrap();
        assert_eq!(meshes.len(), 1);
        let prims = meshes[0]["primitives"].as_array().unwrap();
        // 3 input boxes with 2 distinct materials -> exactly 2 primitives (one per material)
        assert_eq!(prims.len(), 2);

        // Joints inside merge are refused naming the jointed part
        let hinged = a.hinge(Vec3::ZERO, Direction::Up, 0.0, 90.0).unwrap();
        let err_j = Part::merge("bad".into(), vec![SceneNode::Part(hinged)]).unwrap_err();
        assert!(err_j.contains("a") && err_j.contains("hinge"), "unexpected err: {err_j}");

        // Sockets inside merge are refused naming the socket
        let sock = Socket::new("mount".into(), Vec3::ZERO, Direction::Up).unwrap();
        let err_s = Part::merge("bad".into(), vec![SceneNode::Part(b), SceneNode::Socket(sock)]).unwrap_err();
        assert!(err_s.contains("mount") && err_s.contains("socket"), "unexpected err: {err_s}");
    }

    #[test]
    fn displace_keeps_closed_shapes_watertight_deterministic_and_independent() {
        let c = Color::parse("#777a80").unwrap();
        let rock_a = Part::new_lathe(
            vec![(0.4, 0.0), (0.6, 0.3), (0.5, 0.6), (0.0, 0.9)],
            8,
            vec![c.clone()],
            None,
            Some("rock_a".into()),
        )
        .unwrap();

        let d1 = rock_a.displace(0.08, 0.5, None, 42, None).unwrap();
        let d2 = rock_a.displace(0.08, 0.5, None, 42, None).unwrap();
        let m1 = d1.build_mesh("rock_a".into(), "t/rock_a".into());
        let m2 = d2.build_mesh("rock_a".into(), "t/rock_a".into());
        assert_eq!(m1.triangles, m2.triangles, "displace must be deterministic");

        // Watertightness check: every directed edge (u -> v) must have its reverse (v -> u)
        // in the closed displaced mesh, proving coincident seam/corner vertices moved identically.
        let mut edges: std::collections::HashMap<((i64, i64, i64), (i64, i64, i64)), usize> =
            std::collections::HashMap::new();
        let q = |v: Vec3| ((v.x * 1e6).round() as i64, (v.y * 1e6).round() as i64, (v.z * 1e6).round() as i64);
        for tri in &m1.triangles {
            for k in 0..3 {
                let a = q(tri.v[k]);
                let b = q(tri.v[(k + 1) % 3]);
                *edges.entry((a, b)).or_insert(0) += 1;
            }
        }
        for (&(a, b), &cnt) in &edges {
            let rev = edges.get(&(b, a)).copied().unwrap_or(0);
            assert_eq!(
                cnt, rev,
                "displaced mesh has open boundary edge {:?} -> {:?} (cnt={cnt}, rev={rev})",
                a, b
            );
        }

        // Independence: two differently named rocks get different seeds and differ even at the same spot
        let rock_b = Part::new_lathe(
            vec![(0.4, 0.0), (0.6, 0.3), (0.5, 0.6), (0.0, 0.9)],
            8,
            vec![c],
            None,
            Some("rock_b".into()),
        )
        .unwrap();
        let db = rock_b.displace(0.08, 0.5, None, 42, None).unwrap();
        let mb = db.build_mesh("rock_b".into(), "t/rock_b".into());
        assert_ne!(m1.triangles, mb.triangles);
    }

    #[test]
    fn gradient_and_cover_gltf_color0_renderer_pixels_and_palette_checks() {
        let pal = Palette::new(
            None,
            vec![
                ("low".into(), "#aa2222".into()),
                ("high".into(), "#2222aa".into()),
                ("moss".into(), "#228833".into()),
            ],
        )
        .unwrap();

        let low = pal.get("low").unwrap().clone();
        let high = pal.get("high").unwrap().clone();
        let moss = pal.get("moss").unwrap().clone();

        let col = Part::new_cylinder(0.4, 2.0, 8, vec![low.clone()], None, Some("pillar".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
            .gradient(low.clone(), high.clone(), Direction::Up, 0.0, 1.0)
            .unwrap()
            .cover(moss.clone(), Direction::Up, 35.0, 1.0, Some(7), 0)
            .unwrap();

        let asset = Asset::new("grad_cov".into(), vec![SceneNode::Part(col)], None, Some(pal.clone())).unwrap();
        let art = build_asset(&asset, RenderMode::Tile(TileKind::Front)).unwrap();
        assert!(art.check.ok);
        assert!(
            art.check.warnings.is_empty(),
            "on-palette gradient + cover should have no off_palette warning, got: {:?}",
            art.check.warnings
        );

        // glTF must have COLOR_0 on the gradient primitive with a white baseColorFactor material
        let (gltf_json, _) = parse_glb(art.glb.as_ref().unwrap()).unwrap();
        let prims = gltf_json["meshes"][0]["primitives"].as_array().unwrap();
        assert_eq!(prims.len(), 2, "expected 1 moss flat primitive + 1 gradient COLOR_0 primitive");
        let vc_prim = prims
            .iter()
            .find(|p| p["attributes"].get("COLOR_0").is_some())
            .expect("missing COLOR_0 primitive");
        let mat_idx = vc_prim["material"].as_u64().unwrap() as usize;
        let bcf = gltf_json["materials"][mat_idx]["pbrMetallicRoughness"]["baseColorFactor"]
            .as_array()
            .unwrap();
        for ch in bcf {
            assert!((ch.as_f64().unwrap() - 1.0).abs() < 1e-6);
        }

        // Software renderer shades bottom redder and top bluer along the gradient
        let scene = asset.build_scene_mesh();
        let frame = SceneFrame::from_scene(&scene, 30.0, 1.12);
        let cfg = RenderConfig {
            width: 128,
            height: 128,
            supersample: 1,
            azimuth_deg: 0.0,
            elevation_deg: 0.0,
            fov_y_deg: 30.0,
            margin_factor: 1.12,
        };
        let _ = frame;
        let img = SoftwareRenderer.render(&scene, &cfg).unwrap();
        let px = |x: usize, y: usize| -> [u8; 3] {
            let i = (y * 128 + x) * 3;
            [img.rgb[i], img.rgb[i + 1], img.rgb[i + 2]]
        };
        let top_px = px(64, 34);
        let bot_px = px(64, 96);
        assert!(
            bot_px[0] > bot_px[2] + 40,
            "bottom of gradient should be redder, got {:?}",
            bot_px
        );
        assert!(
            top_px[2] > top_px[0] + 40,
            "top of gradient should be bluer, got {:?}",
            top_px
        );

        // Off-palette end colour triggers off_palette warning
        let off = Color::parse("#ff00ff").unwrap();
        let bad = Part::new_box(1.0, 1.0, 1.0, low.clone(), None, Some("b".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
            .gradient(low, off, Direction::Up, 0.0, 1.0)
            .unwrap();
        let bad_asset = Asset::new("bad_pal".into(), vec![SceneNode::Part(bad)], None, Some(pal)).unwrap();
        let bad_art = build_asset(&bad_asset, RenderMode::None).unwrap();
        assert!(bad_art.check.warnings.iter().any(|w| w.code == "off_palette"));
    }

    #[test]
    fn far_form_good_passes_and_bad_triggers_outline_and_colour_and_sheet_tile() {
        let stone = Color::parse("#777a80").unwrap();
        let red = Color::parse("#d02020").unwrap();

        let near_part = Part::new_cylinder(0.8, 2.4, 12, vec![stone.clone()], None, Some("tower".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let near = Asset::new("tower".into(), vec![SceneNode::Part(near_part)], Some(200), None).unwrap();

        let good_far_part = Part::new_cylinder(0.8, 2.4, 6, vec![stone], None, Some("tower_far".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let good_far = Asset::new("tower_far".into(), vec![SceneNode::Part(good_far_part)], Some(50), None).unwrap();

        let ok_art = build_asset_with_far(&near, Some(&good_far), RenderMode::Sheet).unwrap();
        assert!(ok_art.check.ok);
        assert!(ok_art.far_glb.is_some());
        assert!(ok_art.check.warnings.is_empty(), "warnings: {:?}", ok_art.check.warnings);
        let far_rep = ok_art.check.far.as_ref().expect("far report present");
        assert!(far_rep.outline_iou >= 0.80);
        assert!(far_rep.colour_diff < 0.12);
        // Sheet width = 4 columns (2048x1024) because of the far column
        let sheet_bytes = ok_art.sheet_png.as_ref().unwrap();
        let w = u32::from_be_bytes(sheet_bytes[16..20].try_into().unwrap());
        let h = u32::from_be_bytes(sheet_bytes[20..24].try_into().unwrap());
        assert_eq!((w, h), (2048, 1024));

        // Bad far form: half height and bright red -> triggers BOTH far_outline and far_colour
        let bad_far_part = Part::new_box(0.6, 1.0, 0.6, red, None, Some("bad_far".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let bad_far = Asset::new("bad_far".into(), vec![SceneNode::Part(bad_far_part)], Some(50), None).unwrap();
        let bad_art = build_asset_with_far(&near, Some(&bad_far), RenderMode::None).unwrap();
        let codes: Vec<&str> = bad_art.check.warnings.iter().map(|w| w.code.as_str()).collect();
        assert!(codes.contains(&"far_outline"), "expected far_outline, got {codes:?}");
        assert!(codes.contains(&"far_colour"), "expected far_colour, got {codes:?}");
    }

    #[test]
    fn lineup_renders_shared_ground_line_and_scale_deterministically() {
        let c = Color::parse("#7a6852").unwrap();
        let s0 = Asset::new(
            "a".into(),
            vec![SceneNode::Part(
                Part::new_box(1.0, 1.0, 1.0, c.clone(), None, Some("b".into()))
                    .unwrap()
                    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO),
            )],
            None,
            None,
        )
        .unwrap()
        .build_scene_mesh();
        let s1 = Asset::new(
            "a".into(),
            vec![SceneNode::Part(
                Part::new_box(1.0, 2.0, 1.0, c, None, Some("b".into()))
                    .unwrap()
                    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO),
            )],
            None,
            None,
        )
        .unwrap()
        .build_scene_mesh();

        let img1 = crate::render::render_lineup(&[(0, &s0), (1, &s1)]).unwrap();
        let img2 = crate::render::render_lineup(&[(0, &s0), (1, &s1)]).unwrap();
        assert_eq!(img1.width, img2.width);
        assert_eq!(img1.height, img2.height);
        assert_eq!(img1.rgb, img2.rgb);
        assert!(img1.width >= 560 && img1.height > 512);
    }

    #[test]
    fn cross_slice_5_5b_6_intersections() {
        use crate::anim::{Clip, Pose, Quat};
        use crate::curves::{rect_outline, CurvePath, DetailLevel};
        use crate::render::{render_lineup_with_beside, BesideConfig};
        use crate::rig::{Bone, Section, Skeleton};

        let c_body = Color::parse("#446688").unwrap();
        let c_top = Color::parse("#88aa55").unwrap();
        let c_trim = Color::parse("#cc9944").unwrap();

        // 1. Smooth normals on a skinned loft: exported NORMAL differs from flat face normals
        //    and CPU deform_scene_mesh rotates smooth v_normals along with the bone!
        let b_root = Bone::new("root".into(), Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.4, 0.0), None).unwrap();
        let b_top = Bone::new("upper".into(), Vec3::new(0.0, 0.4, 0.0), Vec3::new(0.0, 0.9, 0.0), Some("root".into())).unwrap();
        let skel = Skeleton::new("rig".into(), vec![b_root, b_top], None).unwrap();

        let secs = vec![
            Section::new(Vec3::new(0.0, 0.0, 0.0), 0.30, 0.30, 1.0).unwrap(),
            Section::new(Vec3::new(0.0, 0.45, 0.0), 0.34, 0.34, 1.0).unwrap(),
            Section::new(Vec3::new(0.0, 0.90, 0.0), 0.26, 0.26, 1.0).unwrap(),
        ];
        let torso_flat = Part::new_loft(&secs, 16, c_body.clone(), true, Some("torso".into()))
            .unwrap()
            .skin(vec!["root".into(), "upper".into()], 0.2)
            .unwrap();
        let torso_smooth = torso_flat.smooth(45.0).unwrap();

        // Tube & sweep rigidly attached to upper bone via .on(bone)
        let horn_path = CurvePath::new_arc(
            Vec3::new(0.10, 0.85, 0.0),
            Vec3::new(0.22, 0.98, 0.0),
            Vec3::new(0.28, 1.12, 0.0),
        )
        .unwrap();
        let horn_tube = Part::new_tube(horn_path, 0.03, Some(0.012), None, None, c_trim.clone(), true, Some("horn".into()))
            .unwrap()
            .smooth(45.0)
            .unwrap()
            .on_bone("upper".into())
            .unwrap();
        let crest_path = CurvePath::from_points(
            vec![Vec3::new(0.0, 0.86, 0.0), Vec3::new(0.0, 1.02, 0.08), Vec3::new(0.0, 1.10, 0.14)],
            true,
            false,
        )
        .unwrap();
        let crest_sweep = Part::new_sweep(&rect_outline(0.04, 0.02, 0.005).unwrap(), crest_path, 0.0, c_top.clone(), true, Some("crest".into()))
            .unwrap()
            .on_bone("upper".into())
            .unwrap();

        // Unskinned spin rotor next to the clipped skeleton
        let hub = Part::new_cylinder(0.06, 0.12, 12, vec![c_trim.clone()], None, Some("hub".into()))
            .unwrap()
            .turn(90.0, Direction::Left, None)
            .place(Anchor::parse("back").unwrap(), Vec3::new(0.0, 0.45, 0.14));
        let vane = Part::new_box(0.36, 0.06, 0.02, c_top.clone(), None, Some("vane".into()))
            .unwrap()
            .place(Anchor::parse("back").unwrap(), hub.at(Anchor::parse("front").unwrap()));
        let rotor = Group::new("rotor".into(), vec![SceneNode::Part(hub), SceneNode::Part(vane)])
            .unwrap()
            .spin(Vec3::new(0.0, 0.45, 0.20), Direction::Front)
            .unwrap();

        let mut p_mid = Pose::default();
        p_mid.rotations.insert(
            "upper".into(),
            Quat::from_axis_angle_deg(Direction::Front.unit_vec(), 30.0),
        );
        let clip = Clip::new(
            "nod".into(),
            1.0,
            vec![(0.0, Pose::default()), (0.5, p_mid)],
            true,
        )
        .unwrap();

        let a_flat = Asset::new(
            "flat_bot".into(),
            vec![SceneNode::Skeleton(skel.clone()), SceneNode::Part(torso_flat)],
            None,
            None,
        )
        .unwrap()
        .with_clips(vec![clip.clone()])
        .unwrap();
        let a_smooth = Asset::new(
            "smooth_bot".into(),
            vec![
                SceneNode::Skeleton(skel),
                SceneNode::Part(torso_smooth),
                SceneNode::Part(horn_tube),
                SceneNode::Part(crest_sweep),
                SceneNode::Group(rotor),
            ],
            None,
            None,
        )
        .unwrap()
        .with_clips(vec![clip.clone()])
        .unwrap();

        // Verify CPU deformation rotates smooth v_normals with bone rotation
        let rest_sm = a_smooth.build_scene_mesh();
        assert!(rest_sm.meshes[0].is_smooth);
        let posed_sm = crate::anim::pose_scene_at_clip_time(&rest_sm, &clip, 0.5);
        assert!(posed_sm.meshes[0].is_smooth);
        let top_tri_idx = rest_sm.meshes[0]
            .triangles
            .iter()
            .position(|t| t.v[2].y > 0.6 && t.normal.y.abs() < 0.3)
            .expect("upper side tri");
        let n_rest = rest_sm.meshes[0].triangles[top_tri_idx].v_normals[2];
        let n_posed = posed_sm.meshes[0].triangles[top_tri_idx].v_normals[2];
        // Upper bone rotated 30 deg about Front -> side normal rotates by ~30 deg (dot ~ cos(30 deg) = 0.866)
        assert!(n_rest.dot(n_posed) < 0.96, "smooth normal did not follow bone: dot={}", n_rest.dot(n_posed));

        // Verify glTF export carries smooth normals on skinned mesh + BOTH rotor_spin and nod animations
        let art_flat = build_asset(&a_flat, RenderMode::None).unwrap();
        let art_smooth = build_asset(&a_smooth, RenderMode::Sheet).unwrap();
        assert!(art_smooth.check.ok, "errors: {:?}", art_smooth.check.errors);
        assert!(art_smooth.check.warnings.is_empty(), "warnings: {:?}", art_smooth.check.warnings);
        let (j_smooth, bin_smooth) = parse_glb(art_smooth.glb.as_ref().unwrap()).unwrap();
        let (_j_flat, bin_flat) = parse_glb(art_flat.glb.as_ref().unwrap()).unwrap();
        // Verify smooth skinned mesh NORMAL accessor actually has distinct per-corner normals within a side triangle
        let sk_mesh = j_smooth["meshes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["primitives"][0]["attributes"].get("JOINTS_0").is_some())
            .expect("skinned mesh");
        let norm_acc_idx = sk_mesh["primitives"][0]["attributes"]["NORMAL"].as_u64().unwrap() as usize;
        let norm_acc = &j_smooth["accessors"][norm_acc_idx];
        let norm_bv = &j_smooth["bufferViews"][norm_acc["bufferView"].as_u64().unwrap() as usize];
        let off = norm_bv["byteOffset"].as_u64().unwrap() as usize;
        let cnt = norm_acc["count"].as_u64().unwrap() as usize;
        let mut any_interpolated = false;
        for ti in 0..(cnt / 3) {
            let base = off + ti * 36;
            let n0 = f32::from_le_bytes(bin_smooth[base..base + 4].try_into().unwrap());
            let n1 = f32::from_le_bytes(bin_smooth[base + 12..base + 16].try_into().unwrap());
            if (n0 - n1).abs() > 1e-3 {
                any_interpolated = true;
                break;
            }
        }
        assert!(any_interpolated, "skinned glTF NORMAL accessor should contain smooth per-vertex normals");
        assert_ne!(bin_smooth, bin_flat);

        let anim_names: Vec<&str> = j_smooth["animations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["name"].as_str().unwrap())
            .collect();
        assert!(anim_names.contains(&"rotor_spin"), "missing rotor_spin: {anim_names:?}");
        assert!(anim_names.contains(&"nod"), "missing nod clip: {anim_names:?}");
        assert_eq!(art_smooth.filmstrips.len(), 1);
        assert_eq!(art_smooth.filmstrips[0].0, "nod");

        // 2. Tubes, sweeps, bends with displace, gradient, cover + merge() of curved parts
        let bar = Part::new_box(0.08, 0.08, 0.8, c_body.clone(), None, Some("bar".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
            .bend(40.0, Direction::Front, Direction::Up, None)
            .unwrap()
            .gradient(c_body.clone(), c_top.clone(), Direction::Up, 0.0, 1.0)
            .unwrap()
            .cover(c_trim.clone(), Direction::Up, 60.0, 0.5, Some(7), 0)
            .unwrap()
            .displace(0.006, 0.15, Some(7), 0, None)
            .unwrap();
        let tube_p = Part::new_tube(
            CurvePath::from_points(vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.4, 0.1), Vec3::new(0.0, 0.8, 0.0)], true, false).unwrap(),
            0.05,
            None,
            None,
            None,
            c_body.clone(),
            true,
            Some("stem".into()),
        )
        .unwrap()
        .smooth(45.0)
        .unwrap();
        let merged = Part::merge("curved_merged".into(), vec![SceneNode::Part(bar), SceneNode::Part(tube_p)])
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let merged_mesh = merged.build_mesh("curved_merged".into(), "t/curved_merged".into());
        assert!(merged_mesh.is_smooth);
        assert!(merged_mesh.triangles.iter().any(|t| t.vertex_colors.is_some()));

        // 3. Detail levels on far() form + beside with filmstrips & lineup
        let near_cyl = Part::new_cylinder_ex(0.3, 0.8, None, vec![c_body.clone()], None, Some("c".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let near_a = Asset::new("pillar".into(), vec![SceneNode::Part(near_cyl.clone())], None, None)
            .unwrap()
            .with_detail(DetailLevel::High);
        let far_a = Asset::new("pillar_far".into(), vec![SceneNode::Part(near_cyl)], None, None)
            .unwrap()
            .with_detail(DetailLevel::Low);
        assert!(far_a.triangles < near_a.triangles);
        let beside = BesideConfig::from_image_bytes(art_smooth.png.as_ref().unwrap(), TileKind::FrontLeft).unwrap();
        let far_beside_art = build_asset_with_far_and_beside(&near_a, Some(&far_a), RenderMode::Sheet, Some(&beside)).unwrap();
        assert!(far_beside_art.check.ok);
        let dec = png::Decoder::new(far_beside_art.sheet_png.as_ref().unwrap().as_slice());
        let info = dec.read_info().unwrap();
        assert_eq!(info.info().width, 2560); // 3 base + 1 far + 1 beside = 5 cols

        // Beside + filmstrip -> 768 + 2048 = 2816 x 768
        let film_beside_art = build_asset_with_far_and_beside(
            &a_smooth,
            None,
            RenderMode::Film("nod".into()),
            Some(&beside),
        )
        .unwrap();
        let dec_f = png::Decoder::new(film_beside_art.filmstrips[0].1.as_slice());
        let info_f = dec_f.read_info().unwrap();
        assert_eq!((info_f.info().width, info_f.info().height), (2816, 768));

        // Beside + lineup
        let ns = near_a.build_scene_mesh();
        let lu_plain = render_lineup_with_beside(&[(0, &ns), (1, &ns)], None).unwrap();
        let lu_beside = render_lineup_with_beside(&[(0, &ns), (1, &ns)], Some(&beside)).unwrap();
        assert_eq!(lu_beside.height, lu_plain.height);
        assert_eq!(lu_beside.width, lu_plain.width + lu_plain.height);
    }
}
