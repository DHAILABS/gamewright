use std::borrow::Cow;
use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use jpeg_encoder::{ColorType as JpegColorType, Encoder as JpegEncoder};

use crate::atlas::{build_atlas_layout, AtlasLayout, AtlasReport};
use crate::bake_hi::HiPartBvh;
use crate::decal::apply_decals_to_pbr_sample;
use crate::deposits::{apply_deposits_to_pbr_sample, SceneDepositIndex};
use crate::image::{get_or_prepare_image_maps, PreparedImageMaps, REPEATS_AUTO_THRESHOLD};
use crate::material::{
    compose_material_texel_with_maps, world_fbm_3d, BaseMaterial, MaterialSpec, PbrSample,
    TexelMasks,
};
use crate::math::{linear_to_srgb, srgb_u8_to_linear, Vec3};
use crate::scene::{PartMesh, SceneMesh};
use crate::style::BakeQuality;
use crate::texture::{auto_tile_repeat, BASE_REPEAT_M};
use crate::transparent::{
    dilate_cutout_rgb_under_alpha, encode_rgba8_png, estimate_part_thickness_m, part_is_transparent,
    scene_has_cutout, scene_has_optical_features, AlphaMipChain,
};
use crate::uv::{longest_aabb_axis, wood_project_tri};

const BAKE_CACHE_MAX_ENTRIES: usize = 32;
const BAKE_MAX_THREADS: usize = 8;
const AO_RAYS_PER_TEXEL: usize = 6;

/// One mipmap level of an RGB float image (linear space).
#[derive(Debug, Clone)]
pub struct MipLevelF32 {
    pub width: u32,
    pub height: u32,
    /// Packed `[r, g, b]` per pixel in linear space.
    pub data: Vec<[f32; 3]>,
}

/// Box-filtered mipmap pyramid for fast trilinear sampling in `pbr.rs`.
#[derive(Debug, Clone)]
pub struct MipChain {
    pub levels: Vec<MipLevelF32>,
}

impl MipChain {
    pub fn from_srgb_rgb8(width: u32, height: u32, rgb: &[u8]) -> Self {
        let mut base = Vec::with_capacity((width as usize) * (height as usize));
        for px in rgb.chunks_exact(3) {
            base.push([
                srgb_u8_to_linear(px[0]),
                srgb_u8_to_linear(px[1]),
                srgb_u8_to_linear(px[2]),
            ]);
        }
        Self::build_pyramid(width, height, base, false)
    }

    pub fn from_linear_rgb8(width: u32, height: u32, rgb: &[u8], renormalize_normal: bool) -> Self {
        let inv = 1.0 / 255.0_f32;
        let mut base = Vec::with_capacity((width as usize) * (height as usize));
        for px in rgb.chunks_exact(3) {
            if renormalize_normal {
                let x = px[0] as f32 * inv * 2.0 - 1.0;
                let y = px[1] as f32 * inv * 2.0 - 1.0;
                let z = px[2] as f32 * inv * 2.0 - 1.0;
                let len = (x * x + y * y + z * z).sqrt().max(1e-6);
                base.push([x / len, y / len, z / len]);
            } else {
                base.push([px[0] as f32 * inv, px[1] as f32 * inv, px[2] as f32 * inv]);
            }
        }
        Self::build_pyramid(width, height, base, renormalize_normal)
    }

    fn build_pyramid(
        mut w: u32,
        mut h: u32,
        mut cur: Vec<[f32; 3]>,
        renormalize_normal: bool,
    ) -> Self {
        let mut levels = Vec::new();
        levels.push(MipLevelF32 {
            width: w,
            height: h,
            data: cur.clone(),
        });
        while w > 1 || h > 1 {
            let nw = (w / 2).max(1);
            let nh = (h / 2).max(1);
            let mut next = vec![[0.0_f32; 3]; (nw as usize) * (nh as usize)];
            for y in 0..nh {
                let sy0 = (y * 2).min(h - 1) as usize;
                let sy1 = (y * 2 + 1).min(h - 1) as usize;
                for x in 0..nw {
                    let sx0 = (x * 2).min(w - 1) as usize;
                    let sx1 = (x * 2 + 1).min(w - 1) as usize;
                    let p00 = cur[sy0 * (w as usize) + sx0];
                    let p10 = cur[sy0 * (w as usize) + sx1];
                    let p01 = cur[sy1 * (w as usize) + sx0];
                    let p11 = cur[sy1 * (w as usize) + sx1];
                    let mut avg = [
                        0.25 * (p00[0] + p10[0] + p01[0] + p11[0]),
                        0.25 * (p00[1] + p10[1] + p01[1] + p11[1]),
                        0.25 * (p00[2] + p10[2] + p01[2] + p11[2]),
                    ];
                    if renormalize_normal {
                        let len = (avg[0] * avg[0] + avg[1] * avg[1] + avg[2] * avg[2])
                            .sqrt()
                            .max(1e-6);
                        avg = [avg[0] / len, avg[1] / len, avg[2] / len];
                    }
                    next[(y as usize) * (nw as usize) + (x as usize)] = avg;
                }
            }
            w = nw;
            h = nh;
            cur = next;
            levels.push(MipLevelF32 {
                width: w,
                height: h,
                data: cur.clone(),
            });
        }
        Self { levels }
    }

    #[inline]
    pub fn sample_trilinear(&self, u: f64, v: f64, lod: f32) -> [f32; 3] {
        let max_lod = (self.levels.len().saturating_sub(1)) as f32;
        let clamped_lod = if lod.is_finite() {
            lod.clamp(0.0, max_lod)
        } else {
            0.0
        };
        let l0 = clamped_lod.floor() as usize;
        let l1 = (l0 + 1).min(self.levels.len() - 1);
        let frac = clamped_lod - (l0 as f32);
        let c0 = sample_bilinear_clamped(&self.levels[l0], u, v);
        if l0 == l1 || frac <= 1e-4 {
            c0
        } else {
            let c1 = sample_bilinear_clamped(&self.levels[l1], u, v);
            [
                c0[0] + (c1[0] - c0[0]) * frac,
                c0[1] + (c1[1] - c0[1]) * frac,
                c0[2] + (c1[2] - c0[2]) * frac,
            ]
        }
    }

    #[inline]
    pub fn sample_trilinear_repeat(&self, u: f64, v: f64, lod: f32) -> [f32; 3] {
        let max_lod = (self.levels.len().saturating_sub(1)) as f32;
        let clamped_lod = if lod.is_finite() {
            lod.clamp(0.0, max_lod)
        } else {
            0.0
        };
        let l0 = clamped_lod.floor() as usize;
        let l1 = (l0 + 1).min(self.levels.len() - 1);
        let frac = clamped_lod - (l0 as f32);
        let c0 = sample_bilinear_repeat(&self.levels[l0], u, v);
        if l0 == l1 || frac <= 1e-4 {
            c0
        } else {
            let c1 = sample_bilinear_repeat(&self.levels[l1], u, v);
            [
                c0[0] + (c1[0] - c0[0]) * frac,
                c0[1] + (c1[1] - c0[1]) * frac,
                c0[2] + (c1[2] - c0[2]) * frac,
            ]
        }
    }
}

#[inline]
fn sample_bilinear_repeat(lvl: &MipLevelF32, u: f64, v: f64) -> [f32; 3] {
    let w = lvl.width as usize;
    let h = lvl.height as usize;
    let uc = if u.is_finite() { u.rem_euclid(1.0) } else { 0.0 };
    let vc = if v.is_finite() { v.rem_euclid(1.0) } else { 0.0 };
    let fx = uc * (w as f64) - 0.5;
    let fy = vc * (h as f64) - 0.5;
    let x0 = (fx.floor() as isize).rem_euclid(w as isize) as usize;
    let y0 = (fy.floor() as isize).rem_euclid(h as isize) as usize;
    let x1 = (x0 + 1) % w;
    let y1 = (y0 + 1) % h;
    let tx = (fx - fx.floor()).clamp(0.0, 1.0) as f32;
    let ty = (fy - fy.floor()).clamp(0.0, 1.0) as f32;

    let c00 = lvl.data[y0 * w + x0];
    let c10 = lvl.data[y0 * w + x1];
    let c01 = lvl.data[y1 * w + x0];
    let c11 = lvl.data[y1 * w + x1];

    let top = [
        c00[0] + (c10[0] - c00[0]) * tx,
        c00[1] + (c10[1] - c00[1]) * tx,
        c00[2] + (c10[2] - c00[2]) * tx,
    ];
    let bot = [
        c01[0] + (c11[0] - c01[0]) * tx,
        c01[1] + (c11[1] - c01[1]) * tx,
        c01[2] + (c11[2] - c01[2]) * tx,
    ];
    [
        top[0] + (bot[0] - top[0]) * ty,
        top[1] + (bot[1] - top[1]) * ty,
        top[2] + (bot[2] - top[2]) * ty,
    ]
}

#[inline]
fn sample_bilinear_clamped(lvl: &MipLevelF32, u: f64, v: f64) -> [f32; 3] {
    let w = lvl.width as usize;
    let h = lvl.height as usize;
    let uc = if u.is_finite() { u.clamp(0.0, 1.0) } else { 0.0 };
    let vc = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
    let fx = uc * (w as f64) - 0.5;
    let fy = vc * (h as f64) - 0.5;
    let x0 = (fx.floor() as isize).clamp(0, (w as isize) - 1) as usize;
    let y0 = (fy.floor() as isize).clamp(0, (h as isize) - 1) as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = (fx - fx.floor()).clamp(0.0, 1.0) as f32;
    let ty = (fy - fy.floor()).clamp(0.0, 1.0) as f32;

    let c00 = lvl.data[y0 * w + x0];
    let c10 = lvl.data[y0 * w + x1];
    let c01 = lvl.data[y1 * w + x0];
    let c11 = lvl.data[y1 * w + x1];

    let top = [
        c00[0] + (c10[0] - c00[0]) * tx,
        c00[1] + (c10[1] - c00[1]) * tx,
        c00[2] + (c10[2] - c00[2]) * tx,
    ];
    let bot = [
        c01[0] + (c11[0] - c01[0]) * tx,
        c01[1] + (c11[1] - c01[1]) * tx,
        c01[2] + (c11[2] - c01[2]) * tx,
    ];
    [
        top[0] + (bot[0] - top[0]) * ty,
        top[1] + (bot[1] - top[1]) * ty,
        top[2] + (bot[2] - top[2]) * ty,
    ]
}

/// Complete baked PBR texture set + atlas layout for a realistic-style asset.
#[derive(Debug, Clone)]
pub struct PbrTextureSet {
    pub size: u32,
    pub layout: AtlasLayout,
    /// sRGB RGB8 base colour image (`size * size * 3`).
    pub base_color_rgb: Vec<u8>,
    /// Linear RGB8 ORM image (`R = occlusion`, `G = roughness`, `B = metalness`).
    pub orm_rgb: Vec<u8>,
    /// Linear RGB8 tangent-space normal map (`[128 + 127*nx, 128 + 127*ny, 128 + 127*nz]`).
    pub normal_rgb: Vec<u8>,
    /// Encoded JPEG bytes for `baseColorTexture`.
    pub base_color_jpeg: Vec<u8>,
    /// Optional encoded RGBA PNG bytes for `baseColorTexture` when cut-out alpha is present.
    pub base_color_rgba_png: Option<Vec<u8>>,
    /// Encoded JPEG bytes for shared `occlusionTexture` + `metallicRoughnessTexture`.
    pub orm_jpeg: Vec<u8>,
    /// Encoded lossless PNG bytes for `normalTexture`.
    pub normal_png: Vec<u8>,
    /// Optional per-texel alpha channel (`size * size`, `255` opaque / `0` cut-out) when cut-outs exist.
    pub base_color_alpha: Option<Vec<u8>>,
    /// Optional mipmap pyramid for cut-out alpha channel.
    pub alpha_mips: Option<AlphaMipChain>,
    /// Estimated physical thickness in metres per mesh (populated when optical features exist).
    pub part_thickness_m: Vec<f64>,
    /// Precomputed mipmap pyramids for `pbr.rs`.
    pub base_color_mips: MipChain,
    pub orm_mips: MipChain,
    pub normal_mips: MipChain,
    /// Per-texel geometry masks retained for diagnostic tests (`size * size`).
    pub mask_ao: Vec<f32>,
    pub mask_edge_wear: Vec<f32>,
    pub mask_cavity: Vec<f32>,
    pub mask_chart_id: Vec<i32>,
    /// Per-part high-to-low bake miss telemetry: `(part_name, missed_texels, total_texels)`.
    pub bake_misses: Vec<(String, usize, usize)>,
    /// Per-stage bake timings (milliseconds) from the uncached bake.
    pub stage_timings_ms: Vec<(String, f64)>,
}

impl PbrTextureSet {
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
        let orm = self.orm_jpeg.len();
        let norm = self.normal_png.len();
        AtlasReport {
            size: self.size,
            charts: self.layout.charts.len(),
            shared_groups,
            packing_efficiency: (self.layout.packing_efficiency * 10000.0).round() / 10000.0,
            texel_density_ppm: (self.layout.texel_density_ppm * 100.0).round() / 100.0,
            gutter_px: self.layout.gutter_px,
            base_color_bytes: bc,
            orm_bytes: orm,
            normal_bytes: norm,
            total_bytes: bc + orm + norm,
            target_ppm: None,
            sharing: None,
        }
    }
}

struct BakeCache {
    seq: u64,
    entries: HashMap<u64, (u64, Arc<PbrTextureSet>)>,
}

static BAKE_CACHE: OnceLock<Mutex<BakeCache>> = OnceLock::new();

/// Bake (or retrieve from in-process cache) the single PBR texture set for `scene`.
/// Returns `(Arc<PbrTextureSet>, bake_ms)`.
pub fn bake_pbr_texture_set(
    scene: &SceneMesh,
    quality: BakeQuality,
    edge_rounding_m: f64,
    build_seed: i64,
) -> Result<(Arc<PbrTextureSet>, f64), String> {
    let (set, ms, _) = bake_pbr_texture_set_with_timings(scene, quality, edge_rounding_m, build_seed)?;
    Ok((set, ms))
}

/// Bake (or retrieve from in-process cache) the single PBR texture set for `scene`,
/// returning `(Arc<PbrTextureSet>, bake_ms, bake_stages_ms)`.
pub fn bake_pbr_texture_set_with_timings(
    scene: &SceneMesh,
    quality: BakeQuality,
    edge_rounding_m: f64,
    build_seed: i64,
) -> Result<(Arc<PbrTextureSet>, f64, Vec<(String, f64)>), String> {
    let t0 = Instant::now();
    let (atlas_size, gutter_px) = crate::texels::atlas_dims(scene, quality);
    let cache_key = compute_bake_cache_key(scene, atlas_size, gutter_px, edge_rounding_m, build_seed);

    let cache = BAKE_CACHE.get_or_init(|| {
        Mutex::new(BakeCache {
            seq: 0,
            entries: HashMap::new(),
        })
    });
    if let Ok(mut guard) = cache.lock() {
        guard.seq = guard.seq.wrapping_add(1);
        let seq = guard.seq;
        if let Some((last_used, hit)) = guard.entries.get_mut(&cache_key) {
            *last_used = seq;
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            return Ok((Arc::clone(hit), ms, vec![("cache_hit".to_string(), ms)]));
        }
    }

    let baked = Arc::new(bake_pbr_uncached(
        scene,
        atlas_size,
        gutter_px,
        edge_rounding_m,
        build_seed,
    )?);

    if let Ok(mut guard) = cache.lock() {
        guard.seq = guard.seq.wrapping_add(1);
        let seq = guard.seq;
        if guard.entries.len() >= BAKE_CACHE_MAX_ENTRIES && !guard.entries.contains_key(&cache_key)
        {
            if let Some(oldest_key) = guard
                .entries
                .iter()
                .min_by_key(|(_, (used, _))| *used)
                .map(|(k, _)| *k)
            {
                guard.entries.remove(&oldest_key);
            }
        }
        guard.entries.insert(cache_key, (seq, Arc::clone(&baked)));
    }

    let stages = baked.stage_timings_ms.clone();
    Ok((baked, t0.elapsed().as_secs_f64() * 1000.0, stages))
}

