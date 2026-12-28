use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use crate::atlas::AtlasLayout;
use crate::bake::{
    bake_atlas_masks, compute_bake_cache_key, dilate_alpha_gutters, dilate_gutters,
    encode_rgb8_jpeg, encode_rgb8_png, sample_cover_shell_dielectric, triangle_uv_tangent_basis,
    BakedAtlasMasks, MipChain, PbrTextureSet,
};
use crate::checks::FarMetrics;
use crate::decal::apply_decals_to_pbr_sample;
use crate::deposits::{apply_deposits_to_pbr_sample, SceneDepositIndex};
use crate::glow::apply_bloom_hdr;
use crate::image::{get_or_prepare_image_maps, PreparedImageMaps, REPEATS_AUTO_THRESHOLD};
use crate::look::{broad_dial_spec, dial_spec, LookConfig, LookMeasured};
use crate::material::{
    compose_material_texel_with_maps, BaseMaterial, MaterialSpec, PbrSample, TexelMasks,
};
use crate::math::{linear_to_srgb, round4, Color, Vec3};
use crate::outline::{build_outline_scene, OutlineMesh};
use crate::painted::{
    apply_painterly_light_shift, hsv_to_rgb, noise_3d, parse_light_direction, rgb_to_hsv,
    sample_brushwork, shift_hue_safe, PaintedConfig, PaintedTextureSet,
};
use crate::pbr::{
    aces_filmic_rgb, blit_image, draw_badge_label, render_maps_tile, render_pbr_split_view,
    shade_pbr_pixel_hdr, PbrCam, PbrCameraKind, ShadowMap, StudioIbl, KEY_LIGHT_DIR,
};
use crate::render::{
    render_far_column_tiles, render_parts_tile, BesideConfig, RenderMode, RenderedImage,
    SceneFrame, SheetRenderOutput, SoftwareRenderer, TileKind,
};
use crate::scene::{Asset, SceneMesh};
use crate::style::{BakeQuality, StyleKind};
use crate::tiling::build_tiled_scene;
use crate::transparent::{
    dilate_cutout_rgb_under_alpha, encode_rgba8_png, estimate_part_thickness_m, scene_has_cutout,
    scene_has_optical_features, AlphaMipChain,
};
use crate::uv::wood_project_tri;

const LOOK_MASK_CACHE_MAX: usize = 16;
const LOOK_BAKE_MAX_THREADS: usize = 8;
const LOOK_RENDER_MAX_THREADS: usize = 6;
const OUTLINE_PART_ID: i32 = -2;

struct MaskCache {
    seq: u64,
    entries: HashMap<u64, (u64, Arc<BakedAtlasMasks>)>,
}

static LOOK_MASK_CACHE: OnceLock<Mutex<MaskCache>> = OnceLock::new();

/// Retrieve or bake shared geometry/atlas masks for `scene` (cached in-process AND on disk so
/// changing look dials — even across separate worker subprocesses — skips BVH construction,
/// unwrapping, and AO ray-tracing).
pub(crate) fn get_or_bake_look_masks(
    scene: &SceneMesh,
    atlas_size: u32,
    gutter_px: u32,
    edge_rounding_m: f64,
    build_seed: i64,
) -> Result<(Arc<BakedAtlasMasks>, bool), String> {
    let key = compute_bake_cache_key(scene, atlas_size, gutter_px, edge_rounding_m, build_seed)
        ^ 0x4c4f_4f4b_4d41_534b_u64;
    let cache = LOOK_MASK_CACHE.get_or_init(|| {
        Mutex::new(MaskCache {
            seq: 0,
            entries: HashMap::new(),
        })
    });
    if let Ok(mut guard) = cache.lock() {
        guard.seq = guard.seq.wrapping_add(1);
        let seq = guard.seq;
        if let Some((used, hit)) = guard.entries.get_mut(&key) {
            *used = seq;
            return Ok((Arc::clone(hit), true));
        }
    }

    // Fast path across subprocesses: check on-disk binary mask cache before ray-tracing.
    let (masks, was_cached) = if let Some(disk_hit) = crate::look_cache::load_masks_from_disk(key) {
        (Arc::new(disk_hit), true)
    } else {
        let baked = bake_atlas_masks(scene, atlas_size, gutter_px, edge_rounding_m, true)?;
        crate::look_cache::save_masks_to_disk(key, &baked);
        (Arc::new(baked), false)
    };

    if let Ok(mut guard) = cache.lock() {
        guard.seq = guard.seq.wrapping_add(1);
        let seq = guard.seq;
        if guard.entries.len() >= LOOK_MASK_CACHE_MAX && !guard.entries.contains_key(&key) {
            if let Some(oldest) = guard
                .entries
                .iter()
                .min_by_key(|(_, (u, _))| *u)
                .map(|(k, _)| *k)
            {
                guard.entries.remove(&oldest);
            }
        }
        guard.entries.insert(key, (seq, Arc::clone(&masks)));
    }
    Ok((masks, was_cached))
}

/// Baked texture bundle produced by the unified look baker.
#[derive(Debug, Clone)]
pub struct LookTextureSet {
    pub look: LookConfig,
    pub pbr: PbrTextureSet,
    pub painted: Option<PaintedTextureSet>,
    pub mean_roughness: f64,
    pub crevice_darkness: f64,
    pub mask_cache_hit: bool,
}

#[inline]
fn smoothstep_f32(e0: f32, e1: f32, x: f32) -> f32 {
    if (e1 - e0).abs() < 1e-6 {
        return if x >= e1 { 1.0 } else { 0.0 };
    }
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1e-6 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 1.0, 0.0]
    }
}

#[inline]
fn srgb_to_linear_f32(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Apply orthogonal colour grading in sRGB space (all neutral at 0.5):
/// - `saturation`: luminance-preserving chroma scale around neutral grey `[Y, Y, Y]`.
/// - `contrast`: luminance-only S-curve pivoted around perceptual midtone (`0.36`), keeping
///   hue/chroma ratios intact so brights lift while shadows deepen.
/// - `value`: uniform overall brightness shift.
#[inline]
pub(crate) fn apply_color_grade_srgb(
    mut rgb: [f32; 3],
    saturation: f32,
    contrast: f32,
    value: f32,
) -> [f32; 3] {
    if (saturation - 0.5).abs() > 1e-4 {
        let y = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
        let sat_mul = if saturation < 0.5 {
            saturation * 2.0
        } else {
            1.0 + (saturation - 0.5) * 2.8
        };
        for c in &mut rgb {
            *c = (y + (*c - y) * sat_mul).clamp(0.0, 1.0);
        }
    }
    if (contrast - 0.5).abs() > 1e-4 {
        let y = (0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]).max(1e-4);
        let pivot = 0.44_f32;
        let gain = 0.30 + 1.40 * contrast;
        let new_y = ((y - pivot) * gain + pivot).clamp(0.02, 0.98);
        let scale = new_y / y;
        for c in &mut rgb {
            *c = (*c * scale).clamp(0.0, 1.0);
        }
    }
    if (value - 0.5).abs() > 1e-4 {
        if value < 0.5 {
            let scale = 0.28 + 1.44 * value;
            for c in &mut rgb {
                *c = (*c * scale).clamp(0.0, 1.0);
            }
        } else {
            let lift = (value - 0.5) * 2.0;
            for c in &mut rgb {
                *c = (*c + (1.0 - *c) * lift * 0.65).clamp(0.0, 1.0);
            }
        }
    }
    rgb
}

#[inline]
fn shift_roughness_by_gloss(roughness: f32, gloss: f32) -> f32 {
    let r = roughness.clamp(0.04, 1.0);
    if gloss >= 0.0 {
        (r * (1.0 - 0.84 * gloss) + 0.05 * gloss).clamp(0.04, 1.0)
    } else {
        let m = -gloss;
        (r + (1.0 - r) * m * 0.90).clamp(0.04, 1.0)
    }
}

