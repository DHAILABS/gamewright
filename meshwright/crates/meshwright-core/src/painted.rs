use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::f64::consts::PI;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use crate::atlas::{AtlasLayout, AtlasReport, PackedChart};
use crate::bake::{
    bake_atlas_masks, compute_bake_cache_key, dilate_alpha_gutters, dilate_gutters_single_rgb,
    encode_rgb8_jpeg, BakedAtlasMasks, MipChain,
};
use crate::checks::{CheckOutput, FarMetrics, ReportIssue};
use crate::decal::apply_decals_to_painted_texel;
use crate::deposits::{deposit_coating_color, ResolvedDeposit, SceneDepositIndex};
use crate::image::{get_or_prepare_image_maps, PreparedImageMaps, REPEATS_AUTO_THRESHOLD};
use crate::material::{BaseMaterial, CoatingKind, MaterialSpec};
use crate::math::{linear_to_srgb, round4, Color, Vec3};
use crate::pbr::{
    blit_image, compute_lineup_camera, draw_badge_label, draw_label_rgb, draw_rect_border,
    render_atlas_view, render_atlas_view_internal, set_in_sheet_pool, PbrCameraKind, PbrChannel,
    RenderMaps,
};
use crate::render::{
    compose_lineup_strip, render_far_column_tiles, render_parts_tile, BesideConfig, LineupView,
    RenderMode, RenderedImage, SceneFrame, SheetRenderOutput, SoftwareRenderer, TileKind,
};
use crate::scene::{Asset, SceneMesh};
use crate::style::BakeQuality;
use crate::tiling::build_tiled_scene;
use crate::transparent::{
    dilate_cutout_single_rgb_under_alpha, encode_rgba8_png, estimate_part_thickness_m,
    scene_has_cutout, scene_has_optical_features, scene_has_transparent, AlphaMipChain,
    TransparentPartViewStat,
};
use crate::uv::wood_project_tri;

const PAINTED_CACHE_MAX_ENTRIES: usize = 24;
const PAINTED_MAX_THREADS: usize = 8;

/// Minimum sRGB RMS colour variation across a part's painted texels before `painted_flat` warns.
pub const PAINTED_FLAT_MIN_RMS: f64 = 0.022;
/// Slice 39c (round 2): a dark-metal part whose painted mean value (sRGB luma) is above this reads pale.
const PAINTED_DARK_METAL_MAX_LUMA: f64 = 0.45;
/// Minimum sRGB luminance range (`p95 - p05`) across the asset before `painted_value` warns.
pub const PAINTED_VALUE_MIN_RANGE: f64 = 0.14;
/// Minimum `p95` sRGB luminance before `painted_value` warns that the asset is too dark.
pub const PAINTED_VALUE_MIN_P95: f64 = 0.22;
/// Minimum mean sRGB luminance before `painted_value` warns that the asset is too dark.
pub const PAINTED_VALUE_MIN_MEAN: f64 = 0.14;
/// Maximum acceptable sRGB Euclidean colour jump across a same-surface chart seam (`atlas_seam`).
pub const ATLAS_SEAM_MAX_JUMP: f64 = 0.12;

/// Tuning parameters for `style="painted"` (`mw.painted(...)`).
#[derive(Debug, Clone, PartialEq)]
pub struct PaintedConfig {
    /// Canonical direction words for baked-in painted light (default: `"up left front"`).
    pub light: String,
    /// Unit world-space direction vector parsed from `light`.
    pub light_dir: Vec3,
    /// Strength of warm-light / cool-shadow hue shift in `[0.0, 1.0]` (default: `0.5`).
    pub warmth: f64,
    /// Strength of bright convex-edge highlights in `[0.0, 1.0]` (default: `0.6`).
    pub edges: f64,
    /// Strength of directional chart-aligned brushwork in `[0.0, 1.0]` (default: `0.5`).
    pub strokes: f64,
    /// If `false` (default), export with `KHR_materials_unlit`; if `true`, export matte lit (`roughness=1`, no normal map).
    pub lit: bool,
}

impl Default for PaintedConfig {
    fn default() -> Self {
        Self {
            light: "up left front".to_string(),
            light_dir: Vec3::new(1.0, 1.0, 1.0).normalize(),
            warmth: 0.5,
            edges: 0.6,
            strokes: 0.5,
            lit: false,
        }
    }
}

impl PaintedConfig {
    pub fn new(
        light: &str,
        warmth: f64,
        edges: f64,
        strokes: f64,
        lit: bool,
    ) -> Result<Self, String> {
        let (canonical_light, light_dir) = parse_light_direction(light)?;
        if !warmth.is_finite() || !(0.0..=1.0).contains(&warmth) {
            return Err(format!(
                "warmth: invalid value {warmth}; must be in [0.0, 1.0]"
            ));
        }
        if !edges.is_finite() || !(0.0..=1.0).contains(&edges) {
            return Err(format!(
                "edges: invalid value {edges}; must be in [0.0, 1.0]"
            ));
        }
        if !strokes.is_finite() || !(0.0..=1.0).contains(&strokes) {
            return Err(format!(
                "strokes: invalid value {strokes}; must be in [0.0, 1.0]"
            ));
        }
        Ok(Self {
            light: canonical_light,
            light_dir,
            warmth,
            edges,
            strokes,
            lit,
        })
    }

    pub fn hash_into(&self, h: &mut u64) {
        fn mix(h: &mut u64, v: u64) {
            *h = (*h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            *h ^= *h >> 30;
        }
        mix(h, 0x5041_494e_5445_4431_u64); // "PAINTED1"
        for b in self.light.as_bytes() {
            mix(h, *b as u64);
        }
        mix(h, (self.warmth * 100000.0).round() as i64 as u64);
        mix(h, (self.edges * 100000.0).round() as i64 as u64);
        mix(h, (self.strokes * 100000.0).round() as i64 as u64);
        mix(h, self.lit as u64);
    }
}

/// Parse a space- or underscore-separated combination of the six direction words into a unit vector.
pub fn parse_light_direction(raw: &str) -> Result<(String, Vec3), String> {
    let cleaned = raw.trim().to_ascii_lowercase().replace('_', " ");
    let tokens: Vec<&str> = cleaned.split_whitespace().collect();
    if tokens.is_empty() {
        return Err(
            "light: expected one or more direction words (e.g. 'up left front', 'up', 'up right')"
                .to_string(),
        );
    }
    let mut sum = Vec3::ZERO;
    for &tok in &tokens {
        let v = match tok {
            "up" => Vec3::new(0.0, 1.0, 0.0),
            "down" => Vec3::new(0.0, -1.0, 0.0),
            "left" => Vec3::new(1.0, 0.0, 0.0),
            "right" => Vec3::new(-1.0, 0.0, 0.0),
            "front" => Vec3::new(0.0, 0.0, 1.0),
            "back" => Vec3::new(0.0, 0.0, -1.0),
            _ => {
                return Err(format!(
                    "light: unknown direction word {tok:?} in {raw:?}; valid words are 'up', 'down', 'left', 'right', 'front', 'back'"
                ));
            }
        };
        sum = sum.add(v);
    }
    if sum.length_sq() <= 1e-12 {
        return Err(format!(
            "light: direction {raw:?} cancels out to zero; use non-opposing direction words"
        ));
    }
    Ok((tokens.join(" "), sum.normalize()))
}

/// Complete baked painted base colour texture + atlas layout for a `style="painted"` asset.
#[derive(Debug, Clone)]
pub struct PaintedTextureSet {
    pub size: u32,
    pub layout: AtlasLayout,
    pub config: PaintedConfig,
    /// sRGB RGB8 painted base colour image (`size * size * 3`), with dilated gutters.
    pub base_color_rgb: Vec<u8>,
    /// Encoded JPEG bytes for glTF `baseColorTexture`.
    pub base_color_jpeg: Vec<u8>,
    /// Precomputed linear mipmap pyramid for trilinear sampling.
    pub base_color_mips: MipChain,
    /// Retained geometry masks for diagnostics & tests.
    pub mask_ao: Vec<f32>,
    pub mask_edge_wear: Vec<f32>,
    pub mask_cavity: Vec<f32>,
    pub mask_chart_id: Vec<i32>,
    /// Optional per-texel alpha (`255` solid, `0` cut out) when any part uses `cutout=`.
    pub base_color_alpha: Option<Vec<u8>>,
    /// Lossless RGBA PNG encoded when `base_color_alpha.is_some()` (otherwise `None`).
    pub base_color_rgba_png: Option<Vec<u8>>,
    /// Trilinear alpha mip chain for masked cut-outs (otherwise `None`).
    pub alpha_mips: Option<AlphaMipChain>,
    /// Per-mesh measured thickness (metres) when optical materials are present.
    pub part_thickness_m: Vec<f64>,
    /// Per-part high-to-low bake miss telemetry: `(part_name, missed_texels, total_texels)`.
    pub bake_misses: Vec<(String, usize, usize)>,
    /// Per-stage bake timings (milliseconds) from the uncached bake.
    pub stage_timings_ms: Vec<(String, f64)>,
}

impl PaintedTextureSet {
    pub fn report(&self) -> AtlasReport {
        let shared_groups = self
            .layout
            .copy_groups
            .iter()
            .filter(|g| g.members.len() > 1)
            .count();
        let bc = self
            .base_color_rgba_png
            .as_ref()
            .map_or(self.base_color_jpeg.len(), Vec::len);
        AtlasReport {
            size: self.size,
            charts: self.layout.charts.len(),
            shared_groups,
            packing_efficiency: (self.layout.packing_efficiency * 10000.0).round() / 10000.0,
            texel_density_ppm: (self.layout.texel_density_ppm * 100.0).round() / 100.0,
            gutter_px: self.layout.gutter_px,
            base_color_bytes: bc,
            orm_bytes: 0,
            normal_bytes: 0,
            total_bytes: bc,
            target_ppm: None,
            sharing: None,
        }
    }

    pub(crate) fn render_maps(&self) -> RenderMaps<'_> {
        RenderMaps {
            size: self.size,
            layout: &self.layout,
            base_color_mips: &self.base_color_mips,
            orm_mips: None,
            normal_mips: None,
            alpha_mips: self.alpha_mips.as_ref(),
            part_thickness_m: &self.part_thickness_m,
        }
    }
}

struct PaintedCache {
    map: HashMap<u64, Arc<PaintedTextureSet>>,
    order: VecDeque<u64>,
}

static PAINTED_CACHE: OnceLock<Mutex<PaintedCache>> = OnceLock::new();

/// Bake (or retrieve from in-process cache) the hand-painted base colour atlas for `scene`.
/// Returns `(Arc<PaintedTextureSet>, bake_ms)`.
pub fn bake_painted_texture_set(
    scene: &SceneMesh,
    quality: BakeQuality,
    edge_rounding_m: f64,
    build_seed: i64,
) -> Result<(Arc<PaintedTextureSet>, f64), String> {
    let (set, ms, _) =
        bake_painted_texture_set_with_timings(scene, quality, edge_rounding_m, build_seed)?;
    Ok((set, ms))
}