pub(crate) fn compute_bake_cache_key(
    scene: &SceneMesh,
    atlas_size: u32,
    gutter_px: u32,
    edge_rounding_m: f64,
    build_seed: i64,
) -> u64 {
    fn mix(h: &mut u64, v: u64) {
        *h = (*h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        *h ^= *h >> 30;
    }
    fn mix_f64(h: &mut u64, v: f64) {
        mix(h, (v * 100000.0).round() as i64 as u64);
    }

    let mut h = 0x1465_0fb0_739d_0383_u64;
    mix(&mut h, atlas_size as u64);
    mix(&mut h, gutter_px as u64);
    mix_f64(&mut h, edge_rounding_m);
    mix(&mut h, build_seed as u64);
    mix(&mut h, scene.unique_uv as u64);
    mix_f64(&mut h, scene.tile.unwrap_or(-1.0));
    mix(&mut h, scene.meshes.len() as u64);
    // Slice 28: moving parts' occlusion on static parts.
    mix(&mut h, scene.bake_onto_static as u64);

    for pm in &scene.meshes {
        mix(&mut h, pm.triangles.len() as u64);
        mix(&mut h, (pm.skin_data.is_some() || !pm.morph_targets.is_empty()) as u64);
        mix(&mut h, pm.is_smooth as u64);
        mix(&mut h, pm.copy_signature);
        mix(&mut h, pm.from_copy_op as u64);
        mix(&mut h, pm.is_mirrored_copy as u64);
        mix(&mut h, pm.cover_shell_meta.is_some() as u64);
        mix(&mut h, pm.tri_cover_blend.len() as u64);
        mix(&mut h, pm.soft_covers.len() as u64);
        for cov in &pm.soft_covers {
            mix(&mut h, cov.kind as u64);
            mix(&mut h, cov.facing as u64);
            mix_f64(&mut h, cov.within_deg);
            mix_f64(&mut h, cov.amount);
            mix_f64(&mut h, cov.soft);
            mix_f64(&mut h, cov.grain);
            mix(&mut h, cov.sheltered as u64);
            mix(&mut h, cov.over_stain as u64);
            mix(&mut h, cov.eff_seed as u64);
            for b in cov.color.hex.as_bytes() {
                mix(&mut h, *b as u64);
            }
        }
        mix(&mut h, pm.stains.len() as u64);
        for st in &pm.stains {
            mix_f64(&mut h, st.from_ground);
            mix_f64(&mut h, st.amount);
            mix(&mut h, st.eff_seed as u64);
            for b in st.color.hex.as_bytes() {
                mix(&mut h, *b as u64);
            }
        }
        if let Some(ref cs) = pm.merged_covers {
            // Slice 12c: which triangles each merged leaf's covers reach.
            mix(&mut h, 0xC05E7 + cs.sets.len() as u64);
            for s in &cs.sets {
                mix(&mut h, s.covers.len() as u64);
                for cov in &s.covers {
                    mix(&mut h, cov.kind as u64);
                    mix(&mut h, cov.eff_seed as u64);
                    mix_f64(&mut h, cov.within_deg);
                    mix_f64(&mut h, cov.amount);
                }
                mix(&mut h, s.stains.len() as u64);
                for st in &s.stains {
                    mix_f64(&mut h, st.from_ground);
                    mix(&mut h, st.eff_seed as u64);
                }
            }
            for &k in &cs.tri_set {
                mix(&mut h, k as u64);
            }
        }
        if let Some(ref sm) = pm.soft_meta {
            mix(&mut h, 0x50F7 + (sm.kind as u64));
            mix_f64(&mut h, sm.stiffness);
            mix_f64(&mut h, sm.wrinkle_strength);
            mix_f64(&mut h, sm.rope_twist);
            mix_f64(&mut h, sm.rope_radius);
            mix(&mut h, sm.seed as u64);
        }
        mix_f64(&mut h, pm.bounds.min.x);
        mix_f64(&mut h, pm.bounds.min.y);
        mix_f64(&mut h, pm.bounds.min.z);
        mix_f64(&mut h, pm.bounds.max.x);
        mix_f64(&mut h, pm.bounds.max.y);
        mix_f64(&mut h, pm.bounds.max.z);
        for m in &pm.materials {
            m.hash_into(&mut h);
        }
        for c in &pm.colors {
            for b in c.hex.as_bytes() {
                mix(&mut h, *b as u64);
            }
        }
        // Sample vertex positions across triangles so any geometry edit invalidates cache.
        let step = (pm.triangles.len() / 32).max(1);
        for (ti, tri) in pm.triangles.iter().enumerate().step_by(step) {
            mix(&mut h, ti as u64);
            for v in &tri.v {
                mix_f64(&mut h, v.x);
                mix_f64(&mut h, v.y);
                mix_f64(&mut h, v.z);
            }
        }
        mix(&mut h, pm.needs_general_unwrap as u64);
        if let Some(ref hi) = pm.bake_source {
            mix(&mut h, hi.triangles.len() as u64);
            mix(&mut h, hi.is_smooth as u64);
            mix_f64(&mut h, hi.bounds.min.x);
            mix_f64(&mut h, hi.bounds.min.y);
            mix_f64(&mut h, hi.bounds.min.z);
            mix_f64(&mut h, hi.bounds.max.x);
            mix_f64(&mut h, hi.bounds.max.y);
            mix_f64(&mut h, hi.bounds.max.z);
            let hstep = (hi.triangles.len() / 24).max(1);
            for (ti, tri) in hi.triangles.iter().enumerate().step_by(hstep) {
                mix(&mut h, ti as u64);
                for v in &tri.v {
                    mix_f64(&mut h, v.x);
                    mix_f64(&mut h, v.y);
                    mix_f64(&mut h, v.z);
                }
            }
        }
        mix(&mut h, pm.decals.len() as u64);
        for d in &pm.decals {
            d.hash_into(&mut h);
        }
    }
    h
}

// ---------------------------------------------------------------------------
// Compact BVH for fast deterministic ambient occlusion raytracing
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct BvhTri {
    v0: [f32; 3],
    e1: [f32; 3],
    e2: [f32; 3],
    min: [f32; 3],
    max: [f32; 3],
    centroid: [f32; 3],
    mesh_idx: u32,
}

#[derive(Clone, Copy)]
struct BvhNode {
    min: [f32; 3],
    max: [f32; 3],
    /// When `count > 0`, leaf covering `tris[first_or_left .. first_or_left + count]`.
    /// When `count == 0`, internal node with children `first_or_left` and `first_or_left + 1`.
    first_or_left: u32,
    count: u32,
}

pub(crate) struct Bvh {
    tris: Vec<BvhTri>,
    nodes: Vec<BvhNode>,
    /// Slice 28: for each scene mesh, whether a clip can move it (skinned, on a bone, or morphing).
    moving: Vec<bool>,
    /// Slice 28: the static meshes only; occlusion on static texels is traced against this so a
    /// figure's rest pose leaves no smudge on the floor (unless `bake_onto_static=True`).
    static_only: Option<Box<Bvh>>,
}

impl Bvh {
    pub(crate) fn build(scene: &SceneMesh) -> Self {
        let moving: Vec<bool> = scene
            .meshes
            .iter()
            .map(|pm| pm.skin_data.is_some() || !pm.morph_targets.is_empty())
            .collect();
        let mut full = Self::build_where(scene, &|_| true);
        let any_moving = moving.iter().any(|&m| m);
        let any_static = moving.iter().any(|&m| !m);
        if !scene.bake_onto_static && any_moving && any_static {
            let mv = moving.clone();
            full.static_only = Some(Box::new(Self::build_where(scene, &|mi| !mv[mi])));
        }
        full.moving = moving;
        full
    }

    /// The occluders for texels on mesh `mi`.
    pub(crate) fn occluders_for(&self, mi: usize) -> &Bvh {
        match &self.static_only {
            Some(s) if !self.moving.get(mi).copied().unwrap_or(false) => s,
            _ => self,
        }
    }

    fn build_where(scene: &SceneMesh, keep: &dyn Fn(usize) -> bool) -> Self {
        let mut tris = Vec::new();
        let shifts: &[f64] = match scene.tile {
            Some(l) if l > 1e-6 => &[-l, 0.0, l],
            _ => &[0.0],
        };

        for &dx in shifts {
            let is_real = dx == 0.0;
            for (mi, pm) in scene.meshes.iter().enumerate() {
                // Slice 24: fur, hair and feather cards cast no baked occlusion (they would print
                // a blotch under every card); their strand pictures carry their own root shadow.
                if part_is_transparent(pm) || crate::cards::is_card_mesh(pm) || !keep(mi) {
                    continue;
                }
                let tri_mesh_idx = if is_real { mi as u32 } else { u32::MAX };
                for tri in &pm.triangles {
                    let v0 = [
                        (tri.v[0].x + dx) as f32,
                        tri.v[0].y as f32,
                        tri.v[0].z as f32,
                    ];
                    let v1 = [
                        (tri.v[1].x + dx) as f32,
                        tri.v[1].y as f32,
                        tri.v[1].z as f32,
                    ];
                    let v2 = [
                        (tri.v[2].x + dx) as f32,
                        tri.v[2].y as f32,
                        tri.v[2].z as f32,
                    ];
                    let e1 = [v1[0] - v0[0], v1[1] - v0[1], v1[2] - v0[2]];
                    let e2 = [v2[0] - v0[0], v2[1] - v0[1], v2[2] - v0[2]];
                    let min = [
                        v0[0].min(v1[0]).min(v2[0]),
                        v0[1].min(v1[1]).min(v2[1]),
                        v0[2].min(v1[2]).min(v2[2]),
                    ];
                    let max = [
                        v0[0].max(v1[0]).max(v2[0]),
                        v0[1].max(v1[1]).max(v2[1]),
                        v0[2].max(v1[2]).max(v2[2]),
                    ];
                    let centroid = [
                        (v0[0] + v1[0] + v2[0]) * (1.0 / 3.0),
                        (v0[1] + v1[1] + v2[1]) * (1.0 / 3.0),
                        (v0[2] + v1[2] + v2[2]) * (1.0 / 3.0),
                    ];
                    tris.push(BvhTri {
                        v0,
                        e1,
                        e2,
                        min,
                        max,
                        centroid,
                        mesh_idx: tri_mesh_idx,
                    });
                }
            }
        }

        let mut bvh = Self {
            tris,
            nodes: Vec::new(),
            moving: Vec::new(),
            static_only: None,
        };
        if !bvh.tris.is_empty() {
            let n = bvh.tris.len();
            bvh.nodes.reserve(n * 2);
            bvh.nodes.push(BvhNode {
                min: [0.0; 3],
                max: [0.0; 3],
                first_or_left: 0,
                count: n as u32,
            });
            bvh.subdivide(0, 0, n);
        }
        bvh
    }

    fn subdivide(&mut self, node_idx: usize, start: usize, end: usize) {
        let mut bmin = [f32::INFINITY; 3];
        let mut bmax = [f32::NEG_INFINITY; 3];
        let mut cmin = [f32::INFINITY; 3];
        let mut cmax = [f32::NEG_INFINITY; 3];
        for t in &self.tris[start..end] {
            for a in 0..3 {
                bmin[a] = bmin[a].min(t.min[a]);
                bmax[a] = bmax[a].max(t.max[a]);
                cmin[a] = cmin[a].min(t.centroid[a]);
                cmax[a] = cmax[a].max(t.centroid[a]);
            }
        }
        self.nodes[node_idx].min = bmin;
        self.nodes[node_idx].max = bmax;

        let count = end - start;
        if count <= 4 {
            self.nodes[node_idx].first_or_left = start as u32;
            self.nodes[node_idx].count = count as u32;
            return;
        }

        let ext = [cmax[0] - cmin[0], cmax[1] - cmin[1], cmax[2] - cmin[2]];
        let axis = if ext[0] >= ext[1] && ext[0] >= ext[2] {
            0
        } else if ext[1] >= ext[2] {
            1
        } else {
            2
        };

        if ext[axis] <= 1e-6 {
            self.nodes[node_idx].first_or_left = start as u32;
            self.nodes[node_idx].count = count as u32;
            return;
        }

        let mid = start + count / 2;
        self.tris[start..end].select_nth_unstable_by(mid - start, |a, b| {
            a.centroid[axis].total_cmp(&b.centroid[axis])
        });

        let left_idx = self.nodes.len();
        self.nodes.push(BvhNode {
            min: [0.0; 3],
            max: [0.0; 3],
            first_or_left: 0,
            count: 0,
        });
        self.nodes.push(BvhNode {
            min: [0.0; 3],
            max: [0.0; 3],
            first_or_left: 0,
            count: 0,
        });
        self.nodes[node_idx].first_or_left = left_idx as u32;
        self.nodes[node_idx].count = 0;

        self.subdivide(left_idx, start, mid);
        self.subdivide(left_idx + 1, mid, end);
    }

    /// Return the closest hit distance in `[t_min, t_max]`, optionally excluding one mesh index
    /// (so `bake_from(high)` parts trace cross-part contact AO without self-shadowing on their own
    /// coarse low-poly triangles).
    #[inline]
    pub(crate) fn trace_closest(
        &self,
        origin: [f32; 3],
        dir: [f32; 3],
        t_min: f32,
        t_max: f32,
        exclude_mesh: Option<u32>,
    ) -> Option<f32> {
        if self.nodes.is_empty() {
            return None;
        }
        let inv_dir = [
            if dir[0].abs() > 1e-12 { 1.0 / dir[0] } else { 1e12 },
            if dir[1].abs() > 1e-12 { 1.0 / dir[1] } else { 1e12 },
            if dir[2].abs() > 1e-12 { 1.0 / dir[2] } else { 1e12 },
        ];
        let mut best_t = t_max;
        let mut hit = false;
        let mut stack = [0_usize; 64];
        let mut sp = 0_usize;
        stack[sp] = 0;
        sp += 1;

        while sp > 0 {
            sp -= 1;
            let node = &self.nodes[stack[sp]];
            if !ray_aabb_hit(origin, inv_dir, node.min, node.max, t_min, best_t) {
                continue;
            }
            if node.count > 0 {
                let s = node.first_or_left as usize;
                let e = s + node.count as usize;
                for tri in &self.tris[s..e] {
                    if let Some(ex) = exclude_mesh {
                        if tri.mesh_idx == ex {
                            continue;
                        }
                    }
                    if let Some(t) = ray_tri_hit(origin, dir, tri, t_min, best_t) {
                        best_t = t;
                        hit = true;
                    }
                }
            } else {
                let left = node.first_or_left as usize;
                if sp + 2 <= 64 {
                    stack[sp] = left;
                    stack[sp + 1] = left + 1;
                    sp += 2;
                }
            }
        }
        if hit { Some(best_t) } else { None }
    }
}

#[inline]
fn ray_aabb_hit(
    orig: [f32; 3],
    inv_dir: [f32; 3],
    bmin: [f32; 3],
    bmax: [f32; 3],
    mut tmin: f32,
    mut tmax: f32,
) -> bool {
    for a in 0..3 {
        let t0 = (bmin[a] - orig[a]) * inv_dir[a];
        let t1 = (bmax[a] - orig[a]) * inv_dir[a];
        let lo = t0.min(t1);
        let hi = t0.max(t1);
        tmin = tmin.max(lo);
        tmax = tmax.min(hi);
        if tmax < tmin {
            return false;
        }
    }
    true
}

#[inline]
fn ray_tri_hit(
    orig: [f32; 3],
    dir: [f32; 3],
    tri: &BvhTri,
    t_min: f32,
    t_max: f32,
) -> Option<f32> {
    let pvec = [
        dir[1] * tri.e2[2] - dir[2] * tri.e2[1],
        dir[2] * tri.e2[0] - dir[0] * tri.e2[2],
        dir[0] * tri.e2[1] - dir[1] * tri.e2[0],
    ];
    let det = tri.e1[0] * pvec[0] + tri.e1[1] * pvec[1] + tri.e1[2] * pvec[2];
    if det.abs() < 1e-8 {
        return None;
    }
    let inv_det = 1.0 / det;
    let tvec = [orig[0] - tri.v0[0], orig[1] - tri.v0[1], orig[2] - tri.v0[2]];
    let u = (tvec[0] * pvec[0] + tvec[1] * pvec[1] + tvec[2] * pvec[2]) * inv_det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let qvec = [
        tvec[1] * tri.e1[2] - tvec[2] * tri.e1[1],
        tvec[2] * tri.e1[0] - tvec[0] * tri.e1[2],
        tvec[0] * tri.e1[1] - tvec[1] * tri.e1[0],
    ];
    let v = (dir[0] * qvec[0] + dir[1] * qvec[1] + dir[2] * qvec[2]) * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = (tri.e2[0] * qvec[0] + tri.e2[1] * qvec[1] + tri.e2[2] * qvec[2]) * inv_det;
    if t >= t_min && t <= t_max {
        Some(t)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Convex & concave edge classification (with kit-tiling neighbor stitching)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct ClassifiedEdge {
    p0: Vec3,
    p1: Vec3,
    n1: Vec3,
    n2: Vec3,
    strength: f32,
    is_convex: bool,
}

struct PartEdgeTable {
    edges: Vec<ClassifiedEdge>,
    /// Indices into `edges` near each triangle (fast O(1) lookup per texel).
    tri_edges: Vec<Vec<u32>>,
}

#[inline]
fn q_pos(p: Vec3) -> (i64, i64, i64) {
    (
        (p.x * 10000.0).round() as i64,
        (p.y * 10000.0).round() as i64,
        (p.z * 10000.0).round() as i64,
    )
}

fn build_scene_edge_tables(scene: &SceneMesh) -> Vec<PartEdgeTable> {
    // Collect all edges across the scene (plus virtual shifted copies at ±tile when tiled
    // so the tile seam welds cleanly as coplanar and never gets a fake convex edge stripe).
    #[derive(Clone, Copy)]
    struct HalfFace {
        mesh_idx: usize,
        normal: Vec3,
        opp: Vec3,
        p0: Vec3,
        p1: Vec3,
    }
    type Key = ((i64, i64, i64), (i64, i64, i64));

    let mut edge_faces: HashMap<Key, Vec<HalfFace>> = HashMap::new();
    let shifts: &[f64] = match scene.tile {
        Some(l) if l > 1e-6 => &[-l, 0.0, l],
        _ => &[0.0],
    };

    for &dx in shifts {
        let is_real = dx == 0.0;
        for (mi, pm) in scene.meshes.iter().enumerate() {
            for tri in &pm.triangles {
                let vs = [
                    Vec3::new(tri.v[0].x + dx, tri.v[0].y, tri.v[0].z),
                    Vec3::new(tri.v[1].x + dx, tri.v[1].y, tri.v[1].z),
                    Vec3::new(tri.v[2].x + dx, tri.v[2].y, tri.v[2].z),
                ];
                for e in 0..3 {
                    let a = vs[e];
                    let b = vs[(e + 1) % 3];
                    let opp = vs[(e + 2) % 3];
                    let qa = q_pos(a);
                    let qb = q_pos(b);
                    let key = if qa <= qb { (qa, qb) } else { (qb, qa) };
                    edge_faces.entry(key).or_default().push(HalfFace {
                        mesh_idx: if is_real { mi } else { usize::MAX },
                        normal: tri.normal,
                        opp,
                        p0: a,
                        p1: b,
                    });
                }
            }
        }
    }

    let mut per_mesh_edges: Vec<Vec<ClassifiedEdge>> = vec![Vec::new(); scene.meshes.len()];

    let mut sorted_edge_keys: Vec<Key> = edge_faces.keys().copied().collect();
    sorted_edge_keys.sort_unstable();
    for key in sorted_edge_keys {
        let faces = &edge_faces[&key];
        if faces.len() < 2 {
            continue;
        }
        // If this edge lies on a coplanar tile seam (any real face on this edge continues in the
        // exact same plane onto a virtual tiled neighbor), skip the entire edge bucket so neither
        // the front face nor the hidden internal end-cap emits a fake convex edge stripe at x = ±tile/2!
        if scene.tile.is_some() {
            let has_coplanar_tile_seam = faces.iter().enumerate().any(|(i, f1)| {
                f1.mesh_idx != usize::MAX
                    && faces.iter().enumerate().any(|(k, fk)| {
                        k != i && fk.mesh_idx == usize::MAX && f1.normal.dot(fk.normal) > 0.99
                    })
            });
            if has_coplanar_tile_seam {
                continue;
            }
        }
        // Check pairs where at least one belongs to a real mesh (mesh_idx != usize::MAX).
        for i in 0..faces.len() {
            let f1 = faces[i];
            if f1.mesh_idx == usize::MAX {
                continue;
            }
            for (j, &f2) in faces.iter().enumerate() {
                if i == j {
                    continue;
                }
                // Only stitch with same mesh, or with a virtual tiled neighbor (usize::MAX).
                if f2.mesh_idx != f1.mesh_idx && f2.mesh_idx != usize::MAX {
                    continue;
                }
                let dot = f1.normal.dot(f2.normal).clamp(-1.0, 1.0);
                let angle_deg = dot.acos().to_degrees();
                if angle_deg < 20.0 {
                    continue;
                }
                // Determine convexity from position of f2's opposite vertex relative to f1's plane.
                let signed = f2.opp.sub(f1.p0).dot(f1.normal);
                if signed.abs() < 1e-6 {
                    continue;
                }
                let is_convex = signed < 0.0;
                // Give 45 deg bevel edges strong edge-wear weight (>= 0.85) so bevelled painted boxes
                // clearly wear through along their bevelled corners and ridges.
                let strength = ((angle_deg - 15.0) / 35.0).clamp(0.0, 1.0) as f32;
                per_mesh_edges[f1.mesh_idx].push(ClassifiedEdge {
                    p0: f1.p0,
                    p1: f1.p1,
                    n1: f1.normal,
                    n2: f2.normal,
                    strength,
                    is_convex,
                });
            }
        }
    }

    // Deduplicate identical edges per mesh and assign nearby edges (within 0.032 m of triangle AABB)
    // to each triangle for fast O(1) texel lookup.
    const MARGIN: f64 = 0.032;
    let mut tables = Vec::with_capacity(scene.meshes.len());
    for (mi, pm) in scene.meshes.iter().enumerate() {
        let edges = std::mem::take(&mut per_mesh_edges[mi]);
        let mut tri_edges = vec![Vec::new(); pm.triangles.len()];
        if !edges.is_empty() {
            // Precompute edge AABBs
            let edge_aabbs: Vec<([f64; 3], [f64; 3])> = edges
                .iter()
                .map(|e| {
                    (
                        [
                            e.p0.x.min(e.p1.x) - MARGIN,
                            e.p0.y.min(e.p1.y) - MARGIN,
                            e.p0.z.min(e.p1.z) - MARGIN,
                        ],
                        [
                            e.p0.x.max(e.p1.x) + MARGIN,
                            e.p0.y.max(e.p1.y) + MARGIN,
                            e.p0.z.max(e.p1.z) + MARGIN,
                        ],
                    )
                })
                .collect();
            for (ti, tri) in pm.triangles.iter().enumerate() {
                let tmin = [
                    tri.v[0].x.min(tri.v[1].x).min(tri.v[2].x),
                    tri.v[0].y.min(tri.v[1].y).min(tri.v[2].y),
                    tri.v[0].z.min(tri.v[1].z).min(tri.v[2].z),
                ];
                let tmax = [
                    tri.v[0].x.max(tri.v[1].x).max(tri.v[2].x),
                    tri.v[0].y.max(tri.v[1].y).max(tri.v[2].y),
                    tri.v[0].z.max(tri.v[1].z).max(tri.v[2].z),
                ];
                let list = &mut tri_edges[ti];
                for (ei, &(emin, emax)) in edge_aabbs.iter().enumerate() {
                    if tmax[0] >= emin[0]
                        && tmin[0] <= emax[0]
                        && tmax[1] >= emin[1]
                        && tmin[1] <= emax[1]
                        && tmax[2] >= emin[2]
                        && tmin[2] <= emax[2]
                    {
                        // Only associate edges that lie on or near this triangle's plane/normal
                        let e = &edges[ei];
                        if tri.normal.dot(e.n1) > 0.5 || tri.normal.dot(e.n2) > 0.5 {
                            list.push(ei as u32);
                        }
                    }
                }
            }
        }
        tables.push(PartEdgeTable { edges, tri_edges });
    }
    tables
}

#[inline]
fn point_segment_dist_sq(p: Vec3, a: Vec3, b: Vec3) -> f64 {
    let ab = b.sub(a);
    let len_sq = ab.length_sq();
    if len_sq <= 1e-14 {
        return p.sub(a).length_sq();
    }
    let t = (p.sub(a).dot(ab) / len_sq).clamp(0.0, 1.0);
    let proj = a.add(ab.scale(t));
    p.sub(proj).length_sq()
}

// ---------------------------------------------------------------------------
// Atlas G-buffer rasterization & main parallel bake pipeline
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub(crate) struct AtlasTexel {
    pub(crate) mesh_idx: u32,
    pub(crate) tri_idx: u32,
    pub(crate) chart_id: i32,
    pub(crate) bary: [f32; 3],
    pub(crate) strict_inside: bool,
}

/// Shared geometry masks baked over the packed UV atlas (reused by both `realistic` and `painted` styles).
pub(crate) struct BakedAtlasMasks {
    pub(crate) layout: AtlasLayout,
    pub(crate) gbuf: Vec<AtlasTexel>,
    pub(crate) rep_to_members: Vec<Vec<usize>>,
    pub(crate) longest_axes: Vec<usize>,
    pub(crate) is_round_mesh: Vec<bool>,
    pub(crate) asset_height_m: f32,
    pub(crate) base_period_m: f64,
    pub(crate) mask_ao: Vec<f32>,
    pub(crate) mask_edge_wear: Vec<f32>,
    pub(crate) mask_cavity: Vec<f32>,
    pub(crate) mask_crevice_line: Vec<f32>,
    pub(crate) mask_height: Vec<f32>,
    pub(crate) mask_up: Vec<f32>,
    pub(crate) rounded_normal_w: Vec<[f32; 3]>,
    pub(crate) mask_chart_id: Vec<i32>,
    pub(crate) bake_misses: Vec<(String, usize, usize)>,
    pub(crate) stage_timings_ms: Vec<(String, f64)>,
}

fn rasterize_atlas_gbuffer(scene: &SceneMesh, layout: &AtlasLayout) -> Vec<AtlasTexel> {
    let s = layout.atlas_size as usize;
    let mut gbuf = vec![
        AtlasTexel {
            mesh_idx: 0,
            tri_idx: 0,
            chart_id: -1,
            bary: [0.0; 3],
            strict_inside: false,
        };
        s * s
    ];
    let sf = layout.atlas_size as f64;

    // Rasterize each chart's representative mesh triangles into its exact atlas pixel box.
    for chart in &layout.charts {
        let mi = chart.rep_mesh_idx;
        let cid = chart.chart_id as i32;
        for &ti in &layout.chart_tris[chart.chart_id] {
            let uv = layout.atlas_uvs[mi][ti];
            let p0 = [uv[0][0] * sf, uv[0][1] * sf];
            let p1 = [uv[1][0] * sf, uv[1][1] * sf];
            let p2 = [uv[2][0] * sf, uv[2][1] * sf];

            let area2 = (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p1[1] - p0[1]) * (p2[0] - p0[0]);
            if area2.abs() < 1e-9 {
                continue;
            }
            let inv_area2 = 1.0 / area2;

            // Clamp rasterization strictly inside this chart's allocated inner rect!
            let min_x = p0[0]
                .min(p1[0])
                .min(p2[0])
                .floor()
                .max(chart.px_x as f64) as usize;
            let max_x = p0[0]
                .max(p1[0])
                .max(p2[0])
                .ceil()
                .min((chart.px_x + chart.px_w) as f64 - 1.0)
                .max(min_x as f64) as usize;
            let min_y = p0[1]
                .min(p1[1])
                .min(p2[1])
                .floor()
                .max(chart.px_y as f64) as usize;
            let max_y = p0[1]
                .max(p1[1])
                .max(p2[1])
                .ceil()
                .min((chart.px_y + chart.px_h) as f64 - 1.0)
                .max(min_y as f64) as usize;

            for py in min_y..=max_y.min(s - 1) {
                let cy = (py as f64) + 0.5;
                for px in min_x..=max_x.min(s - 1) {
                    let cx = (px as f64) + 0.5;
                    let w0 = ((p1[0] - cx) * (p2[1] - cy) - (p1[1] - cy) * (p2[0] - cx)) * inv_area2;
                    let w1 = ((p2[0] - cx) * (p0[1] - cy) - (p2[1] - cy) * (p0[0] - cx)) * inv_area2;
                    let w2 = 1.0 - w0 - w1;
                    // Strictly interior pixels always take priority over edge-margin tolerance pixels
                    // so neighboring triangles never overwrite interior texels with clamped edge barys.
                    if w0 >= -0.02 && w1 >= -0.02 && w2 >= -0.02 {
                        let is_strict = w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0;
                        let dst = &mut gbuf[py * s + px];
                        if dst.strict_inside && !is_strict {
                            continue;
                        }
                        let cw0 = w0.max(0.0);
                        let cw1 = w1.max(0.0);
                        let cw2 = w2.max(0.0);
                        let sum = (cw0 + cw1 + cw2).max(1e-9);
                        *dst = AtlasTexel {
                            mesh_idx: mi as u32,
                            tri_idx: ti as u32,
                            chart_id: cid,
                            bary: [(cw0 / sum) as f32, (cw1 / sum) as f32, (cw2 / sum) as f32],
                            strict_inside: is_strict,
                        };
                    }
                }
            }
        }
    }

    // Slice 11b: a sliver (a bevel strip thinner than a texel, often a chart of its own) can
    // cover no texel centre at all and was left unpainted, a grey line across a painted or
    // baked surface. A chart that holds no texel gives its triangles the free texels within
    // 0.75 px of them; a thin chart that holds some fills its box from its own texels.
    crate::atlas_slivers::cover_sliver_triangles(layout, &mut gbuf);

    let _ = scene;
    gbuf
}

pub(crate) fn bake_atlas_masks(
    scene: &SceneMesh,
    atlas_size: u32,
    gutter_px: u32,
    edge_rounding_m: f64,
    compute_crevice_line: bool,
) -> Result<BakedAtlasMasks, String> {
    let mut stage_timings_ms: Vec<(String, f64)> = Vec::with_capacity(8);

    let t_atlas = Instant::now();
    let layout = build_atlas_layout(scene, atlas_size, gutter_px)?;
    stage_timings_ms.push(("atlas".to_string(), t_atlas.elapsed().as_secs_f64() * 1000.0));

    let t_bvh = Instant::now();
    let bvh = Bvh::build(scene);
    stage_timings_ms.push(("bvh".to_string(), t_bvh.elapsed().as_secs_f64() * 1000.0));

    let t_edges = Instant::now();
    let edge_tables = build_scene_edge_tables(scene);
    stage_timings_ms.push(("edges".to_string(), t_edges.elapsed().as_secs_f64() * 1000.0));

    let t_raster = Instant::now();
    let gbuf = rasterize_atlas_gbuffer(scene, &layout);
    stage_timings_ms.push(("raster".to_string(), t_raster.elapsed().as_secs_f64() * 1000.0));

    // Build per-part exploded high-detail BVHs for parts with `.bake_from(high)`.
    let t_hi_bvh = Instant::now();
    let hi_bvhs: Vec<Option<HiPartBvh>> = scene
        .meshes
        .iter()
        .map(|pm| pm.bake_source.as_ref().map(|hi| HiPartBvh::build(pm, hi)))
        .collect();
    if hi_bvhs.iter().any(Option::is_some) {
        stage_timings_ms.push((
            "bake_from_bvh".to_string(),
            t_hi_bvh.elapsed().as_secs_f64() * 1000.0,
        ));
    }
    let t_masks = Instant::now();
    let hi_miss_counts: Vec<AtomicUsize> = (0..scene.meshes.len())
        .map(|_| AtomicUsize::new(0))
        .collect();
    let hi_total_counts: Vec<AtomicUsize> = (0..scene.meshes.len())
        .map(|_| AtomicUsize::new(0))
        .collect();

    // Precompute rep_mesh_idx -> CopyGroup members slice for copy mask averaging.
    let mut rep_to_members: Vec<Vec<usize>> = vec![Vec::new(); scene.meshes.len()];
    for g in &layout.copy_groups {
        rep_to_members[g.rep_mesh_idx] = g.members.clone();
    }

    // Precompute per-part longest axis (for wood grain orientation) and fallback MaterialSpecs.
    let longest_axes: Vec<usize> = scene
        .meshes
        .iter()
        .map(|pm| longest_aabb_axis(pm.bounds))
        .collect();
    let is_round_mesh: Vec<bool> = scene
        .meshes
        .iter()
        .map(|pm| is_mesh_cylindrical_uv(pm))
        .collect();

    let (sx, sy, sz) = scene.bounds.size();
    let scene_diag = (sx * sx + sy * sy + sz * sz).sqrt().max(0.1);
    let ao_radius = (scene_diag * 0.22).clamp(0.14, 0.75) as f32;
    let scene_has_sunk = scene.bounds.min.y < -0.005;
    let crevice_radius = (scene_diag * 0.026).clamp(0.012, 0.024) as f32;
    let asset_height_m = scene.bounds.max.y.max(0.1) as f32;
    let base_period_m = match scene.tile {
        Some(l) if l > 1e-6 => auto_tile_repeat(l),
        _ => BASE_REPEAT_M,
    };

    let s = atlas_size as usize;
    let n_px = s * s;

    // Pass 1: Compute per-texel raw geometry masks in parallel over row bands.
    let mut raw_ao = vec![1.0_f32; n_px];
    let mut mask_edge_wear = vec![0.0_f32; n_px];
    let mut mask_concave = vec![0.0_f32; n_px];
    let mut raw_crevice_line = if compute_crevice_line {
        vec![0.0_f32; n_px]
    } else {
        Vec::new()
    };
    let mut mask_height = vec![0.0_f32; n_px];
    let mut mask_up = vec![0.0_f32; n_px];
    let mut rounded_normal_w = vec![[0.0_f32, 1.0, 0.0]; n_px];
    let mut mask_chart_id = vec![-1_i32; n_px];

    for i in 0..n_px {
        mask_chart_id[i] = gbuf[i].chart_id;
    }

    let n_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, BAKE_MAX_THREADS);
    let rows_per_chunk = (s + n_threads - 1) / n_threads;

    {
        let ao_chunks: Vec<&mut [f32]> = raw_ao.chunks_mut(rows_per_chunk * s).collect();
        let ew_chunks: Vec<&mut [f32]> = mask_edge_wear.chunks_mut(rows_per_chunk * s).collect();
        let cv_chunks: Vec<&mut [f32]> = mask_concave.chunks_mut(rows_per_chunk * s).collect();
        let ht_chunks: Vec<&mut [f32]> = mask_height.chunks_mut(rows_per_chunk * s).collect();
        let up_chunks: Vec<&mut [f32]> = mask_up.chunks_mut(rows_per_chunk * s).collect();
        let rn_chunks: Vec<&mut [[f32; 3]]> = rounded_normal_w.chunks_mut(rows_per_chunk * s).collect();

        let gbuf_ref = &gbuf;
        let bvh_ref = &bvh;
        let edge_ref = &edge_tables;
        let rep_members_ref = &rep_to_members;
        let hi_bvhs_ref = &hi_bvhs;
        let hi_miss_ref = &hi_miss_counts;
        let hi_total_ref = &hi_total_counts;

        std::thread::scope(|scope| {
            for (chunk_idx, (((((ao_c, ew_c), cv_c), ht_c), up_c), rn_c)) in ao_chunks
                .into_iter()
                .zip(ew_chunks)
                .zip(cv_chunks)
                .zip(ht_chunks)
                .zip(up_chunks)
                .zip(rn_chunks)
                .enumerate()
            {
                let y_start = chunk_idx * rows_per_chunk;
                scope.spawn(move || {
                    let rows = ao_c.len() / s;
                    for dy in 0..rows {
                        let py = y_start + dy;
                        let row_off = dy * s;
                        let global_off = py * s;
                        for px in 0..s {
                            let tex = gbuf_ref[global_off + px];
                            if tex.chart_id < 0 {
                                continue;
                            }
                            let rep_mi = tex.mesh_idx as usize;
                            let ti = tex.tri_idx as usize;
                            let rep_pm = &scene.meshes[rep_mi];
                            let members = &rep_members_ref[rep_mi];

                            // Sample up to 3 evenly spaced copy-group members to average masks quickly.
                            let sample_members: [usize; 3];
                            let n_sample: usize = if members.len() <= 1 {
                                sample_members = [rep_mi, 0, 0];
                                1
                            } else if members.len() == 2 {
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

                            let mut ao_sum = 0.0_f32;
                            // Slice 35: copies sharing a patch keep only the shadow they all have
                            // (the most open copy), not a faint average of one copy's contact.
                            let mut ao_open = 0.0_f32;
                            let mut ew_sum = 0.0_f32;
                            let mut cv_sum = 0.0_f32;
                            let mut ht_sum = 0.0_f32;
                            let mut up_sum = 0.0_f32;
                            let inv_m = 1.0 / (n_sample as f32);

                            // Compute AO on a 2x2 checkerboard when atlas >= 1024 (4x fewer rays,
                            // filled cleanly by chart-respecting upsample + blur right below).
                            let trace_ao_here = s < 1024 || ((px & 1) == 0 && (py & 1) == 0);

                            // Deterministic per-texel R2 azimuthal rotation
                            let rot_angle = 2.0 * PI * ((px as f64) * 0.7548776662 + (py as f64) * 0.5698402910).fract();

                            for (si, &mi) in sample_members[..n_sample].iter().enumerate() {
                                let pm = &scene.meshes[mi];
                                let tri = &pm.triangles[ti];
                                let mut b = tex.bary;
                                if pm.is_mirrored_copy != rep_pm.is_mirrored_copy {
                                    b.swap(1, 2);
                                }
                                // Keep ray-cast sample positions strictly inside the triangle (never
                                // on the knife-edge seam shared with a neighboring tilted facet).
                                let b_cast = if b[0].min(b[1]).min(b[2]) < 0.01 {
                                    const INSET: f32 = 0.012;
                                    [
                                        b[0] * (1.0 - INSET) + INSET * (1.0 / 3.0),
                                        b[1] * (1.0 - INSET) + INSET * (1.0 / 3.0),
                                        b[2] * (1.0 - INSET) + INSET * (1.0 / 3.0),
                                    ]
                                } else {
                                    b
                                };
                                let pos = Vec3::new(
                                    tri.v[0].x * b_cast[0] as f64 + tri.v[1].x * b_cast[1] as f64 + tri.v[2].x * b_cast[2] as f64,
                                    tri.v[0].y * b_cast[0] as f64 + tri.v[1].y * b_cast[1] as f64 + tri.v[2].y * b_cast[2] as f64,
                                    tri.v[0].z * b_cast[0] as f64 + tri.v[1].z * b_cast[1] as f64 + tri.v[2].z * b_cast[2] as f64,
                                );
                                let n_face = tri.normal;
                                let n_shade = if pm.is_smooth {
                                    Vec3::new(
                                        tri.v_normals[0].x * b_cast[0] as f64 + tri.v_normals[1].x * b_cast[1] as f64 + tri.v_normals[2].x * b_cast[2] as f64,
                                        tri.v_normals[0].y * b_cast[0] as f64 + tri.v_normals[1].y * b_cast[1] as f64 + tri.v_normals[2].y * b_cast[2] as f64,
                                        tri.v_normals[0].z * b_cast[0] as f64 + tri.v_normals[1].z * b_cast[1] as f64 + tri.v_normals[2].z * b_cast[2] as f64,
                                    )
                                    .normalize()
                                } else {
                                    n_face
                                };

                                if let Some(ref hi_bvh) = hi_bvhs_ref[mi] {
                                    if mi == rep_mi {
                                        hi_total_ref[mi].fetch_add(1, Ordering::Relaxed);
                                    }
                                    let hit_opt = hi_bvh.cast_surface(pos, n_shade, n_face, ti, b_cast);
                                    let (sample_pos, sample_n, sample_fn) = match hit_opt {
                                        Some(hit) => {
                                            // Smoothly guard against grazing/back-facing boundary hits
                                            // near sharp ridges or UV chart borders so tangent-space
                                            // normal maps never emit extreme cyan/orange edge spikes.
                                            let d = hit.normal.dot(n_shade);
                                            let safe_n = if d < 0.50 {
                                                let blend = ((0.50 - d) / 0.85).clamp(0.0, 1.0);
                                                hit.normal
                                                    .scale(1.0 - blend)
                                                    .add(n_shade.scale(blend))
                                                    .normalize()
                                            } else {
                                                hit.normal
                                            };
                                            (hit.pos, safe_n, hit.face_normal)
                                        }
                                        None => {
                                            if mi == rep_mi {
                                                hi_miss_ref[mi].fetch_add(1, Ordering::Relaxed);
                                            }
                                            (pos, n_shade, n_face)
                                        }
                                    };
                                    if trace_ao_here {
                                        // Trace contact AO against OTHER scene parts only (excluding
                                        // `mi`'s own coarse low-poly triangles) and self-occlusion
                                        // directly against `high`'s detailed BVH.
                                        let other_ao = compute_texel_ao(
                                            bvh_ref.occluders_for(mi),
                                            sample_pos,
                                            sample_fn,
                                            ao_radius,
                                            rot_angle + (si as f64) * 1.1,
                                            Some(mi as u32),
                                            scene_has_sunk,
                                        );
                                        let hi_ao = if hit_opt.is_some() {
                                            hi_bvh.compute_ao(
                                                sample_pos,
                                                sample_n,
                                                sample_fn,
                                                ao_radius,
                                                rot_angle + (si as f64) * 1.1,
                                            )
                                        } else {
                                            1.0
                                        };
                                        ao_sum += other_ao.min(hi_ao);
                                        ao_open = ao_open.max(other_ao.min(hi_ao));
                                    }
                                    ht_sum += sample_pos.y.max(0.0) as f32;
                                    up_sum += sample_n.y.clamp(0.0, 1.0) as f32;

                                    const MAX_CONV_SQ: f64 = 0.011 * 0.011;
                                    let et = &edge_ref[mi];
                                    let mut best_ew = 0.0_f32;
                                    for &ei in &et.tri_edges[ti] {
                                        let edge = &et.edges[ei as usize];
                                        let dist_sq = point_segment_dist_sq(pos, edge.p0, edge.p1);
                                        if edge.is_convex && dist_sq < MAX_CONV_SQ {
                                            let dist = dist_sq.sqrt();
                                            let w = (smoothstep_f64(0.011, 0.0, dist).powf(1.35) as f32)
                                                * edge.strength;
                                            if w > best_ew {
                                                best_ew = w;
                                            }
                                        }
                                    }
                                    // Catch sharp baked ridge crests on `high` for edge highlights
                                    // without injecting coarse low-poly concave triangle sticks.
                                    if hit_opt.is_some() {
                                        let dev = (1.0 - sample_n.dot(n_shade).clamp(-1.0, 1.0)) as f32;
                                        if dev > 0.03 {
                                            let ridge_w = ((dev - 0.03) * 3.2).clamp(0.0, 0.65);
                                            if ridge_w > best_ew {
                                                best_ew = ridge_w;
                                            }
                                        }
                                    }
                                    ew_sum += best_ew;
                                    if mi == rep_mi {
                                        rn_c[row_off + px] = [
                                            sample_n.x as f32,
                                            sample_n.y as f32,
                                            sample_n.z as f32,
                                        ];
                                    }
                                } else {
                                    if trace_ao_here {
                                        let ao_val = compute_texel_ao(bvh_ref.occluders_for(mi), pos, n_face, ao_radius, rot_angle + (si as f64) * 1.1, None, scene_has_sunk);
                                        ao_sum += ao_val;
                                        ao_open = ao_open.max(ao_val);
                                    }
                                    ht_sum += pos.y.max(0.0) as f32;
                                    up_sum += n_shade.y.clamp(0.0, 1.0) as f32;

                                    // Convex edge wear, concave crevice proximity, and 3mm rounded-edge normal
                                    // (individual modelled bricks `brick(mortar=False)` use slightly wider ~5mm rounding)
                                    let is_brick_no_mortar = pm
                                        .triangle_material(ti)
                                        .is_some_and(|m| m.base == BaseMaterial::Brick && !m.mortar);
                                    // Slice 11b: a liquid's free surface has no rounded edges; rounding
                                    // its narrow meniscus bands raised a bead at every wall facet.
                                    let is_liquid =
                                        pm.triangle_material(ti).is_some_and(|m| m.base == BaseMaterial::Liquid);
                                    let eff_round = if is_liquid {
                                        0.0
                                    } else if is_brick_no_mortar && edge_rounding_m > 0.0 {
                                        (edge_rounding_m * 1.65).max(0.005)
                                    } else {
                                        edge_rounding_m
                                    };
                                    let max_conv_sq = 0.011_f64.max(eff_round).powi(2);
                                    const MAX_CONC_SQ: f64 = 0.028 * 0.028;

                                    let et = &edge_ref[mi];
                                    let mut best_ew = 0.0_f32;
                                    let mut best_cv = 0.0_f32;
                                    let mut bent_acc = Vec3::ZERO;
                                    for &ei in &et.tri_edges[ti] {
                                        let edge = &et.edges[ei as usize];
                                        let dist_sq = point_segment_dist_sq(pos, edge.p0, edge.p1);
                                        if edge.is_convex {
                                            if dist_sq >= max_conv_sq {
                                                continue;
                                            }
                                            let dist = dist_sq.sqrt();
                                            if dist < 0.011 {
                                                let w = (smoothstep_f64(0.011, 0.0, dist).powf(1.35) as f32) * edge.strength;
                                                if w > best_ew {
                                                    best_ew = w;
                                                }
                                            }
                                            if mi == rep_mi && eff_round > 0.0 && dist < eff_round {
                                                let other_n = if n_face.dot(edge.n1) >= n_face.dot(edge.n2) {
                                                    edge.n2
                                                } else {
                                                    edge.n1
                                                };
                                                let rw = smoothstep_f64(eff_round, 0.0, dist) * 0.48 * (edge.strength as f64);
                                                bent_acc = bent_acc.add(other_n.scale(rw));
                                            }
                                        } else if dist_sq < MAX_CONC_SQ {
                                            let dist = dist_sq.sqrt();
                                            let w = smoothstep_f64(0.028, 0.0, dist) as f32 * edge.strength;
                                            if w > best_cv {
                                                best_cv = w;
                                            }
                                        }
                                    }
                                    ew_sum += best_ew;
                                    cv_sum += best_cv;
                                    if mi == rep_mi {
                                        let macro_n = n_shade.add(bent_acc).normalize();
                                        rn_c[row_off + px] = [macro_n.x as f32, macro_n.y as f32, macro_n.z as f32];
                                    }
                                }
                            }

                            ao_c[row_off + px] = if trace_ao_here {
                                let ao = if n_sample >= 2 { ao_open.clamp(0.0, 1.0) } else { (ao_sum * inv_m).clamp(0.0, 1.0) };
                                // Slice 61: skin lets light through and round a fold. Occlusion at
                                // full strength drew a hard dark line under every fold of a body and
                                // showed its own sampling grain on smooth skin.
                                if rep_pm.triangle_material(ti).is_some_and(|m| m.base == BaseMaterial::Skin) {
                                    1.0 - (1.0 - ao) * SKIN_AO_STRENGTH
                                } else {
                                    ao
                                }
                            } else {
                                -1.0 // filled from same-chart traced neighbors in Pass 2
                            };
                            ew_c[row_off + px] = (ew_sum * inv_m).clamp(0.0, 1.0);
                            cv_c[row_off + px] = (cv_sum * inv_m).clamp(0.0, 1.0);
                            ht_c[row_off + px] = ht_sum * inv_m;
                            up_c[row_off + px] = (up_sum * inv_m).clamp(0.0, 1.0);
                        }
                    }
                });
            }
        });
    }

    // Pass 1b (painted style only): crisp full-res short-range part-contact & concave crevice line mask.
    if compute_crevice_line {
        let cr_chunks: Vec<&mut [f32]> = raw_crevice_line.chunks_mut(rows_per_chunk * s).collect();
        let gbuf_ref = &gbuf;
        let bvh_ref = &bvh;
        let hi_bvhs_ref = &hi_bvhs;
        let cv_ref = &mask_concave;
        let rep_members_ref = &rep_to_members;

        std::thread::scope(|scope| {
            for (chunk_idx, cr_c) in cr_chunks.into_iter().enumerate() {
                let y_start = chunk_idx * rows_per_chunk;
                scope.spawn(move || {
                    let rows = cr_c.len() / s;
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
                            // At >= 1024 px, trace every other pixel on a checkerboard; every
                            // skipped pixel's 4 cardinal neighbours are traced and filled in
                            // `light_aa_same_chart`, cutting Pass 1b BVH rays in half with crisp lines.
                            if s >= 1024 && ((px + py) & 1) == 1 {
                                cr_c[row_off + px] = -1.0;
                                continue;
                            }
                            let rep_mi = tex.mesh_idx as usize;
                            let ti = tex.tri_idx as usize;
                            let rep_pm = &scene.meshes[rep_mi];
                            let members = &rep_members_ref[rep_mi];
                            let sample_members: [usize; 3];
                            let n_sample: usize = if members.len() <= 1 {
                                sample_members = [rep_mi, 0, 0];
                                1
                            } else if members.len() == 2 {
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
                            let rot_angle = 2.0
                                * PI
                                * ((px as f64) * 0.7548776662 + (py as f64) * 0.5698402910)
                                    .fract();
                            let mut sum_cr = 0.0_f32;
                            for (si, &mi) in sample_members[..n_sample].iter().enumerate() {
                                let pm = &scene.meshes[mi];
                                let tri = &pm.triangles[ti];
                                let mut b = tex.bary;
                                if pm.is_mirrored_copy != rep_pm.is_mirrored_copy {
                                    b.swap(1, 2);
                                }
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
                                if let Some(ref hi_bvh) = hi_bvhs_ref[mi] {
                                    let b_cast = if b[0].min(b[1]).min(b[2]) < 0.01 {
                                        const INSET: f32 = 0.012;
                                        [
                                            b[0] * (1.0 - INSET) + INSET * (1.0 / 3.0),
                                            b[1] * (1.0 - INSET) + INSET * (1.0 / 3.0),
                                            b[2] * (1.0 - INSET) + INSET * (1.0 / 3.0),
                                        ]
                                    } else {
                                        b
                                    };
                                    let p_cast = Vec3::new(
                                        tri.v[0].x * b_cast[0] as f64
                                            + tri.v[1].x * b_cast[1] as f64
                                            + tri.v[2].x * b_cast[2] as f64,
                                        tri.v[0].y * b_cast[0] as f64
                                            + tri.v[1].y * b_cast[1] as f64
                                            + tri.v[2].y * b_cast[2] as f64,
                                        tri.v[0].z * b_cast[0] as f64
                                            + tri.v[1].z * b_cast[1] as f64
                                            + tri.v[2].z * b_cast[2] as f64,
                                    );
                                    let n_shade = if pm.is_smooth {
                                        Vec3::new(
                                            tri.v_normals[0].x * b_cast[0] as f64
                                                + tri.v_normals[1].x * b_cast[1] as f64
                                                + tri.v_normals[2].x * b_cast[2] as f64,
                                            tri.v_normals[0].y * b_cast[0] as f64
                                                + tri.v_normals[1].y * b_cast[1] as f64
                                                + tri.v_normals[2].y * b_cast[2] as f64,
                                            tri.v_normals[0].z * b_cast[0] as f64
                                                + tri.v_normals[1].z * b_cast[1] as f64
                                                + tri.v_normals[2].z * b_cast[2] as f64,
                                        )
                                        .normalize()
                                    } else {
                                        tri.normal
                                    };
                                    let (sp, sn, sfn, hi_hit) = match hi_bvh
                                        .cast_surface(p_cast, n_shade, tri.normal, ti, b_cast)
                                    {
                                        Some(hit) => (hit.pos, hit.normal, hit.face_normal, true),
                                        None => (p_cast, n_shade, tri.normal, false),
                                    };
                                    let other_cr = compute_texel_crevice_line(
                                        bvh_ref.occluders_for(mi),
                                        sp,
                                        sfn,
                                        crevice_radius,
                                        rot_angle + (si as f64) * 0.785,
                                        Some(mi as u32),
                                    );
                                    let hi_cr = if hi_hit {
                                        hi_bvh.compute_crevice_line(
                                            sp,
                                            sn,
                                            sfn,
                                            crevice_radius,
                                            rot_angle + (si as f64) * 0.785,
                                        )
                                    } else {
                                        0.0
                                    };
                                    sum_cr += other_cr.max(hi_cr);
                                } else {
                                    sum_cr += compute_texel_crevice_line(
                                        bvh_ref.occluders_for(mi),
                                        pos,
                                        tri.normal,
                                        crevice_radius,
                                        rot_angle + (si as f64) * 0.785,
                                        None,
                                    );
                                }
                            }
                            let contact = (sum_cr / (n_sample as f32)).clamp(0.0, 1.0);
                            // For `bake_from(high)` parts, cracks come from `hi_bvh` grazing rays
                            // and baked AO (never coarse low-poly triangle edges).
                            let concave_sharp = if hi_bvhs_ref[rep_mi].is_some() {
                                0.0
                            } else {
                                cv_ref[idx].powf(1.35)
                            };
                            cr_c[row_off + px] = contact.max(concave_sharp).clamp(0.0, 1.0);
                        }
                    }
                });
            }
        });
    }

    // Pass 2: Fill checkerboard AO samples from same-chart traced neighbors (re-tracing sharp
    // occlusion boundaries so buried under-brick texels never bleed into narrow mortar joints),
    // then run an occlusion-preserving bilateral 3x3 same-chart blur in parallel.
    if s >= 1024 {
        fill_half_res_ao_same_chart(
            &mut raw_ao,
            &mask_chart_id,
            &gbuf,
            scene,
            &bvh,
            &hi_bvhs,
            &rep_to_members,
            ao_radius,
            s,
            n_threads,
        );
    }
    let mask_ao = blur_same_chart(&raw_ao, &mask_chart_id, s, n_threads);
    let mut mask_crevice_line = if compute_crevice_line {
        light_aa_same_chart(&raw_crevice_line, &mask_chart_id, s, n_threads)
    } else {
        Vec::new()
    };
    let mut mask_cavity = vec![0.0_f32; n_px];
    for i in 0..n_px {
        if mask_chart_id[i] >= 0 {
            let ao_cav = ((1.0 - mask_ao[i]) * 1.15).clamp(0.0, 1.0).powf(1.25);
            mask_cavity[i] = mask_concave[i].max(ao_cav).clamp(0.0, 1.0);
            if compute_crevice_line && hi_bvhs[gbuf[i].mesh_idx as usize].is_some() {
                let hi_crack = (((1.0 - mask_ao[i]) - 0.22).max(0.0) * 1.55).clamp(0.0, 0.85);
                if hi_crack > mask_crevice_line[i] {
                    mask_crevice_line[i] = hi_crack;
                }
            }
        }
    }
    let bake_misses: Vec<(String, usize, usize)> = scene
        .meshes
        .iter()
        .enumerate()
        .filter_map(|(mi, pm)| {
            if pm.bake_source.is_some() {
                Some((
                    pm.name.clone(),
                    hi_miss_counts[mi].load(Ordering::Relaxed),
                    hi_total_counts[mi].load(Ordering::Relaxed),
                ))
            } else {
                None
            }
        })
        .collect();
    stage_timings_ms.push(("masks".to_string(), t_masks.elapsed().as_secs_f64() * 1000.0));

    Ok(BakedAtlasMasks {
        layout,
        gbuf,
        rep_to_members,
        longest_axes,
        is_round_mesh,
        asset_height_m,
        base_period_m,
        mask_ao,
        mask_edge_wear,
        mask_cavity,
        mask_crevice_line,
        mask_height,
        mask_up,
        rounded_normal_w,
        mask_chart_id,
        bake_misses,
        stage_timings_ms,
    })
}

fn bake_pbr_uncached(
    scene: &SceneMesh,
    atlas_size: u32,
    gutter_px: u32,
    edge_rounding_m: f64,
    build_seed: i64,
) -> Result<PbrTextureSet, String> {
    let BakedAtlasMasks {
        layout,
        gbuf,
        longest_axes,
        is_round_mesh,
        asset_height_m,
        base_period_m,
        mask_ao,
        mask_edge_wear,
        mask_cavity,
        mask_height,
        mask_up,
        rounded_normal_w,
        mask_chart_id,
        bake_misses,
        mut stage_timings_ms,
        ..
    } = bake_atlas_masks(scene, atlas_size, gutter_px, edge_rounding_m, false)?;

    let s = atlas_size as usize;
    let n_px = s * s;
    let n_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, BAKE_MAX_THREADS);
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

    // Pass 3: Compose final base colour, ORM, and tangent-space normal map in parallel over row bands.
    let t_compose = Instant::now();
    let deposit_index = SceneDepositIndex::build(scene);
    // Pre-prepare each image material's PBR tables ONCE before spawning threads (zero locks per texel).
    let part_image_maps: Vec<Vec<Option<Arc<PreparedImageMaps>>>> = scene
        .meshes
        .iter()
        .map(|pm| {
            pm.materials
                .iter()
                .map(|m| {
                    m.image_base.as_ref().and_then(|img| {
                        let maps = get_or_prepare_image_maps(img)?;
                        let _ = maps.pbr();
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
    let mut orm_rgb = vec![0_u8; n_px * 3];
    for px in orm_rgb.chunks_exact_mut(3) {
        px[0] = 255; // neutral open AO
        px[1] = 200; // neutral matte roughness
        px[2] = 0;   // dielectric metalness
    }
    let mut normal_rgb = vec![128_u8; n_px * 3];
    // Initialize uncovered normal pixels to neutral flat tangent-space normal (128, 128, 255)
    for px in normal_rgb.chunks_exact_mut(3) {
        px[0] = 128;
        px[1] = 128;
        px[2] = 255;
    }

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

        let gbuf_ref = &gbuf;
        let layout_ref = &layout;
        let ao_ref = &mask_ao;
        let ew_ref = &mask_edge_wear;
        let cav_ref = &mask_cavity;
        let ht_ref = &mask_height;
        let up_ref = &mask_up;
        let rn_ref = &rounded_normal_w;
        let longest_ref = &longest_axes;
        let round_ref = &is_round_mesh;
        let dep_index_ref = &deposit_index;
        let img_maps_ref = &part_image_maps;
        let shelter_bvh = crate::cover::build_scene_shelter_bvh(scene);
        let shelter_ref = shelter_bvh.as_ref();

        std::thread::scope(|scope| {
            for (chunk_idx, (((bc_c, orm_c), nrm_c), mut alp_c)) in bc_chunks
                .into_iter()
                .zip(orm_chunks)
                .zip(nrm_chunks)
                .zip(alpha_chunks.drain(..))
                .enumerate()
            {
                let y_start = chunk_idx * rows_per_chunk;
                scope.spawn(move || {
                    // Slice 32b: base recipes keep their finest detail at two texels or more.
                    crate::texel_filter::set_texel_m(1.0 / layout_ref.texel_density_ppm.max(1e-6));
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
                            let mi = tex.mesh_idx as usize;
                            let ti = tex.tri_idx as usize;
                            let pm = &scene.meshes[mi];
                            let tri = &pm.triangles[ti];
                            let b = tex.bary;

                            let pos = Vec3::new(
                                tri.v[0].x * b[0] as f64 + tri.v[1].x * b[1] as f64 + tri.v[2].x * b[2] as f64,
                                tri.v[0].y * b[0] as f64 + tri.v[1].y * b[1] as f64 + tri.v[2].y * b[2] as f64,
                                tri.v[0].z * b[0] as f64 + tri.v[1].z * b[1] as f64 + tri.v[2].z * b[2] as f64,
                            );

                            let is_default_cover_shell =
                                pm.cover_shell_meta.is_some() && pm.materials.is_empty();

                            // Resolve material spec without per-texel cloning when borrowing explicit MaterialSpec.
                            let tri_mat_idx = if !pm.tri_material.is_empty() {
                                pm.tri_material.get(ti).copied().flatten()
                            } else if !pm.materials.is_empty() {
                                Some(0)
                            } else {
                                None
                            };
                            let (resolved_mat, prepped_img): (Cow<'_, MaterialSpec>, Option<&PreparedImageMaps>) =
                                if let Some(mat_idx) = tri_mat_idx {
                                    if let Some(mat) = pm.materials.get(mat_idx) {
                                        let maps = img_maps_ref[mi]
                                            .get(mat_idx)
                                            .and_then(|o| o.as_deref());
                                        (Cow::Borrowed(mat), maps)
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
                                        Cow::Owned(MaterialSpec::from_texture_spec(&pm.textures[tex_idx])),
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

                            // Compute material UV (wood aligns along longest axis + end rings;
                            // generally-unwrapped meshes sample in clean unwrapped world-scale
                            // metres so broken pre-unwrap UVs never smear or flip micro-normals).
                            let (tri_mat_uv, is_end_face) =
                                if !is_default_cover_shell && resolved_mat.is_wood_aligned() && !round_ref[mi] {
                                    wood_project_tri(tri.v, tri.normal, longest_ref[mi])
                                } else if pm.needs_general_unwrap {
                                    let auv = layout_ref.atlas_uvs[mi][ti];
                                    let uv_scale =
                                        (layout_ref.atlas_size as f64) / layout_ref.texel_density_ppm.max(1e-6);
                                    (
                                        [
                                            [auv[0][0] * uv_scale, auv[0][1] * uv_scale],
                                            [auv[1][0] * uv_scale, auv[1][1] * uv_scale],
                                            [auv[2][0] * uv_scale, auv[2][1] * uv_scale],
                                        ],
                                        false,
                                    )
                                } else {
                                    (tri.uv, false)
                                };

                            let u_m = tri_mat_uv[0][0] * b[0] as f64
                                + tri_mat_uv[1][0] * b[1] as f64
                                + tri_mat_uv[2][0] * b[2] as f64;
                            let v_m = tri_mat_uv[0][1] * b[0] as f64
                                + tri_mat_uv[1][1] * b[1] as f64
                                + tri_mat_uv[2][1] * b[2] as f64;

                            if let Some(ref mut a_slice) = alp_c {
                                if let Some(ref cutout) = resolved_mat.cutout {
                                    let chart = &layout_ref.charts[tex.chart_id as usize];
                                    let u_orig = tri.uv[0][0] * b[0] as f64
                                        + tri.uv[1][0] * b[1] as f64
                                        + tri.uv[2][0] * b[2] as f64;
                                    let v_orig = tri.uv[0][1] * b[0] as f64
                                        + tri.uv[1][1] * b[1] as f64
                                        + tri.uv[2][1] * b[2] as f64;
                                    let u_span = (chart.u_max - chart.u_min).max(1e-6);
                                    let v_span = (chart.v_max - chart.v_min).max(1e-6);
                                    let nu = ((u_orig - chart.u_min) / u_span).clamp(0.0, 1.0);
                                    // glTF V runs top-to-bottom, so invert to y-up for cutout outlines
                                    let nv_up = 1.0 - ((v_orig - chart.v_min) / v_span).clamp(0.0, 1.0);
                                    a_slice[row_off + px] =
                                        cutout.alpha_u8_for(u_m, v_m, nu, nv_up, resolved_mat.scale, false);
                                } else {
                                    a_slice[row_off + px] = 255;
                                }
                            }

                            let masks = TexelMasks {
                                ao: ao_ref[idx],
                                edge_wear: ew_ref[idx],
                                cavity: cav_ref[idx],
                                height_m: ht_ref[idx],
                                asset_height_m,
                                up_facing: up_ref[idx],
                            };

                            let (mut sample, image_micro_ao) = if is_default_cover_shell {
                                // Cover shell defaults to a snow-like rough dielectric material tinted to
                                // the shell's cover colour (or vertex-feathered colour when soft > 0).
                                let base_lin = if let Some(vc) = tri.vertex_colors {
                                    [
                                        (vc[0][0] * b[0] + vc[1][0] * b[1] + vc[2][0] * b[2]).clamp(0.0, 1.0),
                                        (vc[0][1] * b[0] + vc[1][1] * b[1] + vc[2][1] * b[2]).clamp(0.0, 1.0),
                                        (vc[0][2] * b[0] + vc[1][2] * b[1] + vc[2][2] * b[2]).clamp(0.0, 1.0),
                                    ]
                                } else {
                                    pm.colors[tri.color_idx].to_linear_rgb()
                                };
                                (
                                    sample_cover_shell_dielectric(
                                        base_lin,
                                        [pos.x, pos.y, pos.z],
                                        scene.tile,
                                        (build_seed as u64) ^ 0x5A0C_E115,
                                    ),
                                    1.0_f32,
                                )
                            } else {
                                let break_repeats = resolved_mat.image_base.as_ref().is_some_and(|img| {
                                    let chart = &layout_ref.charts[tex.chart_id as usize];
                                    let span_m = (chart.u_max - chart.u_min)
                                        .max(chart.v_max - chart.v_min);
                                    (span_m / (img.size_m * resolved_mat.scale).max(1e-4))
                                        >= REPEATS_AUTO_THRESHOLD
                                });
                                let (mut s, mao) = compose_material_texel_with_maps(
                                    &resolved_mat,
                                    u_m,
                                    v_m,
                                    [pos.x, pos.y, pos.z],
                                    is_end_face,
                                    base_period_m * resolved_mat.scale,
                                    scene.tile,
                                    masks,
                                    break_repeats,
                                    prepped_img,
                                );
                                if !resolved_mat.layers.is_empty() {
                                    // Slice 32: layers blended over the composed base by masks.
                                    let nrm = rn_ref[idx];
                                    crate::layers::apply_layers_pbr(
                                        &mut s,
                                        &resolved_mat,
                                        u_m,
                                        v_m,
                                        [pos.x, pos.y, pos.z],
                                        [nrm[0] as f64, nrm[1] as f64, nrm[2] as f64],
                                        is_end_face,
                                        base_period_m,
                                        scene.tile,
                                        masks,
                                    );
                                }
                                if !dep_index_ref.is_empty() {
                                    let deps = dep_index_ref.deposits_for(mi, pm, ti);
                                    if !deps.is_empty() {
                                        apply_deposits_to_pbr_sample(
                                            &mut s,
                                            deps,
                                            pos,
                                            scene.tile,
                                            resolved_mat.seed,
                                        );
                                    }
                                }
                                (s, mao)
                            };

                            // Slice 15: layer cloth micro-wrinkles or twisted rope strands into the normal map.
                            if !is_default_cover_shell {
                                if let Some(ref sm) = pm.soft_meta {
                                    if sm.wrinkle_strength > 1e-4 {
                                        let wn = crate::settle::sample_cloth_wrinkle_normal(
                                            u_m,
                                            v_m,
                                            sm.stiffness,
                                            sm.wrinkle_strength,
                                            sm.seed,
                                        );
                                        let nx = sample.micro_normal[0] + wn[0];
                                        let ny = sample.micro_normal[1] + wn[1];
                                        let nz = (sample.micro_normal[2] * wn[2]).max(0.1);
                                        let nl = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
                                        sample.micro_normal = [nx / nl, ny / nl, nz / nl];
                                    }
                                    if sm.rope_twist > 0.0 && sm.rope_radius > 1e-5 {
                                        let (albedo_mul, rough_add, rn) =
                                            crate::settle::sample_rope_twist_detail(
                                                u_m,
                                                v_m,
                                                sm.rope_radius,
                                                sm.rope_twist,
                                                sm.seed,
                                            );
                                        for ch in 0..3 {
                                            sample.base_color[ch] =
                                                (sample.base_color[ch] * albedo_mul).clamp(0.0, 1.0);
                                        }
                                        sample.roughness =
                                            (sample.roughness + rough_add).clamp(0.04, 1.0);
                                        let nx = sample.micro_normal[0] * 0.45 + rn[0];
                                        let ny = sample.micro_normal[1] * 0.45 + rn[1];
                                        let nz = (sample.micro_normal[2] * rn[2]).max(0.1);
                                        let nl = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
                                        sample.micro_normal = [nx / nl, ny / nl, nz / nl];
                                    }
                                }
                            }

                            // Macro world normal & material tangent basis (needed by stain, per-texel
                            // cover normal relief, and final tangent-space normal projection).
                            let n_macro = Vec3::new(
                                rn_ref[idx][0] as f64,
                                rn_ref[idx][1] as f64,
                                rn_ref[idx][2] as f64,
                            )
                            .normalize();
                            let (t_mat, b_mat) = triangle_uv_tangent_basis(tri.v, tri_mat_uv, n_macro);

                            // Compose soft cover (`cover(soft=...)` / `kind="lichen"|"moss"`) per texel,
                            // or non-cover vertex colours (`gradient()` / `chip()`), then layer
                            // ground-contact soil staining (`part.stain(...)`) over the base zone.
                            let n_geom = if pm.is_smooth {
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
                            if !is_default_cover_shell {
                                let (tri_covers, tri_stains) = pm.covers_at(ti);
                                if !tri_covers.is_empty() {
                                    crate::cover::apply_soft_covers_to_pbr_sample(
                                        tri_covers,
                                        tri_stains,
                                        pos,
                                        n_macro,
                                        n_geom,
                                        t_mat,
                                        b_mat,
                                        masks.ao,
                                        masks.cavity,
                                        shelter_ref,
                                        scene.tile,
                                        &mut sample,
                                    );
                                }
                                if !tri_stains.is_empty() {
                                    crate::stain::apply_stains_to_pbr_sample(
                                        tri_stains,
                                        pos,
                                        n_macro,
                                        t_mat,
                                        b_mat,
                                        masks.cavity,
                                        scene.tile,
                                        &mut sample,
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
                                            (cc[0][0] * b[0] + cc[1][0] * b[1] + cc[2][0] * b[2]).clamp(0.0, 1.0),
                                            (cc[0][1] * b[0] + cc[1][1] * b[1] + cc[2][1] * b[2]).clamp(0.0, 1.0),
                                            (cc[0][2] * b[0] + cc[1][2] * b[1] + cc[2][2] * b[2]).clamp(0.0, 1.0),
                                        ];
                                        let cov_s = sample_cover_shell_dielectric(
                                            cov_rgb,
                                            [pos.x, pos.y, pos.z],
                                            scene.tile,
                                            (build_seed as u64) ^ 0x5A0C_0AE2,
                                        );
                                        for ch in 0..3 {
                                            sample.base_color[ch] = (sample.base_color[ch] * (1.0 - cov_w)
                                                + cov_s.base_color[ch] * cov_w)
                                                .clamp(0.0, 1.0);
                                        }
                                        sample.roughness = (sample.roughness * (1.0 - cov_w)
                                            + cov_s.roughness * cov_w)
                                            .clamp(0.04, 1.0);
                                        sample.metalness = (sample.metalness * (1.0 - cov_w)).clamp(0.0, 1.0);
                                        let nx = sample.micro_normal[0] * (1.0 - cov_w)
                                            + cov_s.micro_normal[0] * cov_w;
                                        let ny = sample.micro_normal[1] * (1.0 - cov_w)
                                            + cov_s.micro_normal[1] * cov_w;
                                        let nz = (sample.micro_normal[2] * (1.0 - cov_w)
                                            + cov_s.micro_normal[2] * cov_w)
                                            .max(0.05);
                                        let nl = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
                                        sample.micro_normal = [nx / nl, ny / nl, nz / nl];
                                    }
                                } else if let Some(vc) = tri.vertex_colors {
                                    let vr = vc[0][0] * b[0] + vc[1][0] * b[1] + vc[2][0] * b[2];
                                    let vg = vc[0][1] * b[0] + vc[1][1] * b[1] + vc[2][1] * b[2];
                                    let vb = vc[0][2] * b[0] + vc[1][2] * b[1] + vc[2][2] * b[2];
                                    if resolved_mat.is_plain_color_fallback {
                                        sample.base_color = [vr.clamp(0.0, 1.0), vg.clamp(0.0, 1.0), vb.clamp(0.0, 1.0)];
                                    } else {
                                        sample.base_color = [
                                            (sample.base_color[0] * vr).clamp(0.0, 1.0),
                                            (sample.base_color[1] * vg).clamp(0.0, 1.0),
                                            (sample.base_color[2] * vb).clamp(0.0, 1.0),
                                        ];
                                    }
                                }
                            }

                            // Slice 24: a card part's chart holds its strand picture.
                            let image_micro_ao = match crate::cards::sheet_of(&resolved_mat) {
                                Some(sheet) => {
                                    let (nu, nv_up) = crate::cards::chart_nuv(
                                        &layout_ref.charts[tex.chart_id as usize],
                                        tri,
                                        b,
                                    );
                                    crate::cards::shade_pbr_sample(sheet, nu, nv_up, &mut sample, image_micro_ao)
                                }
                                None => image_micro_ao,
                            };

                            // Composite surface decals (paint wears/grimes; print stays crisp).
                            if !pm.decals.is_empty() {
                                let n_dec = if pm.is_smooth {
                                    Vec3::new(
                                        tri.v_normals[0].x * b[0] as f64 + tri.v_normals[1].x * b[1] as f64 + tri.v_normals[2].x * b[2] as f64,
                                        tri.v_normals[0].y * b[0] as f64 + tri.v_normals[1].y * b[1] as f64 + tri.v_normals[2].y * b[2] as f64,
                                        tri.v_normals[0].z * b[0] as f64 + tri.v_normals[1].z * b[1] as f64 + tri.v_normals[2].z * b[2] as f64,
                                    )
                                    .normalize()
                                } else {
                                    tri.normal
                                };
                                apply_decals_to_pbr_sample(
                                    &pm.decals,
                                    pos,
                                    n_dec,
                                    &mut sample,
                                    &resolved_mat,
                                    masks,
                                    scene.tile,
                                    build_seed,
                                );
                            }

                            // Perturb rounded-edge macro normal with material micro-normal in world space,
                            // then project into the exact MikkTSpace atlas tangent basis `(T_a, B_a, N_interp)`.
                            let mn = sample.micro_normal;
                            let n_world = t_mat
                                .scale(mn[0] as f64)
                                .add(b_mat.scale(mn[1] as f64))
                                .add(n_macro.scale(mn[2] as f64))
                                .normalize();

                            let n_interp = if pm.is_smooth {
                                Vec3::new(
                                    tri.v_normals[0].x * b[0] as f64 + tri.v_normals[1].x * b[1] as f64 + tri.v_normals[2].x * b[2] as f64,
                                    tri.v_normals[0].y * b[0] as f64 + tri.v_normals[1].y * b[1] as f64 + tri.v_normals[2].y * b[2] as f64,
                                    tri.v_normals[0].z * b[0] as f64 + tri.v_normals[1].z * b[1] as f64 + tri.v_normals[2].z * b[2] as f64,
                                )
                                .normalize()
                            } else {
                                tri.normal
                            };
                            let ts = layout_ref.tangents[mi][ti];
                            let raw_ta = Vec3::new(
                                (ts[0][0] * b[0] + ts[1][0] * b[1] + ts[2][0] * b[2]) as f64,
                                (ts[0][1] * b[0] + ts[1][1] * b[1] + ts[2][1] * b[2]) as f64,
                                (ts[0][2] * b[0] + ts[1][2] * b[1] + ts[2][2] * b[2]) as f64,
                            );
                            let t_orth = raw_ta.sub(n_interp.scale(raw_ta.dot(n_interp)));
                            let t_a = if t_orth.length_sq() > 1e-10 {
                                t_orth.normalize()
                            } else {
                                t_mat
                            };
                            let sign = if ts[0][3] < 0.0 { -1.0_f64 } else { 1.0_f64 };
                            let b_a = n_interp.cross(t_a).scale(sign).normalize();

                            let mut nts_x = n_world.dot(t_a);
                            let mut nts_y = n_world.dot(b_a);
                            let mut nts_z = n_world.dot(n_interp).max(0.05);
                            let nts_len = (nts_x * nts_x + nts_y * nts_y + nts_z * nts_z).sqrt().max(1e-8);
                            nts_x /= nts_len;
                            nts_y /= nts_len;
                            nts_z /= nts_len;

                            let out_i = (row_off + px) * 3;
                            bc_c[out_i] = (linear_to_srgb(sample.base_color[0]) * 255.0).round().clamp(0.0, 255.0) as u8;
                            bc_c[out_i + 1] = (linear_to_srgb(sample.base_color[1]) * 255.0).round().clamp(0.0, 255.0) as u8;
                            bc_c[out_i + 2] = (linear_to_srgb(sample.base_color[2]) * 255.0).round().clamp(0.0, 255.0) as u8;

                            orm_c[out_i] = ((masks.ao * image_micro_ao).clamp(0.0, 1.0) * 255.0).round() as u8;
                            orm_c[out_i + 1] = (sample.roughness.clamp(0.04, 1.0) * 255.0).round() as u8;
                            orm_c[out_i + 2] = (sample.metalness.clamp(0.0, 1.0) * 255.0).round() as u8;

                            nrm_c[out_i] = ((nts_x * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
                            nrm_c[out_i + 1] = ((nts_y * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
                            nrm_c[out_i + 2] = ((nts_z * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
                        }
                    }
                });
            }
        });
    }

    stage_timings_ms.push(("compose".to_string(), t_compose.elapsed().as_secs_f64() * 1000.0));

    // Pass 3b: Dilate cut-out RGB under alpha=0 texels so filtered edges never show a white or black fringe.
    let t_dilate = Instant::now();
    if has_cutout {
        dilate_cutout_rgb_under_alpha(
            &mut base_color_rgb,
            &mut orm_rgb,
            &mut normal_rgb,
            &base_color_alpha,
            &mask_chart_id,
            s,
            16,
        );
    }

    // Pass 4: Dilate albedo/ORM across the full gutter and dilate tangent-space normals well past
    // `gutter_px` (at least 24 px) so mipmaps never sample flat background or show chart-edge seams.
    let color_dilate_iters = (gutter_px as usize).max(4);
    let normal_dilate_iters = ((gutter_px as usize) * 4).max(24);
    dilate_gutters(
        &mut base_color_rgb,
        &mut orm_rgb,
        &mut normal_rgb,
        &mask_chart_id,
        s,
        color_dilate_iters,
        normal_dilate_iters,
    );
    if has_cutout {
        dilate_alpha_gutters(&mut base_color_alpha, &mask_chart_id, s, (gutter_px as usize).max(4));
    }
    stage_timings_ms.push(("dilate".to_string(), t_dilate.elapsed().as_secs_f64() * 1000.0));

    // Pass 5: Build mipmaps & encode images in parallel (JPEG for albedo & ORM, PNG for normals;
    // RGBA PNG for albedo when cut-outs require per-texel alpha).
    let t_encode = Instant::now();
    let (
        base_color_jpeg,
        base_color_rgba_png,
        orm_jpeg,
        normal_png,
        base_color_mips,
        orm_mips,
        normal_mips,
        alpha_mips,
    ) = std::thread::scope(|scope| {
        let bc_ref = &base_color_rgb;
        let alp_ref = &base_color_alpha;
        let orm_ref = &orm_rgb;
        let nrm_ref = &normal_rgb;

        let h_bc_enc = scope.spawn(move || encode_rgb8_jpeg(atlas_size, atlas_size, bc_ref, 88));
        let h_rgba_enc = scope.spawn(move || {
            if has_cutout {
                encode_rgba8_png(atlas_size, atlas_size, bc_ref, alp_ref).map(Some)
            } else {
                Ok(None)
            }
        });
        let h_orm_enc = scope.spawn(move || encode_rgb8_jpeg(atlas_size, atlas_size, orm_ref, 90));
        // Slice 32b: the glb's normal map is in glTF's convention (green up the image).
        let h_nrm_enc = scope.spawn(move || {
            encode_rgb8_png(atlas_size, atlas_size, &crate::gltf_normals::gltf_normal_rgb(nrm_ref))
        });
        let h_bc_mip = scope.spawn(move || MipChain::from_srgb_rgb8(atlas_size, atlas_size, bc_ref));
        let h_orm_mip = scope.spawn(move || MipChain::from_linear_rgb8(atlas_size, atlas_size, orm_ref, false));
        let h_nrm_mip = scope.spawn(move || MipChain::from_linear_rgb8(atlas_size, atlas_size, nrm_ref, true));
        let h_alp_mip = scope.spawn(move || {
            if has_cutout {
                Some(AlphaMipChain::from_u8(atlas_size, atlas_size, alp_ref))
            } else {
                None
            }
        });

        (
            h_bc_enc.join().unwrap(),
            h_rgba_enc.join().unwrap(),
            h_orm_enc.join().unwrap(),
            h_nrm_enc.join().unwrap(),
            h_bc_mip.join().unwrap(),
            h_orm_mip.join().unwrap(),
            h_nrm_mip.join().unwrap(),
            h_alp_mip.join().unwrap(),
        )
    });
    stage_timings_ms.push(("encode".to_string(), t_encode.elapsed().as_secs_f64() * 1000.0));

    Ok(PbrTextureSet {
        size: atlas_size,
        layout,
        base_color_rgb,
        orm_rgb,
        normal_rgb,
        base_color_jpeg: base_color_jpeg?,
        base_color_rgba_png: base_color_rgba_png?,
        orm_jpeg: orm_jpeg?,
        normal_png: normal_png?,
        base_color_alpha: if has_cutout {
            Some(base_color_alpha)
        } else {
            None
        },
        alpha_mips,
        part_thickness_m,
        base_color_mips,
        orm_mips,
        normal_mips,
        mask_ao,
        mask_edge_wear,
        mask_cavity,
        mask_chart_id,
        bake_misses,
        stage_timings_ms,
    })
}

/// Snow-like rough dielectric default surface for cover shells and soft cover blends.
#[inline]
pub(crate) fn sample_cover_shell_dielectric(
    base_lin: [f32; 3],
    world_pos: [f64; 3],
    tile_x: Option<f64>,
    seed: u64,
) -> PbrSample {
    let drift = world_fbm_3d(world_pos, 4.5, 2, tile_x, seed ^ 0x101);
    let powder = world_fbm_3d(world_pos, 42.0, 2, tile_x, seed ^ 0x202);
    let shade = (0.95 + 0.08 * (drift - 0.5) + 0.04 * (powder - 0.5)) as f32;
    let rough = (0.85 + 0.08 * (1.0 - powder) + 0.04 * (0.5 - drift)).clamp(0.76, 0.96) as f32;
    // Fine granular micro-normal from 3D world-space powder variation
    let eps = 0.004;
    let hx = world_fbm_3d([world_pos[0] + eps, world_pos[1], world_pos[2]], 42.0, 2, tile_x, seed ^ 0x202);
    let hz = world_fbm_3d([world_pos[0], world_pos[1], world_pos[2] + eps], 42.0, 2, tile_x, seed ^ 0x202);
    let nx = -((hx - powder) * 0.45) as f32;
    let ny = -((hz - powder) * 0.45) as f32;
    let nz = 1.0_f32;
    let nl = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
    PbrSample {
        base_color: [
            (base_lin[0] * shade).clamp(0.0, 1.0),
            (base_lin[1] * shade).clamp(0.0, 1.0),
            (base_lin[2] * shade).clamp(0.0, 1.0),
        ],
        roughness: rough,
        metalness: 0.0,
        micro_normal: [nx / nl, ny / nl, nz / nl],
    }
}

#[inline]
fn smoothstep_f64(edge0: f64, edge1: f64, x: f64) -> f64 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Slice 61: share of the traced occlusion that skin keeps.
const SKIN_AO_STRENGTH: f32 = 0.5;

#[inline]
fn compute_texel_ao(
    bvh: &Bvh,
    pos: Vec3,
    normal: Vec3,
    ao_radius: f32,
    rot_angle: f64,
    exclude_mesh: Option<u32>,
    scene_has_sunk: bool,
) -> f32 {
    let up = if normal.y.abs() < 0.9 {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        Vec3::new(1.0, 0.0, 0.0)
    };
    let t = up.cross(normal).normalize();
    let b = normal.cross(t).normalize();

    let eps = (ao_radius * 0.005).clamp(0.0005, 0.002) as f64;
    let orig = [
        (pos.x + normal.x * eps) as f32,
        (pos.y + normal.y * eps) as f32,
        (pos.z + normal.z * eps) as f32,
    ];

    let mut occ = 0.0_f32;
    for i in 0..AO_RAYS_PER_TEXEL {
        // Stratified cosine-weighted hemisphere directions (Malleys method)
        let u1 = (i as f64 + 0.5) / (AO_RAYS_PER_TEXEL as f64);
        let r = u1.sqrt();
        let phi = rot_angle + (i as f64) * 2.399963229728653; // golden angle
        let lx = r * phi.cos();
        let ly = r * phi.sin();
        let lz = (1.0 - u1).max(0.02).sqrt();

        let dir = [
            (t.x * lx + b.x * ly + normal.x * lz) as f32,
            (t.y * lx + b.y * ly + normal.y * lz) as f32,
            (t.z * lx + b.z * ly + normal.z * lz) as f32,
        ];

        let geom_hit: Option<f32> = bvh.trace_closest(orig, dir, 0.0005, ao_radius, exclude_mesh);
        // Implicit ground plane at y = 0 for realistic floor-contact AO.
        // On sunk assets, keep ground-contact AO a soft darkening (never a pitch-black band
        // bleeding up from buried geometry across y = 0), while leaving non-sunk assets unchanged.
        let mut ground_hit: Option<f32> = None;
        if orig[1] > 0.0008 {
            if dir[1] < -1e-4 {
                let tg = -orig[1] / dir[1];
                if tg > 0.0005 && tg < ao_radius {
                    ground_hit = Some(tg);
                }
            }
        } else if orig[1] < -0.005 && dir[1] < 0.20 {
            ground_hit = Some(0.001_f32);
        }

        if let Some(tg) = ground_hit {
            let geom_closer = geom_hit.is_some_and(|gt| gt <= tg);
            if geom_closer {
                let falloff = (1.0 - geom_hit.unwrap() / ao_radius).clamp(0.0, 1.0);
                occ += falloff.sqrt();
            } else if scene_has_sunk {
                let falloff = (1.0 - tg / ao_radius).clamp(0.0, 1.0);
                // Soft contact darkening (~0.52..0.75 AO near y=0, ~0.48 underground) rather than
                // crushing lower rock faces and soil stain into pitch black.
                occ += falloff.sqrt() * 0.48;
            } else {
                let falloff = (1.0 - tg / ao_radius).clamp(0.0, 1.0);
                occ += falloff.sqrt();
            }
        } else if let Some(t_hit) = geom_hit {
            let falloff = (1.0 - t_hit / ao_radius).clamp(0.0, 1.0);
            occ += falloff.sqrt();
        }
    }
    let avg_occ = occ / (AO_RAYS_PER_TEXEL as f32);
    (1.0 - avg_occ * 0.92).clamp(0.08, 1.0)
}

/// Short-range grazing ray probe for painted style: returns `[0, 1]` contact-crevice intensity
/// wherever another part, concave fold, or ground plane meets this surface within `crevice_radius`.
#[inline]
fn compute_texel_crevice_line(
    bvh: &Bvh,
    pos: Vec3,
    normal: Vec3,
    crevice_radius: f32,
    rot_angle: f64,
    exclude_mesh: Option<u32>,
) -> f32 {
    let up = if normal.y.abs() < 0.9 {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        Vec3::new(1.0, 0.0, 0.0)
    };
    let t = up.cross(normal).normalize();
    let b = normal.cross(t).normalize();

    let eps = 0.0008_f64;
    let orig = [
        (pos.x + normal.x * eps) as f32,
        (pos.y + normal.y * eps) as f32,
        (pos.z + normal.z * eps) as f32,
    ];

    // 4 grazing orthogonal rays at ~20 deg elevation catch abutting parts & board/hoop seams cleanly
    const COS_EL: f64 = 0.9397;
    const SIN_EL: f64 = 0.3420;
    let mut best = 0.0_f32;
    for i in 0..4 {
        let phi = rot_angle + (i as f64) * (0.5 * PI);
        let lx = COS_EL * phi.cos();
        let ly = COS_EL * phi.sin();
        let lz = SIN_EL;
        let dir = [
            (t.x * lx + b.x * ly + normal.x * lz) as f32,
            (t.y * lx + b.y * ly + normal.y * lz) as f32,
            (t.z * lx + b.z * ly + normal.z * lz) as f32,
        ];
        let hit = bvh.trace_closest(orig, dir, 0.0004, crevice_radius, exclude_mesh);
        if let Some(t_hit) = hit {
            let prox = ((1.0 - t_hit / crevice_radius).clamp(0.0, 1.0)).powf(1.45);
            if prox > best {
                best = prox;
            }
        }
    }
    // Crisp dark ground-contact seam right where upright faces touch y = 0
    if pos.y >= 0.0 && pos.y < (crevice_radius as f64) * 0.75 && normal.y.abs() < 0.6 {
        let g = (1.0 - (pos.y as f32) / (crevice_radius * 0.75)).clamp(0.0, 1.0).powf(1.5) * 0.85;
        if g > best {
            best = g;
        }
    }
    best
}

/// Very light parallel same-chart anti-aliasing (keeps crevice lines crisp 2-4 px wide without pixel stair-steps).
fn light_aa_same_chart(src: &[f32], chart_ids: &[i32], s: usize, n_threads: usize) -> Vec<f32> {
    let mut dst = src.to_vec();
    let rows_per_chunk = (s + n_threads - 1) / n_threads;
    let chunks: Vec<&mut [f32]> = dst.chunks_mut(rows_per_chunk * s).collect();
    std::thread::scope(|scope| {
        for (chunk_idx, out_c) in chunks.into_iter().enumerate() {
            let y_start = chunk_idx * rows_per_chunk;
            scope.spawn(move || {
                let rows = out_c.len() / s;
                for dy in 0..rows {
                    let y = y_start + dy;
                    let row_off = dy * s;
                    for x in 0..s {
                        let idx = y * s + x;
                        let cid = chart_ids[idx];
                        if cid < 0 {
                            continue;
                        }
                        let c0 = src[idx];
                        let (mut sum, mut wsum) = if c0 >= 0.0 {
                            (c0 * 6.0, 6.0_f32)
                        } else {
                            (0.0_f32, 0.0_f32)
                        };
                        for (dx, dy_n) in [(-1_isize, 0_isize), (1, 0), (0, -1), (0, 1)] {
                            let nx = x as isize + dx;
                            let ny = y as isize + dy_n;
                            if nx < 0 || nx >= s as isize || ny < 0 || ny >= s as isize {
                                continue;
                            }
                            let nidx = (ny as usize) * s + (nx as usize);
                            if chart_ids[nidx] == cid && src[nidx] >= 0.0 {
                                sum += src[nidx];
                                wsum += 1.0;
                            }
                        }
                        out_c[row_off + x] = if wsum > 0.0 { sum / wsum } else { 0.0 };
                    }
                }
            });
        }
    });
    dst
}

#[allow(clippy::too_many_arguments)]
fn fill_half_res_ao_same_chart(
    ao: &mut [f32],
    chart_ids: &[i32],
    gbuf: &[AtlasTexel],
    scene: &SceneMesh,
    bvh: &Bvh,
    hi_bvhs: &[Option<HiPartBvh>],
    rep_to_members: &[Vec<usize>],
    ao_radius: f32,
    s: usize,
    n_threads: usize,
) {
    let src = ao.to_vec();
    let rows_per_chunk = (s + n_threads - 1) / n_threads;
    let chunks: Vec<&mut [f32]> = ao.chunks_mut(rows_per_chunk * s).collect();
    let src_ref = &src;

    std::thread::scope(|scope| {
        for (chunk_idx, out_c) in chunks.into_iter().enumerate() {
            let y_start = chunk_idx * rows_per_chunk;
            scope.spawn(move || {
                let rows = out_c.len() / s;
                for dy in 0..rows {
                    let y = y_start + dy;
                    let row_off = dy * s;
                    for x in 0..s {
                        let idx = y * s + x;
                        let cid = chart_ids[idx];
                        if cid < 0 || src_ref[idx] >= 0.0 {
                            continue;
                        }
                        let mut sum = 0.0_f32;
                        let mut count = 0.0_f32;
                        let mut min_n = f32::INFINITY;
                        let mut max_n = f32::NEG_INFINITY;
                        for oy in -1_isize..=1 {
                            let ny = y as isize + oy;
                            if ny < 0 || ny >= s as isize {
                                continue;
                            }
                            for ox in -1_isize..=1 {
                                let nx = x as isize + ox;
                                if nx < 0 || nx >= s as isize {
                                    continue;
                                }
                                let nidx = (ny as usize) * s + (nx as usize);
                                if chart_ids[nidx] == cid && src_ref[nidx] >= 0.0 {
                                    let v = src_ref[nidx];
                                    sum += v;
                                    count += 1.0;
                                    if v < min_n {
                                        min_n = v;
                                    }
                                    if v > max_n {
                                        max_n = v;
                                    }
                                }
                            }
                        }
                        // On sharp buried-vs-exposed contact boundaries (e.g. a narrow pale mortar
                        // joint next to buried under-brick texels), trace AO directly instead of
                        // bleeding dark interior AO into the exposed joint.
                        if count == 0.0 || (min_n < 0.22 && max_n > 0.46) {
                            let tex = gbuf[idx];
                            let rep_mi = tex.mesh_idx as usize;
                            let ti = tex.tri_idx as usize;
                            let rep_pm = &scene.meshes[rep_mi];
                            let members = &rep_to_members[rep_mi];
                            let mi = if members.is_empty() { rep_mi } else { members[0] };
                            let pm = &scene.meshes[mi];
                            let tri = &pm.triangles[ti];
                            let mut b = tex.bary;
                            if pm.is_mirrored_copy != rep_pm.is_mirrored_copy {
                                b.swap(1, 2);
                            }
                            let pos = Vec3::new(
                                tri.v[0].x * b[0] as f64 + tri.v[1].x * b[1] as f64 + tri.v[2].x * b[2] as f64,
                                tri.v[0].y * b[0] as f64 + tri.v[1].y * b[1] as f64 + tri.v[2].y * b[2] as f64,
                                tri.v[0].z * b[0] as f64 + tri.v[1].z * b[1] as f64 + tri.v[2].z * b[2] as f64,
                            );
                            let rot_angle = 2.0 * PI * ((x as f64) * 0.7548776662 + (y as f64) * 0.5698402910).fract();
                            out_c[row_off + x] = if let Some(ref hi_bvh) = hi_bvhs[mi] {
                                let n_shade = if pm.is_smooth {
                                    Vec3::new(
                                        tri.v_normals[0].x * b[0] as f64 + tri.v_normals[1].x * b[1] as f64 + tri.v_normals[2].x * b[2] as f64,
                                        tri.v_normals[0].y * b[0] as f64 + tri.v_normals[1].y * b[1] as f64 + tri.v_normals[2].y * b[2] as f64,
                                        tri.v_normals[0].z * b[0] as f64 + tri.v_normals[1].z * b[1] as f64 + tri.v_normals[2].z * b[2] as f64,
                                    )
                                    .normalize()
                                } else {
                                    tri.normal
                                };
                                let hit_opt = hi_bvh.cast_surface(pos, n_shade, tri.normal, ti, b);
                                let (sample_pos, sample_n, sample_fn) = match hit_opt {
                                    Some(h) => (h.pos, h.normal, h.face_normal),
                                    None => (pos, n_shade, tri.normal),
                                };
                                let other_ao = compute_texel_ao(
                                    bvh.occluders_for(mi),
                                    sample_pos,
                                    sample_fn,
                                    ao_radius,
                                    rot_angle,
                                    Some(mi as u32),
                                    scene.bounds.min.y < -0.005,
                                );
                                let hi_ao = if hit_opt.is_some() {
                                    hi_bvh.compute_ao(sample_pos, sample_n, sample_fn, ao_radius, rot_angle)
                                } else {
                                    1.0
                                };
                                other_ao.min(hi_ao)
                            } else {
                                compute_texel_ao(bvh.occluders_for(mi), pos, tri.normal, ao_radius, rot_angle, None, scene.bounds.min.y < -0.005)
                            };
                        } else {
                            out_c[row_off + x] = sum / count;
                        }
                    }
                }
            });
        }
    });
}

fn blur_same_chart(src: &[f32], chart_ids: &[i32], s: usize, n_threads: usize) -> Vec<f32> {
    let mut dst = src.to_vec();
    let rows_per_chunk = (s + n_threads - 1) / n_threads;
    let chunks: Vec<&mut [f32]> = dst.chunks_mut(rows_per_chunk * s).collect();

    std::thread::scope(|scope| {
        for (chunk_idx, out_c) in chunks.into_iter().enumerate() {
            let y_start = chunk_idx * rows_per_chunk;
            scope.spawn(move || {
                let rows = out_c.len() / s;
                for dy in 0..rows {
                    let y = y_start + dy;
                    let row_off = dy * s;
                    for x in 0..s {
                        let idx = y * s + x;
                        let cid = chart_ids[idx];
                        if cid < 0 {
                            continue;
                        }
                        let center = src[idx];
                        let mut sum = center * 4.0;
                        let mut wsum = 4.0_f32;
                        for oy in -1_isize..=1 {
                            let ny = y as isize + oy;
                            if ny < 0 || ny >= s as isize {
                                continue;
                            }
                            for ox in -1_isize..=1 {
                                if ox == 0 && oy == 0 {
                                    continue;
                                }
                                let nx = x as isize + ox;
                                if nx < 0 || nx >= s as isize {
                                    continue;
                                }
                                let nidx = (ny as usize) * s + (nx as usize);
                                if chart_ids[nidx] == cid {
                                    let nv = src[nidx];
                                    let diff = nv - center;
                                    // Bilateral edge-preserving weight prevents buried under-brick AO
                                    // from darkening adjacent exposed mortar joints.
                                    let w_sp = if ox == 0 || oy == 0 { 2.0_f32 } else { 1.0_f32 };
                                    let w = w_sp / (1.0 + 25.0 * diff * diff);
                                    sum += nv * w;
                                    wsum += w;
                                }
                            }
                        }
                        out_c[row_off + x] = sum / wsum;
                    }
                }
            });
        }
    });
    dst
}

pub(crate) fn dilate_gutters(
    base_color: &mut [u8],
    orm: &mut [u8],
    normal: &mut [u8],
    chart_ids: &[i32],
    s: usize,
    color_iterations: usize,
    normal_iterations: usize,
) {
    let iterations = color_iterations.max(normal_iterations);
    let n_px = s * s;
    let mut valid: Vec<u8> = chart_ids.iter().map(|&c| u8::from(c >= 0)).collect();
    let mut in_frontier: Vec<u8> = vec![0; n_px];
    let mut frontier: Vec<usize> = Vec::with_capacity(n_px / 8);

    let offsets: [(isize, isize); 8] = [
        (-1, 0),
        (1, 0),
        (0, -1),
        (0, 1),
        (-1, -1),
        (1, -1),
        (-1, 1),
        (1, 1),
    ];

    // Seed initial frontier: invalid pixels directly adjacent to at least one valid chart pixel.
    for y in 0..s {
        let row = y * s;
        for x in 0..s {
            let idx = row + x;
            if valid[idx] != 0 {
                continue;
            }
            for &(dx, dy) in &offsets {
                let nx = x as isize + dx;
                let ny = y as isize + dy;
                if nx >= 0 && nx < s as isize && ny >= 0 && ny < s as isize {
                    let nidx = (ny as usize) * s + (nx as usize);
                    if valid[nidx] != 0 {
                        in_frontier[idx] = 1;
                        frontier.push(idx);
                        break;
                    }
                }
            }
        }
    }

    let mut updates: Vec<(usize, [u8; 3], [u8; 3], [u8; 3])> = Vec::with_capacity(frontier.len());
    let mut next_frontier: Vec<usize> = Vec::with_capacity(frontier.len());

    for iter in 0..iterations {
        if frontier.is_empty() {
            break;
        }
        let dilate_color = iter < color_iterations;
        updates.clear();
        next_frontier.clear();

        for &idx in &frontier {
            let x = (idx % s) as isize;
            let y = (idx / s) as isize;
            let mut bc_acc = [0_u32; 3];
            let mut orm_acc = [0_u32; 3];
            let mut nrm_vec = [0.0_f32; 3];
            let mut count = 0_u32;
            for &(dx, dy) in &offsets {
                let nx = x + dx;
                let ny = y + dy;
                if nx < 0 || nx >= s as isize || ny < 0 || ny >= s as isize {
                    continue;
                }
                let nidx = (ny as usize) * s + (nx as usize);
                if valid[nidx] != 0 {
                    let p = nidx * 3;
                    for c in 0..3 {
                        bc_acc[c] += base_color[p + c] as u32;
                        orm_acc[c] += orm[p + c] as u32;
                    }
                    nrm_vec[0] += (normal[p] as f32) * (2.0 / 255.0) - 1.0;
                    nrm_vec[1] += (normal[p + 1] as f32) * (2.0 / 255.0) - 1.0;
                    nrm_vec[2] += (normal[p + 2] as f32) * (2.0 / 255.0) - 1.0;
                    count += 1;
                }
            }
            if count > 0 {
                let half = count / 2;
                let nz = nrm_vec[2].max(0.05 * (count as f32));
                let nlen = (nrm_vec[0] * nrm_vec[0] + nrm_vec[1] * nrm_vec[1] + nz * nz)
                    .sqrt()
                    .max(1e-6);
                let u_nx = ((nrm_vec[0] / nlen) * 0.5 + 0.5) * 255.0;
                let u_ny = ((nrm_vec[1] / nlen) * 0.5 + 0.5) * 255.0;
                let u_nz = ((nz / nlen) * 0.5 + 0.5) * 255.0;
                updates.push((
                    idx,
                    [
                        ((bc_acc[0] + half) / count) as u8,
                        ((bc_acc[1] + half) / count) as u8,
                        ((bc_acc[2] + half) / count) as u8,
                    ],
                    [
                        ((orm_acc[0] + half) / count) as u8,
                        ((orm_acc[1] + half) / count) as u8,
                        ((orm_acc[2] + half) / count) as u8,
                    ],
                    [
                        u_nx.round().clamp(0.0, 255.0) as u8,
                        u_ny.round().clamp(0.0, 255.0) as u8,
                        u_nz.round().clamp(0.0, 255.0) as u8,
                    ],
                ));
            }
        }

        for &(idx, bc_v, orm_v, nrm_v) in &updates {
            let p = idx * 3;
            if dilate_color {
                base_color[p..p + 3].copy_from_slice(&bc_v);
                orm[p..p + 3].copy_from_slice(&orm_v);
            }
            normal[p..p + 3].copy_from_slice(&nrm_v);
            valid[idx] = 1;
        }
        for &(idx, _, _, _) in &updates {
            let x = (idx % s) as isize;
            let y = (idx / s) as isize;
            for &(dx, dy) in &offsets {
                let nx = x + dx;
                let ny = y + dy;
                if nx < 0 || nx >= s as isize || ny < 0 || ny >= s as isize {
                    continue;
                }
                let nidx = (ny as usize) * s + (nx as usize);
                if valid[nidx] == 0 && in_frontier[nidx] == 0 {
                    in_frontier[nidx] = 1;
                    next_frontier.push(nidx);
                }
            }
        }
        std::mem::swap(&mut frontier, &mut next_frontier);
    }
}

pub(crate) fn dilate_alpha_gutters(alpha: &mut [u8], chart_ids: &[i32], s: usize, iterations: usize) {
    let mut valid: Vec<bool> = chart_ids.iter().map(|&c| c >= 0).collect();
    let mut next_valid = valid.clone();
    let mut next_a = alpha.to_vec();
    let offsets: [(isize, isize); 8] = [
        (-1, 0),
        (1, 0),
        (0, -1),
        (0, 1),
        (-1, -1),
        (1, -1),
        (-1, 1),
        (1, 1),
    ];
    for _ in 0..iterations {
        let mut changed = false;
        for y in 0..s {
            for x in 0..s {
                let idx = y * s + x;
                if valid[idx] {
                    continue;
                }
                let mut acc = 0_u32;
                let mut count = 0_u32;
                for &(dx, dy) in &offsets {
                    let nx = x as isize + dx;
                    let ny = y as isize + dy;
                    if nx < 0 || nx >= s as isize || ny < 0 || ny >= s as isize {
                        continue;
                    }
                    let nidx = (ny as usize) * s + (nx as usize);
                    if valid[nidx] {
                        acc += alpha[nidx] as u32;
                        count += 1;
                    }
                }
                if count > 0 {
                    next_a[idx] = ((acc + count / 2) / count) as u8;
                    next_valid[idx] = true;
                    changed = true;
                }
            }
        }
        alpha.copy_from_slice(&next_a);
        valid.copy_from_slice(&next_valid);
        if !changed {
            break;
        }
    }
}

/// Compute orthonormal world-space tangent basis `(T_mat, B_mat)` aligned to a triangle's `(u, v)`.
#[inline]
pub(crate) fn triangle_uv_tangent_basis(v: [Vec3; 3], uv: [[f64; 2]; 3], n: Vec3) -> (Vec3, Vec3) {
    let dp1 = v[1].sub(v[0]);
    let dp2 = v[2].sub(v[0]);
    let du1 = uv[1][0] - uv[0][0];
    let dv1 = uv[1][1] - uv[0][1];
    let du2 = uv[2][0] - uv[0][0];
    let dv2 = uv[2][1] - uv[0][1];
    let det = du1 * dv2 - dv1 * du2;
    if det.abs() > 1e-12 {
        let inv = 1.0 / det;
        let raw_t = dp1.scale(dv2 * inv).sub(dp2.scale(dv1 * inv));
        let raw_b = dp2.scale(du1 * inv).sub(dp1.scale(du2 * inv));
        let t_orth = raw_t.sub(n.scale(raw_t.dot(n)));
        if t_orth.length_sq() > 1e-12 {
            let t = t_orth.normalize();
            let b_raw = n.cross(t);
            let sign = if b_raw.dot(raw_b) < 0.0 { -1.0 } else { 1.0 };
            return (t, b_raw.scale(sign).normalize());
        }
    }
    let up = if n.y.abs() < 0.9 {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        Vec3::new(1.0, 0.0, 0.0)
    };
    let t = up.cross(n).normalize();
    let b = n.cross(t).normalize();
    (t, b)
}

fn is_mesh_cylindrical_uv(pm: &PartMesh) -> bool {
    !pm.curved_info.is_empty()
}

pub(crate) fn dilate_gutters_single_rgb(
    base_color: &mut [u8],
    chart_ids: &[i32],
    s: usize,
    iterations: usize,
) {
    let n_px = s * s;
    let mut valid: Vec<u8> = chart_ids.iter().map(|&c| u8::from(c >= 0)).collect();
    let mut in_frontier: Vec<u8> = vec![0; n_px];
    let mut frontier: Vec<usize> = Vec::with_capacity(n_px / 8);

    let offsets: [(isize, isize); 8] = [
        (-1, 0),
        (1, 0),
        (0, -1),
        (0, 1),
        (-1, -1),
        (1, -1),
        (-1, 1),
        (1, 1),
    ];

    for y in 0..s {
        let row = y * s;
        for x in 0..s {
            let idx = row + x;
            if valid[idx] != 0 {
                continue;
            }
            for &(dx, dy) in &offsets {
                let nx = x as isize + dx;
                let ny = y as isize + dy;
                if nx >= 0 && nx < s as isize && ny >= 0 && ny < s as isize {
                    let nidx = (ny as usize) * s + (nx as usize);
                    if valid[nidx] != 0 {
                        in_frontier[idx] = 1;
                        frontier.push(idx);
                        break;
                    }
                }
            }
        }
    }

    let mut updates: Vec<(usize, [u8; 3])> = Vec::with_capacity(frontier.len());
    let mut next_frontier: Vec<usize> = Vec::with_capacity(frontier.len());

    for _ in 0..iterations {
        if frontier.is_empty() {
            break;
        }
        updates.clear();
        next_frontier.clear();

        for &idx in &frontier {
            let x = (idx % s) as isize;
            let y = (idx / s) as isize;
            let mut bc_acc = [0_u32; 3];
            let mut count = 0_u32;
            for &(dx, dy) in &offsets {
                let nx = x + dx;
                let ny = y + dy;
                if nx < 0 || nx >= s as isize || ny < 0 || ny >= s as isize {
                    continue;
                }
                let nidx = (ny as usize) * s + (nx as usize);
                if valid[nidx] != 0 {
                    let p = nidx * 3;
                    bc_acc[0] += base_color[p] as u32;
                    bc_acc[1] += base_color[p + 1] as u32;
                    bc_acc[2] += base_color[p + 2] as u32;
                    count += 1;
                }
            }
            if count > 0 {
                let half = count / 2;
                updates.push((
                    idx,
                    [
                        ((bc_acc[0] + half) / count) as u8,
                        ((bc_acc[1] + half) / count) as u8,
                        ((bc_acc[2] + half) / count) as u8,
                    ],
                ));
            }
        }

        for &(idx, bc_v) in &updates {
            let p = idx * 3;
            base_color[p..p + 3].copy_from_slice(&bc_v);
            valid[idx] = 1;
        }
        for &(idx, _) in &updates {
            let x = (idx % s) as isize;
            let y = (idx / s) as isize;
            for &(dx, dy) in &offsets {
                let nx = x + dx;
                let ny = y + dy;
                if nx < 0 || nx >= s as isize || ny < 0 || ny >= s as isize {
                    continue;
                }
                let nidx = (ny as usize) * s + (nx as usize);
                if valid[nidx] == 0 && in_frontier[nidx] == 0 {
                    in_frontier[nidx] = 1;
                    next_frontier.push(nidx);
                }
            }
        }
        std::mem::swap(&mut frontier, &mut next_frontier);
    }
}

pub(crate) fn encode_rgb8_jpeg(width: u32, height: u32, rgb: &[u8], quality: u8) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let encoder = JpegEncoder::new(&mut out, quality);
    encoder
        .encode(rgb, width as u16, height as u16, JpegColorType::Rgb)
        .map_err(|e| format!("JPEG encode error: {e}"))?;
    Ok(out)
}

pub(crate) fn encode_rgb8_png(width: u32, height: u32, rgb: &[u8]) -> Result<Vec<u8>, String> {
    // Quantize tangent-space normal XY to step-4 (6-bit = ~1.8 deg precision) and Z to step-2
    // while keeping neutral flat normals (128, 128, 255) exact, then encode with Paeth filtering
    // and Fast DEFLATE compression so 1024 px normal maps encode in ~50 ms and stay well under 1 MB.
    let mut packed = Vec::with_capacity(rgb.len());
    for px in rgb.chunks_exact(3) {
        let rx = if px[0] >= 254 { 255 } else { (px[0].saturating_add(2)) & !3 };
        let ry = if px[1] >= 254 { 255 } else { (px[1].saturating_add(2)) & !3 };
        let rz = if px[2] >= 254 { 255 } else { (px[2].saturating_add(1)) & !1 };
        packed.push(rx);
        packed.push(ry);
        packed.push(rz);
    }
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder.set_filter(png::FilterType::Paeth);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("PNG header error: {e}"))?;
        writer
            .write_image_data(&packed)
            .map_err(|e| format!("PNG write error: {e}"))?;
    }
    Ok(out)
}