/// Bake a unified look texture set for `scene` and `look`.
/// Set `encode_for_gltf = false` for preview-only renders (dial strips, looks strip, look lab) to
/// skip JPEG/PNG encoding of atlas textures.
pub fn bake_look_texture_set(
    scene: &SceneMesh,
    look: &LookConfig,
    quality: BakeQuality,
    build_seed: i64,
    encode_for_gltf: bool,
) -> Result<(LookTextureSet, f64, Vec<(String, f64)>), String> {
    let t0 = Instant::now();
    let (atlas_size, gutter_px) = crate::texels::atlas_dims(scene, quality);
    let (masks, mask_cache_hit) =
        get_or_bake_look_masks(scene, atlas_size, gutter_px, look.rounding, build_seed)?;

    let s = atlas_size as usize;
    let n_px = s * s;
    let n_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, LOOK_BAKE_MAX_THREADS);
    let rows_per_chunk = (s + n_threads - 1) / n_threads;

    let has_cutout = scene_has_cutout(scene);
    let has_optical = scene_has_optical_features(scene);
    let part_thickness_m: Vec<f64> = if has_optical {
        scene
            .meshes
            .iter()
            .map(estimate_part_thickness_m)
            .collect()
    } else {
        Vec::new()
    };

    let t_compose = Instant::now();
    let deposit_index = SceneDepositIndex::build(scene);
    let shelter_bvh = crate::cover::build_scene_shelter_bvh(scene);
    let part_image_maps: Vec<Vec<Option<Arc<PreparedImageMaps>>>> = scene
        .meshes
        .iter()
        .map(|pm| {
            pm.materials
                .iter()
                .map(|m| {
                    m.image_base.as_ref().and_then(|img| {
                        let im = get_or_prepare_image_maps(img)?;
                        let _ = im.pbr();
                        Some(im)
                    })
                })
                .collect()
        })
        .collect();

    let (_, light_dir_vec) = parse_light_direction(&look.light_dir)
        .unwrap_or_else(|_| ("up left front".to_string(), Vec3::new(1.0, 1.0, 1.0).normalize()));

    let detail_d = look.detail as f32;
    let light_d = look.light as f32;
    let strokes_d = look.strokes as f32;
    let edges_d = look.edges as f32;
    let warmth_d = look.warmth as f32;
    let sat_d = look.saturation as f32;
    let con_d = look.contrast as f32;
    let val_d = look.value as f32;
    let gloss_d = look.gloss as f32;
    let rounding_d = look.rounding;
    let weathering_d = look.weathering as f32;
    let wetness_d = look.wetness as f32;
    let snow_d = look.snow as f32;
    let moss_d = look.moss as f32;
    let dust_d = look.dust as f32;
    let variation_d = look.variation as f32;
    let crevices_d = look.crevices as f32;
    let top_light_d = look.top_light as f32;
    let highlights_d = look.highlights as f32;
    let harmony_d = look.harmony as f32;
    let posterize_d = look.posterize as f32;
    let inner_lines_d = look.inner_lines as f32;
    let line_color_d = look.line_color as f32;
    let line_hand_d = look.line_hand as f32;
    // Shading dials that also act on baked (unlit) light, so they work in every look.
    let bake_bands_d = look.bands as f32;
    let bake_soft_d = look.band_softness as f32;
    let bake_shadow_d = look.shadow_amount as f32;
    let bake_rim_d = look.rim as f32;
    let bake_shadow_srgb = {
        let sc = Color::parse(&look.shadow)
            .unwrap_or_else(|_| Color::parse(crate::toon::DEFAULT_TOON_SHADOW_HEX).unwrap());
        [sc.r as f32 / 255.0, sc.g as f32 / 255.0, sc.b as f32 / 255.0]
    };
    let bake_rim_dir = Vec3::new(-light_dir_vec.x, 0.35, -light_dir_vec.z).normalize();
    let key_srgb = {
        let kc = Color::parse(&look.key)
            .unwrap_or_else(|_| Color::parse(crate::look::DEFAULT_HARMONY_KEY_HEX).unwrap());
        [kc.r as f32 / 255.0, kc.g as f32 / 255.0, kc.b as f32 / 255.0]
    };
    let ink_srgb = {
        let oc = Color::parse(&look.outline_color)
            .unwrap_or_else(|_| Color::parse("#1d1b22").unwrap());
        [oc.r as f32 / 255.0, oc.g as f32 / 255.0, oc.b as f32 / 255.0]
    };

    let mut base_color_rgb = vec![128_u8; n_px * 3];
    let mut base_color_alpha = if has_cutout {
        vec![255_u8; n_px]
    } else {
        Vec::new()
    };
    let mut orm_rgb = vec![0_u8; n_px * 3];
    for px in orm_rgb.chunks_exact_mut(3) {
        px[0] = 255;
        px[1] = 200;
        px[2] = 0;
    }
    let mut normal_rgb = vec![128_u8; n_px * 3];
    for px in normal_rgb.chunks_exact_mut(3) {
        px[0] = 128;
        px[1] = 128;
        px[2] = 255;
    }

    // Track roughness & crevice darkness accumulators per thread.
    let mut chunk_stats: Vec<(f64, u64, f64, u64, f64, u64)> =
        vec![(0.0, 0, 0.0, 0, 0.0, 0); n_threads];

    {
        let bc_chunks: Vec<&mut [u8]> = base_color_rgb.chunks_mut(rows_per_chunk * s * 3).collect();
        let orm_chunks: Vec<&mut [u8]> = orm_rgb.chunks_mut(rows_per_chunk * s * 3).collect();
        let nrm_chunks: Vec<&mut [u8]> = normal_rgb.chunks_mut(rows_per_chunk * s * 3).collect();
        let mut alpha_chunks: Vec<Option<&mut [u8]>> = if has_cutout {
            base_color_alpha
                .chunks_mut(rows_per_chunk * s)
                .map(Some)
                .collect()
        } else {
            (0..bc_chunks.len()).map(|_| None).collect()
        };

        let masks_ref = masks.as_ref();
        let dep_ref = &deposit_index;
        let shelter_ref = shelter_bvh.as_ref();
        let img_ref = &part_image_maps;
        let stats_slice = &mut chunk_stats[..bc_chunks.len()];

        std::thread::scope(|scope| {
            for (chunk_idx, ((((bc_c, orm_c), nrm_c), mut alp_c), st)) in bc_chunks
                .into_iter()
                .zip(orm_chunks)
                .zip(nrm_chunks)
                .zip(alpha_chunks.drain(..))
                .zip(stats_slice.iter_mut())
                .enumerate()
            {
                let y_start = chunk_idx * rows_per_chunk;
                scope.spawn(move || {
                    let rows = bc_c.len() / (s * 3);
                    let mut rough_sum = 0.0_f64;
                    let mut rough_cnt = 0_u64;
                    let mut crev_luma_sum = 0.0_f64;
                    let mut crev_cnt = 0_u64;
                    let mut open_luma_sum = 0.0_f64;
                    let mut open_cnt = 0_u64;

                    for dy in 0..rows {
                        let py = y_start + dy;
                        let row_off = dy * s;
                        let global_off = py * s;
                        for px in 0..s {
                            let idx = global_off + px;
                            let tex = masks_ref.gbuf[idx];
                            if tex.chart_id < 0 {
                                continue;
                            }
                            let mi = tex.mesh_idx as usize;
                            let ti = tex.tri_idx as usize;
                            let pm = &scene.meshes[mi];
                            let tri = &pm.triangles[ti];
                            let b = tex.bary;

                            let pos = Vec3::new(
                                tri.v[0].x * b[0] as f64
                                    + tri.v[1].x * b[1] as f64
                                    + tri.v[2].x * b[2] as f64,
                                tri.v[0].y * b[0] as f64
                                    + tri.v[1].y * b[1] as f64
                                    + tri.v[2].y * b[2] as f64,
                                tri.v[0].z * b[0] as f64
                                    + tri.v[1].z * b[1] as f64
                                    + tri.v[2].z * b[2] as f64,
                            );

                            let tri_mat_idx = if !pm.tri_material.is_empty() {
                                pm.tri_material.get(ti).copied().flatten()
                            } else if !pm.materials.is_empty() {
                                Some(0)
                            } else {
                                None
                            };
                            let (resolved_mat, prepped_img): (
                                Cow<'_, MaterialSpec>,
                                Option<&PreparedImageMaps>,
                            ) = if let Some(mat_idx) = tri_mat_idx {
                                if let Some(mat) = pm.materials.get(mat_idx) {
                                    let im = img_ref[mi].get(mat_idx).and_then(|o| o.as_deref());
                                    (Cow::Borrowed(mat), im)
                                } else {
                                    (
                                        Cow::Owned(MaterialSpec::from_plain_color(
                                            &pm.colors[tri.color_idx],
                                            build_seed,
                                        )),
                                        None,
                                    )
                                }
                            } else if let Some(tex_idx) = tri.texture_idx {
                                (
                                    Cow::Owned(MaterialSpec::from_texture_spec(
                                        &pm.textures[tex_idx],
                                    )),
                                    None,
                                )
                            } else {
                                (
                                    Cow::Owned(MaterialSpec::from_plain_color(
                                        &pm.colors[tri.color_idx],
                                        build_seed,
                                    )),
                                    None,
                                )
                            };
                            let mat: &MaterialSpec = &resolved_mat;

                            // Interpolated vertex normal and world UV
                            let mut interp_n = Vec3::new(
                                tri.v_normals[0].x * b[0] as f64
                                    + tri.v_normals[1].x * b[1] as f64
                                    + tri.v_normals[2].x * b[2] as f64,
                                tri.v_normals[0].y * b[0] as f64
                                    + tri.v_normals[1].y * b[1] as f64
                                    + tri.v_normals[2].y * b[2] as f64,
                                tri.v_normals[0].z * b[0] as f64
                                    + tri.v_normals[1].z * b[1] as f64
                                    + tri.v_normals[2].z * b[2] as f64,
                            );
                            if interp_n.length_sq() > 1e-12 {
                                interp_n = interp_n.normalize();
                            } else {
                                interp_n = tri.normal;
                            }

                            let wu = tri.uv[0][0] * b[0] as f64
                                + tri.uv[1][0] * b[1] as f64
                                + tri.uv[2][0] * b[2] as f64;
                            let wv = tri.uv[0][1] * b[0] as f64
                                + tri.uv[1][1] * b[1] as f64
                                + tri.uv[2][1] * b[2] as f64;

                            let is_default_cover_shell =
                                pm.cover_shell_meta.is_some() && pm.materials.is_empty();
                            let (tri_covers, tri_stains) = pm.covers_at(ti);
                            let has_cover_blend = pm.tri_cover_blend.get(ti).is_some();

                            let vc_lin = if has_cover_blend {
                                None
                            } else {
                                tri.vertex_colors.map(|vc| {
                                    [
                                        vc[0][0] * b[0] + vc[1][0] * b[1] + vc[2][0] * b[2],
                                        vc[0][1] * b[0] + vc[1][1] * b[1] + vc[2][1] * b[2],
                                        vc[0][2] * b[0] + vc[1][2] * b[1] + vc[2][2] * b[2],
                                    ]
                                })
                            };

                            let ao = masks_ref.mask_ao[idx];
                            let ew = masks_ref.mask_edge_wear[idx];
                            let cav = masks_ref.mask_cavity[idx];
                            let crev_line = masks_ref
                                .mask_crevice_line
                                .get(idx)
                                .copied()
                                .unwrap_or(cav);
                            let ht = masks_ref.mask_height[idx];
                            let up = masks_ref.mask_up[idx];

                            // 1. Flat base colour + nominal roughness/metalness
                            let mut flat_lin = if let Some(ref img_spec) = mat.image_base {
                                img_spec.average_color().to_linear_rgb()
                            } else {
                                mat.effective_base_linear()
                            };
                            if let Some(vc) = vc_lin {
                                if mat.is_plain_color_fallback {
                                    flat_lin = vc;
                                } else {
                                    flat_lin = [
                                        (flat_lin[0] * vc[0]).clamp(0.0, 1.0),
                                        (flat_lin[1] * vc[1]).clamp(0.0, 1.0),
                                        (flat_lin[2] * vc[2]).clamp(0.0, 1.0),
                                    ];
                                }
                            }
                            // At detail = 0, every material collapses to one flat matte colour
                            // (matching the `flat` preset); metalness, roughness variation, grain,
                            // mottling, wear, grime, and micro-normal relief ramp smoothly in as
                            // `detail` rises to 1.
                            let flat_metal: f32 = 0.0;
                            let flat_rough: f32 = 0.72;

                            // 2. Full layered PBR sample (evaluated when detail > 0 or cutout/decal/deposits active)
                            let mut albedo_lin = flat_lin;
                            let mut roughness = flat_rough;
                            let mut metalness = flat_metal;
                            let mut micro_n = [0.0_f32, 0.0, 1.0];
                            let mut alpha_u8: u8 = 255;

                            let chart = &masks_ref.layout.charts[tex.chart_id as usize];
                            if let Some(ref cutout) = mat.cutout {
                                let u_span = (chart.u_max - chart.u_min).max(1e-6);
                                let v_span = (chart.v_max - chart.v_min).max(1e-6);
                                let nu = ((wu - chart.u_min) / u_span).clamp(0.0, 1.0);
                                let nv_up = 1.0 - ((wv - chart.v_min) / v_span).clamp(0.0, 1.0);
                                alpha_u8 = cutout.alpha_u8_for(wu, wv, nu, nv_up, mat.scale, false);
                            }

                            let need_pbr = detail_d > 1e-4
                                || weathering_d > 1e-4
                                || !pm.decals.is_empty()
                                || !dep_ref.is_empty();
                            if need_pbr {
                                // When `weathering > 0`, amplify material wear and grime dynamically
                                let aged_mat_owned: Option<MaterialSpec> = if weathering_d > 1e-4 {
                                    let mut m2 = mat.clone();
                                    // Clear materials take less wear and grime (slice 27c).
                                    let k = if mat.base.is_transparent() { 0.3 } else { 1.0 };
                                    m2.wear = (m2.wear + (weathering_d as f64) * 0.62 * k).clamp(0.0, 1.0);
                                    m2.grime = (m2.grime + (weathering_d as f64) * 0.52 * k).clamp(0.0, 1.0);
                                    Some(m2)
                                } else {
                                    None
                                };
                                let eff_mat: &MaterialSpec = aged_mat_owned.as_ref().unwrap_or(mat);
                                let (tri_mat_uv, is_end_face) =
                                    if eff_mat.is_wood_aligned() && !masks_ref.is_round_mesh[mi] {
                                        wood_project_tri(tri.v, tri.normal, masks_ref.longest_axes[mi])
                                    } else {
                                        (tri.uv, false)
                                    };
                                let mat_u = tri_mat_uv[0][0] * b[0] as f64
                                    + tri_mat_uv[1][0] * b[1] as f64
                                    + tri_mat_uv[2][0] * b[2] as f64;
                                let mat_v = tri_mat_uv[0][1] * b[0] as f64
                                    + tri_mat_uv[1][1] * b[1] as f64
                                    + tri_mat_uv[2][1] * b[2] as f64;
                                let tmasks = TexelMasks {
                                    ao,
                                    edge_wear: ew,
                                    cavity: cav,
                                    height_m: ht,
                                    asset_height_m: masks_ref.asset_height_m,
                                    up_facing: up,
                                };
                                let break_repeats = eff_mat.image_base.as_ref().is_some_and(|img| {
                                    let span_m = (chart.u_max - chart.u_min)
                                        .max(chart.v_max - chart.v_min);
                                    (span_m / (img.size_m * eff_mat.scale).max(1e-4))
                                        >= REPEATS_AUTO_THRESHOLD
                                });
                                let (mut sample, _img_mao): (PbrSample, f32) =
                                    compose_material_texel_with_maps(
                                        eff_mat,
                                        mat_u,
                                        mat_v,
                                        [pos.x, pos.y, pos.z],
                                        is_end_face,
                                        masks_ref.base_period_m * eff_mat.scale,
                                        scene.tile,
                                        tmasks,
                                        break_repeats,
                                        prepped_img,
                                    );
                                if !eff_mat.layers.is_empty() {
                                    // Slice 32: layers blended over the composed base by masks.
                                    crate::layers::apply_layers_pbr(
                                        &mut sample,
                                        eff_mat,
                                        mat_u,
                                        mat_v,
                                        [pos.x, pos.y, pos.z],
                                        [interp_n.x, interp_n.y, interp_n.z],
                                        is_end_face,
                                        masks_ref.base_period_m,
                                        scene.tile,
                                        tmasks,
                                    );
                                }
                                if !dep_ref.is_empty() {
                                    let deps = dep_ref.deposits_for(mi, pm, ti);
                                    if !deps.is_empty() {
                                        apply_deposits_to_pbr_sample(
                                            &mut sample,
                                            deps,
                                            pos,
                                            scene.tile,
                                            build_seed,
                                        );
                                    }
                                }
                                if !pm.decals.is_empty() {
                                    apply_decals_to_pbr_sample(
                                        &pm.decals,
                                        pos,
                                        interp_n,
                                        &mut sample,
                                        mat,
                                        tmasks,
                                        scene.tile,
                                        build_seed,
                                    );
                                }
                                let mut s_base = sample.base_color;
                                if let Some(vc) = vc_lin {
                                    if mat.is_plain_color_fallback {
                                        s_base = vc;
                                    } else {
                                        s_base = [
                                            (s_base[0] * vc[0]).clamp(0.0, 1.0),
                                            (s_base[1] * vc[1]).clamp(0.0, 1.0),
                                            (s_base[2] * vc[2]).clamp(0.0, 1.0),
                                        ];
                                    }
                                }
                                albedo_lin = lerp_rgb(flat_lin, s_base, detail_d);
                                roughness = flat_rough + (sample.roughness - flat_rough) * detail_d;
                                metalness = flat_metal + (sample.metalness - flat_metal) * detail_d;
                                micro_n = normalize3([
                                    sample.micro_normal[0] * detail_d,
                                    sample.micro_normal[1] * detail_d,
                                    1.0 + (sample.micro_normal[2] - 1.0) * detail_d,
                                ]);
                            }

                            // Per-texel soft covers (`cover(soft=...)` / `kind="lichen"|"moss"|"dust"`)
                            // and ground-contact stains (`part.stain(...)`), matching `bake.rs`.
                            if !is_default_cover_shell
                                && (!tri_covers.is_empty() || !tri_stains.is_empty() || has_cover_blend)
                            {
                                let mut cov_sample = PbrSample {
                                    base_color: albedo_lin,
                                    roughness,
                                    metalness,
                                    micro_normal: micro_n,
                                };
                                let rn = masks_ref.rounded_normal_w[idx];
                                let n_macro_raw = Vec3::new(rn[0] as f64, rn[1] as f64, rn[2] as f64);
                                let n_macro = if n_macro_raw.length_sq() > 1e-12 {
                                    n_macro_raw.normalize()
                                } else {
                                    interp_n
                                };
                                let (t_mat, b_mat) = triangle_uv_tangent_basis(tri.v, tri.uv, n_macro);
                                let n_geom = if pm.is_smooth { interp_n } else { tri.normal };
                                if !tri_covers.is_empty() {
                                    crate::cover::apply_soft_covers_to_pbr_sample(
                                        tri_covers,
                                        tri_stains,
                                        pos,
                                        n_macro,
                                        n_geom,
                                        t_mat,
                                        b_mat,
                                        ao,
                                        cav,
                                        shelter_ref,
                                        scene.tile,
                                        &mut cov_sample,
                                    );
                                }
                                if !tri_stains.is_empty() {
                                    crate::stain::apply_stains_to_pbr_sample(
                                        tri_stains,
                                        pos,
                                        n_macro,
                                        t_mat,
                                        b_mat,
                                        cav,
                                        scene.tile,
                                        &mut cov_sample,
                                    );
                                }
                                if let Some(&(cw, cc)) = pm.tri_cover_blend.get(ti) {
                                    let cov_w = if tri_covers.is_empty() {
                                        (cw[0] * b[0] + cw[1] * b[1] + cw[2] * b[2]).clamp(0.0, 1.0)
                                    } else {
                                        0.0
                                    };
                                    if cov_w > 1e-4 {
                                        let cov_rgb = [
                                            (cc[0][0] * b[0] + cc[1][0] * b[1] + cc[2][0] * b[2])
                                                .clamp(0.0, 1.0),
                                            (cc[0][1] * b[0] + cc[1][1] * b[1] + cc[2][1] * b[2])
                                                .clamp(0.0, 1.0),
                                            (cc[0][2] * b[0] + cc[1][2] * b[1] + cc[2][2] * b[2])
                                                .clamp(0.0, 1.0),
                                        ];
                                        let cov_s = sample_cover_shell_dielectric(
                                            cov_rgb,
                                            [pos.x, pos.y, pos.z],
                                            scene.tile,
                                            (build_seed as u64) ^ 0x5A0C_0AE2,
                                        );
                                        for ch in 0..3 {
                                            cov_sample.base_color[ch] = (cov_sample.base_color[ch]
                                                * (1.0 - cov_w)
                                                + cov_s.base_color[ch] * cov_w)
                                                .clamp(0.0, 1.0);
                                        }
                                        cov_sample.roughness = (cov_sample.roughness * (1.0 - cov_w)
                                            + cov_s.roughness * cov_w)
                                            .clamp(0.04, 1.0);
                                        cov_sample.metalness =
                                            (cov_sample.metalness * (1.0 - cov_w)).clamp(0.0, 1.0);
                                        let nx = cov_sample.micro_normal[0] * (1.0 - cov_w)
                                            + cov_s.micro_normal[0] * cov_w;
                                        let ny = cov_sample.micro_normal[1] * (1.0 - cov_w)
                                            + cov_s.micro_normal[1] * cov_w;
                                        let nz = (cov_sample.micro_normal[2] * (1.0 - cov_w)
                                            + cov_s.micro_normal[2] * cov_w)
                                            .max(0.05);
                                        let nl = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
                                        cov_sample.micro_normal = [nx / nl, ny / nl, nz / nl];
                                    }
                                }
                                albedo_lin = cov_sample.base_color;
                                roughness = cov_sample.roughness;
                                metalness = cov_sample.metalness;
                                micro_n = normalize3([
                                    cov_sample.micro_normal[0] * detail_d,
                                    cov_sample.micro_normal[1] * detail_d,
                                    1.0 + (cov_sample.micro_normal[2] - 1.0) * detail_d,
                                ]);
                            }

                            // Slice 24: a card part's chart holds its strand picture at every dial.
                            if let Some(sheet) = crate::cards::sheet_of(mat) {
                                let (nu, nv_up) = crate::cards::chart_nuv(chart, tri, b);
                                let st = sheet.texel(nu, nv_up, false);
                                albedo_lin = st.color;
                                roughness = st.roughness;
                                metalness = 0.0;
                                micro_n = normalize3([
                                    st.normal[0] * detail_d,
                                    0.0,
                                    1.0 + (st.normal[2] - 1.0) * detail_d,
                                ]);
                            }

                            // 3. Apply gloss dial to roughness
                            roughness = shift_roughness_by_gloss(roughness, gloss_d);

                            // Convert to sRGB for painterly / weathering / story / colour-grade operations
                            let mut col_srgb = [
                                linear_to_srgb(albedo_lin[0]),
                                linear_to_srgb(albedo_lin[1]),
                                linear_to_srgb(albedo_lin[2]),
                            ];

                            let seed_u32 = (build_seed ^ mat.seed.wrapping_mul(0x9e37_79b9)) as u32;
                            let h_norm =
                                (ht / masks_ref.asset_height_m.max(0.1)).clamp(0.0, 1.0);

                            // 3a. Per-part / per-board deterministic colour & value jitter (`variation`)
                            if variation_d > 1e-4 {
                                let part_hash = ((mi as u32).wrapping_mul(0x9e37_79b1)
                                    ^ (build_seed as u32).wrapping_mul(0x85eb_ca6b))
                                    .wrapping_mul(0xc2b2_ae35);
                                let h1 = (((part_hash >> 0) & 0xFF) as f32) / 127.5 - 1.0;
                                let h2 = (((part_hash >> 8) & 0xFF) as f32) / 127.5 - 1.0;
                                let h3 = (((part_hash >> 16) & 0xFF) as f32) / 127.5 - 1.0;
                                let [h, s_c, v_c] = rgb_to_hsv(col_srgb);
                                let nh = (h + h1 * 0.055 * variation_d).rem_euclid(1.0);
                                let ns = (s_c * (1.0 + h2 * 0.30 * variation_d)).clamp(0.0, 0.98);
                                let nv = (v_c * (1.0 + h3 * 0.32 * variation_d)).clamp(0.02, 0.98);
                                col_srgb = hsv_to_rgb([nh, ns, nv]);
                            }

                            // 3b. Material aging & weathering (`weathering`): rust on ferrous metals,
                            // verdigris patina on brass/copper, sun-bleaching & edge chipping on wood/stone
                            if weathering_d > 1e-4 {
                                let w_noise = noise_3d([pos.x, pos.y, pos.z], 11.0, seed_u32 ^ 0x317) as f32;
                                let chip_n = noise_3d([pos.x, pos.y, pos.z], 24.0, seed_u32 ^ 0x51b) as f32;
                                match mat.base {
                                    BaseMaterial::CastIron | BaseMaterial::Steel => {
                                        let rust_m = smoothstep_f32(
                                            0.62 - weathering_d * 0.48,
                                            0.88 - weathering_d * 0.25,
                                            w_noise * 0.65 + (1.0 - ao) * 0.35 + cav * 0.25,
                                        ) * weathering_d;
                                        let rust_col = [0.48_f32, 0.21, 0.09];
                                        col_srgb = lerp_rgb(col_srgb, rust_col, rust_m * 0.88);
                                        roughness = roughness + (0.92 - roughness) * rust_m;
                                        metalness *= 1.0 - rust_m * 0.85;
                                    }
                                    BaseMaterial::Brass | BaseMaterial::Copper => {
                                        let pat_m = smoothstep_f32(
                                            0.56 - weathering_d * 0.44,
                                            0.84 - weathering_d * 0.22,
                                            w_noise * 0.55 + (1.0 - ao) * 0.45 + cav * 0.30,
                                        ) * weathering_d;
                                        let verdigris = [0.24_f32, 0.46, 0.38];
                                        col_srgb = lerp_rgb(col_srgb, verdigris, pat_m * 0.82);
                                        roughness = roughness + (0.86 - roughness) * pat_m;
                                        metalness *= 1.0 - pat_m * 0.78;
                                    }
                                    b if b.is_transparent() => {
                                        // Slice 27c: glass, crystal and liquid dull with age (a
                                        // little chroma lost, a pale film, frosted), but keep
                                        // their colour; silvering to grey made them concrete.
                                        let [h, s_c, v_c] = rgb_to_hsv(col_srgb);
                                        let film = weathering_d * (0.55 + 0.45 * w_noise);
                                        let ns = s_c * (1.0 - 0.28 * film);
                                        let nv = (v_c * (1.0 - 0.10 * film) + 0.05 * film).clamp(0.0, 0.97);
                                        col_srgb = hsv_to_rgb([h, ns, nv]);
                                        roughness = roughness + (0.5 - roughness).max(0.0) * 0.6 * film;
                                    }
                                    _ => {
                                        // Sun-faded silvering on exposed wood/stone + dark pitted chips along edges
                                        let luma = 0.2126 * col_srgb[0]
                                            + 0.7152 * col_srgb[1]
                                            + 0.0722 * col_srgb[2];
                                        let silver = [
                                            (luma * 0.88 + 0.14).clamp(0.0, 0.92),
                                            (luma * 0.87 + 0.13).clamp(0.0, 0.92),
                                            (luma * 0.85 + 0.12).clamp(0.0, 0.92),
                                        ];
                                        let fade_w = (weathering_d * (0.28 + 0.42 * ew + 0.22 * w_noise))
                                            .clamp(0.0, 0.78);
                                        col_srgb = lerp_rgb(col_srgb, silver, fade_w);
                                        // Dark weathered chips & pit flecks
                                        let chip_m = smoothstep_f32(0.58, 0.82, chip_n * 0.75 + ew * 0.45)
                                            * weathering_d
                                            * 0.52;
                                        for c in 0..3 {
                                            col_srgb[c] = (col_srgb[c] * (1.0 - chip_m)).clamp(0.0, 0.98);
                                        }
                                        roughness = (roughness + weathering_d * 0.16).clamp(0.04, 1.0);
                                    }
                                }
                            }

                            // 3c. Rain-soaked dampness (`wetness`): darker porous colour, glossy wet sheen, damp hollows
                            if wetness_d > 1e-4 {
                                let puddle_n = noise_3d([pos.x, pos.y, pos.z], 7.5, seed_u32 ^ 0x419) as f32;
                                let wet_zone = (0.42
                                    + 0.34 * up
                                    + 0.28 * (1.0 - ao)
                                    + 0.20 * (1.0 - h_norm)
                                    + 0.22 * puddle_n)
                                    .clamp(0.0, 1.25);
                                let wet_m = (wetness_d * wet_zone).clamp(0.0, 1.0);
                                let porous_darken = if mat.is_metallic_effective() { 0.18 } else { 0.46 };
                                for c in 0..3 {
                                    col_srgb[c] = (col_srgb[c] * (1.0 - porous_darken * wet_m))
                                        .clamp(0.01, 0.98);
                                }
                                // Boost saturation slightly on wet wood/stone and drop roughness to wet mirror sheen
                                let [h, s_c, v_c] = rgb_to_hsv(col_srgb);
                                col_srgb = hsv_to_rgb([h, (s_c * (1.0 + 0.22 * wet_m)).clamp(0.0, 0.98), v_c]);
                                roughness = roughness + (0.06 - roughness) * (wet_m * 0.92);
                            }

                            // 3d. Ground-hugging & damp-crevice moss cover (`moss`)
                            if moss_d > 1e-4 {
                                let moss_n = noise_3d([pos.x, pos.y, pos.z], 9.5, seed_u32 ^ 0x621) as f32;
                                let moss_hi = noise_3d([pos.x, pos.y, pos.z], 22.0, seed_u32 ^ 0x629) as f32;
                                let habitat = (1.0 - h_norm) * 0.55
                                    + (1.0 - ao) * 0.38
                                    + up * 0.30
                                    + moss_n * 0.38;
                                let thr = 0.88 - moss_d * 0.72;
                                let moss_m = smoothstep_f32(thr - 0.18, thr + 0.22, habitat) * moss_d;
                                if moss_m > 1e-3 {
                                    let moss_col = lerp_rgb(
                                        [0.18_f32, 0.33, 0.11],
                                        [0.34_f32, 0.49, 0.19],
                                        moss_hi.clamp(0.0, 1.0),
                                    );
                                    col_srgb = lerp_rgb(col_srgb, moss_col, (moss_m * 0.94).clamp(0.0, 0.96));
                                    roughness = roughness + (0.88 - roughness) * moss_m;
                                    metalness *= 1.0 - moss_m;
                                }
                            }

                            // 3e. Dry pale dust settling in sheltered hollows, joints, seams, and ledges (`dust`)
                            if dust_d > 1e-4 {
                                let dust_n = noise_3d([pos.x, pos.y, pos.z], 8.0, seed_u32 ^ 0x733) as f32;
                                let pocket = (1.0 - ao) * 0.65 + cav * 0.55 + up * 0.35 + dust_n * 0.26;
                                let thr = 0.60 - dust_d * 0.16;
                                let dust_cap = if mat.base.is_transparent() { 0.35 } else { 0.92 };
                                let dust_m = (smoothstep_f32(thr - 0.18, thr + 0.22, pocket) * dust_d * 0.92)
                                    .clamp(0.0, dust_cap);
                                if dust_m > 1e-3 {
                                    let dust_col = [0.73_f32, 0.66, 0.53];
                                    col_srgb = lerp_rgb(col_srgb, dust_col, dust_m);
                                    roughness = roughness + (0.95 - roughness) * dust_m;
                                    metalness *= 1.0 - dust_m * 0.90;
                                }
                            }

                            // 3f. Snow accumulation on exposed upward-facing tops (`snow`)
                            if snow_d > 1e-4 {
                                let snow_n = noise_3d([pos.x, pos.y, pos.z], 6.5, seed_u32 ^ 0x841) as f32;
                                let shelter = smoothstep_f32(0.28, 0.68, ao);
                                let snow_score = up * 0.82 + snow_n * 0.22;
                                let thr = 0.92 - snow_d * 0.58;
                                let snow_m =
                                    smoothstep_f32(thr - 0.14, thr + 0.14, snow_score) * shelter * snow_d;
                                if snow_m > 1e-3 {
                                    let snow_col = lerp_rgb(
                                        [0.82_f32, 0.88, 0.96],
                                        [0.95_f32, 0.97, 0.99],
                                        snow_m.clamp(0.0, 1.0),
                                    );
                                    col_srgb = lerp_rgb(col_srgb, snow_col, (snow_m * 0.96).clamp(0.0, 0.98));
                                    roughness = roughness + (0.62 - roughness) * snow_m;
                                    metalness *= 1.0 - snow_m;
                                }
                            }
                            let stroke_3d = noise_3d(
                                [pos.x, pos.y, pos.z],
                                6.5 / mat.scale.clamp(0.25, 4.0),
                                seed_u32 ^ 0x701,
                            ) as f32;

                            // 4. Chart-aligned brushwork (`strokes`), scaled cleanly to 0 at
                            // `detail = 0` so `detail = 0` is genuinely one flat colour per material.
                            let mut brush_val = 0.0_f32;
                            // Brushwork reaches its full strength by `detail = 0.25` (the painted
                            // preset), as the old painted bake did, and still fades to nothing at 0.
                            let detail_gate = (detail_d / 0.25).clamp(0.0, 1.0).powf(0.75);
                            let strokes_eff = strokes_d * detail_gate;
                            if strokes_eff > 1e-4 {
                                let brush = sample_brushwork(
                                    mat.base,
                                    mat.is_plain_color_fallback,
                                    mat.mortar,
                                    wu - chart.u_min,
                                    wv - chart.v_min,
                                    (chart.u_max - chart.u_min).max(1e-3),
                                    (chart.v_max - chart.v_min).max(1e-3),
                                    masks_ref.is_round_mesh[mi],
                                    false,
                                    mat.scale,
                                    seed_u32,
                                );
                                brush_val = brush.stroke_val;
                                let [h, s_c, v_c] = rgb_to_hsv(col_srgb);
                                let dv = (brush.stroke_val * 0.28 + brush.sheen * 0.17)
                                    * strokes_eff
                                    * (0.35 + 0.65 * v_c.sqrt());
                                let new_v = (v_c + dv).clamp(0.015, 0.97);
                                let hue_swing =
                                    (brush.stroke_temp * 0.052 + brush.stroke_val * 0.018)
                                        * strokes_eff
                                        * (0.45 + 0.55 * warmth_d);
                                let new_h = if s_c > 0.08 {
                                    (h + hue_swing).rem_euclid(1.0)
                                } else {
                                    h
                                };
                                let stroked = hsv_to_rgb([new_h, s_c, new_v]);
                                let t_shift =
                                    brush.stroke_temp * 0.042 * strokes_eff * warmth_d * v_c.sqrt();
                                col_srgb = [
                                    (stroked[0] + t_shift).clamp(0.0, 0.98),
                                    (stroked[1] + t_shift * 0.35).clamp(0.0, 0.98),
                                    (stroked[2] - t_shift * 0.90).clamp(0.0, 0.98),
                                ];

                                // Thin dark painted lines where planks divide and parts meet (the
                                // old painted bake's board and contact lines), with the brushwork.
                                if !mat.base.is_transparent() {
                                    let line_w = (strokes_eff / 0.5).clamp(0.0, 1.0);
                                    let crev_break = (0.76 + 0.30 * stroke_3d).clamp(0.55, 1.05);
                                    // Contact lines suit hard-surface joins (boards, bands); on
                                    // smooth organic parts and sculpts they read as dirt specks.
                                    // A bevelled box or extrusion stays hard-surface when it takes
                                    // weighted normals (slice 21, from `detail` 0.5), so the lines
                                    // do not vanish at once as `detail` crosses 0.5.
                                    let weighted_hard = matches!(
                                        pm.part_kind,
                                        crate::scene::PartKind::Box | crate::scene::PartKind::Extrude
                                    ) && pm.crease_deg == crate::shade::WEIGHTED_DEFAULT_CREASE_DEG;
                                    let hard = (!pm.is_smooth || weighted_hard) && pm.bake_source.is_none();
                                    let contact = if hard {
                                        smoothstep_f32(0.18, 0.76, crev_line) * crev_break
                                    } else {
                                        0.0
                                    };
                                    let board = brush.seam_groove * (0.45 + 0.55 * strokes_eff);
                                    let dark = contact.max(board).clamp(0.0, 0.92) * line_w;
                                    if dark > 1e-3 {
                                        let [lh, ls, lv] = rgb_to_hsv(col_srgb);
                                        let line_h =
                                            if ls > 0.06 { shift_hue_safe(lh, 0.66, 0.25 * warmth_d) } else { lh };
                                        let line_s =
                                            if ls > 0.06 { (ls * (1.0 + 0.26 * warmth_d)).clamp(0.0, 0.96) } else { ls };
                                        let base_line = hsv_to_rgb([line_h, line_s, (lv * 0.21).clamp(0.02, 0.27)]);
                                        let line_col = [
                                            (base_line[0] * (1.0 - 0.18 * warmth_d)).clamp(0.01, 0.28),
                                            (base_line[1] * (1.0 - 0.08 * warmth_d)).clamp(0.01, 0.28),
                                            (base_line[2] * (1.0 + 0.16 * warmth_d) + 0.025 * warmth_d)
                                                .clamp(0.01, 0.32),
                                        ];
                                        col_srgb = lerp_rgb(col_srgb, line_col, dark * 0.85);
                                    }
                                }
                            }

                            // Tangent frame + combined normal (edge rounding + micro relief),
                            // shared between baked lighting and the exported normal map.
                            let tangents = &masks_ref.layout.tangents[mi][ti];
                            let t_raw = [
                                tangents[0][0] * b[0]
                                    + tangents[1][0] * b[1]
                                    + tangents[2][0] * b[2],
                                tangents[0][1] * b[0]
                                    + tangents[1][1] * b[1]
                                    + tangents[2][1] * b[2],
                                tangents[0][2] * b[0]
                                    + tangents[1][2] * b[1]
                                    + tangents[2][2] * b[2],
                            ];
                            let sign = if tangents[0][3] < 0.0 { -1.0_f32 } else { 1.0_f32 };
                            let n0 = normalize3([
                                interp_n.x as f32,
                                interp_n.y as f32,
                                interp_n.z as f32,
                            ]);
                            let td = dot3(t_raw, n0);
                            let t_orth = normalize3([
                                t_raw[0] - n0[0] * td,
                                t_raw[1] - n0[1] * td,
                                t_raw[2] - n0[2] * td,
                            ]);
                            let b_orth = [
                                (n0[1] * t_orth[2] - n0[2] * t_orth[1]) * sign,
                                (n0[2] * t_orth[0] - n0[0] * t_orth[2]) * sign,
                                (n0[0] * t_orth[1] - n0[1] * t_orth[0]) * sign,
                            ];

                            let mut final_ts = micro_n;
                            if rounding_d > 1e-6 {
                                let rn = masks_ref.rounded_normal_w[idx];
                                let rn_len = (rn[0] * rn[0] + rn[1] * rn[1] + rn[2] * rn[2]).sqrt();
                                if rn_len > 1e-4 {
                                    let nw = [rn[0] / rn_len, rn[1] / rn_len, rn[2] / rn_len];
                                    let round_ts = [
                                        dot3(nw, t_orth),
                                        dot3(nw, b_orth),
                                        dot3(nw, n0).max(0.05),
                                    ];
                                    final_ts = normalize3([
                                        round_ts[0] + micro_n[0],
                                        round_ts[1] + micro_n[1],
                                        (round_ts[2] * micro_n[2]).max(0.05),
                                    ]);
                                }
                            }
                            let shade_n_arr = normalize3([
                                t_orth[0] * final_ts[0] + b_orth[0] * final_ts[1] + n0[0] * final_ts[2],
                                t_orth[1] * final_ts[0] + b_orth[1] * final_ts[1] + n0[1] * final_ts[2],
                                t_orth[2] * final_ts[0] + b_orth[2] * final_ts[1] + n0[2] * final_ts[2],
                            ]);
                            let shade_n = Vec3::new(
                                shade_n_arr[0] as f64,
                                shade_n_arr[1] as f64,
                                shade_n_arr[2] as f64,
                            );

                            // 5. Baked directional lighting (`light`) + micro-relief + cool AO wash + crevice lines
                            if light_d > 1e-4 {
                                let ndotl = shade_n.dot(light_dir_vec) as f32;
                                let h_norm =
                                    (ht / masks_ref.asset_height_m.max(0.1)).clamp(0.0, 1.0);
                                let raw_lit =
                                    (ndotl * 0.76 + (h_norm * 2.0 - 1.0) * 0.24).clamp(-1.0, 1.0);
                                let ramp = 0.5 + 0.5 * raw_lit;
                                let mut ramp_smooth =
                                    ramp * 0.50 + smoothstep_f32(0.0, 1.0, ramp) * 0.50;
                                // Painted cel bands: quantize the baked light ramp so `bands` and
                                // `band_softness` also act on unlit looks (`light` near 1).
                                if bake_bands_d > 1e-4 {
                                    let cel_w = (bake_bands_d / 2.0).clamp(0.0, 1.0);
                                    let q = eval_cel_ramp(
                                        0.08 + 0.78 * ramp_smooth,
                                        bake_bands_d.max(2.0),
                                        bake_soft_d,
                                    );
                                    ramp_smooth += (q - ramp_smooth) * cel_w;
                                }
                                let light_signed = (ramp_smooth - 0.5) * 2.0;

                                let mut lit_col =
                                    apply_painterly_light_shift(col_srgb, light_signed, warmth_d);

                                // Painted shadow tint on the dark side (`shadow_amount`)
                                if bake_shadow_d > 1e-4 {
                                    let dark_w = (1.0 - ramp_smooth).clamp(0.0, 1.0).powf(1.2)
                                        * bake_shadow_d
                                        * 0.70;
                                    let [_, _, v_c] = rgb_to_hsv(lit_col);
                                    let tint = [
                                        bake_shadow_srgb[0] * (0.55 + 0.9 * v_c),
                                        bake_shadow_srgb[1] * (0.55 + 0.9 * v_c),
                                        bake_shadow_srgb[2] * (0.55 + 0.9 * v_c),
                                    ];
                                    lit_col = lerp_rgb(lit_col, tint, dark_w.clamp(0.0, 0.8));
                                }

                                // Painted back-rim light on edges turned away from the key (`rim`)
                                if bake_rim_d > 1e-4 {
                                    let facing = shade_n.dot(bake_rim_dir) as f32;
                                    let rim_t = smoothstep_f32(0.15, 0.75, facing) * bake_rim_d * 0.60;
                                    for c in 0..3 {
                                        lit_col[c] = (lit_col[c] + rim_t * (0.80 + 0.20 * col_srgb[c]))
                                            .clamp(0.0, 0.99);
                                    }
                                }

                                // Painted sheen (`gloss` above 0): a broad lacquer glow toward the
                                // key light plus a tighter core; below 0 a chalky matte lift.
                                if gloss_d > 1e-4 {
                                    let view_hint = Vec3::new(0.45, 0.48, 0.75).normalize();
                                    let half_v = light_dir_vec.add(view_hint).normalize();
                                    let ndoth = (shade_n.dot(half_v) as f32).max(0.0);
                                    let broad = smoothstep_f32(0.50, 1.0, ndoth).powi(2);
                                    let core = ndoth.powf(6.0 + (1.0 - roughness) * 30.0);
                                    let sheen = (broad * 0.30 + core * 0.45)
                                        * (1.0 - roughness).powf(0.6)
                                        * gloss_d;
                                    for c in 0..3 {
                                        lit_col[c] = (lit_col[c] + sheen * (0.85 + 0.15 * col_srgb[c]))
                                            .clamp(0.0, 0.99);
                                    }
                                } else if gloss_d < -1e-4 {
                                    let m = -gloss_d;
                                    let luma = 0.299 * lit_col[0] + 0.587 * lit_col[1] + 0.114 * lit_col[2];
                                    let chalk = [luma * 1.06 + 0.03, luma * 1.06 + 0.03, luma * 1.06 + 0.035];
                                    lit_col = lerp_rgb(lit_col, chalk, (m * 0.22).clamp(0.0, 0.22));
                                }

                                // Enhanced warm sunlit / cool shadow split when `warmth` rises
                                if warmth_d > 1e-4 {
                                    let wt = (light_signed * 1.15).clamp(-1.0, 1.0) * warmth_d;
                                    if wt >= 0.0 {
                                        lit_col[0] = (lit_col[0] * (1.0 + 0.16 * wt)).clamp(0.0, 0.99);
                                        lit_col[1] = (lit_col[1] * (1.0 + 0.04 * wt)).clamp(0.0, 0.99);
                                        lit_col[2] = (lit_col[2] * (1.0 - 0.14 * wt)).clamp(0.0, 0.99);
                                    } else {
                                        let ct = -wt;
                                        lit_col[0] = (lit_col[0] * (1.0 - 0.14 * ct)).clamp(0.0, 0.99);
                                        lit_col[1] = (lit_col[1] * (1.0 - 0.02 * ct)).clamp(0.0, 0.99);
                                        lit_col[2] = (lit_col[2] * (1.0 + 0.22 * ct)).clamp(0.0, 0.99);
                                    }
                                }

                                // Baked micro-relief carving + metallic sheen scaled by `detail` so
                                // high detail visibly brings out grain, pores, and hammered metal even
                                // when `light = 1.0` (unlit).
                                if detail_d > 1e-4 {
                                    let micro_carve =
                                        (micro_n[0] * 0.55 + micro_n[1] * 0.65) * 0.42 * detail_d;
                                    let relief_mul = (1.0 + micro_carve).clamp(0.68, 1.32);
                                    for c in 0..3 {
                                        lit_col[c] = (lit_col[c] * relief_mul).clamp(0.0, 0.99);
                                    }
                                    if metalness > 0.05 {
                                        let view_hint = Vec3::new(0.45, 0.48, 0.75).normalize();
                                        let half_v = light_dir_vec.add(view_hint).normalize();
                                        let ndoth = (shade_n.dot(half_v) as f32).max(0.0);
                                        let exp = (10.0 + (1.0 - roughness) * 28.0).clamp(8.0, 40.0);
                                        let glint = ndoth.powf(exp)
                                            * metalness
                                            * (1.0 - roughness * 0.65)
                                            * 0.42;
                                        for c in 0..3 {
                                            lit_col[c] = (lit_col[c] + glint * (0.65 + 0.35 * col_srgb[c]))
                                                .clamp(0.0, 0.99);
                                        }
                                    }
                                }

                                // Cool AO wash in occluded hollows (warm & gentle on human skin)
                                let ao_wash = if mat.base == BaseMaterial::Skin {
                                    ((1.0 - ao) * 0.36).clamp(0.0, 1.0)
                                } else {
                                    ((1.0 - ao) * 1.20).clamp(0.0, 1.0)
                                };
                                if ao_wash > 1e-3 {
                                    let [h, s_c, v_c] = rgb_to_hsv(lit_col);
                                    if mat.base == BaseMaterial::Skin {
                                        let warm_h = if s_c > 0.04 {
                                            shift_hue_safe(h, 0.035, 0.20 * ao_wash)
                                        } else {
                                            h
                                        };
                                        let warm_s = (s_c * (1.0 + 0.14 * ao_wash)).clamp(0.0, 0.92);
                                        let warm_v = (v_c * (1.0 - 0.22 * ao_wash)).clamp(0.0, 0.96);
                                        lit_col = hsv_to_rgb([warm_h, warm_s, warm_v]);
                                    } else {
                                        let cool_h = if s_c > 0.06 {
                                            shift_hue_safe(h, 0.655, 0.34 * warmth_d * ao_wash)
                                        } else {
                                            h
                                        };
                                        let cool_s = if s_c > 0.06 {
                                            (s_c * (1.0 + 0.28 * warmth_d * ao_wash)).clamp(0.0, 0.96)
                                        } else {
                                            s_c
                                        };
                                        let cool_v = (v_c * (1.0 - 0.56 * ao_wash)).clamp(0.0, 0.95);
                                        lit_col = hsv_to_rgb([cool_h, cool_s, cool_v]);
                                    }
                                }

                                // Contact crevice darkening (skip on smooth skin to prevent dark skull patches)
                                if mat.base != BaseMaterial::Skin {
                                    let dark_line = smoothstep_f32(0.18, 0.76, crev_line)
                                        * (0.76 + 0.30 * stroke_3d).clamp(0.55, 1.05);
                                    if dark_line > 1e-3 {
                                        let line_col = [
                                            lit_col[0] * 0.22,
                                            lit_col[1] * 0.22,
                                            lit_col[2] * 0.28,
                                        ];
                                        lit_col =
                                            lerp_rgb(lit_col, line_col, (dark_line * 0.80).clamp(0.0, 0.9));
                                    }
                                }

                                col_srgb = lerp_rgb(col_srgb, lit_col, light_d);
                            }

                            // 6. Bright convex-edge highlight strokes (`edges`)
                            if edges_d > 1e-4 {
                                let is_metal = mat.is_metallic_effective();
                                let ew_crisp = if is_metal {
                                    smoothstep_f32(0.32, 0.88, ew)
                                } else {
                                    smoothstep_f32(0.24, 0.86, ew)
                                };
                                let dash = noise_3d(
                                    [pos.x, pos.y, pos.z],
                                    13.5 / mat.scale.clamp(0.25, 4.0),
                                    seed_u32 ^ 0x709,
                                ) as f32;
                                let edge_breakup = 0.35
                                    + 0.80
                                        * smoothstep_f32(
                                            0.20,
                                            0.78,
                                            dash * 0.65 + (brush_val * 0.5 + 0.5) * 0.35,
                                        );
                                let mul = if is_metal { 1.55 } else { 1.05 };
                                let edge_t =
                                    (ew_crisp * edge_breakup * edges_d * mul * 0.58).clamp(0.0, 0.92);
                                if edge_t > 1e-3 {
                                    let [h, s_c, v_c] = rgb_to_hsv(col_srgb);
                                    let warm_h = if s_c > 0.06 {
                                        shift_hue_safe(h, 0.13, 0.22 * (0.4 + 0.6 * warmth_d))
                                    } else {
                                        h
                                    };
                                    let hi_col = hsv_to_rgb([
                                        warm_h,
                                        (s_c * 0.55).clamp(0.0, 0.85),
                                        (v_c + 0.38 + 0.25 * (1.0 - v_c)).clamp(0.45, 0.98),
                                    ]);
                                    col_srgb = lerp_rgb(col_srgb, hi_col, edge_t);
                                }
                            }

                            // 6b. Painted crevice occlusion darkening (`crevices`)
                            if crevices_d > 1e-4 {
                                if mat.base == BaseMaterial::Skin {
                                    let crev_w = ((1.0 - ao).powf(1.30) * 0.28 + cav * 0.14)
                                        .clamp(0.0, 1.0)
                                        * crevices_d
                                        * 0.35;
                                    let crev_col = [
                                        col_srgb[0] * 0.68,
                                        col_srgb[1] * 0.54,
                                        col_srgb[2] * 0.48,
                                    ];
                                    col_srgb = lerp_rgb(col_srgb, crev_col, crev_w);
                                } else {
                                    let crev_w = ((1.0 - ao).powf(1.20) * 0.85 + cav * 0.50)
                                        .clamp(0.0, 1.0)
                                        * crevices_d
                                        * 0.86;
                                    let crev_col = [
                                        col_srgb[0] * 0.14,
                                        col_srgb[1] * 0.13,
                                        col_srgb[2] * 0.18,
                                    ];
                                    col_srgb = lerp_rgb(col_srgb, crev_col, crev_w);
                                }
                            }

                            // 6c. Vertical bottom-to-top luminance gradient (`top_light`)
                            if top_light_d > 1e-4 {
                                let grad = (h_norm - 0.5) * 2.0 * top_light_d;
                                let mul = if grad >= 0.0 {
                                    1.0 + grad * 0.42
                                } else {
                                    (1.0 + grad * 0.48).max(0.35)
                                };
                                for c in 0..3 {
                                    col_srgb[c] = (col_srgb[c] * mul).clamp(0.0, 0.99);
                                }
                            }

                            // 6d. Painted hard highlights on metal/gloss in baked-light mode (`highlights`)
                            if highlights_d > 1e-4 && light_d > 0.25 {
                                // Shiny materials take the full highlight; rough ones a painter's
                                // softer catch-light (so the dial acts on every asset).
                                let shiny_k = if mat.is_metallic_effective() || roughness < 0.55 {
                                    1.0
                                } else {
                                    0.45
                                };
                                {
                                    let view_hint = Vec3::new(0.45, 0.48, 0.75).normalize();
                                    let half_v = light_dir_vec.add(view_hint).normalize();
                                    let ndoth = (shade_n.dot(half_v) as f32).max(0.0);
                                    let hard_hi = smoothstep_f32(0.64, 0.72, ndoth)
                                        * highlights_d
                                        * light_d
                                        * (0.45 + 0.55 * (1.0 - roughness))
                                        * shiny_k;
                                    for c in 0..3 {
                                        col_srgb[c] = (col_srgb[c] + hard_hi * 0.58).clamp(0.0, 0.99);
                                    }
                                }
                            }

                            // 6e. Colour harmony pull toward shared `key` colour (`harmony`):
                            //     rotates hue along the shortest arc toward `key`'s hue and blends
                            //     chroma cleanly without muddying complementary hues into grey.
                            if harmony_d > 1e-4 {
                                let [h_c, s_c, v_c] = rgb_to_hsv(col_srgb);
                                let [h_k, s_k, _v_k] = rgb_to_hsv(key_srgb);
                                let new_h = if s_c > 0.04 {
                                    shift_hue_safe(h_c, h_k, harmony_d.clamp(0.0, 1.0))
                                } else {
                                    h_k
                                };
                                // Chroma meets the key's: greys and pale colours take its tint.
                                let target_s = (s_c * 0.45 + s_k * 0.65).clamp(0.24, 0.92);
                                let new_s = s_c + (target_s - s_c) * (harmony_d * 0.95);
                                col_srgb = hsv_to_rgb([new_h, new_s.clamp(0.0, 0.96), v_c]);
                            }

                            // 6f. Graphic screenprint colour quantization (`posterize`)
                            if posterize_d > 1e-4 {
                                // Few value and chroma steps, hue kept: rounding R, G and B
                                // apart would turn browns red and greys cyan.
                                let [h_c, s_c, v_c] = rgb_to_hsv(col_srgb);
                                let v_levels = 5.0_f32;
                                let s_levels = 3.0_f32;
                                let qv = ((v_c * v_levels).round() / v_levels).clamp(0.06, 0.98);
                                let qs = ((s_c * s_levels).round() / s_levels).clamp(0.0, 0.95);
                                let q = hsv_to_rgb([h_c, qs, qv]);
                                col_srgb = lerp_rgb(col_srgb, q, posterize_d.clamp(0.0, 1.0));
                            }

                            // 6g. Interior ink lines along geometric creases & hard edges (`inner_lines`,
                            //     modulated by `line_color` and `line_hand`)
                            if inner_lines_d > 1e-4 {
                                let hand_mod = if line_hand_d > 1e-4 {
                                    let hn1 = noise_3d([pos.x, pos.y, pos.z], 14.0, seed_u32 ^ 0x913) as f32;
                                    let hn2 = noise_3d([pos.x, pos.y, pos.z], 32.0, seed_u32 ^ 0x927) as f32;
                                    let wobble = (hn1 - 0.5) * 0.72 + (hn2 - 0.5) * 0.42;
                                    (1.0 + wobble * line_hand_d * 1.65).clamp(0.15, 2.2)
                                } else {
                                    1.0
                                };
                                let crease_sig = smoothstep_f32(0.24, 0.72, crev_line);
                                let bevel_sig = smoothstep_f32(0.46, 0.84, ew);
                                let raw_line = crease_sig.max(bevel_sig * 0.82);
                                let line_t = (raw_line * inner_lines_d * hand_mod * 0.95).clamp(0.0, 0.96);
                                if line_t > 1e-3 {
                                    let [h, s_c, v_c] = rgb_to_hsv(col_srgb);
                                    let surf_dark = hsv_to_rgb([
                                        h,
                                        (s_c * 1.35 + 0.14).clamp(0.0, 0.98),
                                        (v_c * 0.48 + 0.08).clamp(0.12, 0.60),
                                    ]);
                                    let line_col = lerp_rgb(ink_srgb, surf_dark, line_color_d);
                                    col_srgb = lerp_rgb(col_srgb, line_col, line_t);
                                }
                            }

                            // 7. Saturation grading (contrast + value follow with asset-mean pivot)
                            col_srgb = apply_color_grade_srgb(col_srgb, sat_d, 0.5, 0.5);

                            // 8. `final_ts` already computed above (edge rounding + micro normal)

                            // Write outputs
                            let o3 = (row_off + px) * 3;
                            bc_c[o3] = (col_srgb[0].clamp(0.0, 1.0) * 255.0).round() as u8;
                            bc_c[o3 + 1] = (col_srgb[1].clamp(0.0, 1.0) * 255.0).round() as u8;
                            bc_c[o3 + 2] = (col_srgb[2].clamp(0.0, 1.0) * 255.0).round() as u8;

                            let base_ao = (1.0 - (1.0 - ao) * (1.0 - light_d * 0.5)).clamp(0.0, 1.0);
                            let eff_ao = (base_ao * (1.0 - (1.0 - ao) * crevices_d * 0.55)).clamp(0.05, 1.0);
                            let eff_rough =
                                (roughness + (1.0 - roughness) * light_d * 0.75).clamp(0.04, 1.0);
                            let eff_metal = (metalness * (1.0 - light_d)).clamp(0.0, 1.0);

                            orm_c[o3] = (eff_ao * 255.0).round() as u8;
                            orm_c[o3 + 1] = (eff_rough * 255.0).round() as u8;
                            orm_c[o3 + 2] = (eff_metal * 255.0).round() as u8;

                            nrm_c[o3] =
                                ((final_ts[0] * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
                            nrm_c[o3 + 1] =
                                ((final_ts[1] * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
                            nrm_c[o3 + 2] =
                                ((final_ts[2] * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;

                            if let Some(ref mut ac) = alp_c {
                                ac[row_off + px] = alpha_u8;
                            }

                            if tex.strict_inside {
                                rough_sum += roughness as f64;
                                rough_cnt += 1;
                                let luma = (0.2126 * col_srgb[0]
                                    + 0.7152 * col_srgb[1]
                                    + 0.0722 * col_srgb[2])
                                    as f64
                                    * (eff_ao as f64);
                                if cav > 0.35 || ao < 0.65 {
                                    crev_luma_sum += luma;
                                    crev_cnt += 1;
                                } else {
                                    open_luma_sum += luma;
                                    open_cnt += 1;
                                }
                            }
                        }
                    }
                    *st = (
                        rough_sum,
                        rough_cnt,
                        crev_luma_sum,
                        crev_cnt,
                        open_luma_sum,
                        open_cnt,
                    );
                });
            }
        });
    }

    let mut total_rough = 0.0_f64;
    let mut total_rough_cnt = 0_u64;
    let mut total_crev = 0.0_f64;
    let mut total_crev_cnt = 0_u64;
    let mut total_open = 0.0_f64;
    let mut total_open_cnt = 0_u64;
    for &(rs, rc, cs, cc, os, oc) in &chunk_stats {
        total_rough += rs;
        total_rough_cnt += rc;
        total_crev += cs;
        total_crev_cnt += cc;
        total_open += os;
        total_open_cnt += oc;
    }
    let mean_roughness = if total_rough_cnt > 0 {
        (total_rough / total_rough_cnt as f64).clamp(0.04, 1.0)
    } else {
        0.55
    };
    let crevice_darkness = if total_crev_cnt > 0 && total_open_cnt > 0 {
        let mc = total_crev / total_crev_cnt as f64;
        let mo = (total_open / total_open_cnt as f64).max(0.05);
        (1.0 - mc / mo).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let mut stage_timings_ms = if mask_cache_hit {
        vec![("masks_cached".to_string(), 0.0)]
    } else {
        masks.stage_timings_ms.clone()
    };
    stage_timings_ms.push((
        "compose".to_string(),
        t_compose.elapsed().as_secs_f64() * 1000.0,
    ));

    // Apply contrast (pivoted around the asset's actual covered-texel mean luminance so contrast
    // stretches highlights & shadows symmetrically without shifting mean brightness) and value grade.
    if (con_d - 0.5).abs() > 1e-4 || (val_d - 0.5).abs() > 1e-4 {
        let mut luma_sum = 0.0_f64;
        let mut luma_cnt = 0_u64;
        if (con_d - 0.5).abs() > 1e-4 {
            for idx in 0..n_px {
                if masks.mask_chart_id[idx] >= 0 {
                    let o3 = idx * 3;
                    let r = base_color_rgb[o3] as f64 / 255.0;
                    let g = base_color_rgb[o3 + 1] as f64 / 255.0;
                    let b = base_color_rgb[o3 + 2] as f64 / 255.0;
                    luma_sum += 0.2126 * r + 0.7152 * g + 0.0722 * b;
                    luma_cnt += 1;
                }
            }
        }
        let pivot = if luma_cnt > 0 {
            (luma_sum / luma_cnt as f64).clamp(0.16, 0.80) as f32
        } else {
            0.36
        };
        let gain = 0.25 + 1.50 * con_d;
        for idx in 0..n_px {
            if masks.mask_chart_id[idx] < 0 {
                continue;
            }
            let o3 = idx * 3;
            let mut rgb = [
                base_color_rgb[o3] as f32 / 255.0,
                base_color_rgb[o3 + 1] as f32 / 255.0,
                base_color_rgb[o3 + 2] as f32 / 255.0,
            ];
            if (con_d - 0.5).abs() > 1e-4 {
                let y = (0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]).max(1e-4);
                let new_y = ((y - pivot) * gain + pivot).clamp(0.015, 0.985);
                let sc = new_y / y;
                for c in &mut rgb {
                    *c = (*c * sc).clamp(0.0, 1.0);
                }
            }
            if (val_d - 0.5).abs() > 1e-4 {
                rgb = apply_color_grade_srgb(rgb, 0.5, 0.5, val_d);
            }
            base_color_rgb[o3] = (rgb[0] * 255.0).round() as u8;
            base_color_rgb[o3 + 1] = (rgb[1] * 255.0).round() as u8;
            base_color_rgb[o3 + 2] = (rgb[2] * 255.0).round() as u8;
        }
    }

    // Dilate chart gutters so bilinear/trilinear sampling never bleeds background
    let t_dilate = Instant::now();
    let dilate_iters = (gutter_px as usize).saturating_add(2);
    if has_cutout {
        dilate_alpha_gutters(&mut base_color_alpha, &masks.mask_chart_id, s, dilate_iters);
        dilate_cutout_rgb_under_alpha(
            &mut base_color_rgb,
            &mut orm_rgb,
            &mut normal_rgb,
            &base_color_alpha,
            &masks.mask_chart_id,
            s,
            dilate_iters,
        );
    } else {
        dilate_gutters(
            &mut base_color_rgb,
            &mut orm_rgb,
            &mut normal_rgb,
            &masks.mask_chart_id,
            s,
            dilate_iters,
            // As the legacy bake (slice 12c): normals dilate well past the gutter for mipmaps.
            ((gutter_px as usize) * 4).max(24).max(dilate_iters),
        );
    }
    stage_timings_ms.push((
        "dilate".to_string(),
        t_dilate.elapsed().as_secs_f64() * 1000.0,
    ));

    // Build mipmaps and (optionally) encode glTF images in parallel
    let t_enc = Instant::now();
    let (
        base_color_mips,
        orm_mips,
        normal_mips,
        alpha_mips,
        base_color_jpeg,
        base_color_rgba_png,
        orm_jpeg,
        normal_png,
    ) = std::thread::scope(|scope| {
        let bc_ref = &base_color_rgb;
        let orm_ref = &orm_rgb;
        let nrm_ref = &normal_rgb;
        let alp_ref = &base_color_alpha;

        let h_bc_mip = scope.spawn(move || MipChain::from_srgb_rgb8(atlas_size, atlas_size, bc_ref));
        let h_orm_mip =
            scope.spawn(move || MipChain::from_linear_rgb8(atlas_size, atlas_size, orm_ref, false));
        let h_nrm_mip =
            scope.spawn(move || MipChain::from_linear_rgb8(atlas_size, atlas_size, nrm_ref, true));
        let h_alp_mip = scope.spawn(move || {
            if has_cutout {
                Some(AlphaMipChain::from_u8(atlas_size, atlas_size, alp_ref))
            } else {
                None
            }
        });
        let h_bc_enc = scope.spawn(move || -> Result<(Vec<u8>, Option<Vec<u8>>), String> {
            if !encode_for_gltf {
                return Ok((Vec::new(), None));
            }
            if has_cutout {
                let png = encode_rgba8_png(atlas_size, atlas_size, bc_ref, alp_ref)?;
                Ok((Vec::new(), Some(png)))
            } else {
                let jpg = encode_rgb8_jpeg(atlas_size, atlas_size, bc_ref, 90)?;
                Ok((jpg, None))
            }
        });
        let h_orm_enc = scope.spawn(move || -> Result<Vec<u8>, String> {
            if !encode_for_gltf || look.exports_unlit() {
                return Ok(Vec::new());
            }
            encode_rgb8_jpeg(atlas_size, atlas_size, orm_ref, 90)
        });
        let h_nrm_enc = scope.spawn(move || -> Result<Vec<u8>, String> {
            if !encode_for_gltf || look.exports_unlit() {
                return Ok(Vec::new());
            }
            encode_rgb8_png(atlas_size, atlas_size, &crate::gltf_normals::gltf_normal_rgb(nrm_ref))
        });

        let (bc_jpg, bc_png) = h_bc_enc.join().unwrap().unwrap_or_default();
        let orm_jpg = h_orm_enc.join().unwrap().unwrap_or_default();
        let nrm_png = h_nrm_enc.join().unwrap().unwrap_or_default();
        (
            h_bc_mip.join().unwrap(),
            h_orm_mip.join().unwrap(),
            h_nrm_mip.join().unwrap(),
            h_alp_mip.join().unwrap(),
            bc_jpg,
            bc_png,
            orm_jpg,
            nrm_png,
        )
    });
    stage_timings_ms.push((
        "encode_maps".to_string(),
        t_enc.elapsed().as_secs_f64() * 1000.0,
    ));

    let layout: AtlasLayout = masks.layout.clone();
    let painted = if look.exports_unlit() || look.painted_lit {
        let p_cfg = PaintedConfig::new(
            &look.light_dir,
            look.warmth,
            look.edges,
            look.strokes,
            look.painted_lit,
        )
        .unwrap_or_default();
        Some(PaintedTextureSet {
            size: atlas_size,
            layout: layout.clone(),
            config: p_cfg,
            base_color_rgb: base_color_rgb.clone(),
            base_color_jpeg: base_color_jpeg.clone(),
            base_color_mips: base_color_mips.clone(),
            mask_ao: masks.mask_ao.clone(),
            mask_edge_wear: masks.mask_edge_wear.clone(),
            mask_cavity: masks.mask_cavity.clone(),
            mask_chart_id: masks.mask_chart_id.clone(),
            base_color_alpha: if has_cutout {
                Some(base_color_alpha.clone())
            } else {
                None
            },
            base_color_rgba_png: base_color_rgba_png.clone(),
            alpha_mips: alpha_mips.clone(),
            part_thickness_m: part_thickness_m.clone(),
            bake_misses: masks.bake_misses.clone(),
            stage_timings_ms: stage_timings_ms.clone(),
        })
    } else {
        None
    };

    let pbr = PbrTextureSet {
        size: atlas_size,
        layout,
        base_color_rgb,
        orm_rgb,
        normal_rgb,
        base_color_jpeg,
        orm_jpeg,
        normal_png,
        base_color_mips,
        orm_mips,
        normal_mips,
        mask_ao: masks.mask_ao.clone(),
        mask_edge_wear: masks.mask_edge_wear.clone(),
        mask_cavity: masks.mask_cavity.clone(),
        mask_chart_id: masks.mask_chart_id.clone(),
        base_color_alpha: if has_cutout {
            Some(base_color_alpha)
        } else {
            None
        },
        base_color_rgba_png,
        alpha_mips,
        part_thickness_m,
        bake_misses: masks.bake_misses.clone(),
        stage_timings_ms: stage_timings_ms.clone(),
    };

    let total_ms = t0.elapsed().as_secs_f64() * 1000.0;
    Ok((
        LookTextureSet {
            look: look.clone(),
            pbr,
            painted,
            mean_roughness,
            crevice_darkness,
            mask_cache_hit,
        },
        total_ms,
        stage_timings_ms,
    ))
}

/// Evaluate a smooth continuous N-band cel step function (`bands in [2, 6]`, `softness in [0, 1]`).
#[inline]
fn eval_cel_ramp(lit: f32, bands: f32, softness: f32) -> f32 {
    let steps = (bands.clamp(2.0, 6.0) - 1.0).max(1.0);
    let soft = softness.clamp(0.0, 1.0);
    // Soft cel wraps the light around the form (the dark side lifts into a gentle falloff);
    // hard cel keeps the crisp terminator.
    let wrap = 0.45 * soft;
    let lit_w = (lit + wrap) / (1.0 + wrap);
    let u = ((lit_w - 0.08) / 0.78).clamp(0.0, 1.0);
    let scaled = u * steps;
    let idx = scaled.floor();
    let frac = scaled - idx;
    let hw = (0.015 + soft * 0.475).clamp(0.01, 0.49);
    let stepped = idx + smoothstep_f32(0.5 - hw, 0.5 + hw, frac);
    let hard_ramp = (stepped / steps).clamp(0.0, 1.0);
    // Higher softness feathers band transitions into a soft airbrushed cel falloff
    hard_ramp + (u - hard_ramp) * soft
}

/// Shade a single unified-look surface pixel, returning sRGB `[0, 1]^3`.
#[allow(clippy::too_many_arguments)]
#[inline]
fn shade_look_pixel_srgb(
    base_lin: [f32; 3],
    base_srgb: [f32; 3],
    roughness: f32,
    metalness: f32,
    ao: f32,
    n: [f32; 3],
    v: [f32; 3],
    shadow_vis: f32,
    look: &LookConfig,
    shadow_tint_lin: [f32; 3],
    ibl: &StudioIbl,
) -> [f32; 3] {
    let light_d = look.light as f32;
    let bands_d = look.bands as f32;
    let soft_d = look.band_softness as f32;
    let rim_d = look.rim as f32;
    let s_amt = look.shadow_amount as f32;
    let warmth_d = look.warmth as f32;

    if light_d >= 0.999 && bands_d <= 1e-4 && rim_d <= 1e-4 && s_amt <= 1e-4 {
        return base_srgb;
    }

    // 1. PBR dynamic shading (HDR linear)
    let mut pbr_hdr = shade_pbr_pixel_hdr(base_lin, roughness, metalness, ao, n, v, shadow_vis, ibl);

    let l = normalize3(KEY_LIGHT_DIR);
    let ndotl = dot3(n, l).max(0.0);
    let ndotv = dot3(n, v).max(0.0);
    let lit = ndotl * (0.20 + 0.80 * shadow_vis);

    // Dynamic warmth shift when not fully baked
    if warmth_d > 1e-4 {
        let w_scale = warmth_d * (1.0 - light_d * 0.45);
        let warm_t = (lit * 1.55 - 0.42).clamp(-1.0, 1.0);
        if warm_t >= 0.0 {
            pbr_hdr[0] *= 1.0 + 0.44 * warm_t * w_scale;
            pbr_hdr[1] *= 1.0 + 0.12 * warm_t * w_scale;
            pbr_hdr[2] *= 1.0 - 0.30 * warm_t * w_scale;
        } else {
            let cool_t = -warm_t;
            pbr_hdr[0] *= 1.0 - 0.28 * cool_t * w_scale;
            pbr_hdr[1] *= 1.0 - 0.05 * cool_t * w_scale;
            pbr_hdr[2] *= 1.0 + 0.48 * cool_t * w_scale;
        }
    }

    // Dynamic shadow tinting on PBR side when `shadow_amount > 0`
    if s_amt > 1e-4 {
        let dark_w = (1.0 - lit).clamp(0.0, 1.0).powf(1.35) * s_amt;
        let base_luma =
            (0.2126 * base_lin[0] + 0.7152 * base_lin[1] + 0.0722 * base_lin[2]).clamp(0.0, 1.0);
        let sh_scale = 0.38 + 0.62 * base_luma;
        for c in 0..3 {
            let target = shadow_tint_lin[c] * sh_scale;
            pbr_hdr[c] = pbr_hdr[c] + (target - pbr_hdr[c]) * dark_w * 0.72;
        }
    }

    let pbr_lin = aces_filmic_rgb(pbr_hdr);

    // 2. Cel shading blend when `bands > 0` (strictly exposure-matched to `pbr_lin` so `bands`
    //    and `band_softness` reshape shading transitions without shifting mean brightness)
    let mut dyn_lin = if bands_d > 1e-4 {
        let cel_w = (bands_d / 2.0).clamp(0.0, 1.0);
        let eff_bands = bands_d.max(2.0);
        let ramp = eval_cel_ramp(lit, eff_bands, soft_d);
        let pbr_luma = (0.2126 * pbr_lin[0] + 0.7152 * pbr_lin[1] + 0.0722 * pbr_lin[2]).max(1e-4);
        let u_lit = ((lit - 0.08) / 0.78).clamp(0.0, 1.0);
        let smooth_lit_factor = 0.16 + 1.08 * u_lit;
        let quantized_factor = 0.16 + 1.08 * ramp;
        let step_mul = (quantized_factor / smooth_lit_factor).clamp(0.24, 2.30);
        let mut cel_col = [
            (pbr_lin[0] * step_mul).clamp(0.0, 1.0),
            (pbr_lin[1] * step_mul).clamp(0.0, 1.0),
            (pbr_lin[2] * step_mul).clamp(0.0, 1.0),
        ];
        // Apply shadow tint in the lower cel bands
        if s_amt > 1e-4 {
            let sh_w = (1.0 - ramp) * s_amt * 0.75;
            let sh_scale = (0.35 + 0.65 * pbr_luma).clamp(0.1, 1.0);
            for c in 0..3 {
                let tinted = shadow_tint_lin[c] * sh_scale;
                cel_col[c] = cel_col[c] + (tinted - cel_col[c]) * sh_w;
            }
        }
        // Crisp metallic specular dot in cel mode (softens with `band_softness`)
        if metalness > 0.30 && shadow_vis > 0.35 {
            let h_vec = normalize3([v[0] + l[0], v[1] + l[1], v[2] + l[2]]);
            let ndoth = dot3(n, h_vec).max(0.0);
            let lo_edge = (0.90 - soft_d * 0.24).clamp(0.60, 0.92);
            let spec_t = smoothstep_f32(lo_edge, 0.96, ndoth) * (1.0 - roughness * 0.65);
            for c in 0..3 {
                cel_col[c] = (cel_col[c] + spec_t * 0.55).min(1.0);
            }
        }
        lerp_rgb(pbr_lin, cel_col, cel_w)
    } else {
        pbr_lin
    };

    // 3. Silhouette rim light (available in every look)
    if rim_d > 1e-4 {
        let fresnel = (1.0 - ndotv).clamp(0.0, 1.0).powi(3);
        let rim_mask = smoothstep_f32(0.18, 0.62, fresnel) * (0.35 + 0.65 * lit);
        // Plus a back light opposite the key, which flat faces catch too (as the baked rim).
        let rim_dir = normalize3([-l[0], 0.35, -l[2]]);
        let back = smoothstep_f32(0.15, 0.75, dot3(n, rim_dir)) * 0.45;
        let rim_add = (rim_mask + back).min(1.0) * rim_d * 0.55;
        for c in 0..3 {
            dyn_lin[c] = (dyn_lin[c] + rim_add * (0.94 + 0.06 * (c as f32 * 0.5))).min(1.0);
        }
    }

    // 3b. Painted hard graphic highlights on metal & glossy surfaces (`highlights`)
    let hi_d = look.highlights as f32;
    if hi_d > 1e-4 && shadow_vis > 0.20 {
        let h_vec = normalize3([v[0] + l[0], v[1] + l[1], v[2] + l[2]]);
        let ndoth = dot3(n, h_vec).max(0.0);
        let shiny_w = (metalness * 0.95 + (1.0 - roughness).powi(2) * 0.85).clamp(0.30, 1.0);
        {
            let main_band = smoothstep_f32(0.76, 0.83, ndoth);
            let core_glint = smoothstep_f32(0.92, 0.96, ndoth) * 0.65;
            let hi_add = (main_band * 0.52 + core_glint) * shiny_w * hi_d;
            for c in 0..3 {
                let tint = 0.72 + 0.28 * base_lin[c];
                dyn_lin[c] = (dyn_lin[c] + hi_add * tint).min(1.0);
            }
        }
    }

    let dyn_srgb = [
        linear_to_srgb(dyn_lin[0]),
        linear_to_srgb(dyn_lin[1]),
        linear_to_srgb(dyn_lin[2]),
    ];

    // 4. Cross-fade smoothly from dynamic shading (`light = 0`) to baked unlit colour (`light = 1`)
    lerp_rgb(dyn_srgb, base_srgb, light_d)
}

/// Output of rendering one look view, including foreground & outline masks for `look_measured`.
pub struct LookViewOutput {
    pub image: RenderedImage,
    pub fg_pixels: usize,
    pub outline_pixels: usize,
    pub fg_perimeter_pixels: usize,
    pub mean_saturation: f64,
    pub value_contrast: f64,
}

/// A plain neutral studio corner (a floor and two walls) drawn behind the looks-lab probe.
/// It is part of the backdrop, not the asset: no look dial ever changes it, it gets no outline,
/// and it is not counted in `look_measured`. Objects cast their shadows onto it.
#[derive(Debug, Clone, Copy)]
pub struct ProbeRoom {
    /// The back wall stands at `z = -half` and the side wall at `x = -half`.
    pub half: f64,
    /// The floor reaches to `x, z = far` toward the camera.
    pub far: f64,
    /// Wall height above the floor.
    pub height: f64,
}

impl ProbeRoom {
    /// Nearest hit of a ray with the room: (distance, world point, normal).
    fn hit(&self, ro: Vec3, rd: Vec3) -> Option<(f64, Vec3, [f32; 3])> {
        let mut best: Option<(f64, Vec3, [f32; 3])> = None;
        let mut consider = |t: f64, n: [f32; 3]| {
            if t <= 1e-6 || best.is_some_and(|(bt, _, _)| bt <= t) {
                return;
            }
            let p = ro.add(rd.scale(t));
            let e = 1e-6;
            let inside_xz = |v: f64| v >= -self.half - e && v <= self.far + e;
            let ok = if n[1] > 0.5 {
                inside_xz(p.x) && inside_xz(p.z)
            } else if n[2] > 0.5 {
                inside_xz(p.x) && p.y >= -e && p.y <= self.height
            } else {
                inside_xz(p.z) && p.y >= -e && p.y <= self.height
            };
            if ok {
                best = Some((t, p, n));
            }
        };
        if rd.y.abs() > 1e-9 {
            consider(-ro.y / rd.y, [0.0, 1.0, 0.0]);
        }
        if rd.z.abs() > 1e-9 {
            consider((-self.half - ro.z) / rd.z, [0.0, 0.0, 1.0]);
        }
        if rd.x.abs() > 1e-9 {
            consider((-self.half - ro.x) / rd.x, [1.0, 0.0, 0.0]);
        }
        best
    }

    /// Fixed neutral shading of a room point (display-referred, like the studio backdrop).
    fn shade(&self, p: Vec3, n: [f32; 3], shadow: Option<&ShadowMap>) -> [f32; 3] {
        let base: [f32; 3] = if n[1] > 0.5 {
            [0.760, 0.752, 0.735]
        } else {
            [0.800, 0.795, 0.780]
        };
        let l = normalize3(KEY_LIGHT_DIR);
        let ndl = dot3(n, l).max(0.0);
        let sh = shadow.map_or(1.0, |sm| sm.sample_pcf(p, n));
        // Soft darkening into the corner seams
        let d_back = (p.z + self.half).abs() as f32;
        let d_side = (p.x + self.half).abs() as f32;
        let d_floor = p.y.abs() as f32;
        let seam = if n[1] > 0.5 {
            d_back.min(d_side)
        } else if n[2] > 0.5 {
            d_side.min(d_floor)
        } else {
            d_back.min(d_floor)
        };
        let ao = 1.0 - 0.16 * (-seam / 0.06).exp();
        let k = (0.66 + 0.34 * ndl * (0.35 + 0.65 * sh)) * ao;
        [base[0] * k, base[1] * k, base[2] * k]
    }
}

/// Render a single view of `scene` using the unified look texture set, optional outlines, and look dials.
#[allow(clippy::too_many_arguments)]
pub fn render_look_view_measured(
    scene: &SceneMesh,
    tex_set: &LookTextureSet,
    outlines: &[OutlineMesh],
    frame: SceneFrame,
    cam_kind: PbrCameraKind,
    width: u32,
    height: u32,
    supersample: u32,
    cut_y: Option<f64>,
    x_shifts: &[f64],
    visible_out: Option<&mut [bool]>,
) -> LookViewOutput {
    render_look_view_measured_room(
        scene,
        tex_set,
        outlines,
        frame,
        cam_kind,
        width,
        height,
        supersample,
        cut_y,
        x_shifts,
        visible_out,
        None,
    )
}

/// As [`render_look_view_measured`], optionally drawing a fixed neutral [`ProbeRoom`] backdrop.
#[allow(clippy::too_many_arguments)]
pub fn render_look_view_measured_room(
    scene: &SceneMesh,
    tex_set: &LookTextureSet,
    outlines: &[OutlineMesh],
    frame: SceneFrame,
    cam_kind: PbrCameraKind,
    width: u32,
    height: u32,
    supersample: u32,
    cut_y: Option<f64>,
    x_shifts: &[f64],
    visible_out: Option<&mut [bool]>,
    room: Option<ProbeRoom>,
) -> LookViewOutput {
    let look = &tex_set.look;
    let pbr = &tex_set.pbr;
    let ibl = StudioIbl::global();
    // The floor's cast shadow belongs to the studio, not the look: every look (unlit ones too)
    // gets the same grounded floor, so comparison tiles share one floor.
    let shadow_map = Some(ShadowMap::build(scene, frame, x_shifts));

    let ss = supersample.clamp(1, 2) as usize;
    let rw = (width as usize) * ss;
    let rh = (height as usize) * ss;
    let aspect = (width as f64) / (height as f64);
    let cam = PbrCam::from_kind(frame, cam_kind, aspect);

    let shadow_tint_lin = Color::parse(&look.shadow)
        .map(|c| c.to_linear_rgb())
        .unwrap_or([0.04, 0.07, 0.14]);
    let outline_srgb = Color::parse(&look.outline_color)
        .map(|c| [c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0])
        .unwrap_or([0.114, 0.106, 0.133]);

    let mut fb_rgb = vec![0.0_f32; rw * rh * 3];
    let mut fb_z = vec![f64::INFINITY; rw * rh];
    let mut fb_part = vec![-1_i32; rw * rh];
    let use_glow = scene.has_glow();
    let mut fb_glow = if use_glow {
        vec![[0.0_f32; 3]; rw * rh]
    } else {
        Vec::new()
    };

    // 1. Studio cyclorama background + subtle ground plane with soft contact shadow
    let is_ortho_side = matches!(cam_kind, PbrCameraKind::OrthoFront | PbrCameraKind::OrthoLeft);
    let bounds = scene.bounds;
    let n_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, LOOK_RENDER_MAX_THREADS);
    let rows_per_chunk = (rh + n_threads - 1) / n_threads;

    {
        let sm_ref = shadow_map.as_ref();
        let rgb_chunks: Vec<&mut [f32]> = fb_rgb.chunks_mut(rows_per_chunk * rw * 3).collect();
        let z_chunks: Vec<&mut [f64]> = fb_z.chunks_mut(rows_per_chunk * rw).collect();
        std::thread::scope(|scope| {
            for (ci, (rgb_c, z_c)) in rgb_chunks.into_iter().zip(z_chunks).enumerate() {
                let y0 = ci * rows_per_chunk;
                scope.spawn(move || {
                    let rows = z_c.len() / rw;
                    for dy in 0..rows {
                        let py = y0 + dy;
                        let v_frac = (py as f32) / (rh as f32);
                        let bg_l = 0.80 - 0.08 * v_frac;
                        let bg_col = [bg_l * 0.99, bg_l, bg_l * 1.015];
                        for px in 0..rw {
                            let idx = dy * rw + px;
                            let mut col = bg_col;
                            let room_hit = room.and_then(|rm| {
                                let (ro, rd) = cam.pixel_ray(
                                    px as f64 + 0.5,
                                    py as f64 + 0.5,
                                    rw as f64,
                                    rh as f64,
                                );
                                rm.hit(ro, rd).map(|(_, p, n)| rm.shade(p, n, sm_ref))
                            });
                            if let Some(rc) = room_hit {
                                col = rc;
                            } else if !is_ortho_side {
                                let (ro, rd) = cam.pixel_ray(
                                    px as f64 + 0.5,
                                    py as f64 + 0.5,
                                    rw as f64,
                                    rh as f64,
                                );
                                if rd.y < -1e-6 {
                                    let t = -ro.y / rd.y;
                                    if t > 0.0 {
                                        let gp = ro.add(rd.scale(t));
                                        let dist = gp
                                            .sub(Vec3::new(frame.target.x, 0.0, frame.target.z))
                                            .length();
                                        let fade = (1.0
                                            - smoothstep_f32(
                                                (frame.radius * 1.4) as f32,
                                                (frame.radius * 3.6) as f32,
                                                dist as f32,
                                            ))
                                        .clamp(0.0, 1.0);
                                        if fade > 1e-3 {
                                            let mut floor_col = [0.74_f32, 0.745, 0.755];
                                            if let Some(sm) = sm_ref {
                                                let dx_b = (bounds.min.x - gp.x)
                                                    .max(0.0)
                                                    .max(gp.x - bounds.max.x);
                                                let dz_b = (bounds.min.z - gp.z)
                                                    .max(0.0)
                                                    .max(gp.z - bounds.max.z);
                                                let foot_dist = dx_b.hypot(dz_b) as f32;
                                                let contact_r =
                                                    (frame.radius as f32 * 0.14).clamp(0.04, 0.25);
                                                let contact = 0.82
                                                    + 0.18
                                                        * smoothstep_f32(0.0, contact_r, foot_dist);
                                                let sh = sm.sample_pcf(gp, [0.0, 1.0, 0.0]);
                                                let sh_mul = 0.68 + 0.32 * sh;
                                                let mul = (sh_mul * contact).clamp(0.45, 1.0);
                                                for c in 0..3 {
                                                    floor_col[c] *= mul;
                                                }
                                            }
                                            for c in 0..3 {
                                                col[c] = bg_col[c]
                                                    + (floor_col[c] - bg_col[c]) * fade;
                                            }
                                        }
                                    }
                                }
                            }
                            let p3 = idx * 3;
                            rgb_c[p3] = col[0];
                            rgb_c[p3 + 1] = col[1];
                            rgb_c[p3 + 2] = col[2];
                            z_c[idx] = f64::INFINITY;
                        }
                    }
                });
            }
        });
    }

    // 2. Rasterize surface triangles. Slice 27c: deferred, for speed. Pass A finds each pixel's
    //    winning fragment (depth, cut, alpha test) on one thread; pass B shades each pixel once,
    //    in parallel, from the same barycentrics as before, so the picture is byte-identical
    //    (overdrawn fragments were shaded and thrown away).
    let atlas_sz_f = pbr.size as f32;
    let has_alpha = pbr.alpha_mips.is_some();

    struct SurfRec {
        mi: usize,
        ti: usize,
        world: [Vec3; 3],
        p: [(f64, f64, f64, f64); 3],
        inv_area: f64,
        is_backface: bool,
        lod: f32,
        glow: Option<[f32; 3]>,
        // Slice 38: a piece of the triangle cut at an inside view's near plane.
        piece: Option<crate::near_clip::Piece>,
    }
    let mut recs: Vec<SurfRec> = Vec::new();
    let mut fb_rec = vec![u32::MAX; rw * rh];
    // Slice 38: glass and liquids are set aside and composited after the opaque pass.
    let has_glass = crate::transparent::scene_has_transparent(scene);
    let mut glass: Vec<crate::look_glass::GlassTri> = Vec::new();
    let near_plane = crate::near_clip::plane(cam.is_ortho, cam.eye, cam.forward, cam.near);

    for &dx in x_shifts {
        for (mi, pm) in scene.meshes.iter().enumerate() {
            let part_glow = pm.glow.as_ref().map(|g| {
                let gl = g.color.to_linear_rgb();
                let s = g.strength as f32;
                [gl[0] * s, gl[1] * s, gl[2] * s]
            });
            for (ti, tri) in pm.triangles.iter().enumerate() {
                if let Some(cy) = cut_y {
                    if tri.v[0].y > cy && tri.v[1].y > cy && tri.v[2].y > cy {
                        continue;
                    }
                }
                let world_full = [
                    Vec3::new(tri.v[0].x + dx, tri.v[0].y, tri.v[0].z),
                    Vec3::new(tri.v[1].x + dx, tri.v[1].y, tri.v[1].z),
                    Vec3::new(tri.v[2].x + dx, tri.v[2].y, tri.v[2].z),
                ];
                let mut pieces: [Option<crate::near_clip::Piece>; 2] = [None, None];
                let n_pieces = match near_plane
                    .as_ref()
                    .and_then(|np| crate::near_clip::split(&world_full, np))
                {
                    None => 1,
                    Some(ps) => {
                        for (k, p) in ps.iter().take(2).enumerate() {
                            pieces[k] = Some(*p);
                        }
                        ps.len().min(2)
                    }
                };
                for piece in pieces.into_iter().take(n_pieces) {
                let world = match piece {
                    None => world_full,
                    Some(p) => crate::near_clip::corners(&p, |w| crate::near_clip::mix_v3(&world_full, w)),
                };
                let (Some(p0), Some(p1), Some(p2)) = (
                    cam.project(world[0], rw as f64, rh as f64),
                    cam.project(world[1], rw as f64, rh as f64),
                    cam.project(world[2], rw as f64, rh as f64),
                ) else {
                    continue;
                };
                let area = (p1.0 - p0.0) * (p2.1 - p0.1) - (p2.0 - p0.0) * (p1.1 - p0.1);
                if area.abs() < 1e-6 {
                    continue;
                }
                let is_backface = area > 0.0;
                let is_glass = has_glass && crate::look_glass::tri_is_transparent(scene, mi, ti);
                if is_backface && cut_y.is_none() && (is_glass || !has_alpha) {
                    continue;
                }
                let inv_area = 1.0 / area;

                let min_x = p0.0.min(p1.0).min(p2.0).floor().max(0.0) as usize;
                let max_x = p0.0.max(p1.0).max(p2.0).ceil().min((rw - 1) as f64) as usize;
                let min_y = p0.1.min(p1.1).min(p2.1).floor().max(0.0) as usize;
                let max_y = p0.1.max(p1.1).max(p2.1).ceil().min((rh - 1) as f64) as usize;
                if min_x > max_x || min_y > max_y {
                    continue;
                }

                let auv = pbr.layout.atlas_uvs[mi][ti];

                // Approximate mip LOD from projected screen area vs atlas texel area
                let uv_area = ((auv[1][0] - auv[0][0]) * (auv[2][1] - auv[0][1])
                    - (auv[2][0] - auv[0][0]) * (auv[1][1] - auv[0][1]))
                    .abs() as f32
                    * atlas_sz_f
                    * atlas_sz_f;
                let lod = if uv_area > 0.0 {
                    (0.5 * (uv_area / (area.abs() as f32).max(1.0)).log2()).clamp(0.0, 5.0)
                } else {
                    0.0
                };
                if is_glass {
                    glass.push(crate::look_glass::GlassTri {
                        mi,
                        ti,
                        world,
                        p: [p0, p1, p2],
                        inv_area,
                        is_backface,
                        lod,
                        bbox: [min_x, max_x, min_y, max_y],
                        piece,
                    });
                    continue;
                }

                let tri_glow = part_glow.or_else(|| {
                    pm.triangle_material(ti).and_then(|m| {
                        m.glow.as_ref().map(|g| {
                            let gl = g.color.to_linear_rgb();
                            let s = g.strength as f32;
                            [gl[0] * s, gl[1] * s, gl[2] * s]
                        })
                    })
                });
                let rec_idx = recs.len() as u32;
                let mut used = false;

                for py in min_y..=max_y {
                    let sy = py as f64 + 0.5;
                    for px in min_x..=max_x {
                        let sx = px as f64 + 0.5;
                        let w0 = ((p1.0 - sx) * (p2.1 - sy) - (p2.0 - sx) * (p1.1 - sy)) * inv_area;
                        let w1 = ((p2.0 - sx) * (p0.1 - sy) - (p0.0 - sx) * (p2.1 - sy)) * inv_area;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < -1e-6 || w1 < -1e-6 || w2 < -1e-6 {
                            continue;
                        }
                        let inv_w = w0 * p0.3 + w1 * p1.3 + w2 * p2.3;
                        if inv_w <= 1e-12 {
                            continue;
                        }
                        let b0 = (w0 * p0.3) / inv_w;
                        let b1 = (w1 * p1.3) / inv_w;
                        let b2 = (w2 * p2.3) / inv_w;

                        let cz = b0 * p0.2 + b1 * p1.2 + b2 * p2.2;
                        let idx = py * rw + px;
                        if cz >= fb_z[idx] {
                            continue;
                        }

                        if let Some(cy) = cut_y {
                            let wy = world[0].y * b0 + world[1].y * b1 + world[2].y * b2;
                            if wy > cy {
                                continue;
                            }
                        }

                        if let Some(ref am) = pbr.alpha_mips {
                            let u = auv[0][0] * b0 + auv[1][0] * b1 + auv[2][0] * b2;
                            let v_uv = auv[0][1] * b0 + auv[1][1] * b1 + auv[2][1] * b2;
                            if am.sample_trilinear(u, v_uv, lod) < 0.5 {
                                continue;
                            }
                        }

                        // An overdrawn glowing fragment kept its glow here before; so it does.
                        if let Some(gh) = tri_glow {
                            if use_glow {
                                fb_glow[idx] = gh;
                            }
                        }
                        fb_z[idx] = cz;
                        fb_part[idx] = mi as i32;
                        fb_rec[idx] = rec_idx;
                        used = true;
                    }
                }
                if used {
                    recs.push(SurfRec {
                        mi,
                        ti,
                        world,
                        p: [p0, p1, p2],
                        inv_area,
                        is_backface,
                        lod,
                        glow: tri_glow,
                        piece,
                    });
                }
                }
            }
        }
    }

    // Pass B: shade each covered pixel once, rows in parallel.
    {
        let recs_ref = &recs;
        let fb_rec_ref = &fb_rec;
        let sm_ref = shadow_map.as_ref();
        let cam = &cam;
        let rgb_chunks: Vec<&mut [f32]> = fb_rgb.chunks_mut(rows_per_chunk * rw * 3).collect();
        std::thread::scope(|scope| {
            for (ci, rgb_c) in rgb_chunks.into_iter().enumerate() {
                let y0 = ci * rows_per_chunk;
                scope.spawn(move || {
                    let rows = rgb_c.len() / (rw * 3);
                    for dy in 0..rows {
                        let py = y0 + dy;
                        let sy = py as f64 + 0.5;
                        for px in 0..rw {
                            let idx = py * rw + px;
                            let ri = fb_rec_ref[idx];
                            if ri == u32::MAX {
                                continue;
                            }
                            let r = &recs_ref[ri as usize];
                            let [p0, p1, p2] = r.p;
                            let world = r.world;
                            let sx = px as f64 + 0.5;
                            let w0 = ((p1.0 - sx) * (p2.1 - sy) - (p2.0 - sx) * (p1.1 - sy)) * r.inv_area;
                            let w1 = ((p2.0 - sx) * (p0.1 - sy) - (p0.0 - sx) * (p2.1 - sy)) * r.inv_area;
                            let w2 = 1.0 - w0 - w1;
                            let inv_w = w0 * p0.3 + w1 * p1.3 + w2 * p2.3;
                            let b0 = (w0 * p0.3) / inv_w;
                            let b1 = (w1 * p1.3) / inv_w;
                            let b2 = (w2 * p2.3) / inv_w;
                            let tri = &scene.meshes[r.mi].triangles[r.ti];
                            let auv = pbr.layout.atlas_uvs[r.mi][r.ti];
                            let tangents = pbr.layout.tangents[r.mi][r.ti];
                            let sign = if tangents[0][3] < 0.0 { -1.0_f32 } else { 1.0_f32 };
                            let is_backface = r.is_backface;
                            let lod = r.lod;

                            let wp = Vec3::new(
                                world[0].x * b0 + world[1].x * b1 + world[2].x * b2,
                                world[0].y * b0 + world[1].y * b1 + world[2].y * b2,
                                world[0].z * b0 + world[1].z * b1 + world[2].z * b2,
                            );
                            // A piece cut at the near plane reads the whole triangle's attributes.
                            let (b0, b1, b2) = match r.piece {
                                None => (b0, b1, b2),
                                Some(pc) => {
                                    let c = crate::near_clip::compose(&pc, [b0, b1, b2]);
                                    (c[0], c[1], c[2])
                                }
                            };
                            let u = auv[0][0] * b0 + auv[1][0] * b1 + auv[2][0] * b2;
                            let v_uv = auv[0][1] * b0 + auv[1][1] * b1 + auv[2][1] * b2;

                            let mut col_srgb = if is_backface && cut_y.is_some() {
                                [0.24, 0.22, 0.22]
                            } else {
                                let base_lin = pbr.base_color_mips.sample_trilinear(u, v_uv, lod);
                                let base_srgb = [
                                    linear_to_srgb(base_lin[0]),
                                    linear_to_srgb(base_lin[1]),
                                    linear_to_srgb(base_lin[2]),
                                ];
                                let orm = pbr.orm_mips.sample_trilinear(u, v_uv, lod);
                                let n_ts = pbr.normal_mips.sample_trilinear(u, v_uv, lod);

                                let mut vn = normalize3([
                                    (tri.v_normals[0].x * b0
                                        + tri.v_normals[1].x * b1
                                        + tri.v_normals[2].x * b2) as f32,
                                    (tri.v_normals[0].y * b0
                                        + tri.v_normals[1].y * b1
                                        + tri.v_normals[2].y * b2) as f32,
                                    (tri.v_normals[0].z * b0
                                        + tri.v_normals[1].z * b1
                                        + tri.v_normals[2].z * b2) as f32,
                                ]);
                                if is_backface {
                                    vn = [-vn[0], -vn[1], -vn[2]];
                                }
                                let t_vec = normalize3([
                                    tangents[0][0] * b0 as f32
                                        + tangents[1][0] * b1 as f32
                                        + tangents[2][0] * b2 as f32,
                                    tangents[0][1] * b0 as f32
                                        + tangents[1][1] * b1 as f32
                                        + tangents[2][1] * b2 as f32,
                                    tangents[0][2] * b0 as f32
                                        + tangents[1][2] * b1 as f32
                                        + tangents[2][2] * b2 as f32,
                                ]);
                                let b_vec = [
                                    (vn[1] * t_vec[2] - vn[2] * t_vec[1]) * sign,
                                    (vn[2] * t_vec[0] - vn[0] * t_vec[2]) * sign,
                                    (vn[0] * t_vec[1] - vn[1] * t_vec[0]) * sign,
                                ];
                                let n_world = normalize3([
                                    t_vec[0] * n_ts[0] + b_vec[0] * n_ts[1] + vn[0] * n_ts[2],
                                    t_vec[1] * n_ts[0] + b_vec[1] * n_ts[1] + vn[1] * n_ts[2],
                                    t_vec[2] * n_ts[0] + b_vec[2] * n_ts[1] + vn[2] * n_ts[2],
                                ]);
                                let view_dir = if cam.is_ortho {
                                    [-cam.forward.x as f32, -cam.forward.y as f32, -cam.forward.z as f32]
                                } else {
                                    let vd = cam.eye.sub(wp).normalize();
                                    [vd.x as f32, vd.y as f32, vd.z as f32]
                                };
                                // Cast shadows fade out with the final `light` cross-fade below,
                                // so the light dial has no jump where shading becomes fully baked.
                                let sh_vis = sm_ref.map_or(1.0, |sm| sm.sample_pcf(wp, vn));

                                shade_look_pixel_srgb(
                                    base_lin,
                                    base_srgb,
                                    orm[1],
                                    orm[2],
                                    orm[0],
                                    n_world,
                                    view_dir,
                                    sh_vis,
                                    look,
                                    shadow_tint_lin,
                                    ibl,
                                )
                            };

                            if let Some(gh) = r.glow {
                                if use_glow {
                                    for c in 0..3 {
                                        let lin = srgb_to_linear_f32(col_srgb[c]) + gh[c];
                                        col_srgb[c] = linear_to_srgb(lin.min(1.0));
                                    }
                                }
                            }

                            let p3 = (dy * rw + px) * 3;
                            rgb_c[p3] = col_srgb[0];
                            rgb_c[p3 + 1] = col_srgb[1];
                            rgb_c[p3 + 2] = col_srgb[2];
                        }
                    }
                });
            }
        });
    }

    // 3. Rasterize inverted-hull outlines (back-face culled: flipped winding faces camera only on silhouettes)
    //    When `line_color > 0`, blend each part's outline ink toward a darkened shade of its surface colour.
    // Slice 38: outlines hide behind glass as behind any surface.
    let glass_z = if !glass.is_empty() && !outlines.is_empty() {
        crate::look_glass::nearest_glass_depth(&glass, rw, rh, &fb_z, cut_y)
    } else {
        Vec::new()
    };
    if !outlines.is_empty() {
        let line_color_d = look.line_color as f32;
        for &dx in x_shifts {
            for om in outlines {
                let part_outline_srgb = if line_color_d > 1e-4 {
                    let surf_srgb = scene
                        .meshes
                        .get(om.part_idx)
                        .map(|pm| {
                            if let Some(m) = pm.materials.first() {
                                let lin = m.effective_base_linear();
                                [linear_to_srgb(lin[0]), linear_to_srgb(lin[1]), linear_to_srgb(lin[2])]
                            } else if let Some(c) = pm.colors.first() {
                                [c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0]
                            } else {
                                outline_srgb
                            }
                        })
                        .unwrap_or(outline_srgb);
                    let [h, s_c, v_c] = rgb_to_hsv(surf_srgb);
                    let dark_surf = hsv_to_rgb([
                        h,
                        (s_c * 1.38 + 0.14).clamp(0.0, 0.98),
                        (v_c * 0.56 + 0.08).clamp(0.14, 0.65),
                    ]);
                    lerp_rgb(outline_srgb, dark_surf, line_color_d)
                } else {
                    outline_srgb
                };
                for ot in &om.triangles {
                    if let Some(cy) = cut_y {
                        if ot.v[0].y > cy && ot.v[1].y > cy && ot.v[2].y > cy {
                            continue;
                        }
                    }
                    let world = [
                        Vec3::new(ot.v[0].x + dx, ot.v[0].y, ot.v[0].z),
                        Vec3::new(ot.v[1].x + dx, ot.v[1].y, ot.v[1].z),
                        Vec3::new(ot.v[2].x + dx, ot.v[2].y, ot.v[2].z),
                    ];
                    let (Some(p0), Some(p1), Some(p2)) = (
                        cam.project(world[0], rw as f64, rh as f64),
                        cam.project(world[1], rw as f64, rh as f64),
                        cam.project(world[2], rw as f64, rh as f64),
                    ) else {
                        continue;
                    };
                    // Flipped winding: front-facing triangles have negative screen area
                    let area = (p1.0 - p0.0) * (p2.1 - p0.1) - (p2.0 - p0.0) * (p1.1 - p0.1);
                    if area >= -1e-6 {
                        continue;
                    }
                    let inv_area = 1.0 / area;
                    let min_x = p0.0.min(p1.0).min(p2.0).floor().max(0.0) as usize;
                    let max_x = p0.0.max(p1.0).max(p2.0).ceil().min((rw - 1) as f64) as usize;
                    let min_y = p0.1.min(p1.1).min(p2.1).floor().max(0.0) as usize;
                    let max_y = p0.1.max(p1.1).max(p2.1).ceil().min((rh - 1) as f64) as usize;
                    if min_x > max_x || min_y > max_y {
                        continue;
                    }
                    for py in min_y..=max_y {
                        let sy = py as f64 + 0.5;
                        for px in min_x..=max_x {
                            let sx = px as f64 + 0.5;
                            let w0 =
                                ((p1.0 - sx) * (p2.1 - sy) - (p2.0 - sx) * (p1.1 - sy)) * inv_area;
                            let w1 =
                                ((p2.0 - sx) * (p0.1 - sy) - (p0.0 - sx) * (p2.1 - sy)) * inv_area;
                            let w2 = 1.0 - w0 - w1;
                            if w0 < -1e-6 || w1 < -1e-6 || w2 < -1e-6 {
                                continue;
                            }
                            let inv_w = w0 * p0.3 + w1 * p1.3 + w2 * p2.3;
                            if inv_w <= 1e-12 {
                                continue;
                            }
                            let b0 = (w0 * p0.3) / inv_w;
                            let b1 = (w1 * p1.3) / inv_w;
                            let b2 = (w2 * p2.3) / inv_w;
                            let cz = b0 * p0.2 + b1 * p1.2 + b2 * p2.2;
                            let idx = py * rw + px;
                            if cz >= fb_z[idx] {
                                continue;
                            }
                            if !glass_z.is_empty() && cz >= glass_z[idx] {
                                continue;
                            }
                            fb_z[idx] = cz;
                            fb_part[idx] = OUTLINE_PART_ID;
                            let p3 = idx * 3;
                            fb_rgb[p3] = part_outline_srgb[0];
                            fb_rgb[p3 + 1] = part_outline_srgb[1];
                            fb_rgb[p3 + 2] = part_outline_srgb[2];
                        }
                    }
                }
            }
        }
    }

    crate::look_glass::composite_glass(
        scene,
        pbr,
        look.light as f32,
        &glass,
        &cam,
        rw,
        rh,
        &mut fb_rgb,
        &fb_z,
        &mut fb_part,
        cut_y,
        shadow_map.as_ref(),
        ibl,
    );

    // Optional HDR glow bloom
    if use_glow {
        let mut hdr = vec![[0.0_f32; 3]; rw * rh];
        for i in 0..(rw * rh) {
            hdr[i] = [
                srgb_to_linear_f32(fb_rgb[i * 3]) + fb_glow[i][0],
                srgb_to_linear_f32(fb_rgb[i * 3 + 1]) + fb_glow[i][1],
                srgb_to_linear_f32(fb_rgb[i * 3 + 2]) + fb_glow[i][2],
            ];
        }
        apply_bloom_hdr(&mut hdr, rw, rh, 0.75);
        for i in 0..(rw * rh) {
            fb_rgb[i * 3] = linear_to_srgb(hdr[i][0].clamp(0.0, 1.0));
            fb_rgb[i * 3 + 1] = linear_to_srgb(hdr[i][1].clamp(0.0, 1.0));
            fb_rgb[i * 3 + 2] = linear_to_srgb(hdr[i][2].clamp(0.0, 1.0));
        }
    }

    // Record part visibility
    if let Some(vis) = visible_out {
        for &pid in &fb_part {
            if pid >= 0 && (pid as usize) < vis.len() {
                vis[pid as usize] = true;
            }
        }
    }

    // Downsample to final image + collect look measurements
    let w = width as usize;
    let h = height as usize;
    let mut out_rgb = vec![0_u8; w * h * 3];
    let inv_ss2 = 1.0 / ((ss * ss) as f32);

    let mut fg_mask = vec![false; w * h];
    let mut out_mask = vec![false; w * h];
    let mut sat_sum = 0.0_f64;
    let mut vals: Vec<f32> = Vec::with_capacity(w * h / 4);
    let mut fg_pixels = 0_usize;
    let mut outline_pixels = 0_usize;

    for y in 0..h {
        for x in 0..w {
            let mut r = 0.0_f32;
            let mut g = 0.0_f32;
            let mut b = 0.0_f32;
            let mut any_surf = false;
            let mut any_out = false;
            for sy in 0..ss {
                for sx in 0..ss {
                    let sidx = (y * ss + sy) * rw + (x * ss + sx);
                    let pid = fb_part[sidx];
                    if pid >= 0 {
                        any_surf = true;
                    } else if pid == OUTLINE_PART_ID {
                        any_out = true;
                    }
                    r += fb_rgb[sidx * 3];
                    g += fb_rgb[sidx * 3 + 1];
                    b += fb_rgb[sidx * 3 + 2];
                }
            }
            r *= inv_ss2;
            g *= inv_ss2;
            b *= inv_ss2;
            let pidx = y * w + x;
            out_rgb[pidx * 3] = (r.clamp(0.0, 1.0) * 255.0).round() as u8;
            out_rgb[pidx * 3 + 1] = (g.clamp(0.0, 1.0) * 255.0).round() as u8;
            out_rgb[pidx * 3 + 2] = (b.clamp(0.0, 1.0) * 255.0).round() as u8;

            if any_surf {
                fg_mask[pidx] = true;
                fg_pixels += 1;
                let [_h, sv, vv] = rgb_to_hsv([r, g, b]);
                sat_sum += sv as f64;
                vals.push(vv);
            } else if any_out {
                out_mask[pidx] = true;
                outline_pixels += 1;
            }
        }
    }

    // Count silhouette boundary pixels to measure outline stroke width in pixels
    let mut fg_perimeter_pixels = 0_usize;
    for y in 1..(h.saturating_sub(1)) {
        for x in 1..(w.saturating_sub(1)) {
            let pidx = y * w + x;
            if fg_mask[pidx] {
                let adj_non_fg = !fg_mask[pidx - 1]
                    || !fg_mask[pidx + 1]
                    || !fg_mask[pidx - w]
                    || !fg_mask[pidx + w];
                if adj_non_fg {
                    fg_perimeter_pixels += 1;
                }
            }
        }
    }

    let mean_saturation = if fg_pixels > 0 {
        sat_sum / fg_pixels as f64
    } else {
        0.0
    };
    let value_contrast = if vals.len() >= 10 {
        vals.sort_by(|a, b| a.total_cmp(b));
        let p05 = vals[(vals.len() * 5) / 100] as f64;
        let p95 = vals[((vals.len() * 95) / 100).min(vals.len() - 1)] as f64;
        (p95 - p05).clamp(0.0, 1.0)
    } else {
        0.0
    };

    LookViewOutput {
        image: RenderedImage {
            width,
            height,
            rgb: out_rgb,
        },
        fg_pixels,
        outline_pixels,
        fg_perimeter_pixels,
        mean_saturation,
        value_contrast,
    }
}

/// Compute `LookMeasured` from a 512x512 front-left `LookViewOutput` and `LookTextureSet`.
pub fn compute_look_measured_from_view(
    view: &LookViewOutput,
    tex_set: &LookTextureSet,
    scene: &SceneMesh,
) -> LookMeasured {
    let scale_to_512 = 512.0 / (view.image.width.max(1) as f64);
    let outline_width_px = if view.outline_pixels > 0 && view.fg_perimeter_pixels > 0 {
        ((view.outline_pixels as f64) / (view.fg_perimeter_pixels as f64) * scale_to_512)
            .clamp(0.0, 64.0)
    } else if tex_set.look.has_outline() {
        let r = scene_bounding_radius(scene);
        let tcfg = tex_set.look.to_toon_config(r);
        let frame = SceneFrame::from_scene(scene, 30.0, 1.12);
        let px_per_m = 512.0 / (2.0 * frame.ortho_half_extent.max(1e-4));
        (tcfg.outline * px_per_m).clamp(0.0, 64.0)
    } else {
        0.0
    };
    let gloss = (1.0 - tex_set.mean_roughness).clamp(0.0, 1.0);
    LookMeasured {
        mean_saturation: round4(view.mean_saturation),
        value_contrast: round4(view.value_contrast),
        outline_width_px: round4(outline_width_px),
        crevice_darkness: round4(tex_set.crevice_darkness),
        gloss: round4(gloss),
    }
}

/// Measure `LookMeasured` directly from any rendered RGB image (used for legacy presets too).
pub fn measure_look_from_rendered_image(
    img: &RenderedImage,
    scene: &SceneMesh,
    look: &LookConfig,
    outline_m: f64,
) -> LookMeasured {
    let w = img.width as usize;
    let h = img.height as usize;
    if w < 4 || h < 4 || img.rgb.len() < w * h * 3 {
        return LookMeasured {
            mean_saturation: 0.0,
            value_contrast: 0.0,
            outline_width_px: 0.0,
            crevice_darkness: 0.0,
            gloss: 0.0,
        };
    }
    // Estimate background row colour from left/right edge pixels on each row
    let mut sat_sum = 0.0_f64;
    let mut vals: Vec<f32> = Vec::with_capacity(w * h / 4);
    let mut fg_cnt = 0_usize;

    for y in 0..h {
        let l_idx = (y * w + 1) * 3;
        let r_idx = (y * w + (w - 2)) * 3;
        let bg = [
            0.5 * (img.rgb[l_idx] as f32 + img.rgb[r_idx] as f32),
            0.5 * (img.rgb[l_idx + 1] as f32 + img.rgb[r_idx + 1] as f32),
            0.5 * (img.rgb[l_idx + 2] as f32 + img.rgb[r_idx + 2] as f32),
        ];
        // Skip top label strip (24 px)
        if y < 26 {
            continue;
        }
        for x in 2..(w - 2) {
            let p = (y * w + x) * 3;
            let dr = (img.rgb[p] as f32 - bg[0]).abs();
            let dg = (img.rgb[p + 1] as f32 - bg[1]).abs();
            let db = (img.rgb[p + 2] as f32 - bg[2]).abs();
            if dr + dg + db > 24.0 {
                let rgb = [
                    img.rgb[p] as f32 / 255.0,
                    img.rgb[p + 1] as f32 / 255.0,
                    img.rgb[p + 2] as f32 / 255.0,
                ];
                let [_hh, ss, vv] = rgb_to_hsv(rgb);
                sat_sum += ss as f64;
                vals.push(vv);
                fg_cnt += 1;
            }
        }
    }

    let mean_saturation = if fg_cnt > 0 {
        sat_sum / fg_cnt as f64
    } else {
        0.0
    };
    let (value_contrast, crevice_darkness) = if vals.len() >= 10 {
        vals.sort_by(|a, b| a.total_cmp(b));
        let p05 = vals[(vals.len() * 5) / 100] as f64;
        let p50 = vals[vals.len() / 2] as f64;
        let p95 = vals[((vals.len() * 95) / 100).min(vals.len() - 1)] as f64;
        let vc = (p95 - p05).clamp(0.0, 1.0);
        let cd = if p50 > 0.05 {
            ((p50 - p05) / p50).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (vc, cd)
    } else {
        (0.0, 0.0)
    };

    let outline_width_px = if outline_m > 0.0 {
        let frame = SceneFrame::from_scene(scene, 30.0, 1.12);
        let px_per_m = 512.0 / (2.0 * frame.ortho_half_extent.max(1e-4));
        (outline_m * px_per_m).clamp(0.0, 64.0)
    } else {
        0.0
    };

    // Estimate average gloss from scene materials shifted by gloss dial
    let mut r_sum = 0.0_f64;
    let mut r_cnt = 0_usize;
    for pm in &scene.meshes {
        if pm.materials.is_empty() {
            r_sum += shift_roughness_by_gloss(0.68, look.gloss as f32) as f64;
            r_cnt += 1;
        } else {
            for m in &pm.materials {
                let base_r = if m.is_metallic_effective() {
                    0.34
                } else if m.base == BaseMaterial::GlazedCeramic {
                    0.16
                } else {
                    0.68
                };
                r_sum += shift_roughness_by_gloss(base_r, look.gloss as f32) as f64;
                r_cnt += 1;
            }
        }
    }
    let mean_rough = if r_cnt > 0 {
        r_sum / r_cnt as f64
    } else {
        0.65
    };
    let gloss = (1.0 - mean_rough).clamp(0.0, 1.0);

    LookMeasured {
        mean_saturation: round4(mean_saturation),
        value_contrast: round4(value_contrast),
        outline_width_px: round4(outline_width_px),
        crevice_darkness: round4(crevice_darkness),
        gloss: round4(gloss),
    }
}

pub fn scene_bounding_radius(scene: &SceneMesh) -> f64 {
    let target = scene.bounds.center();
    let mut r2 = 0.0_f64;
    for pm in &scene.meshes {
        for tri in &pm.triangles {
            for v in &tri.v {
                let d = v.sub(target).length_sq();
                if d > r2 {
                    r2 = d;
                }
            }
        }
    }
    let r = r2.sqrt();
    if r.is_finite() && r > 1e-4 {
        r
    } else {
        0.5
    }
}

/// Slice 27c: `look_measured` from a small front-left view of the look, for builds whose
/// requested picture is not a look view (`--render none`, parts, maps, atlas, uv, pbr tiles).
pub fn measure_look_small(
    scene: &SceneMesh,
    tex_set: &LookTextureSet,
    outlines: &[OutlineMesh],
    frame: SceneFrame,
    cam: PbrCameraKind,
) -> LookMeasured {
    let out = render_look_view_measured(scene, tex_set, outlines, frame, cam, 256, 256, 2, None, &[0.0], None);
    compute_look_measured_from_view(&out, tex_set, scene)
}

/// Render all requested views/tiles for the unified look pipeline.
#[allow(clippy::too_many_arguments)]
pub fn render_look_mode(
    scene: &SceneMesh,
    moved_scene: Option<&SceneMesh>,
    far_scene: Option<&SceneMesh>,
    far_metrics: Option<FarMetrics>,
    tex_set: &LookTextureSet,
    outlines: &[OutlineMesh],
    mode: RenderMode,
    beside: Option<&BesideConfig>,
) -> Result<(SheetRenderOutput, LookMeasured), String> {
    let (mut out, measured) =
        render_look_mode_drawn(scene, moved_scene, far_scene, far_metrics, tex_set, outlines, mode, beside)?;
    // Slice 27c: a part counts as visible when the five geometry views see it, as in the flat
    // renderer (a single tile, a focus view or a small bolt on a 512 px tile no longer hide it).
    if let Some(vis) = out.visible_parts.as_mut() {
        let t = Instant::now();
        for (d, s) in vis.iter_mut().zip(crate::render::geometry_visibility(scene, moved_scene)) {
            *d |= s;
        }
        out.tile_timings_ms.push(("id_pass".to_string(), t.elapsed().as_secs_f64() * 1000.0));
    }
    Ok((out, measured))
}

#[allow(clippy::too_many_arguments)]
fn render_look_mode_drawn(
    scene: &SceneMesh,
    moved_scene: Option<&SceneMesh>,
    far_scene: Option<&SceneMesh>,
    far_metrics: Option<FarMetrics>,
    tex_set: &LookTextureSet,
    outlines: &[OutlineMesh],
    mode: RenderMode,
    beside: Option<&BesideConfig>,
) -> Result<(SheetRenderOutput, LookMeasured), String> {
    let frame = SceneFrame::from_scenes(scene, moved_scene, 30.0, 1.12);
    let mut tile_timings_ms: Vec<(String, f64)> = Vec::new();
    let mut vis = vec![false; scene.meshes.len()];

    let cam_fl = PbrCameraKind::Perspective {
        azimuth_deg: 35.0,
        elevation_deg: 30.0,
    };
    let cam_br = PbrCameraKind::Perspective {
        azimuth_deg: -145.0,
        elevation_deg: 30.0,
    };

    match mode {
        // Slice 27c: a film-only render draws its filmstrips and nothing else, as the style
        // pipelines do (it drew the whole sheet and view before).
        RenderMode::None | RenderMode::Film(_) | RenderMode::Films(_) | RenderMode::Clips => {
            // Slice 27c: measure what the look draws, from a small front-left view, so a build
            // without pictures still reports saturation and contrast (they read 0 before).
            let measured = measure_look_small(scene, tex_set, outlines, frame, cam_fl);
            Ok((
                SheetRenderOutput {
                    view: None,
                    sheet: None,
                    visible_parts: None,
                    tile_timings_ms,
                },
                measured,
            ))
        }
        RenderMode::View => {
            let t = Instant::now();
            let out = render_look_view_measured(
                scene,
                tex_set,
                outlines,
                frame,
                cam_fl,
                768,
                768,
                2,
                None,
                &[0.0],
                Some(&mut vis),
            );
            tile_timings_ms.push(("view".to_string(), t.elapsed().as_secs_f64() * 1000.0));
            let measured = compute_look_measured_from_view(&out, tex_set, scene);
            // `beside`: the view on the left, the fitted reference on the right (as before).
            let view_img = match beside {
                Some(b) => {
                    let mut ref_tile = b.fit_to_tile(768, 768);
                    crate::render::draw_tile_label_scaled(&mut ref_tile.rgb, 768, 768, 0, 0, "reference", 2);
                    crate::render::compose_side_by_side(&out.image, &ref_tile)
                }
                None => out.image,
            };
            Ok((
                SheetRenderOutput {
                    view: Some(view_img),
                    sheet: None,
                    visible_parts: Some(vis),
                    tile_timings_ms,
                },
                measured,
            ))
        }
        RenderMode::Tile(kind) => {
            let t = Instant::now();
            let tile_sz = 1024;
            let (mut img, measured) = match kind {
                TileKind::Parts => {
                    // The parts tile draws its own label (slice 27c: it was drawn twice).
                    let (pimg, _lbl) = render_parts_tile(scene, frame, tile_sz, tile_sz, 2);
                    let m = measure_look_small(scene, tex_set, outlines, frame, cam_fl);
                    (pimg, m)
                }
                TileKind::Maps => {
                    let mimg = render_maps_tile(&tex_set.pbr, tile_sz, tile_sz);
                    let m = measure_look_small(scene, tex_set, outlines, frame, cam_fl);
                    (mimg, m)
                }
                TileKind::Atlas => {
                    let aimg = crate::painted::render_atlas_outline_tile(
                        scene,
                        &tex_set.pbr.layout,
                        &tex_set.pbr.base_color_rgb,
                        &tex_set.pbr.mask_chart_id,
                        tex_set.pbr.size,
                        tile_sz,
                        tile_sz,
                    );
                    let m = measure_look_small(scene, tex_set, outlines, frame, cam_fl);
                    (aimg, m)
                }
                TileKind::PbrFrontLeft
                | TileKind::PbrFront
                | TileKind::PbrLeft
                | TileKind::PbrBackRight
                | TileKind::PbrTop => {
                    let ck = match kind {
                        TileKind::PbrFront => PbrCameraKind::OrthoFront,
                        TileKind::PbrLeft => PbrCameraKind::OrthoLeft,
                        TileKind::PbrBackRight => cam_br,
                        TileKind::PbrTop => PbrCameraKind::OrthoTop,
                        _ => cam_fl,
                    };
                    let pimg = render_pbr_split_view(
                        scene,
                        &tex_set.pbr,
                        frame,
                        ck,
                        tile_sz,
                        tile_sz,
                        kind.label(),
                    );
                    let m = measure_look_small(scene, tex_set, outlines, frame, cam_fl);
                    (pimg, m)
                }
                TileKind::UvFrontLeft
                | TileKind::UvFront
                | TileKind::UvLeft
                | TileKind::UvBackRight
                | TileKind::UvTop => {
                    let sr = SoftwareRenderer;
                    let res = sr.render_mode_with_far_atlas_and_beside(
                        scene,
                        moved_scene,
                        far_scene,
                        far_metrics,
                        None,
                        RenderMode::Tile(kind),
                        None,
                    )?;
                    let uimg = res.view.unwrap();
                    let m = measure_look_small(scene, tex_set, outlines, frame, cam_fl);
                    (uimg, m)
                }
                TileKind::Tiled => {
                    let tile_len = scene.tile.ok_or_else(|| {
                        "render: tiled view requested, but asset does not declare tile=".to_string()
                    })?;
                    let tiled_sc = build_tiled_scene(scene, scene, tile_len);
                    let tf = SceneFrame::from_scene(&tiled_sc, 30.0, 1.12);
                    let out = render_look_view_measured(
                        scene,
                        tex_set,
                        outlines,
                        tf,
                        cam_fl,
                        tile_sz,
                        tile_sz,
                        2,
                        None,
                        &[-tile_len, 0.0, tile_len],
                        Some(&mut vis),
                    );
                    let m = compute_look_measured_from_view(&out, tex_set, scene);
                    (out.image, m)
                }
                _ => {
                    let (target_scene, target_outlines, ck, cut_y) = match kind {
                        TileKind::Front => (scene, outlines, PbrCameraKind::OrthoFront, None),
                        TileKind::Left => (scene, outlines, PbrCameraKind::OrthoLeft, None),
                        TileKind::BackRight => (scene, outlines, cam_br, None),
                        TileKind::Top => (scene, outlines, PbrCameraKind::OrthoTop, None),
                        TileKind::MovedFrontLeft => {
                            let ms = moved_scene.ok_or_else(|| {
                                "render: moved view requested, but asset has no joints".to_string()
                            })?;
                            (ms, &[][..], cam_fl, None)
                        }
                        TileKind::MovedLeft => {
                            let ms = moved_scene.ok_or_else(|| {
                                "render: moved view requested, but asset has no joints".to_string()
                            })?;
                            (ms, &[][..], PbrCameraKind::OrthoLeft, None)
                        }
                        TileKind::CutFrontLeft => {
                            let cy = scene.cutaway.ok_or_else(|| {
                                "render: cut view requested, but asset does not declare cutaway="
                                    .to_string()
                            })?;
                            (scene, outlines, cam_fl, Some(cy))
                        }
                        TileKind::CutTop => {
                            let cy = scene.cutaway.ok_or_else(|| {
                                "render: cut view requested, but asset does not declare cutaway="
                                    .to_string()
                            })?;
                            (scene, outlines, PbrCameraKind::OrthoTop, Some(cy))
                        }
                        _ => (scene, outlines, cam_fl, None),
                    };
                    let out = render_look_view_measured(
                        target_scene,
                        tex_set,
                        target_outlines,
                        frame,
                        ck,
                        tile_sz,
                        tile_sz,
                        2,
                        cut_y,
                        &[0.0],
                        Some(&mut vis),
                    );
                    let m = compute_look_measured_from_view(&out, tex_set, scene);
                    (out.image, m)
                }
            };
            if kind != TileKind::Parts {
                draw_badge_label(&mut img.rgb, img.width as usize, img.height as usize, 8, 8, kind.label());
            }
            if let Some(b) = beside {
                img = b.prepend_beside(&img);
            }
            tile_timings_ms.push((
                kind.label().to_string(),
                t.elapsed().as_secs_f64() * 1000.0,
            ));
            Ok((
                SheetRenderOutput {
                    view: Some(img),
                    sheet: None,
                    visible_parts: Some(vis),
                    tile_timings_ms,
                },
                measured,
            ))
        }
        RenderMode::Focus(part_name) => {
            // Slice 9b's focus view in the dial pipeline: one part or group close up.
            let t0 = Instant::now();
            let fv = crate::focus_view::resolve_focus_view(scene, &part_name)?;
            let out = fv.with(|| {
                render_look_view_measured(
                    scene,
                    tex_set,
                    outlines,
                    fv.frame,
                    cam_fl,
                    1024,
                    1024,
                    2,
                    None,
                    &[0.0],
                    Some(&mut vis),
                )
            });
            let measured = compute_look_measured_from_view(&out, tex_set, scene);
            let img = fv.finish(out.image, beside);
            tile_timings_ms.push((format!("focus: {part_name}"), t0.elapsed().as_secs_f64() * 1000.0));
            Ok((
                SheetRenderOutput {
                    view: Some(img),
                    sheet: None,
                    visible_parts: Some(vis),
                    tile_timings_ms,
                },
                measured,
            ))
        }
        RenderMode::Sheet => {
            const TILE: u32 = 512;
            // Render primary 768x768 view + 512x512 sheet tiles
            let t_fl = Instant::now();
            let fl_view = render_look_view_measured(
                scene,
                tex_set,
                outlines,
                frame,
                cam_fl,
                768,
                768,
                2,
                None,
                &[0.0],
                Some(&mut vis),
            );
            let measured = compute_look_measured_from_view(&fl_view, tex_set, scene);
            tile_timings_ms.push(("view".to_string(), t_fl.elapsed().as_secs_f64() * 1000.0));

            // Sheet tiles, each timed under its label (as on the old sheet).
            // Columns: 3 base, then moved, cutaway, far, tiled, cloth pattern, beside reference.
            struct LookTileJob<'a> {
                label: &'static str,
                col: usize,
                row: usize,
                scene: &'a SceneMesh,
                outlines: &'a [OutlineMesh],
                cam: PbrCameraKind,
                cut_y: Option<f64>,
            }
            let m_outlines: Vec<OutlineMesh> = match moved_scene {
                Some(ms) if tex_set.look.has_outline() => {
                    let r = scene_bounding_radius(ms);
                    build_outline_scene(ms, &tex_set.look.to_toon_config(r))
                }
                _ => Vec::new(),
            };
            let mut jobs: Vec<LookTileJob<'_>> = Vec::new();
            jobs.push(LookTileJob { label: "front left", col: 0, row: 0, scene, outlines, cam: cam_fl, cut_y: None });
            jobs.push(LookTileJob { label: "front", col: 1, row: 0, scene, outlines, cam: PbrCameraKind::OrthoFront, cut_y: None });
            jobs.push(LookTileJob { label: "left", col: 2, row: 0, scene, outlines, cam: PbrCameraKind::OrthoLeft, cut_y: None });
            jobs.push(LookTileJob { label: "back right", col: 0, row: 1, scene, outlines, cam: cam_br, cut_y: None });
            jobs.push(LookTileJob { label: "top", col: 1, row: 1, scene, outlines, cam: PbrCameraKind::OrthoTop, cut_y: None });
            let mut next_col = 3_usize;
            if let Some(ms) = moved_scene {
                jobs.push(LookTileJob { label: "moved: front left", col: next_col, row: 0, scene: ms, outlines: &m_outlines, cam: cam_fl, cut_y: None });
                jobs.push(LookTileJob { label: "moved: left", col: next_col, row: 1, scene: ms, outlines: &m_outlines, cam: PbrCameraKind::OrthoLeft, cut_y: None });
                next_col += 1;
            }
            if let Some(cy) = scene.cutaway {
                jobs.push(LookTileJob { label: "cut: front left", col: next_col, row: 0, scene, outlines, cam: cam_fl, cut_y: Some(cy) });
                jobs.push(LookTileJob { label: "cut: top", col: next_col, row: 1, scene, outlines, cam: PbrCameraKind::OrthoTop, cut_y: Some(cy) });
                next_col += 1;
            }
            let mut take_col = |present: bool| -> Option<usize> {
                if present {
                    next_col += 1;
                    Some(next_col - 1)
                } else {
                    None
                }
            };
            let far_col = take_col(far_scene.is_some() && far_metrics.is_some());
            let tiled_col = take_col(scene.tile.is_some());
            // Slice 27c: a look that bakes an atlas keeps the old painted and PBR sheets' maps and
            // atlas column (the sheet kept all its columns before one pipeline drew every look).
            let maps_col = take_col(
                crate::look_export::look_export(&tex_set.look) == crate::look_export::LookExport::Atlas,
            );
            let pattern_col = take_col(crate::cloth::scene_has_cloth_pattern(scene));
            let beside_col = take_col(beside.is_some());
            let cols = next_col;
            let n_parts = scene.meshes.len();

            type TileOut = (&'static str, usize, usize, RenderedImage, Vec<bool>, f64);
            let (tile_results, (t_parts, parts_ms), far_res, tiled_res): (
                Vec<TileOut>,
                (RenderedImage, f64),
                Option<(RenderedImage, RenderedImage, f64)>,
                Option<(RenderedImage, RenderedImage, f64)>,
            ) = {
                // Tiles render one after another: each tile's renderer already uses every core,
                // and nesting tile threads over it can exhaust the process's thread limit.
                let tiles: Vec<TileOut> = jobs
                    .iter()
                    .map(|jb| {
                        let t0 = Instant::now();
                        let mut local_vis = vec![false; n_parts];
                        let mut img = render_look_view_measured(
                            jb.scene,
                            tex_set,
                            jb.outlines,
                            frame,
                            jb.cam,
                            TILE,
                            TILE,
                            2,
                            jb.cut_y,
                            &[0.0],
                            Some(&mut local_vis),
                        )
                        .image;
                        draw_badge_label(&mut img.rgb, TILE as usize, TILE as usize, 8, 8, jb.label);
                        (jb.label, jb.col, jb.row, img, local_vis, t0.elapsed().as_secs_f64() * 1000.0)
                    })
                    .collect();
                let parts = {
                    let t0 = Instant::now();
                    let (img, _lbl) = render_parts_tile(scene, frame, TILE, TILE, 2);
                    (img, t0.elapsed().as_secs_f64() * 1000.0)
                };
                let far = match (far_scene, far_metrics) {
                    (Some(fs), Some(fm)) => {
                        let t0 = Instant::now();
                        let (a, b) = render_far_column_tiles(scene, fs, None, fm, TILE);
                        Some((a, b, t0.elapsed().as_secs_f64() * 1000.0))
                    }
                    _ => None,
                };
                let tiled = scene.tile.map(|tile_len| {
                    let t0 = Instant::now();
                    let tiled_sc = build_tiled_scene(scene, scene, tile_len);
                    let tf = SceneFrame::from_scene(&tiled_sc, 30.0, 1.12);
                    let shifts = [-tile_len, 0.0, tile_len];
                    let mut a = render_look_view_measured(
                        scene, tex_set, outlines, tf, cam_fl, TILE, TILE, 2, None, &shifts, None,
                    )
                    .image;
                    draw_badge_label(&mut a.rgb, TILE as usize, TILE as usize, 8, 8, "tiled");
                    let mut b = render_look_view_measured(
                        scene,
                        tex_set,
                        outlines,
                        tf,
                        PbrCameraKind::OrthoFront,
                        TILE,
                        TILE,
                        2,
                        None,
                        &shifts,
                        None,
                    )
                    .image;
                    draw_badge_label(&mut b.rgb, TILE as usize, TILE as usize, 8, 8, "tiled: front");
                    (a, b, t0.elapsed().as_secs_f64() * 1000.0)
                });
                (tiles, parts, far, tiled)
            };

            let sw = (cols as u32) * TILE;
            let sh = 2 * TILE;
            let (swu, shu, ts) = (sw as usize, sh as usize, TILE as usize);
            let mut sheet_rgb = vec![226_u8; swu * shu * 3];
            for (label, col, row, img, local_vis, ms) in &tile_results {
                blit_image(&mut sheet_rgb, swu, shu, col * ts, row * ts, img);
                for (dst, &src) in vis.iter_mut().zip(local_vis.iter()) {
                    *dst |= src;
                }
                tile_timings_ms.push(((*label).to_string(), *ms));
            }
            blit_image(&mut sheet_rgb, swu, shu, 2 * ts, ts, &t_parts);
            tile_timings_ms.push(("parts".to_string(), parts_ms));
            if let (Some(col), Some((a, b, ms))) = (far_col, far_res.as_ref()) {
                blit_image(&mut sheet_rgb, swu, shu, col * ts, 0, a);
                blit_image(&mut sheet_rgb, swu, shu, col * ts, ts, b);
                tile_timings_ms.push(("far".to_string(), *ms));
            }
            if let (Some(col), Some((a, b, ms))) = (tiled_col, tiled_res.as_ref()) {
                blit_image(&mut sheet_rgb, swu, shu, col * ts, 0, a);
                blit_image(&mut sheet_rgb, swu, shu, col * ts, ts, b);
                tile_timings_ms.push(("tiled".to_string(), *ms));
            }
            if let Some(col) = maps_col {
                let t0 = Instant::now();
                // Both tiles draw their own labels (no badge over them).
                let a = render_maps_tile(&tex_set.pbr, TILE, TILE);
                tile_timings_ms.push(("maps".to_string(), t0.elapsed().as_secs_f64() * 1000.0));
                let t1 = Instant::now();
                let b = crate::painted::render_atlas_outline_tile(
                    scene,
                    &tex_set.pbr.layout,
                    &tex_set.pbr.base_color_rgb,
                    &tex_set.pbr.mask_chart_id,
                    tex_set.pbr.size,
                    TILE,
                    TILE,
                );
                tile_timings_ms.push(("atlas".to_string(), t1.elapsed().as_secs_f64() * 1000.0));
                blit_image(&mut sheet_rgb, swu, shu, col * ts, 0, &a);
                blit_image(&mut sheet_rgb, swu, shu, col * ts, ts, &b);
            }
            if let Some(col) = pattern_col {
                let t0 = Instant::now();
                let (a, b) = crate::cloth::render_pattern_column_tiles(scene, TILE);
                blit_image(&mut sheet_rgb, swu, shu, col * ts, 0, &a);
                blit_image(&mut sheet_rgb, swu, shu, col * ts, ts, &b);
                tile_timings_ms.push(("pattern".to_string(), t0.elapsed().as_secs_f64() * 1000.0));
            }
            if let (Some(b), Some(col)) = (beside, beside_col) {
                let chosen: Option<&RenderedImage> = if b.view == TileKind::Parts {
                    Some(&t_parts)
                } else if b.view == TileKind::Far {
                    far_res.as_ref().map(|r| &r.0)
                } else if b.view == TileKind::Tiled {
                    tiled_res.as_ref().map(|r| &r.0)
                } else {
                    tile_results.iter().find(|r| r.0 == b.view.label()).map(|r| &r.3)
                };
                if let Some(img) = chosen {
                    blit_image(&mut sheet_rgb, swu, shu, col * ts, 0, img);
                }
                let mut ref_tile = b.fit_to_tile(TILE, TILE);
                draw_badge_label(&mut ref_tile.rgb, ts, ts, 8, 8, "reference");
                blit_image(&mut sheet_rgb, swu, shu, col * ts, ts, &ref_tile);
            }
            // Tile divider lines, as on the old sheet.
            let divider = [176_u8, 182, 190];
            for c in 1..cols {
                let dx = ts * c;
                for y in 0..shu {
                    let i = (y * swu + dx) * 3;
                    sheet_rgb[i..i + 3].copy_from_slice(&divider);
                }
            }
            for x in 0..swu {
                let i = (ts * swu + x) * 3;
                sheet_rgb[i..i + 3].copy_from_slice(&divider);
            }
            let sheet_img = RenderedImage {
                width: sw,
                height: sh,
                rgb: sheet_rgb,
            };

            Ok((
                SheetRenderOutput {
                    view: Some(fl_view.image),
                    sheet: Some(sheet_img),
                    visible_parts: Some(vis),
                    tile_timings_ms,
                },
                measured,
            ))
        }
        RenderMode::Dial(_) | RenderMode::Looks => Err(
            "internal: RenderMode::Dial / RenderMode::Looks must be dispatched via render_dial_strip / render_looks_strip"
                .to_string(),
        ),
    }
}

/// Build inverted-hull outlines for a `LookConfig`, applying organic hand-inked width swell
/// and nib wobble when `look.line_hand > 0`.
pub fn build_look_outlines(
    scene: &SceneMesh,
    look: &LookConfig,
    bounding_radius: f64,
    build_seed: i64,
) -> Vec<OutlineMesh> {
    if !look.has_outline() {
        return Vec::new();
    }
    let mut outlines = build_outline_scene(scene, &look.to_toon_config(bounding_radius));
    let hand_d = look.line_hand;
    if hand_d > 1e-4 {
        let seed_u32 = (build_seed as u32) ^ 0x6a09_e667;
        for om in &mut outlines {
            let base_w = om.width_m.max(1e-4);
            for ot in &mut om.triangles {
                // Compute outward normal of flipped outline triangle (negated face normal)
                let e1 = ot.v[1].sub(ot.v[0]);
                let e2 = ot.v[2].sub(ot.v[0]);
                let fnrm = e2.cross(e1);
                let flen = fnrm.length();
                let out_dir = if flen > 1e-12 {
                    fnrm.scale(1.0 / flen)
                } else {
                    Vec3::new(0.0, 1.0, 0.0)
                };
                for v in &mut ot.v {
                    let n1 = noise_3d([v.x, v.y, v.z], 10.5, seed_u32) * 2.0 - 1.0;
                    let n2 = noise_3d([v.x, v.y, v.z], 23.0, seed_u32 ^ 0x517) * 2.0 - 1.0;
                    let swell = (n1 * 0.72 + n2 * 0.38) * hand_d * base_w * 1.15;
                    let jitter_x =
                        (noise_3d([v.x, v.y, v.z], 16.0, seed_u32 ^ 0x101) * 2.0 - 1.0)
                            * hand_d
                            * base_w
                            * 0.35;
                    let jitter_y =
                        (noise_3d([v.x, v.y, v.z], 16.0, seed_u32 ^ 0x202) * 2.0 - 1.0)
                            * hand_d
                            * base_w
                            * 0.35;
                    *v = Vec3::new(
                        v.x + out_dir.x * swell + jitter_x,
                        v.y + out_dir.y * swell + jitter_y,
                        v.z + out_dir.z * swell,
                    );
                }
            }
        }
    }
    outlines
}

/// Render a single comparison preview tile of `asset` under `look`.
/// Always uses the unified studio renderer so every tile in a comparison (`--render looks`,
/// `--render "dial: ..."`, and `look_lab`) shares one identical background, floor, camera,
/// and light. (Single-asset builds still dispatch exact legacy presets for byte-identity.)
pub fn render_asset_preview_tile_for_look(
    asset: &Asset,
    look: &LookConfig,
    quality: BakeQuality,
    build_seed: i64,
    tile_size: u32,
) -> Result<(RenderedImage, LookMeasured), String> {
    let cam_fl = PbrCameraKind::Perspective {
        azimuth_deg: 35.0,
        elevation_deg: 28.0,
    };

    let (sm, _) = asset.build_scene_mesh_for_look(look)?;
    let (tex_set, _, _) = bake_look_texture_set(&sm, look, quality, build_seed, false)?;
    let r = scene_bounding_radius(&sm);
    let outlines = build_look_outlines(&sm, look, r, build_seed);
    // Frame every comparison tile from the full, unsimplified scene so `simplify` (which drops
    // fine parts and thins curves) never moves the camera: all tiles share one camera.
    let frame = if look.simplify > 1e-4 || look.shape.any() {
        SceneFrame::from_scene(&asset.build_scene_mesh(), 30.0, 1.12)
    } else {
        SceneFrame::from_scene(&sm, 30.0, 1.12)
    };
    let out = render_look_view_measured(
        &sm,
        &tex_set,
        &outlines,
        frame,
        cam_fl,
        tile_size,
        tile_size,
        2,
        None,
        &[0.0],
        None,
    );
    let m = compute_look_measured_from_view(&out, &tex_set, &sm);
    Ok((out.image, m))
}

/// Render `--render "dial: <name>"`: 5 steps along one fine or broad dial in a single horizontal strip.
pub fn render_dial_strip(
    asset: &Asset,
    base_look: &LookConfig,
    dial_name: &str,
    quality: BakeQuality,
    build_seed: i64,
) -> Result<RenderedImage, String> {
    let (canon_name, min_v, max_v) = if let Some(b) = broad_dial_spec(dial_name) {
        (b.name, b.min, b.max)
    } else if let Some(f) = dial_spec(dial_name) {
        (f.name, f.min, f.max)
    } else if let Some(f) = crate::shape_dials::shape_dial_spec(dial_name) {
        (f.name, f.min, f.max)
    } else {
        let mut valid: Vec<&str> = crate::look::BROAD_DIALS.iter().map(|d| d.name).collect();
        valid.extend(crate::look::FINE_DIALS.iter().map(|d| d.name));
        valid.extend(crate::shape_dials::SHAPE_DIALS.iter().map(|d| d.name));
        return Err(format!(
            "render: unknown dial {dial_name:?} in 'dial: {dial_name}'; valid dials are {}",
            valid.join(", ")
        ));
    };
    const TILE: u32 = 384;
    let steps = [0.0_f64, 0.25, 0.5, 0.75, 1.0];
    let mut tiles: Vec<RenderedImage> = Vec::with_capacity(steps.len());

    // Use unified look renderer across all 5 steps so the strip shows pure dial progression
    for &frac in &steps {
        let val = min_v + (max_v - min_v) * frac;
        let mut lk = base_look.clone();
        lk.set_dial(canon_name, val)?;
        lk.exact_legacy = None;
        let (mut img, _) =
            render_asset_preview_tile_for_look(asset, &lk, quality, build_seed, TILE)?;
        let label = if max_v <= 0.05 {
            format!("{} {:.4}", canon_name, val)
        } else {
            format!("{} {:.2}", canon_name, val)
        };
        draw_badge_label(&mut img.rgb, TILE as usize, TILE as usize, 8, 8, &label);
        tiles.push(img);
    }

    let total_w = TILE * (tiles.len() as u32);
    let mut rgb = vec![226_u8; (total_w as usize) * (TILE as usize) * 3];
    for (i, t) in tiles.iter().enumerate() {
        blit_image(
            &mut rgb,
            total_w as usize,
            TILE as usize,
            i * (TILE as usize),
            0,
            t,
        );
    }
    Ok(RenderedImage {
        width: total_w,
        height: TILE,
        rgb,
    })
}

/// Render `--render "looks"`: the four presets (`flat`, `toon`, `painted`, `realistic`) plus
/// the asset's own look side by side in one labelled strip.
pub fn render_looks_strip(
    asset: &Asset,
    own_look: &LookConfig,
    quality: BakeQuality,
    build_seed: i64,
) -> Result<RenderedImage, String> {
    const TILE: u32 = 384;
    let presets = [
        ("flat", LookConfig::for_preset(StyleKind::Flat)),
        ("toon", LookConfig::for_preset(StyleKind::Toon)),
        ("painted", LookConfig::for_preset(StyleKind::Painted)),
        ("realistic", LookConfig::for_preset(StyleKind::Realistic)),
    ];
    let own_label = format!("own ({})", own_look.preset);
    let mut items: Vec<(String, LookConfig)> = presets
        .into_iter()
        .map(|(n, l)| (n.to_string(), l))
        .collect();
    items.push((own_label, own_look.clone()));

    let mut tiles: Vec<RenderedImage> = Vec::with_capacity(items.len());
    for (label, lk) in &items {
        let (mut img, _) = render_asset_preview_tile_for_look(asset, lk, quality, build_seed, TILE)?;
        draw_badge_label(&mut img.rgb, TILE as usize, TILE as usize, 8, 8, label);
        tiles.push(img);
    }

    let total_w = TILE * (tiles.len() as u32);
    let mut rgb = vec![226_u8; (total_w as usize) * (TILE as usize) * 3];
    for (i, t) in tiles.iter().enumerate() {
        blit_image(
            &mut rgb,
            total_w as usize,
            TILE as usize,
            i * (TILE as usize),
            0,
            t,
        );
    }
    Ok(RenderedImage {
        width: total_w,
        height: TILE,
        rgb,
    })
}

/// Bilinear resize helper for square/rectangular preview tiles.
#[allow(dead_code)]
pub(crate) fn resize_image_bilinear(src: &RenderedImage, nw: u32, nh: u32) -> RenderedImage {
    if src.width == nw && src.height == nh {
        return src.clone();
    }
    let sw = src.width as usize;
    let sh = src.height as usize;
    let dw = nw as usize;
    let dh = nh as usize;
    let mut rgb = vec![0_u8; dw * dh * 3];
    for y in 0..dh {
        let fy = ((y as f64 + 0.5) * (sh as f64) / (dh as f64) - 0.5).clamp(0.0, (sh - 1) as f64);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let ty = fy - (y0 as f64);
        for x in 0..dw {
            let fx =
                ((x as f64 + 0.5) * (sw as f64) / (dw as f64) - 0.5).clamp(0.0, (sw - 1) as f64);
            let x0 = fx.floor() as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let tx = fx - (x0 as f64);
            for c in 0..3 {
                let c00 = src.rgb[(y0 * sw + x0) * 3 + c] as f64;
                let c10 = src.rgb[(y0 * sw + x1) * 3 + c] as f64;
                let c01 = src.rgb[(y1 * sw + x0) * 3 + c] as f64;
                let c11 = src.rgb[(y1 * sw + x1) * 3 + c] as f64;
                let top = c00 + (c10 - c00) * tx;
                let bot = c01 + (c11 - c01) * tx;
                let v = top + (bot - top) * ty;
                rgb[(y * dw + x) * 3 + c] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    RenderedImage {
        width: nw,
        height: nh,
        rgb,
    }
}

/// Apply `simplify` geometry reduction to non-planar curved meshes when `simplify > 0`.
/// True when every per-triangle array of `pm` (skin weights, morph deltas, cover blends, merged
/// covers) is empty or has one entry per triangle, so a reduction can carry it along.
fn per_triangle_data_fits(pm: &crate::scene::PartMesh) -> bool {
    let n = pm.triangles.len();
    let fits = |len: usize| len == 0 || len == n;
    pm.skin_data
        .as_ref()
        .map_or(true, |sd| fits(sd.tri_joints.len()) && sd.tri_joints.len() == sd.tri_weights.len())
        && pm
            .morph_targets
            .iter()
            .all(|mt| fits(mt.tri_pos_deltas.len()) && fits(mt.tri_norm_deltas.len()))
        && fits(pm.tri_cover_blend.len())
        && pm.merged_covers.as_ref().map_or(true, |mc| mc.fits(n))
}

/// Hands `pm`'s per-triangle data to the triangles of its reduction (call it before replacing
/// `pm.triangles`): each new corner takes the data of the old corner it stands for, and each new
/// triangle its old triangle's cover set (round 4; before, a reduced part kept the old arrays and
/// its weights, deltas and blends landed on the wrong triangles).
fn carry_per_triangle_data(pm: &mut crate::scene::PartMesh, trace: &crate::reduce::QemTrace) {
    fn corners<T: Copy>(old: &[[T; 3]], trace: &crate::reduce::QemTrace) -> Vec<[T; 3]> {
        if old.is_empty() {
            return Vec::new();
        }
        trace
            .corner_origin
            .iter()
            .map(|c| [old[c[0].0][c[0].1], old[c[1].0][c[1].1], old[c[2].0][c[2].1]])
            .collect()
    }
    if let Some(sd) = pm.skin_data.as_mut() {
        sd.tri_joints = corners(&sd.tri_joints, trace);
        sd.tri_weights = corners(&sd.tri_weights, trace);
    }
    for mt in &mut pm.morph_targets {
        mt.tri_pos_deltas = std::sync::Arc::new(corners(&mt.tri_pos_deltas, trace));
        mt.tri_norm_deltas = std::sync::Arc::new(corners(&mt.tri_norm_deltas, trace));
    }
    if !pm.tri_cover_blend.is_empty() {
        let old = &pm.tri_cover_blend;
        pm.tri_cover_blend = trace
            .corner_origin
            .iter()
            .map(|c| {
                let w = [old[c[0].0].0[c[0].1], old[c[1].0].0[c[1].1], old[c[2].0].0[c[2].1]];
                let rgb = [old[c[0].0].1[c[0].1], old[c[1].0].1[c[1].1], old[c[2].0].1[c[2].1]];
                (w, rgb)
            })
            .collect();
    }
    if let Some(mc) = pm.merged_covers.as_ref() {
        let tri_set = trace.tri_origin.iter().map(|&t| mc.tri_set[t]).collect();
        pm.merged_covers = Some(std::sync::Arc::new(crate::scene::CoverSets {
            sets: mc.sets.clone(),
            tri_set,
        }));
    }
}

pub(crate) fn simplify_scene_curves(scene: &mut SceneMesh, simplify: f64) {
    if simplify <= 1e-4 {
        return;
    }
    // Flat-shaded parts (extrusions, a chest lid's curved top and end caps) are reduced without
    // the relaxed passes: forcing them to the target folds faces into visible creases, so they
    // stop where no collapse keeps every face within ~37 degrees of its old normal.
    let ratio = (1.0 - 0.55 * simplify).clamp(0.35, 1.0);
    for pm in &mut scene.meshes {
        if pm.triangles.len() <= 24 {
            continue;
        }
        // Skin weights, morph deltas and cover blends are stored per triangle; the reduction says
        // where each new corner came from and they follow it (`carry_per_triangle_data`). A part
        // whose data does not match its triangles already is left whole.
        if !per_triangle_data_fits(pm) {
            continue;
        }
        let target = ((pm.triangles.len() as f64) * ratio).round() as usize;
        let target = target.max(12);
        if target < pm.triangles.len() {
            // A bevelled box with weighted normals (slice 21) simplifies as the hard surface it
            // is, and keeps weighted normals, so `detail` crossing 0.5 changes only its shading.
            let weighted_hard = matches!(
                pm.part_kind,
                crate::scene::PartKind::Box | crate::scene::PartKind::Extrude
            ) && pm.is_smooth
                && pm.crease_deg == crate::shade::WEIGHTED_DEFAULT_CREASE_DEG;
            let strict = if pm.is_smooth && !weighted_hard { None } else { Some(0.8) };
            let (new_tris, new_mats, trace) = crate::reduce::simplify_triangles_qem_traced(
                &pm.triangles,
                &pm.tri_material,
                target,
                strict,
            );
            if !new_tris.is_empty() {
                carry_per_triangle_data(pm, &trace);
                pm.triangles = new_tris;
                pm.tri_material = new_mats;
                if weighted_hard {
                    crate::shade::apply_weighted_normals(&mut pm.triangles, pm.crease_deg);
                } else if pm.is_smooth {
                    crate::smooth::compute_smooth_normals(&mut pm.triangles, pm.crease_deg);
                }
                // The reduction keeps each corner's UV and its seams (`reduce.rs`), so the part
                // keeps its own charts: a general unwrap here re-laid the whole texture as soon
                // as `simplify` left 0, a jump on the slider (round 3).
            }
        }
    }
}