/// Bake (or retrieve from in-process cache) the hand-painted base colour atlas for `scene`,
/// returning `(Arc<PaintedTextureSet>, bake_ms, bake_stages_ms)`.
pub fn bake_painted_texture_set_with_timings(
    scene: &SceneMesh,
    quality: BakeQuality,
    edge_rounding_m: f64,
    build_seed: i64,
) -> Result<(Arc<PaintedTextureSet>, f64, Vec<(String, f64)>), String> {
    let t0 = Instant::now();
    let (atlas_size, gutter_px) = crate::texels::atlas_dims(scene, quality);
    let mut cache_key =
        compute_bake_cache_key(scene, atlas_size, gutter_px, edge_rounding_m, build_seed);
    scene.painted.hash_into(&mut cache_key);
    for pm in &scene.meshes {
        if let Some(ref g) = pm.glow {
            for b in g.color.hex.as_bytes() {
                cache_key = (cache_key ^ (*b as u64)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            }
            cache_key = (cache_key ^ g.strength.to_bits()).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
        for m in &pm.materials {
            if let Some(ref g) = m.glow {
                for b in g.color.hex.as_bytes() {
                    cache_key = (cache_key ^ (*b as u64)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                }
                cache_key = (cache_key ^ g.strength.to_bits()).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            }
        }
    }

    let cache = PAINTED_CACHE.get_or_init(|| {
        Mutex::new(PaintedCache {
            map: HashMap::new(),
            order: VecDeque::new(),
        })
    });
    if let Ok(guard) = cache.lock() {
        if let Some(hit) = guard.map.get(&cache_key) {
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            return Ok((Arc::clone(hit), ms, vec![("cache_hit".to_string(), ms)]));
        }
    }

    let baked = Arc::new(bake_painted_uncached(
        scene,
        atlas_size,
        gutter_px,
        edge_rounding_m,
        build_seed,
    )?);

    if let Ok(mut guard) = cache.lock() {
        if !guard.map.contains_key(&cache_key) {
            while guard.map.len() >= PAINTED_CACHE_MAX_ENTRIES {
                if let Some(oldest) = guard.order.pop_front() {
                    guard.map.remove(&oldest);
                } else {
                    break;
                }
            }
            guard.order.push_back(cache_key);
        }
        guard.map.insert(cache_key, Arc::clone(&baked));
    }

    let stages = baked.stage_timings_ms.clone();
    Ok((baked, t0.elapsed().as_secs_f64() * 1000.0, stages))
}

fn bake_painted_uncached(
    scene: &SceneMesh,
    atlas_size: u32,
    gutter_px: u32,
    edge_rounding_m: f64,
    build_seed: i64,
) -> Result<PaintedTextureSet, String> {
    let BakedAtlasMasks {
        layout,
        gbuf,
        rep_to_members,
        longest_axes,
        is_round_mesh,
        asset_height_m,
        mask_ao,
        mask_edge_wear,
        mask_cavity,
        mask_crevice_line,
        mask_height,
        rounded_normal_w,
        mask_chart_id,
        bake_misses,
        mut stage_timings_ms,
        ..
    } = bake_atlas_masks(scene, atlas_size, gutter_px, edge_rounding_m, true)?;

    let s = atlas_size as usize;
    let n_px = s * s;
    let cfg = &scene.painted;

    // Precompute per-chart wrap flag: true if a chart belongs to a cylindrical/round mesh
    // OR has an explicit closed U-wrap seam (such as `mw.sweep(mw.circle(...))`, tubes, lathes,
    // or cylinders where shared 3D edges meet at u_min and u_max of the same chart).
    let chart_is_periodic_u: Vec<bool> = layout
        .charts
        .iter()
        .enumerate()
        .map(|(cid, c)| {
            let u_span = c.u_max - c.u_min;
            if u_span <= 1e-3 {
                return false;
            }
            if is_round_mesh[c.rep_mesh_idx] {
                return true;
            }
            let pm = &scene.meshes[c.rep_mesh_idx];
            let tris_in_chart = &layout.chart_tris[cid];
            if tris_in_chart.len() < 4 {
                return false;
            }
            let mut edge_u: HashMap<((i64, i64, i64), (i64, i64, i64)), f64> = HashMap::new();
            for &ti in tris_in_chart {
                let tri = &pm.triangles[ti];
                for e in 0..3 {
                    let c0 = e;
                    let c1 = (e + 1) % 3;
                    let u_mid = 0.5 * (tri.uv[c0][0] + tri.uv[c1][0]);
                    let nu = (u_mid - c.u_min) / u_span;
                    if nu > 0.03 && nu < 0.97 {
                        continue;
                    }
                    let p0 = q3_key(tri.v[c0]);
                    let p1 = q3_key(tri.v[c1]);
                    if p0 == p1 {
                        continue;
                    }
                    let key = if p0 < p1 { (p0, p1) } else { (p1, p0) };
                    if let Some(&prev_nu) = edge_u.get(&key) {
                        if (prev_nu - nu).abs() > 0.90 {
                            return true;
                        }
                    } else {
                        edge_u.insert(key, nu);
                    }
                }
            }
            false
        })
        .collect();

    let has_cutout = scene_has_cutout(scene);
    let has_optical = scene_has_optical_features(scene);
    let part_thickness_m: Vec<f64> = if has_optical {
        scene.meshes.iter().map(estimate_part_thickness_m).collect()
    } else {
        Vec::new()
    };

    let t_compose = Instant::now();
    let deposit_index = SceneDepositIndex::build(scene);
    // Pre-prepare each image material's painted tables ONCE before spawning threads (zero locks per texel).
    let part_image_maps: Vec<Vec<Option<Arc<PreparedImageMaps>>>> = scene
        .meshes
        .iter()
        .map(|pm| {
            pm.materials
                .iter()
                .map(|m| {
                    m.image_base.as_ref().and_then(|img| {
                        let maps = get_or_prepare_image_maps(img)?;
                        let _ = maps.painted();
                        Some(maps)
                    })
                })
                .collect()
        })
        .collect();
    let mut base_color_rgb = vec![128_u8; n_px * 3];
    let mut base_color_alpha = if has_cutout {
        vec![255_u8; n_px]
    } else {
        Vec::new()
    };

    let n_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, PAINTED_MAX_THREADS);
    let rows_per_chunk = (s + n_threads - 1) / n_threads;

    {
        let bc_chunks: Vec<&mut [u8]> = base_color_rgb.chunks_mut(rows_per_chunk * s * 3).collect();
        let mut alpha_chunks: Vec<Option<&mut [u8]>> = if has_cutout {
            base_color_alpha
                .chunks_mut(rows_per_chunk * s)
                .map(Some)
                .collect()
        } else {
            (0..bc_chunks.len()).map(|_| None).collect()
        };
        let gbuf_ref = &gbuf;
        let layout_ref = &layout;
        let rep_members_ref = &rep_to_members;
        let ao_ref = &mask_ao;
        let ew_ref = &mask_edge_wear;
        let cav_ref = &mask_cavity;
        let crev_ref = &mask_crevice_line;
        let ht_ref = &mask_height;
        let rn_ref = &rounded_normal_w;
        let longest_ref = &longest_axes;
        let round_ref = &is_round_mesh;
        let periodic_ref = &chart_is_periodic_u;
        let dep_index_ref = &deposit_index;
        let img_maps_ref = &part_image_maps;
        let shelter_bvh = crate::cover::build_scene_shelter_bvh(scene);
        let shelter_ref = shelter_bvh.as_ref();
        let tile_x = scene.tile;

        std::thread::scope(|scope| {
            for (chunk_idx, (bc_c, mut alpha_c)) in
                bc_chunks.into_iter().zip(alpha_chunks.drain(..)).enumerate()
            {
                let y_start = chunk_idx * rows_per_chunk;
                scope.spawn(move || {
                    let rows = bc_c.len() / (s * 3);
                    for dy in 0..rows {
                        let py = y_start + dy;
                        let row_off = dy * s;
                        let global_off = py * s;
                        for px in 0..s {
                            let idx = global_off + px;
                            let tex = gbuf_ref[idx];
                            if tex.chart_id < 0 {
                                continue;
                            }
                            let cid = tex.chart_id as usize;
                            let chart = &layout_ref.charts[cid];
                            let rep_mi = tex.mesh_idx as usize;
                            let ti = tex.tri_idx as usize;
                            let rep_pm = &scene.meshes[rep_mi];
                            let tri = &rep_pm.triangles[ti];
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

                            // Average N·L across copy-group members so mirrored/rotated copies
                            // never receive backwards directional lighting on shared charts.
                            let members = &rep_members_ref[rep_mi];
                            let avg_ndotl = if members.len() <= 1 {
                                let rn = rn_ref[idx];
                                let n_w = Vec3::new(rn[0] as f64, rn[1] as f64, rn[2] as f64)
                                    .normalize();
                                n_w.dot(cfg.light_dir) as f32
                            } else {
                                let sample_members: [usize; 3];
                                let n_sample = if members.len() == 2 {
                                    sample_members = [members[0], members[1], 0];
                                    2
                                } else {
                                    sample_members = [
                                        members[0],
                                        members[members.len() / 2],
                                        members[members.len() - 1],
                                    ];
                                    3
                                };
                                let mut dot_sum = 0.0_f64;
                                for &mi in &sample_members[..n_sample] {
                                    let pm = &scene.meshes[mi];
                                    let mtri = &pm.triangles[ti];
                                    let mut mb = b;
                                    if pm.is_mirrored_copy != rep_pm.is_mirrored_copy {
                                        mb.swap(1, 2);
                                    }
                                    let n_m = if pm.is_smooth {
                                        Vec3::new(
                                            mtri.v_normals[0].x * mb[0] as f64
                                                + mtri.v_normals[1].x * mb[1] as f64
                                                + mtri.v_normals[2].x * mb[2] as f64,
                                            mtri.v_normals[0].y * mb[0] as f64
                                                + mtri.v_normals[1].y * mb[1] as f64
                                                + mtri.v_normals[2].y * mb[2] as f64,
                                            mtri.v_normals[0].z * mb[0] as f64
                                                + mtri.v_normals[1].z * mb[1] as f64
                                                + mtri.v_normals[2].z * mb[2] as f64,
                                        )
                                        .normalize()
                                    } else {
                                        mtri.normal
                                    };
                                    dot_sum += n_m.dot(cfg.light_dir);
                                }
                                (dot_sum / (n_sample as f64)) as f32
                            };

                            let is_default_cover_shell =
                                rep_pm.cover_shell_meta.is_some() && rep_pm.materials.is_empty();

                            // Resolve MaterialSpec without per-texel cloning when borrowing explicit MaterialSpec.
                            let tri_mat_idx = if !rep_pm.tri_material.is_empty() {
                                rep_pm.tri_material.get(ti).copied().flatten()
                            } else if !rep_pm.materials.is_empty() {
                                Some(0)
                            } else {
                                None
                            };
                            let (resolved_mat, prepped_img): (Cow<'_, MaterialSpec>, Option<&PreparedImageMaps>) =
                                if is_default_cover_shell {
                                    (
                                        Cow::Owned(
                                            MaterialSpec::new(
                                                BaseMaterial::Plaster,
                                                Some(rep_pm.colors[tri.color_idx].clone()),
                                                None,
                                                None,
                                                0.15,
                                                0.0,
                                                1.0,
                                                build_seed,
                                            )
                                            .unwrap_or_else(|_| {
                                                MaterialSpec::from_plain_color(
                                                    &rep_pm.colors[tri.color_idx],
                                                    build_seed,
                                                )
                                            }),
                                        ),
                                        None,
                                    )
                                } else if let Some(mat_idx) = tri_mat_idx {
                                    if let Some(mat) = rep_pm.materials.get(mat_idx) {
                                        let maps = img_maps_ref[rep_mi]
                                            .get(mat_idx)
                                            .and_then(|o| o.as_deref());
                                        (Cow::Borrowed(mat), maps)
                                    } else {
                                        (
                                            Cow::Owned(MaterialSpec::from_plain_color(
                                                &rep_pm.colors[tri.color_idx],
                                                build_seed,
                                            )),
                                            None,
                                        )
                                    }
                                } else if let Some(tex_idx) = tri.texture_idx {
                                    (
                                        Cow::Owned(MaterialSpec::from_texture_spec(
                                            &rep_pm.textures[tex_idx],
                                        )),
                                        None,
                                    )
                                } else {
                                    (
                                        Cow::Owned(MaterialSpec::from_plain_color(
                                            &rep_pm.colors[tri.color_idx],
                                            build_seed,
                                        )),
                                        None,
                                    )
                                };

                            // Analytic chart-local UV in metres. For general-unwrapped sculpted parts
                            // (`facet`, `split`, `reduce`), `tri.uv` holds stale pre-sculpt UVs while
                            // arbitrary chart boundaries split curved stone across dozens of charts;
                            // projecting world `pos` continuously keeps brushwork seamless and
                            // unstretched across every facet and chart boundary.
                            let u_raw = tri.uv[0][0] * b[0] as f64
                                + tri.uv[1][0] * b[1] as f64
                                + tri.uv[2][0] * b[2] as f64;
                            let v_raw = tri.uv[0][1] * b[0] as f64
                                + tri.uv[1][1] * b[1] as f64
                                + tri.uv[2][1] * b[2] as f64;
                            let (cu, cv, u_span, v_span, is_end_face, eff_periodic, img_u_m, img_v_m) =
                                if rep_pm.needs_general_unwrap {
                                    let wu = pos.x * 0.85 + pos.z * 0.52;
                                    let wv = pos.y * 0.92 + pos.z * 0.39;
                                    (wu, wv, 2.0, 1.0, false, false, wu, wv)
                                } else {
                                    let (mat_tri_uv, end_face) = if !is_default_cover_shell
                                        && resolved_mat.is_wood_aligned()
                                        && !round_ref[rep_mi]
                                    {
                                        wood_project_tri(tri.v, tri.normal, longest_ref[rep_mi])
                                    } else {
                                        (tri.uv, false)
                                    };
                                    let iu = mat_tri_uv[0][0] * b[0] as f64
                                        + mat_tri_uv[1][0] * b[1] as f64
                                        + mat_tri_uv[2][0] * b[2] as f64;
                                    let iv = mat_tri_uv[0][1] * b[0] as f64
                                        + mat_tri_uv[1][1] * b[1] as f64
                                        + mat_tri_uv[2][1] * b[2] as f64;

                                    let us = (chart.u_max - chart.u_min).max(1e-4);
                                    let vs = (chart.v_max - chart.v_min).max(1e-4);
                                    let c_u = (u_raw - chart.u_min).clamp(0.0, us);
                                    let c_v = (v_raw - chart.v_min).clamp(0.0, vs);
                                    (c_u, c_v, us, vs, end_face, periodic_ref[cid], iu, iv)
                                };

                            // Soft cover (`cover(soft=...)`) blends its own painted cover layer over the
                            // base material without double-darkening via `tri.vertex_colors`.
                            let cover_blend = if !is_default_cover_shell {
                                rep_pm.tri_cover_blend.get(ti).copied()
                            } else {
                                None
                            };

                            // Vertex colours from `gradient()` / `chip()` or feathered cover shells
                            let mut base_mat_for_tex: Cow<'_, MaterialSpec> = resolved_mat;
                            let vc_interp = if cover_blend.is_some() {
                                None
                            } else if is_default_cover_shell {
                                // Override shell tint directly with feathered vertex colour if present
                                if let Some(vc) = tri.vertex_colors {
                                    let r = (vc[0][0] * b[0] + vc[1][0] * b[1] + vc[2][0] * b[2]).clamp(0.0, 1.0);
                                    let g = (vc[0][1] * b[0] + vc[1][1] * b[1] + vc[2][1] * b[2]).clamp(0.0, 1.0);
                                    let bl = (vc[0][2] * b[0] + vc[1][2] * b[1] + vc[2][2] * b[2]).clamp(0.0, 1.0);
                                    let hex = format!(
                                        "#{:02x}{:02x}{:02x}",
                                        (linear_to_srgb(r) * 255.0).round().clamp(0.0, 255.0) as u8,
                                        (linear_to_srgb(g) * 255.0).round().clamp(0.0, 255.0) as u8,
                                        (linear_to_srgb(bl) * 255.0).round().clamp(0.0, 255.0) as u8,
                                    );
                                    if let Ok(c) = Color::parse(&hex) {
                                        base_mat_for_tex.to_mut().tint = Some(c);
                                    }
                                }
                                None
                            } else {
                                tri.vertex_colors.map(|vc| {
                                    [
                                        (vc[0][0] * b[0] + vc[1][0] * b[1] + vc[2][0] * b[2])
                                            .clamp(0.0, 1.0),
                                        (vc[0][1] * b[0] + vc[1][1] * b[1] + vc[2][1] * b[2])
                                            .clamp(0.0, 1.0),
                                        (vc[0][2] * b[0] + vc[1][2] * b[1] + vc[2][2] * b[2])
                                            .clamp(0.0, 1.0),
                                    ]
                                })
                            };

                            let part_seed = build_seed ^ (rep_mi as i64).wrapping_mul(0x517c_c1b7);
                            let mut srgb = if let Some(glow) = rep_pm.effective_glow(ti) {
                                // Glowing painted part (lamp, ember, rune): luminous painterly
                                // self-lit core with gentle warm-to-hot brushwork and no dark AO/crevices.
                                let g_lin = glow.emissive_linear();
                                let g_srgb = [
                                    linear_to_srgb(g_lin[0]),
                                    linear_to_srgb(g_lin[1]),
                                    linear_to_srgb(g_lin[2]),
                                ];
                                let [gh, gs, gv] = rgb_to_hsv(g_srgb);
                                let flicker = noise_3d(
                                    [pos.x, pos.y, pos.z],
                                    8.0 / base_mat_for_tex.scale.clamp(0.25, 4.0),
                                    (part_seed as u32) ^ 0x6100_0001,
                                ) as f32;
                                let lit_t = (avg_ndotl * 0.5 + 0.5).clamp(0.0, 1.0);
                                let hot_v = (gv.max(0.76) * (0.86 + 0.16 * lit_t + 0.08 * (flicker - 0.5)))
                                    .clamp(0.68, 0.99);
                                let hot_s = (gs * (1.05 - 0.18 * lit_t)).clamp(0.0, 0.98);
                                hsv_to_rgb([gh, hot_s, hot_v])
                            } else {
                                let img_override = base_mat_for_tex.image_base.as_ref().map(|img| {
                                    let break_rep = (u_span.max(v_span)
                                        / (img.size_m * base_mat_for_tex.scale).max(1e-4))
                                        >= REPEATS_AUTO_THRESHOLD;
                                    if let Some(maps) = prepped_img {
                                        img.sample_painted_srgb_from_maps(
                                            maps,
                                            img_u_m,
                                            img_v_m,
                                            base_mat_for_tex.scale,
                                            base_mat_for_tex.seed ^ part_seed,
                                            base_mat_for_tex.tint.as_ref(),
                                            break_rep,
                                            tile_x,
                                        )
                                    } else {
                                        img.sample_painted_srgb(
                                            img_u_m,
                                            img_v_m,
                                            base_mat_for_tex.scale,
                                            base_mat_for_tex.seed ^ part_seed,
                                            base_mat_for_tex.tint.as_ref(),
                                            break_rep,
                                            tile_x,
                                        )
                                    }
                                });
                                synthesize_painted_texel_layered(
                                    rn_ref[idx],
                                    img_u_m,
                                    img_v_m,
                                    tile_x,
                                    &base_mat_for_tex,
                                    cfg,
                                    cu,
                                    cv,
                                    u_span,
                                    v_span,
                                    eff_periodic,
                                    is_end_face,
                                    [pos.x, pos.y, pos.z],
                                    avg_ndotl,
                                    rn_ref[idx][1],
                                    ao_ref[idx],
                                    ew_ref[idx],
                                    cav_ref[idx],
                                    crev_ref[idx],
                                    ht_ref[idx],
                                    asset_height_m,
                                    vc_interp,
                                    part_seed,
                                    img_override,
                                )
                            };

                            if !is_default_cover_shell && rep_pm.effective_glow(ti).is_none() {
                                if let Some(ref sm) = rep_pm.soft_meta {
                                    apply_painted_soft_detail(
                                        &mut srgb,
                                        sm,
                                        u_raw,
                                        v_raw,
                                        cfg.warmth as f32,
                                        cfg.strokes as f32,
                                    );
                                }
                            }

                            let deps = dep_index_ref.deposits_for(rep_mi, rep_pm, ti);
                            if !deps.is_empty() {
                                apply_painted_deposits(
                                    &mut srgb,
                                    deps,
                                    pos,
                                    tile_x,
                                    base_mat_for_tex.seed,
                                    avg_ndotl,
                                    cfg.warmth as f32,
                                    cfg.strokes as f32,
                                    base_mat_for_tex.scale,
                                );
                            }

                            let (tri_covers, tri_stains) = rep_pm.covers_at(ti);
                            if !is_default_cover_shell && !tri_covers.is_empty() {
                                let rn = rn_ref[idx];
                                let n_w = Vec3::new(rn[0] as f64, rn[1] as f64, rn[2] as f64).normalize();
                                let n_geom = if rep_pm.is_smooth {
                                    Vec3::new(
                                        tri.v_normals[0].x * b[0] as f64
                                            + tri.v_normals[1].x * b[1] as f64
                                            + tri.v_normals[2].x * b[2] as f64,
                                        tri.v_normals[0].y * b[0] as f64
                                            + tri.v_normals[1].y * b[1] as f64
                                            + tri.v_normals[2].y * b[2] as f64,
                                        tri.v_normals[0].z * b[0] as f64
                                            + tri.v_normals[1].z * b[1] as f64
                                            + tri.v_normals[2].z * b[2] as f64,
                                    )
                                    .normalize()
                                } else {
                                    tri.normal
                                };
                                crate::cover::apply_soft_covers_to_painted_srgb(
                                    tri_covers,
                                    tri_stains,
                                    pos,
                                    n_w,
                                    n_geom,
                                    ao_ref[idx],
                                    cav_ref[idx],
                                    shelter_ref,
                                    tile_x,
                                    &mut srgb,
                                );
                            }

                            if !is_default_cover_shell && !tri_stains.is_empty() {
                                let rn = rn_ref[idx];
                                let n_w = Vec3::new(rn[0] as f64, rn[1] as f64, rn[2] as f64).normalize();
                                crate::stain::apply_stains_to_painted_srgb(
                                    tri_stains,
                                    pos,
                                    n_w,
                                    cav_ref[idx],
                                    tile_x,
                                    &mut srgb,
                                );
                            }

                            if tri_covers.is_empty() {
                                if let Some((cw, cc)) = cover_blend {
                                let cov_w = (cw[0] * b[0] + cw[1] * b[1] + cw[2] * b[2]).clamp(0.0, 1.0);
                                if cov_w > 1e-4 {
                                    let cr = (cc[0][0] * b[0] + cc[1][0] * b[1] + cc[2][0] * b[2]).clamp(0.0, 1.0);
                                    let cg = (cc[0][1] * b[0] + cc[1][1] * b[1] + cc[2][1] * b[2]).clamp(0.0, 1.0);
                                    let cb = (cc[0][2] * b[0] + cc[1][2] * b[1] + cc[2][2] * b[2]).clamp(0.0, 1.0);
                                    let hex = format!(
                                        "#{:02x}{:02x}{:02x}",
                                        (linear_to_srgb(cr) * 255.0).round().clamp(0.0, 255.0) as u8,
                                        (linear_to_srgb(cg) * 255.0).round().clamp(0.0, 255.0) as u8,
                                        (linear_to_srgb(cb) * 255.0).round().clamp(0.0, 255.0) as u8,
                                    );
                                    let cov_col = Color::parse(&hex).unwrap_or_else(|_| Color::parse("#eef2f6").unwrap());
                                    let cov_mat = MaterialSpec::new(
                                        BaseMaterial::Plaster,
                                        Some(cov_col),
                                        None,
                                        None,
                                        0.12,
                                        0.0,
                                        1.0,
                                        build_seed ^ 0x5A0C_0AE2_i64,
                                    )
                                    .unwrap_or_else(|_| MaterialSpec::from_plain_color(&rep_pm.colors[tri.color_idx], build_seed));
                                    let cov_srgb = synthesize_painted_texel_full(
                                        &cov_mat,
                                        cfg,
                                        cu,
                                        cv,
                                        u_span,
                                        v_span,
                                        eff_periodic,
                                        false,
                                        [pos.x, pos.y, pos.z],
                                        avg_ndotl,
                                        rn_ref[idx][1],
                                        ao_ref[idx],
                                        ew_ref[idx] * 0.55,
                                        cav_ref[idx],
                                        crev_ref[idx] * 0.75,
                                        ht_ref[idx],
                                        asset_height_m,
                                        None,
                                        part_seed ^ 0x5A0C_0AE2_i64,
                                    );
                                    srgb = lerp_rgb(srgb, cov_srgb, cov_w);
                                }
                            }
                            }

                            if !rep_pm.decals.is_empty() {
                                let n_dec = if rep_pm.is_smooth {
                                    Vec3::new(
                                        tri.v_normals[0].x * b[0] as f64
                                            + tri.v_normals[1].x * b[1] as f64
                                            + tri.v_normals[2].x * b[2] as f64,
                                        tri.v_normals[0].y * b[0] as f64
                                            + tri.v_normals[1].y * b[1] as f64
                                            + tri.v_normals[2].y * b[2] as f64,
                                        tri.v_normals[0].z * b[0] as f64
                                            + tri.v_normals[1].z * b[1] as f64
                                            + tri.v_normals[2].z * b[2] as f64,
                                    )
                                    .normalize()
                                } else {
                                    tri.normal
                                };
                                apply_decals_to_painted_texel(
                                    &rep_pm.decals,
                                    pos,
                                    n_dec,
                                    &mut srgb,
                                    &base_mat_for_tex,
                                    cfg,
                                    avg_ndotl,
                                    ao_ref[idx],
                                    ew_ref[idx],
                                    cav_ref[idx],
                                    ht_ref[idx],
                                    asset_height_m,
                                    tile_x,
                                    part_seed,
                                );
                            }

                            if let Some(ref mut a_slice) = alpha_c {
                                if let Some(ref cutout) = base_mat_for_tex.cutout {
                                    let nu = (cu / u_span).clamp(0.0, 1.0);
                                    // glTF V runs top-to-bottom, invert to y-up for cutout outlines
                                    let nv_up = 1.0 - (cv / v_span).clamp(0.0, 1.0);
                                    a_slice[row_off + px] = cutout.alpha_u8_for(
                                        u_raw,
                                        v_raw,
                                        nu,
                                        nv_up,
                                        base_mat_for_tex.scale,
                                        true,
                                    );
                                    // Slice 24: a card part's chart holds painted strands.
                                    if let crate::transparent::CutoutPattern::Strands(ref sheet) = cutout {
                                        crate::cards::shade_painted_srgb(sheet, nu, nv_up, &mut srgb);
                                    }
                                } else {
                                    a_slice[row_off + px] = 255;
                                }
                            }

                            let out_i = (row_off + px) * 3;
                            bc_c[out_i] = (srgb[0] * 255.0).round().clamp(0.0, 255.0) as u8;
                            bc_c[out_i + 1] = (srgb[1] * 255.0).round().clamp(0.0, 255.0) as u8;
                            bc_c[out_i + 2] = (srgb[2] * 255.0).round().clamp(0.0, 255.0) as u8;
                        }
                    }
                });
            }
        });
    }

    // Smoothly feather the periodic wrap seam on thin curved/cylindrical charts (such as thin
    // swept handles, pipes, and narrow collars where 1 px spans a wide normal/AO arc) when the
    // chart exhibits a visible boundary jump, eliminating seam steps without altering thicker charts.
    blend_thin_periodic_chart_seams(
        &mut base_color_rgb,
        &layout.charts,
        &chart_is_periodic_u,
        &mask_chart_id,
        s,
    );
    // Slice 11b: pull both sides of every seam on a continuous surface to one colour.
    crate::atlas_seam_blend::blend_atlas_seams(scene, &layout, &mut base_color_rgb, &mask_chart_id, s);

    stage_timings_ms.push(("compose".to_string(), t_compose.elapsed().as_secs_f64() * 1000.0));

    // For alpha cut-outs, dilate opaque painted RGB into transparent hole texels BEFORE gutter
    // dilation so bilinear/trilinear filtering never pulls dark/white fringes into cut-out edges.
    let t_dilate = Instant::now();
    if has_cutout {
        dilate_cutout_single_rgb_under_alpha(
            &mut base_color_rgb,
            &base_color_alpha,
            &mask_chart_id,
            s,
            16,
        );
    }

    // Dilate painted base colour into gutters so mipmaps never bleed across chart edges.
    dilate_gutters_single_rgb(
        &mut base_color_rgb,
        &mask_chart_id,
        s,
        (gutter_px as usize).max(4),
    );
    if has_cutout {
        dilate_alpha_gutters(
            &mut base_color_alpha,
            &mask_chart_id,
            s,
            (gutter_px as usize).max(4),
        );
    }
    stage_timings_ms.push(("dilate".to_string(), t_dilate.elapsed().as_secs_f64() * 1000.0));

    // Encode JPEG (plus lossless RGBA PNG & alpha mips when cutouts exist) and build RGB mip chain in parallel.
    let t_encode = Instant::now();
    let (base_color_jpeg, base_color_rgba_png, base_color_mips, alpha_mips) =
        std::thread::scope(|scope| {
            let bc_ref = &base_color_rgb;
            let a_ref = &base_color_alpha;
            let h_enc = scope.spawn(move || encode_rgb8_jpeg(atlas_size, atlas_size, bc_ref, 90));
            let h_rgba = scope.spawn(move || {
                if has_cutout {
                    Some(encode_rgba8_png(atlas_size, atlas_size, bc_ref, a_ref))
                } else {
                    None
                }
            });
            let h_mip =
                scope.spawn(move || MipChain::from_srgb_rgb8(atlas_size, atlas_size, bc_ref));
            let h_amip = scope.spawn(move || {
                if has_cutout {
                    Some(AlphaMipChain::from_u8(atlas_size, atlas_size, a_ref))
                } else {
                    None
                }
            });
            (
                h_enc.join().unwrap(),
                h_rgba.join().unwrap(),
                h_mip.join().unwrap(),
                h_amip.join().unwrap(),
            )
        });
    let base_color_rgba_png = match base_color_rgba_png {
        Some(res) => Some(res?),
        None => None,
    };
    stage_timings_ms.push(("encode".to_string(), t_encode.elapsed().as_secs_f64() * 1000.0));

    Ok(PaintedTextureSet {
        size: atlas_size,
        layout,
        config: cfg.clone(),
        base_color_rgb,
        base_color_jpeg: base_color_jpeg?,
        base_color_mips,
        mask_ao,
        mask_edge_wear,
        mask_cavity,
        mask_chart_id,
        base_color_alpha: if has_cutout {
            Some(base_color_alpha)
        } else {
            None
        },
        base_color_rgba_png,
        alpha_mips,
        part_thickness_m,
        bake_misses,
        stage_timings_ms,
    })
}

/// Feather the periodic wrap seam on thin curved/cylindrical charts (`u_span < 0.14 m`,
/// `u_px <= 40`) whenever that chart has a noticeable seam step (`mean > 0.07`).
/// On thin pipes, swept handles, and narrow collars a single texel spans a wide arc of
/// surface normal and non-periodic AO blur, which can otherwise create a visible seam line.
fn blend_thin_periodic_chart_seams(
    base_color_rgb: &mut [u8],
    charts: &[PackedChart],
    chart_is_periodic_u: &[bool],
    mask_chart_id: &[i32],
    s: usize,
) {
    let blend_px = |rgb: &mut [u8], idx: usize, target: [f32; 3], t: f32| {
        let i = idx * 3;
        for c in 0..3 {
            let v = rgb[i + c] as f32;
            rgb[i + c] = (v + (target[c] - v) * t).round().clamp(0.0, 255.0) as u8;
        }
    };

    for (cid, chart) in charts.iter().enumerate() {
        if !chart_is_periodic_u.get(cid).copied().unwrap_or(false) {
            continue;
        }
        let u_span_m = chart.u_max - chart.u_min;
        let u_px_span = if !chart.rotated { chart.px_w } else { chart.px_h } as usize;
        if u_span_m >= 0.14 || u_px_span < 4 || u_px_span > 40 {
            continue;
        }

        let cid_i32 = cid as i32;
        let v_len = if !chart.rotated { chart.px_h } else { chart.px_w } as usize;
        let mut pairs: Vec<(usize, usize, usize)> = Vec::with_capacity(v_len);
        let mut diff_sum = 0.0_f64;

        for dv in 0..v_len {
            let mut lo: Option<usize> = None;
            let mut hi: Option<usize> = None;
            for du in 0..u_px_span {
                let (px, py) = if !chart.rotated {
                    (chart.px_x as usize + du, chart.px_y as usize + dv)
                } else {
                    (chart.px_x as usize + dv, chart.px_y as usize + du)
                };
                if px < s && py < s && mask_chart_id[py * s + px] == cid_i32 {
                    if lo.is_none() {
                        lo = Some(du);
                    }
                    hi = Some(du);
                }
            }
            if let (Some(a), Some(b)) = (lo, hi) {
                if b > a + 2 {
                    let (ax, ay) = if !chart.rotated {
                        (chart.px_x as usize + a, chart.px_y as usize + dv)
                    } else {
                        (chart.px_x as usize + dv, chart.px_y as usize + a)
                    };
                    let (bx, by) = if !chart.rotated {
                        (chart.px_x as usize + b, chart.px_y as usize + dv)
                    } else {
                        (chart.px_x as usize + dv, chart.px_y as usize + b)
                    };
                    let ia = (ay * s + ax) * 3;
                    let ib = (by * s + bx) * 3;
                    let dr = (base_color_rgb[ia] as f64 - base_color_rgb[ib] as f64) / 255.0;
                    let dg = (base_color_rgb[ia + 1] as f64 - base_color_rgb[ib + 1] as f64) / 255.0;
                    let db = (base_color_rgb[ia + 2] as f64 - base_color_rgb[ib + 2] as f64) / 255.0;
                    diff_sum += (dr * dr + dg * dg + db * db).sqrt();
                    pairs.push((dv, a, b));
                }
            }
        }

        if pairs.is_empty() {
            continue;
        }
        let mean_diff = diff_sum / (pairs.len() as f64);
        if mean_diff <= 0.07 {
            continue;
        }

        for (dv, a, b) in pairs {
            let idx_of = |du: usize| -> usize {
                let (px, py) = if !chart.rotated {
                    (chart.px_x as usize + du, chart.px_y as usize + dv)
                } else {
                    (chart.px_x as usize + dv, chart.px_y as usize + du)
                };
                py * s + px
            };
            let ia = idx_of(a);
            let ib = idx_of(b);
            let mid = [
                0.5 * (base_color_rgb[ia * 3] as f32 + base_color_rgb[ib * 3] as f32),
                0.5 * (base_color_rgb[ia * 3 + 1] as f32 + base_color_rgb[ib * 3 + 1] as f32),
                0.5 * (base_color_rgb[ia * 3 + 2] as f32 + base_color_rgb[ib * 3 + 2] as f32),
            ];
            blend_px(base_color_rgb, ia, mid, 0.90);
            blend_px(base_color_rgb, ib, mid, 0.90);
            if b - a >= 4 {
                let ia1 = idx_of(a + 1);
                let ib1 = idx_of(b - 1);
                if mask_chart_id[ia1] == cid_i32 {
                    blend_px(base_color_rgb, ia1, mid, 0.50);
                }
                if mask_chart_id[ib1] == cid_i32 {
                    blend_px(base_color_rgb, ib1, mid, 0.50);
                }
            }
            if b - a >= 6 {
                let ia2 = idx_of(a + 2);
                let ib2 = idx_of(b - 2);
                if mask_chart_id[ia2] == cid_i32 {
                    blend_px(base_color_rgb, ia2, mid, 0.20);
                }
                if mask_chart_id[ib2] == cid_i32 {
                    blend_px(base_color_rgb, ib2, mid, 0.20);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Deterministic painted colour & directional brushwork synthesis
// ---------------------------------------------------------------------------

#[inline]
fn hash_u32(x: i32, y: i32, seed: u32) -> f64 {
    let mut n = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(1_442_695_041));
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    n ^= n >> 16;
    (n as f64) * (1.0 / 4_294_967_296.0)
}

#[inline]
fn hash3_u32(x: i32, y: i32, z: i32, seed: u32) -> f64 {
    let mut n = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263))
        .wrapping_add((z as u32).wrapping_mul(2_147_483_647))
        .wrapping_add(seed.wrapping_mul(1_442_695_041));
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    n ^= n >> 16;
    (n as f64) * (1.0 / 4_294_967_296.0)
}

#[inline]
fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// 2D smooth value noise in `[0, 1]`, optionally periodic along X (`period_x > 0`) and/or Y (`period_y > 0`).
#[inline]
fn periodic_noise_2d(x: f64, y: f64, period_x: i32, period_y: i32, seed: u32) -> f64 {
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let fx = fade(x - ix as f64);
    let fy = fade(y - iy as f64);

    let wrap = |v: i32, p: i32| -> i32 {
        if p > 0 {
            v.rem_euclid(p)
        } else {
            v
        }
    };

    let x0 = wrap(ix, period_x);
    let x1 = wrap(ix + 1, period_x);
    let y0 = wrap(iy, period_y);
    let y1 = wrap(iy + 1, period_y);

    let v00 = hash_u32(x0, y0, seed);
    let v10 = hash_u32(x1, y0, seed);
    let v01 = hash_u32(x0, y1, seed);
    let v11 = hash_u32(x1, y1, seed);

    let a = v00 + (v10 - v00) * fx;
    let b = v01 + (v11 - v01) * fx;
    a + (b - a) * fy
}

/// Smooth 3D value noise in `[0, 1]` for world-continuous grime, coating wear, and edge breakup.
#[inline]
pub(crate) fn noise_3d(p: [f64; 3], freq: f64, seed: u32) -> f64 {
    let x = p[0] * freq;
    let y = p[1] * freq;
    let z = p[2] * freq;
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let iz = z.floor() as i32;
    let fx = fade(x - ix as f64);
    let fy = fade(y - iy as f64);
    let fz = fade(z - iz as f64);

    let c000 = hash3_u32(ix, iy, iz, seed);
    let c100 = hash3_u32(ix + 1, iy, iz, seed);
    let c010 = hash3_u32(ix, iy + 1, iz, seed);
    let c110 = hash3_u32(ix + 1, iy + 1, iz, seed);
    let c001 = hash3_u32(ix, iy, iz + 1, seed);
    let c101 = hash3_u32(ix + 1, iy, iz + 1, seed);
    let c011 = hash3_u32(ix, iy + 1, iz + 1, seed);
    let c111 = hash3_u32(ix + 1, iy + 1, iz + 1, seed);

    let x00 = c000 + (c100 - c000) * fx;
    let x10 = c010 + (c110 - c010) * fx;
    let x01 = c001 + (c101 - c001) * fx;
    let x11 = c011 + (c111 - c011) * fx;
    let y0 = x00 + (x10 - x00) * fy;
    let y1 = x01 + (x11 - x01) * fy;
    y0 + (y1 - y0) * fz
}

#[inline]
fn smoothstep_f32(e0: f32, e1: f32, x: f32) -> f32 {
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
pub(crate) fn rgb_to_hsv(rgb: [f32; 3]) -> [f32; 3] {
    let r = rgb[0];
    let g = rgb[1];
    let b = rgb[2];
    let max_c = r.max(g).max(b);
    let min_c = r.min(g).min(b);
    let d = max_c - min_c;
    let h = if d < 1e-6 {
        0.0
    } else if (max_c - r).abs() < 1e-6 {
        let mut t = (g - b) / d;
        if t < 0.0 {
            t += 6.0;
        }
        t / 6.0
    } else if (max_c - g).abs() < 1e-6 {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    let s = if max_c > 1e-6 { d / max_c } else { 0.0 };
    [h.rem_euclid(1.0), s, max_c]
}

#[inline]
pub(crate) fn hsv_to_rgb(hsv: [f32; 3]) -> [f32; 3] {
    let h = hsv[0].rem_euclid(1.0) * 6.0;
    let s = hsv[1].clamp(0.0, 1.0);
    let v = hsv[2].clamp(0.0, 1.0);
    let i = h.floor() as i32;
    let f = h - (i as f32);
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i % 6 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

/// Shift hue cleanly along the shortest arc toward `target_h` (in `[0, 1)`),
/// skipping shifts that would cross the opposite side of the colour wheel (e.g. blue -> magenta -> yellow).
#[inline]
pub(crate) fn shift_hue_safe(h: f32, target_h: f32, amount: f32) -> f32 {
    let mut diff = target_h - h;
    if diff > 0.5 {
        diff -= 1.0;
    } else if diff < -0.5 {
        diff += 1.0;
    }
    // Never sweep across magenta/green when hue is nearly opposite target_h
    if diff.abs() > 0.34 {
        return h;
    }
    let taper = 1.0 - smoothstep_f32(0.22, 0.34, diff.abs());
    (h + diff * amount.clamp(0.0, 1.0) * taper).rem_euclid(1.0)
}

/// Apply warm-light or cool-shadow painterly colour shift while keeping colours saturated
/// and preventing blue/cool materials from ever sweeping through magenta/pink.
#[inline]
pub(crate) fn apply_painterly_light_shift(
    rgb: [f32; 3],
    light_signed: f32,
    warmth: f32,
) -> [f32; 3] {
    let [h, s, v] = rgb_to_hsv(rgb);
    if v < 1e-4 {
        return rgb;
    }
    let v_scale = v.sqrt().clamp(0.0, 1.0);
    if light_signed >= 0.0 {
        let t = light_signed.clamp(0.0, 1.0);
        // Brighten value clearly while protecting already-bright bases (like pale rope/parchment) from bleaching
        let headroom = (1.0 - v * 0.62).clamp(0.18, 1.0);
        let new_v = (v + t * (0.21 * v_scale + 0.14 * v) * headroom).clamp(0.0, 0.94);
        // Hue-shift warm/mid colours safely toward golden amber (~0.118), never crossing magenta on blues
        let new_h = if s > 0.08 {
            shift_hue_safe(h, 0.118, t * 0.24 * warmth)
        } else {
            h
        };
        let new_s = if s > 0.08 {
            (s * (1.0 + 0.08 * t * warmth - 0.10 * t * (new_v - 0.78).max(0.0))).clamp(0.0, 0.96)
        } else {
            s
        };
        let lifted = hsv_to_rgb([new_h, new_s, new_v]);
        // Warm sunlit golden RGB glaze (never produces pink on cool grey/iron or cyan!)
        let glaze = t * warmth * v_scale;
        [
            (lifted[0] + 0.075 * glaze * (1.0 - lifted[0] * 0.35)).clamp(0.0, 0.97),
            (lifted[1] + 0.048 * glaze * (1.0 - lifted[1] * 0.35)).clamp(0.0, 0.97),
            (lifted[2] - 0.038 * glaze * lifted[2]).clamp(0.0, 0.95),
        ]
    } else {
        let t = (-light_signed).clamp(0.0, 1.0);
        // Darken value clearly while shifting into rich cool indigo/cobalt shadows (never muddy grey)
        let new_v = (v * (1.0 - 0.56 * t)).clamp(0.0, 0.95);
        let new_h = if s > 0.08 {
            shift_hue_safe(h, 0.644, t * 0.24 * warmth)
        } else {
            h
        };
        let new_s = if s > 0.08 {
            (s * (1.0 + 0.26 * t * warmth)).clamp(0.0, 0.96)
        } else {
            s
        };
        let shaded = hsv_to_rgb([new_h, new_s, new_v]);
        // Cool sky-bounce RGB multiply/glaze so neutral stone/iron & warm wood both go cleanly cool
        let cool = t * warmth;
        [
            (shaded[0] * (1.0 - 0.20 * cool)).clamp(0.0, 0.95),
            (shaded[1] * (1.0 - 0.08 * cool)).clamp(0.0, 0.95),
            (shaded[2] * (1.0 + 0.14 * cool) + 0.045 * cool * v_scale).clamp(0.0, 0.95),
        ]
    }
}

/// Crisp-yet-soft cellular painterly brush dab field (Voronoi patches blended by exp(-sharp * d2)).
/// Returns `(dab_val, dab_temp)` in `[-1, 1]` with NO noise finer than a stroke width.
#[inline]
fn brush_dab_field(
    x: f64,
    y: f64,
    period_x: i32,
    period_y: i32,
    sharpness: f64,
    seed: u32,
) -> (f64, f64) {
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let wrap = |v: i32, p: i32| -> i32 {
        if p > 0 {
            v.rem_euclid(p)
        } else {
            v
        }
    };

    let mut w_sum = 0.0_f64;
    let mut val_sum = 0.0_f64;
    let mut temp_sum = 0.0_f64;

    for dy in -1..=1 {
        let cy_i = iy + dy;
        let wy = wrap(cy_i, period_y);
        for dx in -1..=1 {
            let cx_i = ix + dx;
            let wx = wrap(cx_i, period_x);
            let jx = hash_u32(wx, wy, seed ^ 0x1357_9bdf) * 0.72 + 0.14;
            let jy = hash_u32(wx, wy, seed ^ 0x2468_ace0) * 0.72 + 0.14;
            let px = (cx_i as f64) + jx;
            let py = (cy_i as f64) + jy;
            let ddx = x - px;
            let ddy = y - py;
            let d2 = ddx * ddx + ddy * ddy;
            let w = (-sharpness * d2).exp();
            let v = hash_u32(wx, wy, seed ^ 0x55aa_33cc) * 2.0 - 1.0;
            let t = hash_u32(wx, wy, seed ^ 0xaa55_cc33) * 2.0 - 1.0;
            w_sum += w;
            val_sum += w * v;
            temp_sum += w * t;
        }
    }
    if w_sum > 1e-12 {
        (val_sum / w_sum, temp_sum / w_sum)
    } else {
        (0.0, 0.0)
    }
}

/// Output of material brushwork sampling at one texel.
pub(crate) struct BrushSample {
    /// Broad stroke value modulation in `[-1, 1]`.
    pub(crate) stroke_val: f32,
    /// Broad stroke warm/cool hue variation in `[-1, 1]`.
    pub(crate) stroke_temp: f32,
    /// Painted dark board/stave/brick seam groove in `[0, 1]`.
    pub(crate) seam_groove: f32,
    /// Subtle bright bevel highlight right next to a board/stave/brick seam in `[0, 1]`.
    pub(crate) seam_rim: f32,
    /// Painted glazed/metallic sheen band in `[-1, 1]`.
    pub(crate) sheen: f32,
}

/// Evaluate directional, stroke-scale brushwork aligned to the chart's long axis (zero sub-stroke noise).
#[allow(clippy::too_many_arguments)]
pub(crate) fn sample_brushwork(
    base: BaseMaterial,
    is_plain_fallback: bool,
    mortar: bool,
    cu: f64,
    cv: f64,
    u_span: f64,
    v_span: f64,
    periodic_u: bool,
    is_end_face: bool,
    scale: f64,
    seed: u32,
) -> BrushSample {
    let inv_scale = 1.0 / scale.clamp(0.25, 4.0);
    // On upright cylindrical/lathe wood (e.g. bucket staves, barrels), grain & stave seams run
    // vertically along `v`, while on all other charts brushwork aligns to the chart's long axis.
    let long_is_u = if periodic_u && base.is_wood() {
        false
    } else {
        u_span >= v_span
    };
    let (s_long, s_short, long_span, short_span, periodic_long, periodic_short) = if long_is_u {
        (cu, cv, u_span, v_span, periodic_u, false)
    } else {
        (cv, cu, v_span, u_span, false, periodic_u)
    };

    // On large flat faces (wide in BOTH dimensions, e.g. plinth walls, stone slabs, axe blades,
    // tabletops — NOT narrow hoops/straps/rims), scale brushwork down in frequency proportionally
    // with face size, stretch strokes further along the face's long direction, and sharpen dab
    // edges so big surfaces show bold, sparse painted strokes rather than airbrushing.
    let face_min = long_span.min(short_span);
    let face_geom = (long_span * short_span).sqrt();
    let width_gate = ((face_min - 0.12) / 0.10).clamp(0.0, 1.0);
    let large_t = if !periodic_u {
        (((face_geom - 0.24) / 0.65).clamp(0.0, 1.0)) * width_gate
    } else {
        0.0
    };
    let face_freq_mul = if large_t > 0.0 {
        (0.26 / face_geom.max(0.26)).powf(0.55).clamp(0.32, 1.0)
    } else {
        1.0
    };
    let long_freq_mul = face_freq_mul * (1.0 - 0.24 * large_t);
    let short_freq_mul = face_freq_mul;
    let sharp_boost = 3.2 * large_t;
    let bold_boost = (1.0 + 0.26 * large_t) as f32;

    // Sample discrete painterly brush dabs stretched along `(long, short)` with seamless periodic wrapping.
    let dabs = |freq_long: f64, freq_short: f64, warp_short: f64, sharp: f64, sd: u32| -> (f64, f64) {
        let fl = freq_long * inv_scale * long_freq_mul;
        let fs = freq_short * inv_scale * short_freq_mul;
        let (x, px) = if periodic_long {
            let p = (long_span * fl).round().max(2.0) as i32;
            ((s_long / long_span) * (p as f64), p)
        } else {
            (s_long * fl, 0)
        };
        let (y, py) = if periodic_short {
            let p = (short_span * fs).round().max(2.0) as i32;
            (((s_short + warp_short) / short_span) * (p as f64), p)
        } else {
            ((s_short + warp_short) * fs, 0)
        };
        brush_dab_field(x, y, px, py, sharp + sharp_boost, sd)
    };

    let smooth_wave = |freq_long: f64, freq_short: f64, sd: u32| -> f64 {
        let fl = freq_long * inv_scale;
        let fs = freq_short * inv_scale;
        let (x, px) = if periodic_long {
            let p = (long_span * fl).round().max(2.0) as i32;
            ((s_long / long_span) * (p as f64), p)
        } else {
            (s_long * fl, 0)
        };
        let (y, py) = if periodic_short {
            let p = (short_span * fs).round().max(2.0) as i32;
            ((s_short / short_span) * (p as f64), p)
        } else {
            (s_short * fs, 0)
        };
        periodic_noise_2d(x, y, px, py, sd)
    };

    if is_plain_fallback {
        let (v1, t1) = dabs(6.0, 18.0, 0.0, 9.5, seed ^ 0x11);
        return BrushSample {
            stroke_val: (v1 as f32 * bold_boost).clamp(-1.0, 1.0),
            stroke_temp: t1 as f32,
            seam_groove: 0.0,
            seam_rim: 0.0,
            sheen: 0.0,
        };
    }

    match base {
        BaseMaterial::Oak | BaseMaterial::Pine | BaseMaterial::WeatheredWood | BaseMaterial::Bark => {
            if is_end_face && !periodic_u {
                // Clean painted concentric growth rings + broad dabs (no fine noise)
                let du = cu - u_span * 0.5;
                let dv = cv - v_span * 0.5;
                let r = du.hypot(dv) * inv_scale;
                let wob = periodic_noise_2d(cu * 5.0, cv * 5.0, 0, 0, seed ^ 0x101) * 0.012;
                let ring_s = ((r + wob) * 28.0 * PI).sin();
                let ring_line = smoothstep_f32(0.72, 0.94, ring_s.abs() as f32) * ring_s.signum() as f32;
                let (dv_dab, dt_dab) = brush_dab_field(cu * 14.0, cv * 14.0, 0, 0, 9.0, seed ^ 0x102);
                return BrushSample {
                    stroke_val: (dv_dab as f32 * 0.65 - ring_line * 0.45).clamp(-1.0, 1.0),
                    stroke_temp: dt_dab as f32,
                    seam_groove: 0.0,
                    seam_rim: 0.0,
                    sheen: 0.0,
                };
            }

            // 1. Stave / plank seams so cylindrical staves and wide boards read as separate pieces
            let mut seam_groove = 0.0_f32;
            let mut seam_rim = 0.0_f32;
            let mut plank_val_shift = 0.0_f64;
            let mut plank_temp_shift = 0.0_f64;
            let mut plank_grain_off = 0.0_f64;

            if periodic_short && short_span >= 0.25 {
                // Cylindrical wooden staves (e.g. water bucket): ~7 cm per stave, exact integer wrap
                let n_staves = (short_span / (0.068 * scale)).round().clamp(8.0, 20.0);
                let n_staves_i = n_staves as i32;
                let stave_pos = (s_short / short_span) * n_staves;
                let stave_idx = (stave_pos.floor() as i32).rem_euclid(n_staves_i);
                let frac = stave_pos.fract(); // [0, 1) across this stave
                let dist_edge_m = frac.min(1.0 - frac) * (short_span / n_staves);

                // Subtle brokenness along the stave seam line so it reads hand-painted
                let seam_wob = (smooth_wave(4.5, 0.0, seed ^ 0x241) - 0.5) * 0.0014;
                let d_seam = (dist_edge_m + seam_wob).max(0.0) as f32;
                seam_groove = smoothstep_f32(0.0042, 0.0008, d_seam);
                // Crisp catch-light stroke right on the bevel just beside the dark stave seam
                if frac > 0.04 && frac < 0.22 {
                    seam_rim = smoothstep_f32(0.011, 0.0045, d_seam) * smoothstep_f32(0.0025, 0.0048, d_seam);
                }
                plank_val_shift = (hash_u32(stave_idx, 17, seed ^ 0x251) * 2.0 - 1.0) * 0.42;
                plank_temp_shift = (hash_u32(stave_idx, 31, seed ^ 0x252) * 2.0 - 1.0) * 0.65;
                plank_grain_off = hash_u32(stave_idx, 47, seed ^ 0x253) * 1.7;
            } else if !periodic_short && short_span >= 0.21 {
                // Wide flat wood boards (e.g. shelf top/boards): 2-3 clean painted planks
                let n_planks = (short_span / (0.12 * scale)).round().clamp(2.0, 4.0);
                let plank_pos = (s_short / short_span) * n_planks;
                let plank_idx = plank_pos.floor() as i32;
                let frac = plank_pos.fract();
                // Only draw interior seams between planks (not on outer board border)
                let near_lo = plank_idx > 0 && frac < 0.14;
                let near_hi = (plank_idx as f64) < (n_planks - 1.0) && frac > 0.86;
                if near_lo || near_hi {
                    let dist_edge_m = frac.min(1.0 - frac) * (short_span / n_planks);
                    let seam_wob = (smooth_wave(3.5, 0.0, seed ^ 0x261) - 0.5) * 0.0014;
                    let d_seam = (dist_edge_m + seam_wob).max(0.0) as f32;
                    seam_groove = smoothstep_f32(0.0038, 0.0006, d_seam) * 0.85;
                    if near_lo {
                        seam_rim = smoothstep_f32(0.010, 0.004, d_seam) * smoothstep_f32(0.002, 0.0045, d_seam);
                    }
                }
                plank_val_shift = (hash_u32(plank_idx, 19, seed ^ 0x262) * 2.0 - 1.0) * 0.28;
                plank_temp_shift = (hash_u32(plank_idx, 37, seed ^ 0x263) * 2.0 - 1.0) * 0.45;
                plank_grain_off = hash_u32(plank_idx, 53, seed ^ 0x264) * 1.9;
            }

            // 2. Broad 3 cm x 18 cm painterly brush dabs along the grain (zero fine noise!)
            let gentle_sway = (smooth_wave(2.2, 6.0, seed ^ 0x201) - 0.5) * 0.018;
            let (dab_v, dab_t) = dabs(4.2, 19.0, gentle_sway, 10.5, seed ^ 0x202);

            // 3. Wood grain drawn as a FEW clean, flowing painted lines (~3-4 lines per 10 cm, NOT photo noise)
            let grain_period_m = 0.032 * scale;
            let g_phase = if periodic_short {
                let n_lines = (short_span / grain_period_m).round().max(4.0);
                ((s_short + gentle_sway) / short_span) * n_lines * 2.0 * PI + plank_grain_off
            } else {
                ((s_short + gentle_sway) / grain_period_m) * 2.0 * PI + plank_grain_off
            };
            let g_wave = g_phase.sin() as f32;
            // Crisp dark painted grain ribbon + subtle bright highlight beside it
            let dark_line = smoothstep_f32(0.74, 0.95, g_wave) * 0.68;
            let light_line = smoothstep_f32(0.76, 0.96, -g_wave) * 0.38;
            // Gently break grain lines along their length so they look brushed, not ruled
            let line_break = (0.52 + 0.48 * smooth_wave(3.8, 12.0, seed ^ 0x205)) as f32;
            let grain_lines = (light_line - dark_line) * line_break;

            // 4. Small, rare oval knot eye (<= 14% of 0.38 m cells, ~1.2 cm x 2.6 cm crisp rings)
            let mut knot_delta = 0.0_f32;
            if !periodic_short {
                let kx_cell = (s_long / (0.38 * scale)).floor() as i32;
                let ky_cell = (s_short / (0.28 * scale)).floor() as i32;
                let k_chance = hash_u32(kx_cell, ky_cell, seed ^ 0x277);
                if k_chance < 0.14 {
                    let kcx = (kx_cell as f64 + 0.25 + 0.5 * hash_u32(kx_cell, ky_cell, seed ^ 0x278)) * 0.38 * scale;
                    let kcy = (ky_cell as f64 + 0.25 + 0.5 * hash_u32(kx_cell, ky_cell, seed ^ 0x279)) * 0.28 * scale;
                    let dx_k = (s_long - kcx) / (0.015 * scale);
                    let dy_k = (s_short - kcy) / (0.007 * scale);
                    let r_k = dx_k.hypot(dy_k) as f32;
                    if r_k < 1.35 {
                        let ring = ((r_k * 5.0).cos() * 0.5 + 0.5) * smoothstep_f32(1.35, 0.2, r_k);
                        knot_delta = -0.34 * ring;
                    }
                }
            }

            let val = ((dab_v as f32 * 0.66) * bold_boost + plank_val_shift as f32 + grain_lines + knot_delta)
                .clamp(-1.0, 1.0);
            let temp = (dab_t * 0.68 + plank_temp_shift * 0.32).clamp(-1.0, 1.0) as f32;
            BrushSample {
                stroke_val: val,
                stroke_temp: temp,
                seam_groove,
                seam_rim,
                sheen: 0.0,
            }
        }
        BaseMaterial::Steel | BaseMaterial::CastIron | BaseMaterial::Brass | BaseMaterial::Copper => {
            // Bold directional painterly metal streaks (~6:1); broad specular sheen is computed in 3D world space
            // so curved hoops and rings never show a sheen discontinuity across chart boundaries.
            let (s1, t1) = dabs(4.0, 24.0, 0.0, 10.5, seed ^ 0x301);
            let (s2, _) = dabs(2.4, 13.0, 0.0, 8.5, seed ^ 0x302);
            let val = ((s1 * 0.62 + s2 * 0.38) as f32 * bold_boost).clamp(-1.0, 1.0);
            BrushSample {
                stroke_val: val,
                stroke_temp: t1 as f32,
                seam_groove: 0.0,
                seam_rim: 0.0,
                sheen: 0.0,
            }
        }
        BaseMaterial::Skin => {
            // Soft painterly flesh blending: broad smooth warm/cool strokes, no harsh weave
            let (p1, t1) = dabs(4.5, 11.0, 0.0, 6.0, seed ^ 0x451);
            let (p2, t2) = dabs(9.0, 6.0, 0.0, 5.0, seed ^ 0x452);
            BrushSample {
                stroke_val: ((p1 * 0.65 + p2 * 0.35) * 0.45).clamp(-1.0, 1.0) as f32,
                stroke_temp: ((t1 * 0.60 + t2 * 0.40) * 0.70 + 0.12).clamp(-1.0, 1.0) as f32,
                seam_groove: 0.0,
                seam_rim: 0.0,
                sheen: 0.0,
            }
        }
        BaseMaterial::Cloth | BaseMaterial::Linen | BaseMaterial::Leather => {
            // Visible painterly crisscross brush dabs; slightly tighter on narrow straps/ropes
            let narrow_mul = if short_span < 0.14 { 1.35 } else { 1.0 };
            let (p1, t1) = dabs(6.5 * narrow_mul, 20.0 * narrow_mul, 0.0, 10.5, seed ^ 0x401);
            let (p2, t2) = dabs(20.0 * narrow_mul, 6.5 * narrow_mul, 0.0, 10.5, seed ^ 0x402);
            let val = (p1 * 0.66 + p2 * 0.34).clamp(-1.0, 1.0) as f32;
            let temp = (t1 * 0.65 + t2 * 0.35).clamp(-1.0, 1.0) as f32;
            BrushSample {
                stroke_val: val,
                stroke_temp: temp,
                seam_groove: 0.0,
                seam_rim: 0.0,
                sheen: 0.0,
            }
        }
        BaseMaterial::Silk => {
            // Long, flowing painterly silk strokes with soft luminous sheen
            let sway = (smooth_wave(2.5, 5.0, seed ^ 0x411) - 0.5) * 0.015;
            let (p1, t1) = dabs(4.8, 24.0, sway, 9.5, seed ^ 0x412);
            let (p2, t2) = dabs(9.0, 18.0, -sway * 0.5, 8.5, seed ^ 0x413);
            let sheen_band = smoothstep_f32(0.28, 0.80, p1 as f32) * 0.55;
            BrushSample {
                stroke_val: (p1 * 0.72 + p2 * 0.28).clamp(-1.0, 1.0) as f32,
                stroke_temp: (t1 * 0.70 + t2 * 0.30).clamp(-1.0, 1.0) as f32,
                seam_groove: 0.0,
                seam_rim: 0.0,
                sheen: sheen_band,
            }
        }
        BaseMaterial::Wool => {
            // Soft, cozy short painterly dabs with gentle warm/cool felted loft
            let (p1, t1) = dabs(8.5, 13.0, 0.0, 7.5, seed ^ 0x421);
            let (p2, t2) = dabs(14.0, 8.5, 0.0, 7.5, seed ^ 0x422);
            BrushSample {
                stroke_val: (p1 * 0.58 + p2 * 0.42).clamp(-1.0, 1.0) as f32,
                stroke_temp: (t1 * 0.55 + t2 * 0.45).clamp(-1.0, 1.0) as f32,
                seam_groove: 0.0,
                seam_rim: 0.0,
                sheen: 0.0,
            }
        }
        BaseMaterial::Canvas => {
            // Sturdy duck-weave painterly warp & weft strokes
            let narrow_mul = if short_span < 0.14 { 1.30 } else { 1.0 };
            let (p1, t1) = dabs(7.5 * narrow_mul, 22.0 * narrow_mul, 0.0, 11.0, seed ^ 0x431);
            let (p2, t2) = dabs(22.0 * narrow_mul, 7.5 * narrow_mul, 0.0, 11.0, seed ^ 0x432);
            BrushSample {
                stroke_val: (p1 * 0.62 + p2 * 0.38).clamp(-1.0, 1.0) as f32,
                stroke_temp: (t1 * 0.60 + t2 * 0.40).clamp(-1.0, 1.0) as f32,
                seam_groove: 0.0,
                seam_rim: 0.0,
                sheen: 0.0,
            }
        }
        BaseMaterial::Burlap => {
            // Coarse rustic open-weave painted crosshatch strokes
            let (p1, t1) = dabs(9.0, 26.0, 0.0, 12.0, seed ^ 0x441);
            let (p2, t2) = dabs(26.0, 9.0, 0.0, 12.0, seed ^ 0x442);
            let slub = smoothstep_f32(0.72, 0.94, (p1.abs().max(p2.abs())) as f32) * 0.25;
            BrushSample {
                stroke_val: (p1 * 0.54 + p2 * 0.46).clamp(-1.0, 1.0) as f32,
                stroke_temp: (t1 * 0.52 + t2 * 0.48).clamp(-1.0, 1.0) as f32,
                seam_groove: slub,
                seam_rim: 0.0,
                sheen: 0.0,
            }
        }
        BaseMaterial::Granite
        | BaseMaterial::Sandstone
        | BaseMaterial::Limestone
        | BaseMaterial::Slate
        | BaseMaterial::Soil
        | BaseMaterial::Brick
        | BaseMaterial::Plaster
        | BaseMaterial::Terracotta
        | BaseMaterial::GlazedCeramic => {
            // Broad, organic chunky painterly brush dabs (~3-5 cm on small parts, scaling up to
            // bold sparse strokes along the long axis on large flat stone/plaster/slate faces).
            let dab_warp = (smooth_wave(3.0 * face_freq_mul, 3.0 * face_freq_mul, seed ^ 0x501) - 0.5)
                * (0.022 / face_freq_mul.max(0.32));
            let (d1, t1) = dabs(4.0, 11.0, dab_warp, 7.6, seed ^ 0x502);
            let (d2, t2) = dabs(7.2, 16.5, -dab_warp * 0.6, 8.6, seed ^ 0x503);
            let mut val = (((d1 * (0.68 + 0.14 * large_t)) + d2 * (0.32 - 0.14 * large_t)) as f32)
                * bold_boost;
            let mut temp = (t1 * 0.72 + t2 * 0.28) as f32;
            let mut seam_groove = 0.0_f32;
            let mut seam_rim = 0.0_f32;
            let mut sheen = 0.0_f32;

            if base == BaseMaterial::GlazedCeramic {
                // Glazed highlight sheen is computed in 3D world space in synthesize_painted_texel_full
                sheen = 0.0;
            }
            if base == BaseMaterial::Brick && mortar {
                let row_h = 0.075 * scale;
                let row_f = (cv / row_h).fract();
                let row_idx = (cv / row_h).floor() as i32;
                let brick_w = 0.21 * scale;
                let off = if (row_idx & 1) == 0 { 0.0 } else { 0.5 };
                let col_pos = cu / brick_w + off;
                let col_idx = col_pos.floor() as i32;
                let col_f = col_pos.fract();
                let dist_row = row_f.min(1.0 - row_f) as f32;
                let dist_col = col_f.min(1.0 - col_f) as f32;
                let mort = smoothstep_f32(0.08, 0.02, dist_row).max(smoothstep_f32(0.04, 0.01, dist_col));
                seam_groove = mort * 0.85;
                if row_f > 0.08 && row_f < 0.22 {
                    seam_rim = smoothstep_f32(0.22, 0.10, row_f as f32) * 0.6;
                }
                let bv = (hash_u32(col_idx, row_idx, seed ^ 0x506) * 2.0 - 1.0) as f32;
                let bt = (hash_u32(col_idx, row_idx, seed ^ 0x507) * 2.0 - 1.0) as f32;
                val = (val * 0.65 + bv * 0.45).clamp(-1.0, 1.0);
                temp = (temp * 0.6 + bt * 0.4).clamp(-1.0, 1.0);
            }
            BrushSample {
                stroke_val: val.clamp(-1.0, 1.0),
                stroke_temp: temp.clamp(-1.0, 1.0),
                seam_groove,
                seam_rim,
                sheen,
            }
        }
        BaseMaterial::Glass | BaseMaterial::FrostedGlass => {
            if base == BaseMaterial::Glass {
                // Crisp hand-painted glass diagonal reflection streaks with gentle brush-edge breakup
                let (d1, t1) = dabs(3.4, 11.0, 0.0, 6.2, seed ^ 0x611);
                let u_n = (s_long / long_span.max(1e-4)).clamp(0.0, 1.0);
                let v_n = (s_short / short_span.max(1e-4)).clamp(0.0, 1.0);
                let wobble = (d1 as f32) * 0.018;
                let diag = (u_n as f32) * 0.68 + (v_n as f32) * 0.72 + wobble;
                // Keep streaks cleanly framed inside flat panes (taper gently at very corners)
                let end_taper = if !periodic_u {
                    let edge_d = u_n.min(1.0 - u_n).min(v_n).min(1.0 - v_n) as f32;
                    smoothstep_f32(0.04, 0.16, edge_d)
                } else {
                    1.0
                };
                let main_streak = smoothstep_f32(0.075, 0.018, (diag - 0.56).abs()) * end_taper;
                let thin_streak =
                    smoothstep_f32(0.032, 0.008, (diag - 0.72).abs()) * 0.78 * end_taper;
                let sheen = if periodic_u {
                    // On round bottles/flasks, 3D lit-shoulder highlight handles the main seamless glare
                    (smoothstep_f32(0.08, 0.02, ((diag * 1.4).fract() - 0.35).abs()) * 0.35)
                        .clamp(0.0, 1.0)
                } else {
                    (main_streak + thin_streak).clamp(0.0, 1.0)
                };
                BrushSample {
                    stroke_val: (d1 as f32 * 0.25).clamp(-1.0, 1.0),
                    stroke_temp: t1 as f32,
                    seam_groove: 0.0,
                    seam_rim: 0.0,
                    sheen,
                }
            } else {
                // Frosted glass: soft hazy painted brush dabs
                let (d1, t1) = dabs(3.8, 9.0, 0.0, 6.0, seed ^ 0x612);
                let (d2, t2) = dabs(6.5, 14.0, 0.0, 7.0, seed ^ 0x613);
                BrushSample {
                    stroke_val: (d1 * 0.58 + d2 * 0.32).clamp(-1.0, 1.0) as f32,
                    stroke_temp: (t1 * 0.7 + t2 * 0.3).clamp(-1.0, 1.0) as f32,
                    seam_groove: 0.0,
                    seam_rim: 0.0,
                    sheen: 0.18,
                }
            }
        }
        BaseMaterial::Liquid => {
            // Swirling painterly potion/liquid strokes with smooth flow along the horizontal/long axis
            let swirl = (smooth_wave(2.6, 5.0, seed ^ 0x621) - 0.5) * 0.025;
            let (d1, t1) = dabs(3.6, 12.5, swirl, 7.0, seed ^ 0x622);
            let (d2, t2) = dabs(6.2, 18.0, -swirl * 0.5, 8.0, seed ^ 0x623);
            BrushSample {
                stroke_val: (d1 * 0.58 + d2 * 0.34).clamp(-1.0, 1.0) as f32,
                stroke_temp: (t1 * 0.7 + t2 * 0.3).clamp(-1.0, 1.0) as f32,
                seam_groove: 0.0,
                seam_rim: 0.0,
                sheen: 0.22,
            }
        }
    }
}

/// Synthesise one hand-painted sRGB `[0, 1]` texel (compatibility entrypoint using `cavity` for crevice lines).
#[allow(clippy::too_many_arguments)]
pub fn synthesize_painted_texel(
    mat: &MaterialSpec,
    cfg: &PaintedConfig,
    cu: f64,
    cv: f64,
    u_span: f64,
    v_span: f64,
    periodic_u: bool,
    is_end_face: bool,
    world_pos: [f64; 3],
    avg_ndotl: f32,
    ao: f32,
    edge_wear: f32,
    cavity: f32,
    height_m: f32,
    asset_height_m: f32,
    vertex_color_lin: Option<[f32; 3]>,
    seed_i64: i64,
) -> [f32; 3] {
    synthesize_painted_texel_full(
        mat,
        cfg,
        cu,
        cv,
        u_span,
        v_span,
        periodic_u,
        is_end_face,
        world_pos,
        avg_ndotl,
        avg_ndotl,
        ao,
        edge_wear,
        cavity,
        cavity,
        height_m,
        asset_height_m,
        vertex_color_lin,
        seed_i64,
    )
}

/// Full hand-painted sRGB `[0, 1]` texel synthesis with dedicated part-contact `crevice_line` and `normal_y`.
#[allow(clippy::too_many_arguments)]
pub fn synthesize_painted_texel_full(
    mat: &MaterialSpec,
    cfg: &PaintedConfig,
    cu: f64,
    cv: f64,
    u_span: f64,
    v_span: f64,
    periodic_u: bool,
    is_end_face: bool,
    world_pos: [f64; 3],
    avg_ndotl: f32,
    normal_y: f32,
    ao: f32,
    edge_wear: f32,
    cavity: f32,
    crevice_line: f32,
    height_m: f32,
    asset_height_m: f32,
    vertex_color_lin: Option<[f32; 3]>,
    seed_i64: i64,
) -> [f32; 3] {
    synthesize_painted_texel_ex(
        mat,
        cfg,
        cu,
        cv,
        u_span,
        v_span,
        periodic_u,
        is_end_face,
        world_pos,
        avg_ndotl,
        normal_y,
        ao,
        edge_wear,
        cavity,
        crevice_line,
        height_m,
        asset_height_m,
        vertex_color_lin,
        seed_i64,
        None,
    )
}

/// Slice 32: the painted texel of a material with layers, each layer painted in full and laid
/// over the base where its mask (broken into stroke-sized dabs) says. Without layers this is
/// exactly `synthesize_painted_texel_ex`.
#[allow(clippy::too_many_arguments)]
fn synthesize_painted_texel_layered(
    normal: [f32; 3],
    u_m: f64,
    v_m: f64,
    tile_x: Option<f64>,
    mat: &MaterialSpec,
    cfg: &PaintedConfig,
    cu: f64,
    cv: f64,
    u_span: f64,
    v_span: f64,
    periodic_u: bool,
    is_end_face: bool,
    world_pos: [f64; 3],
    avg_ndotl: f32,
    normal_y: f32,
    ao: f32,
    edge_wear: f32,
    cavity: f32,
    crevice_line: f32,
    height_m: f32,
    asset_height_m: f32,
    vertex_color_lin: Option<[f32; 3]>,
    seed_i64: i64,
    image_base_srgb: Option<[f32; 3]>,
) -> [f32; 3] {
    let mut col = synthesize_painted_texel_ex(
        mat, cfg, cu, cv, u_span, v_span, periodic_u, is_end_face, world_pos, avg_ndotl, normal_y, ao,
        edge_wear, cavity, crevice_line, height_m, asset_height_m, vertex_color_lin, seed_i64,
        image_base_srgb,
    );
    if mat.layers.is_empty() {
        return col;
    }
    let ctx = crate::layers::MaskCtx {
        pos: world_pos,
        normal: [normal[0] as f64, normal[1] as f64, normal[2] as f64],
        u_m,
        v_m,
        ao,
        edge: edge_wear,
        cavity,
        tile_x,
        seed: mat.seed as u64,
    };
    for l in &mat.layers {
        let a = crate::layers::painted_alpha(l, &ctx, cfg.strokes as f32);
        if a <= 1e-4 {
            continue;
        }
        let top = synthesize_painted_texel_ex(
            &l.material, cfg, cu, cv, u_span, v_span, periodic_u, is_end_face, world_pos, avg_ndotl,
            normal_y, ao, edge_wear, cavity, crevice_line, height_m, asset_height_m, None, seed_i64,
            None,
        );
        col = lerp_rgb(col, top, a);
    }
    col
}

/// The painted texel, with slice 32's parametric bases adjusted by what they are (painted metal
/// keeps its hue, sheen and subsurface glow, thin-film hues). Older materials pass through.
#[allow(clippy::too_many_arguments)]
fn synthesize_painted_texel_ex(
    mat: &MaterialSpec,
    cfg: &PaintedConfig,
    cu: f64,
    cv: f64,
    u_span: f64,
    v_span: f64,
    periodic_u: bool,
    is_end_face: bool,
    world_pos: [f64; 3],
    avg_ndotl: f32,
    normal_y: f32,
    ao: f32,
    edge_wear: f32,
    cavity: f32,
    crevice_line: f32,
    height_m: f32,
    asset_height_m: f32,
    vertex_color_lin: Option<[f32; 3]>,
    seed_i64: i64,
    image_base_srgb: Option<[f32; 3]>,
) -> [f32; 3] {
    let col = synthesize_painted_texel_core(
        mat, cfg, cu, cv, u_span, v_span, periodic_u, is_end_face, world_pos, avg_ndotl, normal_y, ao,
        edge_wear, cavity, crevice_line, height_m, asset_height_m, vertex_color_lin, seed_i64,
        image_base_srgb,
    );
    match &mat.principled {
        Some(p) if mat.coating.is_none() || mat.coating.is_some_and(|c| c.is_crevice_deposit()) => {
            crate::principled::painted_adjust(p, col, avg_ndotl, normal_y, edge_wear, cfg.strokes as f32)
        }
        _ => col,
    }
}

#[allow(clippy::too_many_arguments)]
fn synthesize_painted_texel_core(
    mat: &MaterialSpec,
    cfg: &PaintedConfig,
    cu: f64,
    cv: f64,
    u_span: f64,
    v_span: f64,
    periodic_u: bool,
    is_end_face: bool,
    world_pos: [f64; 3],
    avg_ndotl: f32,
    normal_y: f32,
    ao: f32,
    edge_wear: f32,
    cavity: f32,
    crevice_line: f32,
    height_m: f32,
    asset_height_m: f32,
    vertex_color_lin: Option<[f32; 3]>,
    seed_i64: i64,
    image_base_srgb: Option<[f32; 3]>,
) -> [f32; 3] {
    let seed = (seed_i64 ^ mat.seed.wrapping_mul(0x9e37_79b9)) as u32;
    let warmth = cfg.warmth as f32;
    let edges_cfg = cfg.edges as f32;
    let strokes_cfg = if image_base_srgb.is_some() {
        (cfg.strokes as f32) * 0.35
    } else {
        cfg.strokes as f32
    };

    // 1. Mid-tone colour from material base/tint + coatings (working in sRGB for clean painterly chroma)
    let auto_blacking = mat.auto_blacking_color();
    let mut base_lin = if auto_blacking.is_some() {
        // Dark metallic tint auto-promoted to a blacking film: keep bare bright metal underneath.
        mat.base.default_color().to_linear_rgb()
    } else {
        mat.effective_base_linear()
    };
    if let Some(vc) = vertex_color_lin {
        if mat.is_plain_color_fallback {
            base_lin = vc;
        } else {
            base_lin = [
                (base_lin[0] * vc[0]).clamp(0.0, 1.0),
                (base_lin[1] * vc[1]).clamp(0.0, 1.0),
                (base_lin[2] * vc[2]).clamp(0.0, 1.0),
            ];
        }
    }
    let base_srgb = if let Some(img_s) = image_base_srgb {
        if let Some(vc) = vertex_color_lin {
            [
                (img_s[0] * linear_to_srgb(vc[0])).clamp(0.0, 1.0),
                (img_s[1] * linear_to_srgb(vc[1])).clamp(0.0, 1.0),
                (img_s[2] * linear_to_srgb(vc[2])).clamp(0.0, 1.0),
            ]
        } else {
            img_s
        }
    } else {
        [
            linear_to_srgb(base_lin[0]),
            linear_to_srgb(base_lin[1]),
            linear_to_srgb(base_lin[2]),
        ]
    };

    // Stroke-scale 3D variation only (no noise finer than a stroke width)
    let stroke_3d = noise_3d(world_pos, 6.5 / mat.scale.clamp(0.25, 4.0), seed ^ 0x701) as f32;
    let macro_3d = noise_3d(world_pos, 3.2 / mat.scale.clamp(0.25, 4.0), seed ^ 0x702) as f32;

    let mut col = base_srgb;
    let mut exposed_metal = mat.is_metallic_effective();
    let mut is_blacked_metal = false;

    // Helper: dark worn blacking film that rubs off convex edges back to bright metal.
    let apply_blacking_film = |black_lin: [f32; 3],
                               bare_srgb: [f32; 3],
                               wear: f32,
                               ew: f32,
                               s3d: f32,
                               m3d: f32|
     -> [f32; 3] {
        // Lift extreme near-black slightly in sRGB so painted light & shadows stay readable
        let raw_srgb = [
            linear_to_srgb(black_lin[0]),
            linear_to_srgb(black_lin[1]),
            linear_to_srgb(black_lin[2]),
        ];
        let [bh, bs, bv] = rgb_to_hsv(raw_srgb);
        let black_srgb = hsv_to_rgb([
            if bs > 0.04 { bh } else { 0.61 },
            bs.clamp(0.06, 0.30),
            bv.clamp(0.17, 0.34),
        ]);
        let eff_wear = wear.max(0.18);
        let edge_pull = ew.powf(0.58) * (0.68 + 0.68 * s3d);
        let patch_pull = (m3d - (1.0 - eff_wear * 0.48)).max(0.0) * 1.15;
        let wear_mask = ((edge_pull * (0.42 + 1.45 * eff_wear)) + patch_pull * eff_wear)
            .clamp(0.0, 1.0);
        lerp_rgb(black_srgb, bare_srgb, smoothstep_f32(0.16, 0.72, wear_mask))
    };

    if let Some(ref auto_col) = auto_blacking {
        col = apply_blacking_film(
            auto_col.to_linear_rgb(),
            base_srgb,
            mat.wear as f32,
            edge_wear,
            stroke_3d,
            macro_3d,
        );
        exposed_metal = true;
        is_blacked_metal = true;
    }

    if let Some(coat) = mat.coating {
        let wear = mat.wear as f32;
        match coat {
            CoatingKind::Paint | CoatingKind::Enamel => {
                let coat_lin = match &mat.coating_tint {
                    Some(c) => c.to_linear_rgb(),
                    None => coat
                        .default_tint_hex()
                        .and_then(|hex| crate::math::Color::parse(hex).ok())
                        .map_or([0.55, 0.20, 0.16], |c| c.to_linear_rgb()),
                };
                let coat_srgb = [
                    linear_to_srgb(coat_lin[0]),
                    linear_to_srgb(coat_lin[1]),
                    linear_to_srgb(coat_lin[2]),
                ];
                let wear_mask = if wear > 1e-3 {
                    let edge_pull = edge_wear.powf(0.65) * (0.65 + 0.70 * stroke_3d);
                    let patch_pull = (macro_3d - (1.0 - wear * 0.55)).max(0.0) * 1.4;
                    ((edge_pull * wear * 1.65) + patch_pull * wear).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                col = lerp_rgb(coat_srgb, base_srgb, smoothstep_f32(0.18, 0.72, wear_mask));
                exposed_metal = mat.base.is_metallic() && wear_mask > 0.38;
            }
            CoatingKind::Blacking => {
                if auto_blacking.is_none() {
                    let black_lin = match &mat.coating_tint {
                        Some(c) => c.to_linear_rgb(),
                        None => coat
                            .default_tint_hex()
                            .and_then(|hex| crate::math::Color::parse(hex).ok())
                            .map_or([0.03, 0.032, 0.036], |c| c.to_linear_rgb()),
                    };
                    col = apply_blacking_film(
                        black_lin,
                        base_srgb,
                        wear,
                        edge_wear,
                        stroke_3d,
                        macro_3d,
                    );
                    exposed_metal = true;
                    is_blacked_metal = true;
                }
            }
            CoatingKind::Varnish => {
                let [h, s, v] = rgb_to_hsv(col);
                let enriched = hsv_to_rgb([h, (s * 1.12).min(0.96), (v * 0.90).max(0.02)]);
                let worn = (edge_wear.powf(0.7) * wear * (0.6 + 0.6 * stroke_3d)).clamp(0.0, 1.0);
                col = lerp_rgb(enriched, base_srgb, worn);
            }
            CoatingKind::Lacquer => {
                // Rich glossy lacquered paint: deepens chroma slightly and adds a crisp painted gloss band on lit shoulders
                let [h, s, v] = rgb_to_hsv(col);
                let enriched = hsv_to_rgb([h, (s * 1.16).min(0.96), (v * 0.92).max(0.02)]);
                let worn = (edge_wear.powf(0.72) * wear * (0.6 + 0.6 * stroke_3d)).clamp(0.0, 1.0);
                col = lerp_rgb(enriched, base_srgb, worn);
            }
            CoatingKind::Rust | CoatingKind::Soot | CoatingKind::Verdigris => {
                let deposit_col: [f32; 3] = match coat {
                    CoatingKind::Rust => [0.58, 0.25, 0.11],
                    CoatingKind::Soot => [0.14, 0.14, 0.20],
                    CoatingKind::Verdigris => [0.24, 0.62, 0.56],
                    _ => unreachable!(),
                };
                let h_low = (1.0 - (height_m / asset_height_m.max(0.1))).clamp(0.0, 1.0);
                let deposit_amt = ((cavity * 0.70 + crevice_line * 0.55 + h_low * 0.30)
                    * (0.55 + 0.60 * stroke_3d)
                    * (0.25 + 0.80 * wear))
                    .clamp(0.0, 0.78);
                col = lerp_rgb(col, deposit_col, deposit_amt);
            }
        }
    }

    // 2. Stroke-scale directional brushwork aligned to the chart's long axis
    let brush = sample_brushwork(
        mat.base,
        mat.is_plain_color_fallback,
        mat.mortar,
        cu,
        cv,
        u_span,
        v_span,
        periodic_u,
        is_end_face,
        mat.scale,
        seed,
    );

    // 3. Bold painted light with real value range + vertical top-to-bottom gradient
    let h_norm = (height_m / asset_height_m.max(0.1)).clamp(0.0, 1.0);
    let raw_lit = (avg_ndotl * 0.74 + (h_norm * 2.0 - 1.0) * 0.26).clamp(-1.0, 1.0);
    let ramp = 0.5 + 0.5 * raw_lit;
    let ramp_smooth = ramp * 0.50 + smoothstep_f32(0.0, 1.0, ramp) * 0.50;
    let light_signed = (ramp_smooth - 0.5) * 2.0; // [-1, +1]

    if mat.base == BaseMaterial::Glass {
        // Keep clear glass body at a cool, translucent mid-light value (~0.56-0.70) so crisp
        // hand-painted white highlight streaks (0.94-0.98) pop cleanly against clear glass.
        let [h, s, _v] = rgb_to_hsv(col);
        let glass_h = if s > 0.05 { h } else { 0.54 };
        let glass_s = s.clamp(0.10, 0.38);
        let glass_v = (0.56 + 0.14 * ramp_smooth).clamp(0.50, 0.72);
        col = hsv_to_rgb([glass_h, glass_s, glass_v]);
    } else if mat.base == BaseMaterial::FrostedGlass {
        let [h, s, _v] = rgb_to_hsv(col);
        let fg_h = if s > 0.05 { h } else { 0.53 };
        let fg_s = s.clamp(0.06, 0.28);
        let fg_v = (0.64 + 0.14 * ramp_smooth).clamp(0.58, 0.80);
        col = hsv_to_rgb([fg_h, fg_s, fg_v]);
    } else if mat.base == BaseMaterial::Liquid {
        // Keep painted potion/liquid richly saturated (avoid washing ruby/emerald/amber into pastel)
        let [h, s, v] = rgb_to_hsv(col);
        let liq_s = (s * 1.12).clamp(0.0, 0.96);
        let liq_v = (v * (0.66 + 0.42 * ramp_smooth)).clamp(0.08, 0.90);
        let liq_h = if light_signed >= 0.0 {
            shift_hue_safe(h, 0.13, light_signed * 0.14 * warmth)
        } else {
            shift_hue_safe(h, 0.65, (-light_signed) * 0.18 * warmth)
        };
        col = hsv_to_rgb([liq_h, liq_s, liq_v]);
    } else {
        col = apply_painterly_light_shift(col, light_signed, warmth);
    }

    // 4. Cool dark AO wash in corners and under overhangs (saturated cool shadow, never muddy grey)
    // Skip heavy AO darkening on clear/frosted glass so panes stay crisp and luminous without edge stipple.
    let ao_strength = match mat.base {
        BaseMaterial::Glass => 0.12,
        BaseMaterial::FrostedGlass => 0.25,
        BaseMaterial::Skin => 0.34,
        BaseMaterial::Liquid => 0.45,
        _ => 1.25,
    };
    let ao_wash = ((1.0 - ao) * ao_strength).clamp(0.0, 1.0);
    if ao_wash > 1e-3 {
        let wash_mod = (0.84 + 0.24 * brush.stroke_val * strokes_cfg).clamp(0.60, 1.15);
        let wash_t = (ao_wash * wash_mod).clamp(0.0, 1.0);
        let [h, s, v] = rgb_to_hsv(col);
        if mat.base == BaseMaterial::Skin {
            // Soft warm subsurface-tinted shadow in facial/body hollows (never cold skull rings).
            let warm_sh = if s > 0.04 {
                shift_hue_safe(h, 0.035, 0.22 * wash_t)
            } else {
                h
            };
            let warm_s = (s * (1.0 + 0.16 * wash_t)).clamp(0.0, 0.92);
            let warm_v = (v * (1.0 - 0.24 * wash_t)).clamp(0.0, 0.96);
            col = hsv_to_rgb([warm_sh, warm_s, warm_v]);
        } else {
            let cool_h = if s > 0.06 {
                shift_hue_safe(h, 0.655, 0.30 * warmth * wash_t)
            } else {
                h
            };
            let cool_s = if s > 0.06 {
                (s * (1.0 + 0.28 * warmth * wash_t)).clamp(0.0, 0.96)
            } else {
                s
            };
            let cool_v = (v * (1.0 - 0.58 * wash_t)).clamp(0.0, 0.95);
            let washed = hsv_to_rgb([cool_h, cool_s, cool_v]);
            let c = warmth * wash_t;
            col = [
                (washed[0] * (1.0 - 0.22 * c)).clamp(0.0, 0.95),
                (washed[1] * (1.0 - 0.09 * c)).clamp(0.0, 0.95),
                (washed[2] * (1.0 + 0.14 * c) + 0.04 * c * v.sqrt()).clamp(0.0, 0.95),
            ];
        }
    }

    // 5. Grime in lower areas and crevices (warm saturated umber/moss strokes, not grey)
    let grime = mat.grime as f32;
    if grime > 1e-3 {
        let h_low = (1.0 - (height_m / (asset_height_m * 0.42).max(0.12))).clamp(0.0, 1.0);
        let grime_amt = ((h_low * 0.68 + cavity * 0.45)
            * (0.60 + 0.45 * macro_3d)
            * grime)
            .clamp(0.0, 0.62);
        let [h, s, v] = rgb_to_hsv(col);
        let grime_h = shift_hue_safe(h, 0.11, 0.25); // warm earthy umber-olive
        let grime_col = hsv_to_rgb([grime_h, (s * 0.92).max(0.24), (v * 0.48).clamp(0.04, 0.36)]);
        col = lerp_rgb(col, grime_col, grime_amt);
    }

    // 6. Visible brushwork: stroke-scale hue and value variation between strokes + 3D seamless metallic/glaze sheen
    if strokes_cfg > 1e-4 {
        let stroke_amp: f32 = if mat.base == BaseMaterial::Skin {
            0.09
        } else if mat.base.is_metallic() {
            0.18
        } else if mat.base.is_wood() || mat.base == BaseMaterial::Bark {
            0.22
        } else if matches!(
            mat.base,
            BaseMaterial::Cloth
                | BaseMaterial::Linen
                | BaseMaterial::Silk
                | BaseMaterial::Wool
                | BaseMaterial::Canvas
                | BaseMaterial::Burlap
                | BaseMaterial::Leather
        ) {
            0.20
        } else {
            0.19
        };
        let [h, s, v] = rgb_to_hsv(col);
        // 3D world-space painterly sheen so curved metal hoops, glazed ceramics, glass, liquids, & lacquer stay seamless
        let lacquer_gloss = if mat.coating == Some(CoatingKind::Lacquer) {
            let intact = (1.0 - (mat.wear as f32) * 0.72).clamp(0.15, 1.0);
            smoothstep_f32(0.28, 0.78, avg_ndotl) * smoothstep_f32(-0.05, 0.60, normal_y) * 0.28 * intact
        } else {
            0.0
        };
        let sheen_3d = if mat.base.is_metallic() {
            let sw = macro_3d * 2.0 - 1.0;
            (smoothstep_f32(0.22, 0.74, sw) - smoothstep_f32(0.30, 0.78, -sw) * 0.60) * 0.17
        } else if mat.base == BaseMaterial::Glass {
            // Bold hand-painted glass specular highlight band (crisp diagonal pane strokes & curved bottle glare)
            let lit_band = smoothstep_f32(0.56, 0.86, avg_ndotl)
                * smoothstep_f32(-0.15, 0.55, normal_y)
                * (0.72 + 0.28 * stroke_3d);
            let spec_hi = if periodic_u {
                // Curved bottle/flask: crisp painted glare running down the sunlit shoulder
                (lit_band * 0.52 + brush.sheen * 0.26).clamp(0.0, 0.62)
            } else {
                // Flat glass pane: bold diagonal painted sheen strokes
                (brush.sheen * 0.54 + lit_band * 0.14).clamp(0.0, 0.62)
            };
            spec_hi
        } else if mat.base == BaseMaterial::FrostedGlass {
            smoothstep_f32(0.32, 0.82, avg_ndotl) * 0.22 + brush.sheen * 0.10
        } else if mat.base == BaseMaterial::Liquid {
            // Bright painted meniscus highlight near top-lit shoulder (keeps body jewel-saturated)
            let meniscus =
                smoothstep_f32(0.22, 0.78, avg_ndotl) * smoothstep_f32(0.35, 0.88, normal_y) * 0.24;
            meniscus + brush.sheen * 0.06
        } else if mat.base == BaseMaterial::GlazedCeramic {
            let sw = macro_3d * 2.0 - 1.0;
            let band = smoothstep_f32(0.24, 0.74, sw) * 0.15;
            let shoulder =
                smoothstep_f32(0.15, 0.72, avg_ndotl) * smoothstep_f32(0.0, 0.55, normal_y) * 0.22;
            band + shoulder
        } else {
            brush.sheen * 0.15
        } + lacquer_gloss;
        let dv = (brush.stroke_val * stroke_amp + sheen_3d)
            * strokes_cfg
            * (0.35 + 0.65 * v.sqrt());
        let new_v = if mat.base == BaseMaterial::Glass {
            (v + dv).clamp(0.015, 0.99)
        } else {
            (v + dv).clamp(0.015, 0.96)
        };
        // Gentle warm/cool hue swing between neighbouring brush dabs (keeps palette lively & saturated)
        let hue_swing = (brush.stroke_temp * 0.042 + brush.stroke_val * 0.015) * strokes_cfg * (0.45 + 0.55 * warmth);
        let new_h = if s > 0.08 {
            (h + hue_swing).rem_euclid(1.0)
        } else {
            h
        };
        let new_s = if mat.base == BaseMaterial::Glass && sheen_3d > 0.18 {
            // Painted white/pale-sky glass highlight strokes stay clean and bright
            (s * (1.0 - smoothstep_f32(0.18, 0.52, sheen_3d) * 0.78)).clamp(0.02, 0.96)
        } else if s > 0.08 {
            (s * (1.0 - dv * 0.18 + brush.stroke_temp.abs() * 0.08 * strokes_cfg)).clamp(0.06, 0.96)
        } else {
            s
        };
        let stroked = hsv_to_rgb([new_h, new_s, new_v]);
        // Subtle warm/cool stroke temperature tint in RGB (safe for grey/iron too)
        let t_shift = brush.stroke_temp * 0.032 * strokes_cfg * warmth * v.sqrt();
        let max_c = if mat.base == BaseMaterial::Glass {
            0.99
        } else {
            0.97
        };
        col = [
            (stroked[0] + t_shift).clamp(0.0, max_c),
            (stroked[1] + t_shift * 0.35).clamp(0.0, max_c),
            (stroked[2] - t_shift * 0.90).clamp(0.0, max_c),
        ];
    }

    // 7. Thin dark painted crevice lines where parts meet or staves/planks divide
    // Skip ink-dark crevice lines on transparent glass, liquids, and human skin (prevents skull rings).
    if !mat.base.is_transparent() && mat.base != BaseMaterial::Skin {
        let crev_break = (0.76 + 0.30 * stroke_3d).clamp(0.55, 1.05);
        let contact_line = smoothstep_f32(0.18, 0.76, crevice_line) * crev_break;
        let board_line = brush.seam_groove * (0.45 + 0.55 * strokes_cfg);
        let dark_line = contact_line.max(board_line).clamp(0.0, 0.92);
        if dark_line > 1e-3 {
            let [h, s, v] = rgb_to_hsv(col);
            let line_h = if s > 0.06 {
                shift_hue_safe(h, 0.66, 0.25 * warmth)
            } else {
                h
            };
            let line_s = if s > 0.06 {
                (s * (1.0 + 0.26 * warmth)).clamp(0.0, 0.96)
            } else {
                s
            };
            let line_v = (v * 0.21).clamp(0.02, 0.27);
            let base_line = hsv_to_rgb([line_h, line_s, line_v]);
            let line_col = [
                (base_line[0] * (1.0 - 0.18 * warmth)).clamp(0.01, 0.28),
                (base_line[1] * (1.0 - 0.08 * warmth)).clamp(0.01, 0.28),
                (base_line[2] * (1.0 + 0.16 * warmth) + 0.025 * warmth).clamp(0.01, 0.32),
            ];
            col = lerp_rgb(col, line_col, dark_line * 0.85);
        }
    }

    // 8. Bright, slightly broken edge strokes along convex edges (strongest on metal & top edges of wood)
    if edges_cfg > 1e-4 {
        let is_metal = exposed_metal || mat.base.is_metallic();
        let is_wood = mat.base.is_wood() || mat.base == BaseMaterial::Bark;
        // Keep edge strokes thin and crisp (especially on tiny metal rivets/studs)
        let ew_crisp = if is_metal {
            smoothstep_f32(0.36, 0.90, edge_wear)
        } else {
            smoothstep_f32(0.28, 0.88, edge_wear)
        };
        // Organic painterly stroke breakup along edges so highlights visibly dash and taper
        let dash_3d = noise_3d(world_pos, 13.5 / mat.scale.clamp(0.25, 4.0), seed ^ 0x709) as f32;
        let edge_dash = smoothstep_f32(0.20, 0.78, dash_3d * 0.65 + (brush.stroke_val * 0.5 + 0.5) * 0.35);
        let edge_breakup = 0.20 + 0.96 * edge_dash;

        let up_factor = ((normal_y * 0.5 + 0.5).clamp(0.0, 1.0) * 0.65 + ramp_smooth * 0.35).clamp(0.0, 1.0);

        let mat_edge_mul: f32 = if is_blacked_metal {
            // Blackened metal wears sharply along convex rims to reveal bright bare metal edges
            1.80
        } else if is_metal {
            1.65
        } else if mat.base == BaseMaterial::Glass {
            1.40
        } else if mat.base == BaseMaterial::FrostedGlass {
            1.15
        } else if is_wood {
            // Strong bright highlights on top/lit wood edges, subtler underneath
            0.50 + 0.90 * up_factor
        } else if mat.base == BaseMaterial::GlazedCeramic {
            1.15
        } else if mat.base == BaseMaterial::Brick && !mat.mortar {
            // Single kiln-fired mortarless brick: softer warm edge highlight so rounded bricks read individually
            0.62 + 0.35 * up_factor
        } else if matches!(
            mat.base,
            BaseMaterial::Granite
                | BaseMaterial::Sandstone
                | BaseMaterial::Limestone
                | BaseMaterial::Slate
                | BaseMaterial::Brick
                | BaseMaterial::Terracotta
        ) {
            1.02
        } else {
            0.70
        };

        let wear_boost = 1.0 + 0.26 * (mat.wear as f32);
        let light_boost = if is_metal || mat.base == BaseMaterial::Glass {
            0.76 + 0.24 * ramp_smooth
        } else {
            0.46 + 0.54 * up_factor
        };

        let convex_strength =
            (ew_crisp * edge_breakup * mat_edge_mul * wear_boost * light_boost * edges_cfg)
                .clamp(0.0, 0.95);
        let seam_rim_strength =
            (brush.seam_rim * edges_cfg * (0.45 + 0.55 * up_factor) * 0.62).clamp(0.0, 0.62);
        let total_edge = convex_strength.max(seam_rim_strength);

        if total_edge > 1e-3 {
            let [h, s, v] = rgb_to_hsv(col);
            let edge_col = if is_metal {
                // Crisp luminous metallic rim highlight (warm silver on iron/steel, bright gold on brass)
                // NEVER sweeps cool blue-grey through magenta!
                let is_warm_metal = matches!(mat.base, BaseMaterial::Brass | BaseMaterial::Copper);
                if is_warm_metal {
                    let eh = shift_hue_safe(h, 0.13, 0.28 * warmth);
                    let es = (s * 0.58).clamp(0.14, 0.65);
                    let ev = (v * 0.30 + 0.68).clamp(0.78, 0.98);
                    hsv_to_rgb([eh, es, ev])
                } else {
                    // Cool/neutral iron or steel -> bright sunlit silver-pewter glint
                    let rim_v = (v * 0.32 + 0.62).clamp(0.74, 0.96);
                    [
                        (rim_v * (0.98 + 0.02 * warmth)).clamp(0.0, 0.98),
                        (rim_v * (0.99 + 0.01 * warmth)).clamp(0.0, 0.98),
                        (rim_v * (1.00 - 0.04 * warmth)).clamp(0.0, 0.98),
                    ]
                }
            } else if mat.base == BaseMaterial::Glass {
                [0.93, 0.97, 0.99]
            } else {
                // Warm sunlit worn edge stroke keeping hue vivid and opposite-hue safe
                let eh = shift_hue_safe(h, 0.12, 0.28 * warmth);
                let es = (s * 0.78).clamp(0.06, 0.88);
                let ev = (v * 0.44 + 0.48).clamp(0.56, 0.95);
                let base_e = hsv_to_rgb([eh, es, ev]);
                [
                    (base_e[0] + 0.04 * warmth * (1.0 - base_e[0])).clamp(0.0, 0.96),
                    (base_e[1] + 0.025 * warmth * (1.0 - base_e[1])).clamp(0.0, 0.96),
                    (base_e[2] * (1.0 - 0.03 * warmth)).clamp(0.0, 0.96),
                ]
            };
            let blend_cap = if is_metal { 0.86 } else { 0.72 };
            col = lerp_rgb(col, edge_col, total_edge * blend_cap);
        }
    }

    [
        col[0].clamp(0.0, 1.0),
        col[1].clamp(0.0, 1.0),
        col[2].clamp(0.0, 1.0),
    ]
}

/// Paint cloth wrinkles and twisted rope strands directly into hand-painted sRGB brushwork
/// so folds and helical strands read clearly without a normal map.
fn apply_painted_soft_detail(
    col: &mut [f32; 3],
    sm: &crate::settle::SoftMeshMeta,
    u_raw: f64,
    v_raw: f64,
    warmth: f32,
    strokes_cfg: f32,
) {
    let stroke_mul = 0.55 + 0.60 * strokes_cfg.clamp(0.0, 1.0);

    // 1. Cloth / stuffed drape wrinkles: warm lit fold crests & cool shadowed fold valleys
    if sm.wrinkle_strength > 1e-4 {
        let wn = crate::settle::sample_cloth_wrinkle_normal(
            u_raw,
            v_raw,
            sm.stiffness,
            sm.wrinkle_strength,
            sm.seed,
        );
        // Project wrinkle slope along the painted key light direction in tangent space,
        // keeping folds painterly and readable without harsh mottling.
        let fold_slope = (wn[0] * 0.62 + wn[1] * 0.78) * (1.95 * stroke_mul);
        let fold_signed = fold_slope.clamp(-0.52, 0.52);
        if fold_signed.abs() > 1e-3 {
            let [h, s, v] = rgb_to_hsv(*col);
            let new_h = if s > 0.05 {
                if fold_signed > 0.0 {
                    shift_hue_safe(h, 0.13, fold_signed * 0.22 * warmth)
                } else {
                    shift_hue_safe(h, 0.65, (-fold_signed) * 0.28 * warmth)
                }
            } else {
                h
            };
            let new_s = if s > 0.05 {
                let s_mod = if fold_signed > 0.0 {
                    1.0 - fold_signed * 0.15
                } else {
                    1.0 + (-fold_signed) * 0.22 * warmth
                };
                (s * s_mod).clamp(0.04, 0.96)
            } else {
                s
            };
            let v_shift = if fold_signed > 0.0 {
                fold_signed * 0.20 * (0.45 + 0.55 * v.sqrt())
            } else {
                fold_signed * 0.28 * v
            };
            let new_v = (v + v_shift).clamp(0.03, 0.96);
            let shifted = hsv_to_rgb([new_h, new_s, new_v]);
            // Add subtle cool shadow / warm highlight tint matching painted lighting
            let t = fold_signed * 0.042 * warmth;
            *col = [
                (shifted[0] + t).clamp(0.0, 0.97),
                (shifted[1] + t * 0.35).clamp(0.0, 0.97),
                (shifted[2] - t * 0.85).clamp(0.0, 0.97),
            ];
        }
    }

    // 2. Laid-rope helical twist: crisp diagonal painted grooves & sunlit strand crests
    if sm.rope_twist > 0.0 && sm.rope_radius > 1e-5 {
        let (albedo_mul, _rough_add, rn) = crate::settle::sample_rope_twist_detail(
            u_raw,
            v_raw,
            sm.rope_radius,
            sm.rope_twist,
            sm.seed,
        );
        let strand_h = ((albedo_mul - 0.74) / 0.34).clamp(0.0, 1.0);
        let strand_lit = (rn[0] * 0.66 + rn[1] * 0.75).clamp(-1.0, 1.0);
        let groove = smoothstep_f32(0.45, 0.08, strand_h);
        let crest = smoothstep_f32(0.54, 0.92, strand_h) * (0.58 + 0.42 * strand_lit.max(0.0));
        let [h, s, v] = rgb_to_hsv(*col);

        // Dark cool-umber painted groove between helical strands
        let mut out = *col;
        if groove > 1e-3 {
            let gh = if s > 0.05 {
                shift_hue_safe(h, 0.66, 0.28 * warmth)
            } else {
                h
            };
            let gs = if s > 0.05 {
                (s * (1.0 + 0.26 * warmth)).clamp(0.05, 0.96)
            } else {
                s
            };
            let gv = (v * (0.30 + 0.14 * (1.0 - stroke_mul.min(1.0)))).clamp(0.03, 0.40);
            let groove_col = hsv_to_rgb([gh, gs, gv]);
            out = lerp_rgb(out, groove_col, (groove * 0.84 * stroke_mul).clamp(0.0, 0.88));
        }

        // Warm sunlit highlight stroke along the upper ridge of each rope strand
        if crest > 1e-3 {
            let [ch, cs, cv] = rgb_to_hsv(out);
            let rh = if cs > 0.05 {
                shift_hue_safe(ch, 0.12, 0.30 * warmth)
            } else {
                ch
            };
            let rs = (cs * 0.82).clamp(0.04, 0.94);
            let rv = (cv + 0.22 * crest * stroke_mul).clamp(0.06, 0.96);
            let crest_col = hsv_to_rgb([rh, rs, rv]);
            out = lerp_rgb(out, crest_col, (crest * 0.76).clamp(0.0, 0.82));
        }
        *col = out;
    }
}

/// Apply localized `mw.near(...)` deposits (`soot`, `rust`, `verdigris`, `blacking`, etc.) onto a
/// synthesized hand-painted sRGB texel using the exact BVH plume distance (`strictly 0` outside reach).
#[allow(clippy::too_many_arguments)]
fn apply_painted_deposits(
    col: &mut [f32; 3],
    deposits: &[ResolvedDeposit],
    pos: Vec3,
    tile_x: Option<f64>,
    mat_seed: i64,
    avg_ndotl: f32,
    warmth: f32,
    strokes_cfg: f32,
    scale: f64,
) {
    let wp = [pos.x, pos.y, pos.z];
    let light_signed = (avg_ndotl * 0.72).clamp(-1.0, 1.0);
    for (di, dep) in deposits.iter().enumerate() {
        let alpha = dep.eval_alpha(pos, tile_x, mat_seed);
        if alpha <= 1e-4 {
            continue;
        }
        let sd = ((mat_seed as u32) ^ ((di as u32).wrapping_mul(0x9e37_79b9))) ^ 0x5d11_0000;
        let stroke = noise_3d(wp, 7.5 / scale.clamp(0.25, 4.0), sd) as f32;
        let base_dep_srgb: [f32; 3] = match dep.coating {
            CoatingKind::Soot => lerp_rgb([0.10, 0.10, 0.15], [0.18, 0.17, 0.22], stroke),
            CoatingKind::Rust => lerp_rgb([0.50, 0.19, 0.08], [0.68, 0.30, 0.11], stroke),
            CoatingKind::Verdigris => lerp_rgb([0.18, 0.52, 0.46], [0.30, 0.68, 0.60], stroke),
            CoatingKind::Blacking => lerp_rgb([0.15, 0.16, 0.20], [0.23, 0.24, 0.28], stroke),
            other => {
                let lin = deposit_coating_color(other, stroke);
                [
                    linear_to_srgb(lin[0]),
                    linear_to_srgb(lin[1]),
                    linear_to_srgb(lin[2]),
                ]
            }
        };
        let mut lit_dep = apply_painterly_light_shift(base_dep_srgb, light_signed * 0.65, warmth);
        // Subtle stroke-scale value breakup so painted soot/rust plumes feel brushed
        let dv = (stroke - 0.5) * 0.12 * strokes_cfg;
        for ch in 0..3 {
            lit_dep[ch] = (lit_dep[ch] + dv).clamp(0.02, 0.96);
        }
        let blend = (alpha * 0.92).clamp(0.0, 0.94);
        *col = lerp_rgb(*col, lit_dep, blend);
    }
}

// ---------------------------------------------------------------------------
// Painted style checks: `painted_flat`, `painted_value`, `atlas_seam`
// ---------------------------------------------------------------------------

/// Record painted atlas metrics and run shared UV/budget checks plus `painted_flat`,
/// `painted_value`, and `atlas_seam`.
pub fn apply_painted_checks(
    check: &mut CheckOutput,
    asset: &Asset,
    scene: &SceneMesh,
    painted: &PaintedTextureSet,
    requested_atlas_size: u32,
) {
    let report = painted.report();
    check.texture_bytes = report.total_bytes;
    check.atlas = Some(report);

    // 1. texture_budget
    if let Some(cap) = asset.texture_budget {
        if requested_atlas_size > cap {
            let mut issue = ReportIssue::new(
                "texture_budget",
                format!(
                    "Requested atlas size {} px exceeds asset '{}' texture budget of {} px.",
                    requested_atlas_size, asset.name, cap
                ),
            );
            issue.budget = Some(cap as usize);
            check.warnings.push(issue);
        }
    }

    // 2. uv_stretch & per-part chart/stretch reporting
    for pm in &painted.layout.part_metrics {
        if let Some(pr) = check.parts.get_mut(pm.mesh_idx) {
            pr.uv_charts = Some(pm.charts);
            pr.uv_stretch = Some(round4(pm.max_stretch));
        }
        // Slice 9c: warn on the stretch the eye sees (a fair share of the surface, or a broken chart).
        let vs = crate::uv_visible::VisibleStretch {
            max: pm.max_stretch,
            share_over: painted.layout.visible_stretch.get(pm.mesh_idx).map_or(1.0, |v| v.share_over),
        };
        if vs.warns() {
            let stretch_r = round4(pm.max_stretch);
            let mut issue = ReportIssue::new(
                "uv_stretch",
                crate::uv_visible::uv_stretch_message(&pm.part_name, &vs, "painted brushwork"),
            );
            issue.part = Some(pm.part_name.clone());
            issue.stretch = Some(stretch_r);
            check.warnings.push(issue);
        }
    }

    // 2b. bake_miss: warn when `bake_from(high)` ray casts missed the high-detail mesh.
    for (part_name, missed, total) in &painted.bake_misses {
        if *missed > 0 {
            let pct = if *total > 0 {
                (*missed as f64) * 100.0 / (*total as f64)
            } else {
                100.0
            };
            let mut issue = ReportIssue::new(
                "bake_miss",
                format!(
                    "Part '{}' had {} missed high-to-low bake texel(s) out of {} ({:.1}%); check that the high shape covers the low shape closely.",
                    part_name, missed, total, pct
                ),
            );
            issue.part = Some(part_name.clone());
            check.warnings.push(issue);
        }
    }

    // 3. texel_density
    let mut densities: Vec<f64> = painted
        .layout
        .part_metrics
        .iter()
        .filter(|pm| {
            pm.world_area_m2 > 1e-5
                && pm.texel_density_ppm.is_finite()
                && pm.texel_density_ppm > 0.0
        })
        .map(|pm| pm.texel_density_ppm)
        .collect();
    if !densities.is_empty() {
        densities.sort_by(|a, b| a.total_cmp(b));
        let median = if densities.len() % 2 == 1 {
            densities[densities.len() / 2]
        } else {
            0.5 * (densities[densities.len() / 2 - 1] + densities[densities.len() / 2])
        };
        for pm in &painted.layout.part_metrics {
            if pm.world_area_m2 > 1e-5 && pm.texel_density_ppm < median * 0.5 {
                let ppm_r = round4(pm.texel_density_ppm);
                let mut issue = ReportIssue::new(
                    "texel_density",
                    format!(
                        "Part '{}' has texel density {:.1} px/m, below half the asset median ({:.1} px/m); it may look blurry.",
                        pm.part_name, pm.texel_density_ppm, median
                    ),
                );
                issue.part = Some(pm.part_name.clone());
                issue.texel_density_ppm = Some(ppm_r);
                check.warnings.push(issue);
            }
        }
    }

    // 4. Painted-specific checks
    let painted_issues = run_painted_quality_checks(scene, painted);
    check.warnings.extend(painted_issues);
}

/// Evaluate `painted_flat`, `painted_value`, and `atlas_seam` on a baked `PaintedTextureSet`.
pub fn run_painted_quality_checks(
    scene: &SceneMesh,
    painted: &PaintedTextureSet,
) -> Vec<ReportIssue> {
    let mut warnings = Vec::new();
    let s = painted.size as usize;
    let n_px = s * s;

    // Map each chart_id -> rep_mesh_idx
    let chart_to_rep: Vec<usize> = painted.layout.charts.iter().map(|c| c.rep_mesh_idx).collect();

    // Per-representative-mesh colour statistics (for `painted_flat`) and whole-asset luminance histogram (for `painted_value`).
    let n_meshes = scene.meshes.len();
    let mut sum_rgb = vec![[0.0_f64; 3]; n_meshes];
    let mut sum_sq_rgb = vec![[0.0_f64; 3]; n_meshes];
    let mut count_px = vec![0_usize; n_meshes];

    let mut luma_hist = [0_u64; 256];
    let mut total_covered: u64 = 0;
    let mut luma_sum = 0.0_f64;

    let alpha_opt = painted.base_color_alpha.as_deref();
    for idx in 0..n_px {
        let cid = painted.mask_chart_id[idx];
        if cid < 0 {
            continue;
        }
        if let Some(alpha) = alpha_opt {
            if alpha[idx] < 128 {
                continue;
            }
        }
        let rep_mi = chart_to_rep[cid as usize];
        let p = idx * 3;
        let r = painted.base_color_rgb[p] as f64 / 255.0;
        let g = painted.base_color_rgb[p + 1] as f64 / 255.0;
        let b = painted.base_color_rgb[p + 2] as f64 / 255.0;

        sum_rgb[rep_mi][0] += r;
        sum_rgb[rep_mi][1] += g;
        sum_rgb[rep_mi][2] += b;
        sum_sq_rgb[rep_mi][0] += r * r;
        sum_sq_rgb[rep_mi][1] += g * g;
        sum_sq_rgb[rep_mi][2] += b * b;
        count_px[rep_mi] += 1;

        let luma = (0.2126 * r + 0.7152 * g + 0.0722 * b).clamp(0.0, 1.0);
        let bin = (luma * 255.0).round().clamp(0.0, 255.0) as usize;
        luma_hist[bin] += 1;
        total_covered += 1;
        luma_sum += luma;
    }

    // Map every mesh index to its copy-group representative so copy-group members share stats.
    let mut mesh_to_rep: Vec<usize> = (0..n_meshes).collect();
    for g in &painted.layout.copy_groups {
        for &mi in &g.members {
            mesh_to_rep[mi] = g.rep_mesh_idx;
        }
    }

    // Check 1: `painted_flat` — per part colour RMS deviation (skip intentionally glowing cores)
    for (mi, pm) in scene.meshes.iter().enumerate() {
        if pm.glow.is_some() || pm.materials.iter().any(|m| m.glow.is_some()) {
            continue;
        }
        let rep_mi = mesh_to_rep[mi];
        let cnt = count_px[rep_mi];
        let min_cnt = ((16.0 * (s as f64 / 1024.0).powi(2)).round() as usize).max(4);
        if cnt < min_cnt {
            continue;
        }
        let inv = 1.0 / (cnt as f64);
        let mut var_sum = 0.0_f64;
        for c in 0..3 {
            let mean = sum_rgb[rep_mi][c] * inv;
            let var = (sum_sq_rgb[rep_mi][c] * inv - mean * mean).max(0.0);
            var_sum += var;
        }
        let rms = var_sum.sqrt();
        if rms < PAINTED_FLAT_MIN_RMS {
            let mut issue = ReportIssue::new(
                "painted_flat",
                format!(
                    "Part '{}' has very low painted colour variation (RMS {:.4}, minimum {:.3}); it will read as a flat sticker.",
                    pm.name, rms, PAINTED_FLAT_MIN_RMS
                ),
            );
            issue.part = Some(pm.name.clone());
            warnings.push(issue);
        }
    }

    // Check 1b (slice 39c round 2): `metal_tint` — dark iron that paints pale. On a thin rod, strap
    // or frame nearly every texel is a convex edge, so the metal rim highlight (and blacking worn
    // back to bare metal) covers the part: an alpha tester's cast_iron #33353a came out silver.
    for (mi, pm) in scene.meshes.iter().enumerate() {
        let Some(mat) = pm.materials.iter().find(|m| m.base.is_metallic()) else {
            continue;
        };
        // Only a script that chose a dark colour for its metal: a near-black `tint=` (the tester's case).
        // A blacking coat, plain or with a near-black `coating_tint=`, is not judged: the sea chest's and
        // the village well's iron paint weathered on purpose, and the release goes out mid-alpha.
        let dark = |c: &crate::math::Color| crate::material::linear_luma(c.to_linear_rgb()) < 0.05;
        let meant_dark = mat.tint.as_ref().is_some_and(dark);
        // A near-black tint already warns `metal_tint` from the main checks.
        if !meant_dark || mat.should_warn_metal_tint() {
            continue;
        }
        let rep_mi = mesh_to_rep[mi];
        let cnt = count_px[rep_mi];
        if cnt < 4 {
            continue;
        }
        let inv = 1.0 / (cnt as f64);
        let mean = [sum_rgb[rep_mi][0] * inv, sum_rgb[rep_mi][1] * inv, sum_rgb[rep_mi][2] * inv];
        let luma = 0.2126 * mean[0] + 0.7152 * mean[1] + 0.0722 * mean[2];
        if luma > PAINTED_DARK_METAL_MAX_LUMA {
            let hex = mat.tint.as_ref().map(|c| c.hex.clone()).unwrap_or_else(|| mat.base.default_hex().to_string());
            let mut issue = ReportIssue::new(
                "metal_tint",
                format!(
                    "Part '{}' is dark metal ('{}', {}) but paints pale in the painted style (mean value {:.2}): on a thin part the metal edge highlight covers it. For dark iron in painted, use a non-metal base, mw.base(\"{}\", roughness=0.6, metal=0.0), or a thicker part.",
                    pm.name,
                    mat.base_name(),
                    hex,
                    luma,
                    hex
                ),
            );
            issue.part = Some(pm.name.clone());
            warnings.push(issue);
        }
    }

    // Check 2: `painted_value` — whole-asset value range & darkness check
    if total_covered > 0 {
        let percentile = |frac: f64| -> f64 {
            let target = ((total_covered as f64) * frac).ceil() as u64;
            let mut acc = 0_u64;
            for (bin, &c) in luma_hist.iter().enumerate() {
                acc += c;
                if acc >= target {
                    return bin as f64 / 255.0;
                }
            }
            1.0
        };
        let p05 = percentile(0.05);
        let p95 = percentile(0.95);
        let mean_val = luma_sum / (total_covered as f64);
        let range = p95 - p05;
        let too_dark = p95 < PAINTED_VALUE_MIN_P95 || mean_val < PAINTED_VALUE_MIN_MEAN;
        let too_narrow = range < PAINTED_VALUE_MIN_RANGE;
        if too_dark || too_narrow {
            let reason = match (too_dark, too_narrow) {
                (true, true) => "too dark and too narrow",
                (true, false) => "too dark",
                (false, true) => "too narrow",
                (false, false) => unreachable!(),
            };
            warnings.push(ReportIssue::new(
                "painted_value",
                format!(
                    "Painted values sit in a {} range to read at a distance (p05={:.2}, p95={:.2}, range={:.2}, mean={:.2}).",
                    reason, p05, p95, range, mean_val
                ),
            ));
        }
    }

    // Check 3: `atlas_seam` — colour jumps across chart seams on one surface along shared edges
    let seam_issues = check_atlas_seams(scene, &painted.layout, &painted.base_color_rgb, painted.size);
    warnings.extend(seam_issues);

    warnings
}

#[inline]
fn q3_key(p: Vec3) -> (i64, i64, i64) {
    (
        (p.x * 10000.0).round() as i64,
        (p.y * 10000.0).round() as i64,
        (p.z * 10000.0).round() as i64,
    )
}

#[inline]
fn sample_rgb8_bilinear_srgb(rgb: &[u8], s: usize, u: f64, v: f64) -> [f64; 3] {
    let sf = s as f64;
    let fx = (u.clamp(0.0, 1.0) * sf - 0.5).clamp(0.0, sf - 1.0);
    let fy = (v.clamp(0.0, 1.0) * sf - 0.5).clamp(0.0, sf - 1.0);
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(s - 1);
    let y1 = (y0 + 1).min(s - 1);
    let tx = fx - (x0 as f64);
    let ty = fy - (y0 as f64);

    let px = |x: usize, y: usize| -> [f64; 3] {
        let i = (y * s + x) * 3;
        [
            rgb[i] as f64 / 255.0,
            rgb[i + 1] as f64 / 255.0,
            rgb[i + 2] as f64 / 255.0,
        ]
    };
    let c00 = px(x0, y0);
    let c10 = px(x1, y0);
    let c01 = px(x0, y1);
    let c11 = px(x1, y1);
    let mut out = [0.0_f64; 3];
    for c in 0..3 {
        let top = c00[c] + (c10[c] - c00[c]) * tx;
        let bot = c01[c] + (c11[c] - c01[c]) * tx;
        out[c] = top + (bot - top) * ty;
    }
    out
}

/// Measure colour discontinuities across same-surface chart seams along shared 3D edges.
pub fn check_atlas_seams(
    scene: &SceneMesh,
    layout: &AtlasLayout,
    base_color_rgb: &[u8],
    atlas_size: u32,
) -> Vec<ReportIssue> {
    let mut warnings = Vec::new();
    let s = atlas_size as usize;
    let sf = atlas_size as f64;
    let uv_seam_tol = 1.5 / sf;

    for (mi, pm) in scene.meshes.iter().enumerate() {
        let tris = &pm.triangles;
        if tris.len() < 2 {
            continue;
        }
        let uvs = &layout.atlas_uvs[mi];
        let cids = &layout.tri_chart_id[mi];

        // Index edges by unordered quantized 3D endpoints: (p_lo, p_hi) -> Vec<(tri_idx, v_lo_corner, v_hi_corner)>
        type Key3 = ((i64, i64, i64), (i64, i64, i64));
        let mut edge_map: HashMap<Key3, Vec<(usize, usize, usize)>> =
            HashMap::with_capacity(tris.len() * 2);

        for (ti, tri) in tris.iter().enumerate() {
            for e in 0..3 {
                let c0 = e;
                let c1 = (e + 1) % 3;
                let p0 = q3_key(tri.v[c0]);
                let p1 = q3_key(tri.v[c1]);
                if p0 == p1 {
                    continue;
                }
                let (key, lo_c, hi_c) = if p0 < p1 {
                    ((p0, p1), c0, c1)
                } else {
                    ((p1, p0), c1, c0)
                };
                edge_map.entry(key).or_default().push((ti, lo_c, hi_c));
            }
        }

        let mut seam_jumps: Vec<f64> = Vec::new();

        for entries in edge_map.values() {
            if entries.len() != 2 {
                continue;
            }
            let (ta, a0, a1) = entries[0];
            let (tb, b0, b1) = entries[1];
            let tri_a = &tris[ta];
            let tri_b = &tris[tb];

            // Must lie on one continuous shaded surface (same material & colour):
            // - Flat-shaded parts legitimately change N·L brightness across angled facets (e.g. tapered/bevelled boxes),
            //   so only check seams across coplanar flat faces (`dot >= 0.995`).
            // - Smooth-shaded parts share continuous vertex normals across smooth chart seams (`v_normal dot >= 0.90`).
            if pm.is_smooth {
                if tri_a.normal.dot(tri_b.normal) < 0.85 {
                    continue;
                }
                let vn0 = tri_a.v_normals[a0].dot(tri_b.v_normals[b0]);
                let vn1 = tri_a.v_normals[a1].dot(tri_b.v_normals[b1]);
                if vn0 < 0.90 || vn1 < 0.90 {
                    continue;
                }
            } else if tri_a.normal.dot(tri_b.normal) < 0.995 {
                continue;
            }
            if pm.triangle_material(ta) != pm.triangle_material(tb) || tri_a.color_idx != tri_b.color_idx {
                continue;
            }

            // Must be an atlas seam (either different charts OR UV endpoints separated, e.g. wrap seam)
            let ua0 = uvs[ta][a0];
            let ua1 = uvs[ta][a1];
            let ub0 = uvs[tb][b0];
            let ub1 = uvs[tb][b1];
            let d0 = (ua0[0] - ub0[0]).hypot(ua0[1] - ub0[1]);
            let d1 = (ua1[0] - ub1[0]).hypot(ua1[1] - ub1[1]);
            let is_seam = cids[ta] != cids[tb] || d0 > uv_seam_tol || d1 > uv_seam_tol;
            if !is_seam {
                continue;
            }
            // Slice 35: a seam against a token chart (faces no view sees) cannot be seen.
            if crate::texels::is_token_chart(layout, cids[ta]) || crate::texels::is_token_chart(layout, cids[tb]) {
                continue;
            }

            // Use 1024-equivalent normalized UV spans so seam detection and sampling positions
            // stay invariant across bake qualities (draft / standard / final).
            let norm_sf = 1024.0_f64;
            let edge_norm_a = ((ua1[0] - ua0[0]) * norm_sf).hypot((ua1[1] - ua0[1]) * norm_sf);
            let edge_norm_b = ((ub1[0] - ub0[0]) * norm_sf).hypot((ub1[1] - ub0[1]) * norm_sf);
            if edge_norm_a < 2.0 || edge_norm_b < 2.0 {
                continue;
            }

            let a_opp = 3 - a0 - a1;
            let b_opp = 3 - b0 - b1;
            let ua_opp = uvs[ta][a_opp];
            let ub_opp = uvs[tb][b_opp];

            let alt_norm_a = ((ua_opp[0] - 0.5 * (ua0[0] + ua1[0])) * norm_sf)
                .hypot((ua_opp[1] - 0.5 * (ua0[1] + ua1[1])) * norm_sf);
            let alt_norm_b = ((ub_opp[0] - 0.5 * (ub0[0] + ub1[0])) * norm_sf)
                .hypot((ub_opp[1] - 0.5 * (ub0[1] + ub1[1])) * norm_sf);
            if alt_norm_a < 1.5 || alt_norm_b < 1.5 {
                continue;
            }

            // Compute consistent resolution-independent inward inset toward each triangle's opposite corner
            let inset_a = (0.5 / alt_norm_a.max(1.0)).min(0.18);
            let inset_b = (0.5 / alt_norm_b.max(1.0)).min(0.18);

            for k in 0..5 {
                let t = 0.15 + (k as f64) * 0.175;
                let ea_u = ua0[0] + (ua1[0] - ua0[0]) * t;
                let ea_v = ua0[1] + (ua1[1] - ua0[1]) * t;
                let eb_u = ub0[0] + (ub1[0] - ub0[0]) * t;
                let eb_v = ub0[1] + (ub1[1] - ub0[1]) * t;

                let sa_u = ea_u + (ua_opp[0] - ea_u) * inset_a;
                let sa_v = ea_v + (ua_opp[1] - ea_v) * inset_a;
                let sb_u = eb_u + (ub_opp[0] - eb_u) * inset_b;
                let sb_v = eb_v + (ub_opp[1] - eb_v) * inset_b;

                let ca = sample_rgb8_bilinear_srgb(base_color_rgb, s, sa_u, sa_v);
                let cb = sample_rgb8_bilinear_srgb(base_color_rgb, s, sb_u, sb_v);
                let dist = ((ca[0] - cb[0]).powi(2)
                    + (ca[1] - cb[1]).powi(2)
                    + (ca[2] - cb[2]).powi(2))
                .sqrt();
                seam_jumps.push(dist);
            }
        }

        if seam_jumps.len() >= 3 {
            seam_jumps.sort_by(|a, b| a.total_cmp(b));
            let p90 = seam_jumps[(seam_jumps.len() * 9) / 10];
            let mean = seam_jumps.iter().sum::<f64>() / (seam_jumps.len() as f64);
            if p90 > ATLAS_SEAM_MAX_JUMP && mean > ATLAS_SEAM_MAX_JUMP * 0.72 {
                let mut issue = ReportIssue::new(
                    "atlas_seam",
                    format!(
                        "Part '{}' has a visible painted colour jump across an atlas seam (mean {:.3}, p90 {:.3}, limit {:.2}).",
                        pm.name, mean, p90, ATLAS_SEAM_MAX_JUMP
                    ),
                );
                issue.part = Some(pm.name.clone());
                warnings.push(issue);
            }
        }
    }

    warnings
}

// ---------------------------------------------------------------------------
// Painted maps tile, `--render atlas` chart-outline view, and sheet renderer
// ---------------------------------------------------------------------------

/// Render the `maps` tile for `style="painted"`: the painted base colour atlas with diagnostics.
pub fn render_painted_maps_tile(
    painted: &PaintedTextureSet,
    width: u32,
    height: u32,
) -> RenderedImage {
    let w = width as usize;
    let h = height as usize;
    let mut rgb = vec![34_u8; w * h * 3];

    let pad = (w / 48).max(8);
    let top_bar = (h / 18).max(20);
    let bot_bar = (h / 16).max(20);
    let side = w
        .saturating_sub(pad * 2)
        .min(h.saturating_sub(top_bar + bot_bar + pad * 2))
        .max(16);
    let ix0 = (w.saturating_sub(side)) / 2;
    let iy0 = top_bar + (h.saturating_sub(top_bar + bot_bar + side)) / 2;

    let mode_tag = if painted.config.lit {
        "maps: painted (lit matte)"
    } else {
        "maps: painted (unlit)"
    };
    draw_label_rgb(&mut rgb, w, h, pad, 6, mode_tag, [235, 238, 242]);

    let s = painted.size as usize;
    for dy in 0..side {
        let sy = ((dy * s) / side).min(s - 1);
        for dx in 0..side {
            let sx = ((dx * s) / side).min(s - 1);
            let src = (sy * s + sx) * 3;
            let dst = ((iy0 + dy) * w + (ix0 + dx)) * 3;
            rgb[dst] = painted.base_color_rgb[src];
            rgb[dst + 1] = painted.base_color_rgb[src + 1];
            rgb[dst + 2] = painted.base_color_rgb[src + 2];
        }
    }
    draw_rect_border(&mut rgb, w, h, ix0, iy0, side, side, [86, 92, 102]);

    let rep = painted.report();
    let footer = format!(
        "{}x{}  {} charts  {:.0}% used  {:.0} px/m  {}K",
        rep.size,
        rep.size,
        rep.charts,
        rep.packing_efficiency * 100.0,
        rep.texel_density_ppm,
        (rep.base_color_bytes + 512) / 1024
    );
    draw_label_rgb(
        &mut rgb,
        w,
        h,
        pad,
        h.saturating_sub(bot_bar - 4),
        &footer,
        [192, 200, 210],
    );

    RenderedImage { width, height, rgb }
}

/// Draw a crisp Bresenham line on an RGB8 buffer.
#[allow(clippy::too_many_arguments)]
fn draw_line_rgb(
    rgb: &mut [u8],
    w: usize,
    h: usize,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    col: [u8; 3],
    thick: bool,
) {
    let mut cx = x0;
    let mut cy = y0;
    let dx = (x1 - x0).abs();
    let dy = -(y1 - y0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;

    let mut plot = |px: i32, py: i32| {
        if px >= 0 && py >= 0 && (px as usize) < w && (py as usize) < h {
            let i = ((py as usize) * w + (px as usize)) * 3;
            rgb[i] = col[0];
            rgb[i + 1] = col[1];
            rgb[i + 2] = col[2];
        }
    };

    loop {
        plot(cx, cy);
        if thick {
            plot(cx + 1, cy);
            plot(cx, cy + 1);
        }
        if cx == x1 && cy == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            cx += sx;
        }
        if e2 <= dx {
            err += dx;
            cy += sy;
        }
    }
}

/// Render `--render "atlas"`: the atlas alone with crisp chart outlines, highlighted surface seams,
/// and hatched empty space so wasted area and seams are immediately visible.
pub fn render_atlas_outline_tile(
    scene: &SceneMesh,
    layout: &AtlasLayout,
    base_color_rgb: &[u8],
    mask_chart_id: &[i32],
    atlas_size: u32,
    width: u32,
    height: u32,
) -> RenderedImage {
    let w = width as usize;
    let h = height as usize;
    let mut rgb = vec![28_u8; w * h * 3];

    let pad = (w / 48).max(8);
    let top_bar = (h / 18).max(20);
    let bot_bar = (h / 16).max(20);
    let side = w
        .saturating_sub(pad * 2)
        .min(h.saturating_sub(top_bar + bot_bar + pad * 2))
        .max(16);
    let ix0 = (w.saturating_sub(side)) / 2;
    let iy0 = top_bar + (h.saturating_sub(top_bar + bot_bar + side)) / 2;

    let s = atlas_size as usize;
    let scale = (side as f64) / (s as f64);

    // 1. Draw atlas pixels; mark uncovered wasted space with a subtle dark diagonal hatch
    for dy in 0..side {
        let sy = ((dy * s) / side).min(s - 1);
        for dx in 0..side {
            let sx = ((dx * s) / side).min(s - 1);
            let idx = sy * s + sx;
            let dst = ((iy0 + dy) * w + (ix0 + dx)) * 3;
            if mask_chart_id[idx] >= 0 {
                let src = idx * 3;
                rgb[dst] = base_color_rgb[src];
                rgb[dst + 1] = base_color_rgb[src + 1];
                rgb[dst + 2] = base_color_rgb[src + 2];
            } else {
                let hatch = ((dx + dy) / 6) & 1 == 0;
                let v = if hatch { 44_u8 } else { 32_u8 };
                rgb[dst] = v;
                rgb[dst + 1] = v + 2;
                rgb[dst + 2] = v + 6;
            }
        }
    }

    // 2. Subtle bounding-rect outlines around each packed chart box
    for chart in &layout.charts {
        let rx = ix0 + ((chart.px_x as f64) * scale).floor() as usize;
        let ry = iy0 + ((chart.px_y as f64) * scale).floor() as usize;
        let rw = ((chart.px_w as f64) * scale).ceil().max(2.0) as usize;
        let rh = ((chart.px_h as f64) * scale).ceil().max(2.0) as usize;
        draw_rect_border(
            &mut rgb,
            w,
            h,
            rx.min(ix0 + side - 1),
            ry.min(iy0 + side - 1),
            rw.min((ix0 + side).saturating_sub(rx)),
            rh.min((iy0 + side).saturating_sub(ry)),
            [95, 108, 124],
        );
    }

    // 3. Crisp UV perimeter outlines for every chart (cyan for hard edges, amber-orange for same-surface seams)
    let thick = width >= 800;
    let q_uv = |uv: [f64; 2]| -> (i64, i64) {
        (
            (uv[0] * (atlas_size as f64) * 16.0).round() as i64,
            (uv[1] * (atlas_size as f64) * 16.0).round() as i64,
        )
    };

    // Build 3D edge adjacency per rep mesh so we know which boundary edges are smooth-surface seams
    let mut rep_seen = vec![false; scene.meshes.len()];
    for chart in &layout.charts {
        let mi = chart.rep_mesh_idx;
        if rep_seen[mi] {
            continue;
        }
        rep_seen[mi] = true;
        let pm = &scene.meshes[mi];
        let uvs = &layout.atlas_uvs[mi];

        // Count how many triangles share each 3D edge and whether they form a continuous surface
        type Key3 = ((i64, i64, i64), (i64, i64, i64));
        let mut edge3_smooth: HashMap<Key3, bool> = HashMap::new();
        let mut edge3_tris: HashMap<Key3, Vec<usize>> = HashMap::new();
        for (ti, tri) in pm.triangles.iter().enumerate() {
            for e in 0..3 {
                let p0 = q3_key(tri.v[e]);
                let p1 = q3_key(tri.v[(e + 1) % 3]);
                let k = if p0 <= p1 { (p0, p1) } else { (p1, p0) };
                edge3_tris.entry(k).or_default().push(ti);
            }
        }
        for (k, ts) in &edge3_tris {
            if ts.len() == 2 {
                let smooth = pm.triangles[ts[0]]
                    .normal
                    .dot(pm.triangles[ts[1]].normal)
                    >= 0.85;
                edge3_smooth.insert(*k, smooth);
            }
        }

        // Count UV-space edges inside this mesh; count == 1 means chart boundary edge!
        type KeyUv = ((i64, i64), (i64, i64));
        let mut uv_edge_count: HashMap<KeyUv, (usize, [f64; 2], [f64; 2], bool)> = HashMap::new();
        for (ti, tri) in pm.triangles.iter().enumerate() {
            for e in 0..3 {
                let c0 = e;
                let c1 = (e + 1) % 3;
                let u0 = uvs[ti][c0];
                let u1 = uvs[ti][c1];
                let q0 = q_uv(u0);
                let q1 = q_uv(u1);
                let uk = if q0 <= q1 { (q0, q1) } else { (q1, q0) };
                let p0 = q3_key(tri.v[c0]);
                let p1 = q3_key(tri.v[c1]);
                let pk = if p0 <= p1 { (p0, p1) } else { (p1, p0) };
                let is_smooth_seam = edge3_smooth.get(&pk).copied().unwrap_or(false);
                uv_edge_count
                    .entry(uk)
                    .and_modify(|entry| entry.0 += 1)
                    .or_insert((1, u0, u1, is_smooth_seam));
            }
        }

        // Sort boundary edges deterministically (cyan hard edges first, amber surface seams on top)
        // so atlas outline rendering is 100% byte-for-byte deterministic across runs.
        let mut boundary_edges: Vec<(bool, KeyUv, [f64; 2], [f64; 2])> = uv_edge_count
            .into_iter()
            .filter_map(|(uk, (cnt, u0, u1, is_smooth_seam))| {
                if cnt == 1 {
                    Some((is_smooth_seam, uk, u0, u1))
                } else {
                    None
                }
            })
            .collect();
        boundary_edges.sort_by_key(|&(is_seam, uk, _, _)| (is_seam, uk));

        for (is_smooth_seam, _, u0, u1) in boundary_edges {
            let x0 = ix0 as i32 + (u0[0] * (side as f64)).round() as i32;
            let y0 = iy0 as i32 + (u0[1] * (side as f64)).round() as i32;
            let x1 = ix0 as i32 + (u1[0] * (side as f64)).round() as i32;
            let y1 = iy0 as i32 + (u1[1] * (side as f64)).round() as i32;
            let col = if is_smooth_seam {
                [255, 190, 40] // warm amber: surface UV seam
            } else {
                [40, 232, 255] // crisp cyan: chart outer boundary
            };
            draw_line_rgb(&mut rgb, w, h, x0, y0, x1, y1, col, thick);
        }
    }

    draw_rect_border(&mut rgb, w, h, ix0, iy0, side, side, [110, 118, 130]);

    let eff_pct = layout.packing_efficiency * 100.0;
    let waste_pct = (100.0 - eff_pct).max(0.0);
    let header = format!(
        "atlas  {}x{}  {} charts  {:.0}% used  {:.0}% waste",
        atlas_size,
        atlas_size,
        layout.charts.len(),
        eff_pct,
        waste_pct
    );
    draw_label_rgb(&mut rgb, w, h, pad, 6, &header, [235, 238, 242]);

    let legend = format!(
        "{:.0} px/m  gutter {}px  cyan=chart edge  amber=surface seam",
        layout.texel_density_ppm, layout.gutter_px
    );
    draw_label_rgb(
        &mut rgb,
        w,
        h,
        pad,
        h.saturating_sub(bot_bar - 4),
        &legend,
        [192, 200, 210],
    );

    RenderedImage { width, height, rgb }
}

/// Top-level renderer for `style="painted"` supporting `Sheet`, `View`, `Tile(_)`, `Film(_)`, and `None`.
pub fn render_painted_mode(
    scene: &SceneMesh,
    moved_scene: Option<&SceneMesh>,
    far_scene: Option<&SceneMesh>,
    far_metrics: Option<FarMetrics>,
    painted: &PaintedTextureSet,
    mode: RenderMode,
    beside: Option<&BesideConfig>,
) -> Result<SheetRenderOutput, String> {
    let (out, _) = render_painted_mode_with_optical_stats(
        scene,
        moved_scene,
        far_scene,
        far_metrics,
        painted,
        mode,
        beside,
    )?;
    Ok(out)
}

/// Top-level renderer for `style="painted"` also returning per-view transparent-part coverage
/// statistics for `transparent_inside` when transparent parts are present.
pub fn render_painted_mode_with_optical_stats(
    scene: &SceneMesh,
    moved_scene: Option<&SceneMesh>,
    far_scene: Option<&SceneMesh>,
    far_metrics: Option<FarMetrics>,
    painted: &PaintedTextureSet,
    mode: RenderMode,
    beside: Option<&BesideConfig>,
) -> Result<(SheetRenderOutput, Vec<Vec<TransparentPartViewStat>>), String> {
    if matches!(mode, RenderMode::None) {
        return Ok((
            SheetRenderOutput {
                view: None,
                sheet: None,
                visible_parts: None,
                tile_timings_ms: Vec::new(),
            },
            Vec::new(),
        ));
    }

    let cut_y = scene.cutaway;
    let tile_len = scene.tile;

    if let RenderMode::Tile(kind) = mode {
        if kind.is_moved() && moved_scene.is_none() {
            return Err(format!(
                "render: tile '{}' requested, but asset '{}' has no joints",
                kind.label(),
                scene.asset_name
            ));
        }
        if kind.is_cut() && cut_y.is_none() {
            return Err(format!(
                "render: tile '{}' requested, but asset '{}' has no cutaway",
                kind.label(),
                scene.asset_name
            ));
        }
        if kind.is_far() && far_scene.is_none() {
            return Err(format!(
                "render: tile '{}' requested, but script has no far() function",
                kind.label()
            ));
        }
        if kind.is_tiled() && tile_len.is_none() {
            return Err(format!(
                "render: tile '{}' requested, but asset '{}' has no tile=",
                kind.label(),
                scene.asset_name
            ));
        }
    }

    let channel = if painted.config.lit {
        PbrChannel::MatteLit
    } else {
        PbrChannel::BaseColor
    };
    let maps = painted.render_maps();
    let frame = SceneFrame::from_scenes(scene, moved_scene, 30.0, 1.12);
    let n_parts = scene.meshes.len();
    let mut visible = vec![false; n_parts];
    let mut timings: Vec<(String, f64)> = Vec::new();
    let collect_trans = scene_has_transparent(scene);

    match mode {
        RenderMode::None => unreachable!(),
        RenderMode::View => {
            let t0 = Instant::now();
            let mut trans_stats = if collect_trans {
                vec![TransparentPartViewStat::default(); n_parts]
            } else {
                Vec::new()
            };
            let mut img = render_atlas_view_internal(
                scene,
                &maps,
                None,
                frame,
                PbrCameraKind::Perspective {
                    azimuth_deg: 35.0,
                    elevation_deg: 30.0,
                },
                768,
                768,
                2,
                channel,
                None,
                &[0.0],
                false,
                Some(&mut visible),
                if collect_trans {
                    Some(&mut trans_stats)
                } else {
                    None
                },
            );
            if let Some(b) = beside {
                img = b.prepend_beside(&img);
            }
            timings.push(("view".to_string(), t0.elapsed().as_secs_f64() * 1000.0));
            let per_view_stats = if collect_trans {
                vec![trans_stats]
            } else {
                Vec::new()
            };
            Ok((
                SheetRenderOutput {
                    view: Some(img),
                    sheet: None,
                    visible_parts: None,
                    tile_timings_ms: timings,
                },
                per_view_stats,
            ))
        }
        RenderMode::Tile(kind) => {
            let t0 = Instant::now();
            let mut img = render_single_painted_tile(
                scene,
                moved_scene,
                far_scene,
                far_metrics,
                painted,
                channel,
                frame,
                kind,
                1024,
                1024,
                Some(&mut visible),
                None,
            )?;
            if let Some(b) = beside {
                img = b.prepend_beside(&img);
            }
            timings.push((kind.label().to_string(), t0.elapsed().as_secs_f64() * 1000.0));
            Ok((
                SheetRenderOutput {
                    view: Some(img),
                    sheet: None,
                    visible_parts: None,
                    tile_timings_ms: timings,
                },
                Vec::new(),
            ))
        }
        RenderMode::Focus(part_name) => {
            let t0 = Instant::now();
            let fv = crate::focus_view::resolve_focus_view(scene, &part_name)?;
            let raw = fv.with(|| {
                render_single_painted_tile(
                    scene,
                    moved_scene,
                    far_scene,
                    far_metrics,
                    painted,
                    channel,
                    fv.frame,
                    TileKind::FrontLeft,
                    1024,
                    1024,
                    None,
                    None,
                )
            })?;
            let img = fv.finish(raw, beside);
            timings.push((format!("focus: {part_name}"), t0.elapsed().as_secs_f64() * 1000.0));
            Ok((
                SheetRenderOutput {
                    view: Some(img),
                    sheet: None,
                    visible_parts: None,
                    tile_timings_ms: timings,
                },
                Vec::new(),
            ))
        }
        RenderMode::Film(_) | RenderMode::Films(_) | RenderMode::Clips => Ok((
            SheetRenderOutput {
                view: None,
                sheet: None,
                visible_parts: None,
                tile_timings_ms: Vec::new(),
            },
            Vec::new(),
        )),
        RenderMode::Sheet => {
            let mut specs: Vec<TileKind> = vec![
                TileKind::FrontLeft,
                TileKind::Front,
                TileKind::Left,
                TileKind::BackRight,
                TileKind::Top,
                TileKind::Parts,
            ];
            let has_moved = moved_scene.is_some();
            if has_moved {
                specs.push(TileKind::MovedFrontLeft);
                specs.push(TileKind::MovedLeft);
            }
            let has_cut = cut_y.is_some();
            if has_cut {
                specs.push(TileKind::CutFrontLeft);
                specs.push(TileKind::CutTop);
            }
            let has_tiled = tile_len.is_some();
            if has_tiled {
                specs.push(TileKind::Tiled);
            }

            enum SheetJob {
                View,
                Spec(usize, TileKind),
                TiledBot(f64),
                Maps,
                Atlas,
            }
            let mut jobs: Vec<SheetJob> = Vec::with_capacity(specs.len() + 4);
            jobs.push(SheetJob::View);
            for (si, &kind) in specs.iter().enumerate() {
                jobs.push(SheetJob::Spec(si, kind));
            }
            if let Some(tl) = tile_len {
                jobs.push(SheetJob::TiledBot(tl));
            }
            jobs.push(SheetJob::Maps);
            jobs.push(SheetJob::Atlas);

            let view_slot: Mutex<Option<(RenderedImage, Vec<bool>, f64)>> = Mutex::new(None);
            let tiles_slots: Mutex<
                Vec<Option<(TileKind, Result<RenderedImage, String>, Vec<bool>, f64)>>,
            > = Mutex::new((0..specs.len()).map(|_| None).collect());
            let tiled_bot_slot: Mutex<Option<RenderedImage>> = Mutex::new(None);
            let maps_slot: Mutex<Option<(RenderedImage, f64)>> = Mutex::new(None);
            let atlas_slot: Mutex<Option<(RenderedImage, f64)>> = Mutex::new(None);
            let trans_stats_all: Mutex<Vec<Vec<TransparentPartViewStat>>> = Mutex::new(Vec::new());

            let next_job = AtomicUsize::new(0);
            let n_workers = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(2)
                .clamp(1, PAINTED_MAX_THREADS)
                .min(jobs.len());

            std::thread::scope(|s| {
                let jobs_ref = &jobs;
                let next_ref = &next_job;
                let view_ref = &view_slot;
                let tiles_ref = &tiles_slots;
                let tiled_bot_ref = &tiled_bot_slot;
                let maps_ref = &maps_slot;
                let atlas_ref = &atlas_slot;
                let trans_ref = &trans_stats_all;
                let maps_ctx = &maps;

                for _ in 0..n_workers {
                    s.spawn(move || {
                        set_in_sheet_pool(true);
                        loop {
                            let ji = next_ref.fetch_add(1, Ordering::Relaxed);
                            if ji >= jobs_ref.len() {
                                break;
                            }
                            match jobs_ref[ji] {
                                SheetJob::View => {
                                    let t0 = Instant::now();
                                    let mut v = vec![false; n_parts];
                                    let img = render_atlas_view(
                                        scene,
                                        maps_ctx,
                                        None,
                                        frame,
                                        PbrCameraKind::Perspective {
                                            azimuth_deg: 35.0,
                                            elevation_deg: 30.0,
                                        },
                                        768,
                                        768,
                                        2,
                                        channel,
                                        None,
                                        &[0.0],
                                        false,
                                        Some(&mut v),
                                    );
                                    *view_ref.lock().unwrap() =
                                        Some((img, v, t0.elapsed().as_secs_f64() * 1000.0));
                                }
                                SheetJob::Spec(si, kind) => {
                                    let t0 = Instant::now();
                                    let mut v = vec![false; n_parts];
                                    let track_vis = !matches!(kind, TileKind::Parts | TileKind::Tiled);
                                    let track_trans = collect_trans
                                        && matches!(
                                            kind,
                                            TileKind::FrontLeft
                                                | TileKind::Front
                                                | TileKind::Left
                                                | TileKind::BackRight
                                                | TileKind::Top
                                        );
                                    let mut ts = if track_trans {
                                        vec![TransparentPartViewStat::default(); n_parts]
                                    } else {
                                        Vec::new()
                                    };
                                    let img = render_single_painted_tile(
                                        scene,
                                        moved_scene,
                                        far_scene,
                                        far_metrics,
                                        painted,
                                        channel,
                                        frame,
                                        kind,
                                        512,
                                        512,
                                        if track_vis { Some(&mut v) } else { None },
                                        if track_trans { Some(&mut ts) } else { None },
                                    );
                                    if track_trans {
                                        let mut guard = trans_ref.lock().unwrap();
                                        guard.push(ts);
                                    }
                                    tiles_ref.lock().unwrap()[si] = Some((
                                        kind,
                                        img,
                                        v,
                                        t0.elapsed().as_secs_f64() * 1000.0,
                                    ));
                                }
                                SheetJob::TiledBot(tl) => {
                                    let tiled_frame = SceneFrame {
                                        target: frame.target,
                                        radius: frame.radius + tl,
                                        distance: frame.distance * 1.45,
                                        tan_half_fov: frame.tan_half_fov,
                                        ortho_half_extent: (frame.ortho_half_extent + tl)
                                            .max(tl * 1.6),
                                    };
                                    let mut bot = render_atlas_view(
                                        scene,
                                        maps_ctx,
                                        None,
                                        tiled_frame,
                                        PbrCameraKind::OrthoFront,
                                        512,
                                        512,
                                        2,
                                        channel,
                                        None,
                                        &[-tl, 0.0, tl],
                                        true,
                                        None,
                                    );
                                    draw_badge_label(&mut bot.rgb, 512, 512, 8, 8, "tiled: front");
                                    *tiled_bot_ref.lock().unwrap() = Some(bot);
                                }
                                SheetJob::Maps => {
                                    let t0 = Instant::now();
                                    let img = render_painted_maps_tile(painted, 512, 512);
                                    *maps_ref.lock().unwrap() =
                                        Some((img, t0.elapsed().as_secs_f64() * 1000.0));
                                }
                                SheetJob::Atlas => {
                                    let t0 = Instant::now();
                                    let img = render_atlas_outline_tile(
                                        scene,
                                        &painted.layout,
                                        &painted.base_color_rgb,
                                        &painted.mask_chart_id,
                                        painted.size,
                                        512,
                                        512,
                                    );
                                    *atlas_ref.lock().unwrap() =
                                        Some((img, t0.elapsed().as_secs_f64() * 1000.0));
                                }
                            }
                        }
                        set_in_sheet_pool(false);
                    });
                }
            });

            let (view_img, view_vis, view_ms) = view_slot.into_inner().unwrap().unwrap();
            for i in 0..n_parts {
                visible[i] |= view_vis[i];
            }
            timings.push(("view".to_string(), view_ms));

            let tiles_res: Vec<_> = tiles_slots
                .into_inner()
                .unwrap()
                .into_iter()
                .map(|o| o.unwrap())
                .collect();
            let mut tile_imgs = Vec::with_capacity(tiles_res.len());
            for (kind, img_res, vis, ms) in tiles_res {
                let img = img_res?;
                for i in 0..n_parts {
                    visible[i] |= vis[i];
                }
                timings.push((kind.label().to_string(), ms));
                tile_imgs.push(img);
            }

            let mut it = tile_imgs.into_iter();
            let t_fl = it.next().unwrap();
            let t_f = it.next().unwrap();
            let t_l = it.next().unwrap();
            let t_br = it.next().unwrap();
            let t_top = it.next().unwrap();
            let t_parts = it.next().unwrap();

            let mut cols_data: Vec<(RenderedImage, RenderedImage)> =
                vec![(t_fl, t_br), (t_f, t_top), (t_l, t_parts)];
            if has_moved {
                cols_data.push((it.next().unwrap(), it.next().unwrap()));
            }
            if has_cut {
                cols_data.push((it.next().unwrap(), it.next().unwrap()));
            }
            if has_tiled {
                cols_data.push((it.next().unwrap(), tiled_bot_slot.into_inner().unwrap().unwrap()));
            }

            let (maps_tile, maps_ms) = maps_slot.into_inner().unwrap().unwrap();
            let (atlas_tile, atlas_ms) = atlas_slot.into_inner().unwrap().unwrap();
            timings.push(("maps".to_string(), maps_ms));
            timings.push(("atlas".to_string(), atlas_ms));
            cols_data.push((maps_tile, atlas_tile));

            if crate::cloth::scene_has_cloth_pattern(scene) {
                let t_pat = Instant::now();
                let (pat_top, pat_bot) = crate::cloth::render_pattern_column_tiles(scene, 512);
                timings.push(("pattern".to_string(), t_pat.elapsed().as_secs_f64() * 1000.0));
                cols_data.push((pat_top, pat_bot));
            }

            if let (Some(fs), Some(fm)) = (far_scene, far_metrics) {
                let t_far = Instant::now();
                let (far_top, far_bot) = render_far_column_tiles(scene, fs, None, fm, 512);
                timings.push(("far".to_string(), t_far.elapsed().as_secs_f64() * 1000.0));
                cols_data.push((far_top, far_bot));
            }

            if let Some(b) = beside {
                let mut ref_tile = b.fit_to_tile(512, 512);
                draw_badge_label(&mut ref_tile.rgb, 512, 512, 8, 8, "reference");
                let match_tile = render_single_painted_tile(
                    scene,
                    moved_scene,
                    far_scene,
                    far_metrics,
                    painted,
                    channel,
                    frame,
                    b.view,
                    512,
                    512,
                    None,
                    None,
                )?;
                cols_data.push((ref_tile, match_tile));
            }

            let num_cols = cols_data.len();
            let sheet_w = (num_cols * 512) as u32;
            let sheet_h = 1024_u32;
            let mut sheet_rgb = vec![42_u8; (sheet_w as usize) * (sheet_h as usize) * 3];
            for (ci, (top, bot)) in cols_data.into_iter().enumerate() {
                blit_image(&mut sheet_rgb, sheet_w as usize, sheet_h as usize, ci * 512, 0, &top);
                blit_image(&mut sheet_rgb, sheet_w as usize, sheet_h as usize, ci * 512, 512, &bot);
            }
            for x in 0..(sheet_w as usize) {
                let p = (512 * (sheet_w as usize) + x) * 3;
                sheet_rgb[p..p + 3].copy_from_slice(&[64, 68, 74]);
            }
            for c in 1..num_cols {
                let x = c * 512;
                for y in 0..(sheet_h as usize) {
                    let p = (y * (sheet_w as usize) + x) * 3;
                    sheet_rgb[p..p + 3].copy_from_slice(&[64, 68, 74]);
                }
            }

            let collected_trans = trans_stats_all.into_inner().unwrap();
            Ok((
                SheetRenderOutput {
                    view: Some(view_img),
                    sheet: Some(RenderedImage {
                        width: sheet_w,
                        height: sheet_h,
                        rgb: sheet_rgb,
                    }),
                    visible_parts: Some(visible),
                    tile_timings_ms: timings,
                },
                collected_trans,
            ))
        }
        RenderMode::Dial(_) | RenderMode::Looks => Err(
            "render: dial/looks strips are handled by the look pipeline".to_string(),
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn render_single_painted_tile(
    scene: &SceneMesh,
    moved_scene: Option<&SceneMesh>,
    far_scene: Option<&SceneMesh>,
    far_metrics: Option<FarMetrics>,
    painted: &PaintedTextureSet,
    channel: PbrChannel,
    frame: SceneFrame,
    kind: TileKind,
    w: u32,
    h: u32,
    visible: Option<&mut [bool]>,
    trans_stats_out: Option<&mut [TransparentPartViewStat]>,
) -> Result<RenderedImage, String> {
    let ss = 2;
    let maps = painted.render_maps();
    let mut img = match kind {
        TileKind::Maps => return Ok(render_painted_maps_tile(painted, w, h)),
        TileKind::Atlas => {
            return Ok(render_atlas_outline_tile(
                scene,
                &painted.layout,
                &painted.base_color_rgb,
                &painted.mask_chart_id,
                painted.size,
                w,
                h,
            ))
        }
        TileKind::Parts => {
            let (p_img, _) = render_parts_tile(scene, frame, w, h, ss);
            return Ok(p_img);
        }
        TileKind::Pattern => return Ok(crate::cloth::render_pattern_single_tile(scene, w, h)),
        TileKind::Materials => return Ok(crate::neutral::render_materials_tile(scene, w, h)),
        TileKind::Collision => {
            let cols = crate::collision::resolve_scene_colliders(scene);
            return Ok(crate::collision::render_collision_tile(scene, &cols, w, false));
        }
        TileKind::Lod => {
            let levels = scene
                .lod
                .as_ref()
                .map(|c| crate::lod::build_lod_chain(scene, c, far_scene))
                .unwrap_or_default();
            return Ok(crate::lod::render_lod_tile(&levels, w));
        }
        TileKind::Morphs => return Ok(crate::morph::render_morphs_tile(scene, w, false)),
        TileKind::UvFrontLeft
        | TileKind::UvFront
        | TileKind::UvLeft
        | TileKind::UvBackRight
        | TileKind::UvTop
        | TileKind::Far => {
            let flat = SoftwareRenderer.render_mode_with_far_atlas_and_beside(
                scene,
                moved_scene,
                far_scene,
                far_metrics,
                None,
                RenderMode::Tile(kind),
                None,
            )?;
            return Ok(flat.view.expect("single tile returns view"));
        }
        TileKind::PbrFrontLeft
        | TileKind::PbrFront
        | TileKind::PbrLeft
        | TileKind::PbrBackRight
        | TileKind::PbrTop => {
            let cam = match kind {
                TileKind::PbrFront => PbrCameraKind::OrthoFront,
                TileKind::PbrLeft => PbrCameraKind::OrthoLeft,
                TileKind::PbrBackRight => PbrCameraKind::Perspective {
                    azimuth_deg: 215.0,
                    elevation_deg: 30.0,
                },
                TileKind::PbrTop => PbrCameraKind::OrthoTop,
                _ => PbrCameraKind::Perspective {
                    azimuth_deg: 35.0,
                    elevation_deg: 30.0,
                },
            };
            render_atlas_view(
                scene, &maps, None, frame, cam, w, h, ss, channel, None, &[0.0], false, visible,
            )
        }
        TileKind::FrontLeft => render_atlas_view_internal(
            scene,
            &maps,
            None,
            frame,
            PbrCameraKind::Perspective {
                azimuth_deg: 35.0,
                elevation_deg: 30.0,
            },
            w,
            h,
            ss,
            channel,
            None,
            &[0.0],
            false,
            visible,
            trans_stats_out,
        ),
        TileKind::Front => render_atlas_view_internal(
            scene,
            &maps,
            None,
            frame,
            PbrCameraKind::OrthoFront,
            w,
            h,
            ss,
            channel,
            None,
            &[0.0],
            true,
            visible,
            trans_stats_out,
        ),
        TileKind::Left => render_atlas_view_internal(
            scene,
            &maps,
            None,
            frame,
            PbrCameraKind::OrthoLeft,
            w,
            h,
            ss,
            channel,
            None,
            &[0.0],
            true,
            visible,
            trans_stats_out,
        ),
        TileKind::BackRight => render_atlas_view_internal(
            scene,
            &maps,
            None,
            frame,
            PbrCameraKind::Perspective {
                azimuth_deg: 215.0,
                elevation_deg: 30.0,
            },
            w,
            h,
            ss,
            channel,
            None,
            &[0.0],
            false,
            visible,
            trans_stats_out,
        ),
        TileKind::Top => render_atlas_view_internal(
            scene,
            &maps,
            None,
            frame,
            PbrCameraKind::OrthoTop,
            w,
            h,
            ss,
            channel,
            None,
            &[0.0],
            false,
            visible,
            trans_stats_out,
        ),
        TileKind::MovedFrontLeft => {
            let mscene = moved_scene.unwrap_or(scene);
            render_atlas_view(
                mscene,
                &maps,
                None,
                frame,
                PbrCameraKind::Perspective {
                    azimuth_deg: 35.0,
                    elevation_deg: 30.0,
                },
                w,
                h,
                ss,
                channel,
                None,
                &[0.0],
                false,
                visible,
            )
        }
        TileKind::MovedLeft => {
            let mscene = moved_scene.unwrap_or(scene);
            render_atlas_view(
                mscene,
                &maps,
                None,
                frame,
                PbrCameraKind::OrthoLeft,
                w,
                h,
                ss,
                channel,
                None,
                &[0.0],
                true,
                visible,
            )
        }
        TileKind::CutFrontLeft => render_atlas_view(
            scene,
            &maps,
            None,
            frame,
            PbrCameraKind::Perspective {
                azimuth_deg: 35.0,
                elevation_deg: 30.0,
            },
            w,
            h,
            ss,
            channel,
            scene.cutaway,
            &[0.0],
            false,
            visible,
        ),
        TileKind::CutTop => render_atlas_view(
            scene,
            &maps,
            None,
            frame,
            PbrCameraKind::OrthoTop,
            w,
            h,
            ss,
            channel,
            scene.cutaway,
            &[0.0],
            false,
            visible,
        ),
        TileKind::Tiled => {
            let tl = scene.tile.unwrap_or(1.0);
            let tiled_frame = SceneFrame {
                target: frame.target,
                radius: frame.radius + tl,
                distance: frame.distance * 1.45,
                tan_half_fov: frame.tan_half_fov,
                ortho_half_extent: frame.ortho_half_extent + tl,
            };
            render_atlas_view(
                scene,
                &maps,
                None,
                tiled_frame,
                PbrCameraKind::Perspective {
                    azimuth_deg: 35.0,
                    elevation_deg: 28.0,
                },
                w,
                h,
                ss,
                channel,
                None,
                &[-tl, 0.0, tl],
                false,
                None,
            )
        }
    };

    draw_badge_label(&mut img.rgb, w as usize, h as usize, 8, 8, kind.label());
    Ok(img)
}

/// Render a hand-painted labelled lineup image for seeds or forms from `view` (`Front`,
/// `FrontLeft`, or `Top`), optionally flanking each cell with copies of `tiled_flank` at
/// `-tile_len` and `+tile_len`. Shares camera framing (`compute_lineup_camera`), atlas rasterizer
/// (`render_atlas_view`), and strip composition (`compose_lineup_strip`) with the PBR and flat paths.
pub fn render_painted_labeled_lineup_with_view(
    items: &[(String, &SceneMesh, i64)],
    tiled_flank: Option<(&SceneMesh, f64, i64)>,
    view: LineupView,
    quality: BakeQuality,
    edge_rounding_m: f64,
) -> Result<RenderedImage, String> {
    if items.is_empty() {
        return Err("render_lineup: at least one scene is required".to_string());
    }

    let owned_tiled: Option<Vec<(String, SceneMesh, i64)>> =
        tiled_flank.map(|(flank_scene, tile_len, _)| {
            items
                .iter()
                .map(|(label, sc, seed)| (label.clone(), build_tiled_scene(sc, flank_scene, tile_len), *seed))
                .collect()
        });
    let effective_items: Vec<(String, &SceneMesh, i64)> = match owned_tiled.as_ref() {
        Some(ts) => ts.iter().map(|(l, s, sd)| (l.clone(), s, *sd)).collect(),
        None => items.to_vec(),
    };

    // Bake (or hit in-process painted bake cache) each cell's painted texture set.
    let mut bakes = Vec::with_capacity(effective_items.len());
    for (_, sc, seed) in &effective_items {
        let (pset, _) = bake_painted_texture_set(sc, quality, edge_rounding_m, *seed)?;
        bakes.push(pset);
    }

    let cell_w: u32 = 512;
    let cell_h: u32 = 512;
    let (shared_frame, cam_kind, show_grid) = compute_lineup_camera(&effective_items, view);

    let n_cells = effective_items.len();
    let slots: Mutex<Vec<Option<(String, RenderedImage)>>> =
        Mutex::new((0..n_cells).map(|_| None).collect());
    let next_idx = AtomicUsize::new(0);
    let n_workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, PAINTED_MAX_THREADS)
        .min(n_cells);

    std::thread::scope(|s| {
        let items_ref = &effective_items;
        let bakes_ref = &bakes;
        let slots_ref = &slots;
        let next_ref = &next_idx;
        for _ in 0..n_workers {
            s.spawn(move || {
                set_in_sheet_pool(true);
                loop {
                    let i = next_ref.fetch_add(1, Ordering::Relaxed);
                    if i >= items_ref.len() {
                        break;
                    }
                    let (ref lbl, sc, _) = items_ref[i];
                    let channel = if sc.painted.lit {
                        PbrChannel::MatteLit
                    } else {
                        PbrChannel::BaseColor
                    };
                    let maps = bakes_ref[i].render_maps();
                    let img = render_atlas_view(
                        sc,
                        &maps,
                        None,
                        shared_frame,
                        cam_kind,
                        cell_w,
                        cell_h,
                        2,
                        channel,
                        None,
                        &[0.0],
                        show_grid,
                        None,
                    );
                    slots_ref.lock().unwrap()[i] = Some((lbl.clone(), img));
                }
                set_in_sheet_pool(false);
            });
        }
    });

    let rendered_cells: Vec<(String, RenderedImage)> = slots
        .into_inner()
        .unwrap()
        .into_iter()
        .map(|o| o.unwrap())
        .collect();
    Ok(compose_lineup_strip(&rendered_cells, cell_w, cell_h))
}
