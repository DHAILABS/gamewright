//! Slice 73: tiling materials for large painted and realistic models.
//!
//! Exports one repeating texture set per distinct material at world-scale UVs (`TEXCOORD_0`,
//! `WRAP_REPEAT`, mipmapped) sized to `texel_density` (capped at 2048 px/side), plus a low-res
//! model-wide overlay (`TEXCOORD_1`) carrying baked painted light, occlusion, edges, wear and grime.

use std::collections::HashMap;
use std::f64::consts::PI;
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::atlas::{compute_mikktspace_tangents, AtlasLayout, PartUvMetrics};
use crate::bake::{
    bake_atlas_masks, dilate_gutters_single_rgb, encode_rgb8_jpeg, encode_rgb8_png,
    BakedAtlasMasks, Bvh, MipChain,
};
use crate::checks::{CheckOutput, ReportIssue};
use crate::glow::GlowSpec;
use crate::image::{
    apply_image_tint, get_or_prepare_image_maps, sample_pbr_bilinear,
    sample_pbr_stochastic_periodic_2d, ImageKind, ImageTileMode, PreparedImageMaps,
    REPEATS_AUTO_THRESHOLD,
};
use crate::material::{
    sample_base_material_ex, world_fbm_3d, BaseMaterial, CoatingKind, MaterialSpec,
};
use crate::math::{linear_to_srgb, round4, srgb_u8_to_linear, Color, Vec3};
use crate::painted::{hsv_to_rgb, rgb_to_hsv, PaintedConfig};
use crate::scene::{PartKind, PartMesh, SceneMesh};
use crate::style::BakeQuality;
use crate::texels::MAX_TEXTURE_SIZE;
use crate::texture::{auto_tile_repeat, BASE_REPEAT_M};
use crate::transparent::{encode_rgba8_png, estimate_part_thickness_m, AlphaMipChain};
use crate::uv::{box_project_tri, longest_aabb_axis, wood_project_tri};

const TILED_MAX_THREADS: usize = 8;

/// Headroom divisor for glTF `COLOR_0` (`[0, 1]` linear) so brighter boards and convex edge
/// highlights rise cleanly above neutral (`1.0 / TILED_VC_HEADROOM`) without clipping at `1.0`.
/// The model overlay compensates by `TILED_VC_HEADROOM`, keeping combined luminance calibrated.
pub const TILED_VC_HEADROOM: f32 = 1.22;

/// Asset-level material export mode (`mw.asset(..., materials="atlas"|"tiled")`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialMode {
    #[default]
    Atlas,
    Tiled,
}

impl MaterialMode {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "atlas" => Ok(Self::Atlas),
            "tiled" => Ok(Self::Tiled),
            _ => Err(format!(
                "materials: unknown mode {raw:?}; valid modes are 'atlas' and 'tiled'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Atlas => "atlas",
            Self::Tiled => "tiled",
        }
    }
}

/// One repeating tile set for a single material in `materials="tiled"` mode.
#[derive(Debug, Clone)]
pub struct TiledMaterial {
    pub name: String,
    pub key_hash: u64,
    pub tile_w_m: f64,
    pub tile_h_m: f64,
    pub px_w: u32,
    pub px_h: u32,
    /// Actual linear texel density of this tile in px/m (`sqrt((px_w*px_h)/(tile_w_m*tile_h_m))`).
    pub px_per_m: f64,
    /// sRGB RGB8 repeating base colour tile (`px_w * px_h * 3`).
    pub base_color_rgb: Vec<u8>,
    /// Encoded JPEG bytes for glTF `baseColorTexture`.
    pub base_color_jpeg: Vec<u8>,
    /// Optional lossless RGBA PNG when this material has a `cutout=`.
    pub base_color_rgba_png: Option<Vec<u8>>,
    /// Linear mipmap pyramid (sampled with `sample_trilinear_repeat`).
    pub base_color_mips: MipChain,
    /// Optional ORM tile for realistic mode (`R = micro-AO, G = roughness, B = metalness`).
    pub orm_rgb: Option<Vec<u8>>,
    pub orm_jpeg: Option<Vec<u8>>,
    pub orm_mips: Option<MipChain>,
    /// Linear RGB8 tangent-space normal tile (`px_w * px_h * 3`).
    pub normal_rgb: Vec<u8>,
    /// Encoded lossless PNG bytes for glTF `normalTexture`.
    pub normal_png: Vec<u8>,
    pub normal_mips: MipChain,
    /// Optional cutout alpha mip chain.
    pub alpha_mips: Option<AlphaMipChain>,
    pub is_image: bool,
    pub image_tile_mode: Option<ImageTileMode>,
    pub stochastic_macro: (u32, u32),
    pub base_material: BaseMaterial,
    pub is_metallic: bool,
    pub is_transparent: bool,
    pub is_cutout: bool,
    pub clarity: f64,
    pub ior: f32,
    pub has_clearcoat: bool,
    pub clearcoat_factor: f32,
    pub clearcoat_roughness: f32,
    pub glow: Option<GlowSpec>,
}

impl TiledMaterial {
    pub fn base_color_bytes(&self) -> usize {
        self.base_color_rgba_png
            .as_ref()
            .map_or(self.base_color_jpeg.len(), Vec::len)
    }

    pub fn orm_bytes(&self) -> usize {
        self.orm_jpeg.as_ref().map_or(0, Vec::len)
    }

    pub fn normal_bytes(&self) -> usize {
        self.normal_png.len()
    }

    pub fn total_bytes(&self) -> usize {
        self.base_color_bytes() + self.orm_bytes() + self.normal_bytes()
    }
}

/// Low-resolution model-wide overlay (Item 2): baked painted light, occlusion, edges, wear & grime.
#[derive(Debug, Clone)]
pub struct TiledOverlay {
    pub size: u32,
    pub px_per_m: f64,
    pub lit: bool,
    pub includes_occlusion: bool,
    pub layout: AtlasLayout,
    /// sRGB RGB8 multiply-2x overlay (`linear 0.5 == 1.0x identity`).
    pub overlay_rgb: Vec<u8>,
    pub overlay_jpeg: Vec<u8>,
    pub overlay_mips: MipChain,
    /// Linear RGB8 occlusion map (`R = AO/crevice shadow`, `G = wear`, `B = grime`).
    pub occlusion_rgb: Vec<u8>,
    pub occlusion_jpeg: Vec<u8>,
    pub occlusion_mips: MipChain,
    pub mask_ao: Vec<f32>,
    pub mask_edge_wear: Vec<f32>,
    pub mask_cavity: Vec<f32>,
    pub mask_chart_id: Vec<i32>,
}

impl TiledOverlay {
    pub fn total_bytes(&self) -> usize {
        self.overlay_jpeg.len() + self.occlusion_jpeg.len()
    }
}

/// Complete baked tiled texture bundle + UVs + tangents + optional overlay for a scene.
#[derive(Debug, Clone)]
pub struct TiledTextureSet {
    pub is_painted: bool,
    pub lit: bool,
    pub target_ppm: f64,
    pub tiles: Vec<TiledMaterial>,
    /// Tile index owning each `[mesh_idx][tri_idx]`.
    pub tri_tile_idx: Vec<Vec<usize>>,
    /// Repeating world-scale tile UVs (`TEXCOORD_0`): `[mesh_idx][tri_idx][corner]`.
    pub tile_uvs: Vec<Vec<[[f64; 2]; 3]>>,
    /// MikkTSpace tangents for `TEXCOORD_0`: `[mesh_idx][tri_idx][corner]`.
    pub tangents: Vec<Vec<[[f32; 4]; 3]>>,
    /// Per-vertex linear RGB multiplier (`COLOR_0`, clamped to `[0, 1]`): per-piece `colors=`
    /// shade + seeded hue/value variation + geometry-scale gap/crevice AO + convex edge highlights.
    pub vertex_colors: Vec<Vec<[[f32; 3]; 3]>>,
    /// Per-part seeded UV offset/orientation `(off_u, off_v, rot_code)` when applied to pieces.
    pub piece_uv_offsets: Vec<Option<(f64, f64, i32)>>,
    /// Per-part UV density metrics measured on the repeating tiles (`TEXCOORD_0`).
    pub part_metrics: Vec<PartUvMetrics>,
    /// Measured physical thickness per mesh (for optical materials).
    pub part_thickness_m: Vec<f64>,
    /// Low-resolution model-wide light/occlusion/wear/grime overlay (populated by Item 2).
    pub overlay: Option<TiledOverlay>,
    pub stage_timings_ms: Vec<(String, f64)>,
}

impl TiledTextureSet {
    /// Area-weighted mean texel density across all parts on their repeating tiles (px/m).
    pub fn mean_texel_density_ppm(&self) -> f64 {
        let mut w_sum = 0.0_f64;
        let mut d_sum = 0.0_f64;
        for m in &self.part_metrics {
            if m.world_area_m2 > 1e-6 && m.texel_density_ppm.is_finite() && m.texel_density_ppm > 0.0 {
                w_sum += m.world_area_m2;
                d_sum += m.world_area_m2 * m.texel_density_ppm;
            }
        }
        if w_sum > 1e-9 {
            d_sum / w_sum
        } else {
            self.target_ppm
        }
    }

    pub fn total_bytes(&self) -> usize {
        let tile_b: usize = self.tiles.iter().map(TiledMaterial::total_bytes).sum();
        let ov_b = self.overlay.as_ref().map_or(0, TiledOverlay::total_bytes);
        tile_b + ov_b
    }

    pub fn max_texture_dim(&self) -> u32 {
        let mut m = self.overlay.as_ref().map_or(0, |o| o.size);
        for t in &self.tiles {
            m = m.max(t.px_w).max(t.px_h);
        }
        m
    }
}

/// Summary report entry for one repeating tile set in `report["tiled"]["tiles"]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TiledMaterialReport {
    pub material: String,
    pub px_per_m: f64,
    pub pixels: [u32; 2],
    pub size_m: [f64; 2],
    pub base_color_bytes: usize,
    pub orm_bytes: usize,
    pub normal_bytes: usize,
    pub bytes: usize,
}

/// Summary report entry for the model-wide overlay in `report["tiled"]["overlay"]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TiledOverlayReport {
    pub size: u32,
    pub px_per_m: f64,
    pub lit: bool,
    pub overlay_bytes: usize,
    pub occlusion_bytes: usize,
    pub bytes: usize,
}

/// Top-level `report["tiled"]` entry emitted when `materials="tiled"`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TiledReport {
    pub mode: String,
    pub target_ppm: f64,
    pub texel_density_ppm: f64,
    pub tiles: Vec<TiledMaterialReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlay: Option<TiledOverlayReport>,
    pub total_bytes: usize,
}

impl TiledTextureSet {
    pub fn to_report(&self) -> TiledReport {
        let tiles: Vec<TiledMaterialReport> = self
            .tiles
            .iter()
            .map(|t| TiledMaterialReport {
                material: t.name.clone(),
                px_per_m: (t.px_per_m * 10.0).round() / 10.0,
                pixels: [t.px_w, t.px_h],
                size_m: [round4(t.tile_w_m), round4(t.tile_h_m)],
                base_color_bytes: t.base_color_bytes(),
                orm_bytes: t.orm_bytes(),
                normal_bytes: t.normal_bytes(),
                bytes: t.total_bytes(),
            })
            .collect();
        let overlay = self.overlay.as_ref().map(|ov| TiledOverlayReport {
            size: ov.size,
            px_per_m: (ov.px_per_m * 10.0).round() / 10.0,
            lit: ov.lit,
            overlay_bytes: ov.overlay_jpeg.len(),
            occlusion_bytes: ov.occlusion_jpeg.len(),
            bytes: ov.total_bytes(),
        });
        TiledReport {
            mode: "tiled".to_string(),
            target_ppm: (self.target_ppm * 10.0).round() / 10.0,
            texel_density_ppm: (self.mean_texel_density_ppm() * 10.0).round() / 10.0,
            tiles,
            overlay,
            total_bytes: self.total_bytes(),
        }
    }
}

// ---------------------------------------------------------------------------
// Helpers: hashing, dimension rounding, material resolution, UV projection
// ---------------------------------------------------------------------------

#[inline]
fn round_tile_px(raw: f64) -> u32 {
    let px = (raw.round() as i32).clamp(64, MAX_TEXTURE_SIZE as i32);
    (((px + 4) / 8) * 8).clamp(64, MAX_TEXTURE_SIZE as i32) as u32
}

#[inline]
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[inline]
fn hash_u01(a: u64, b: u64) -> f64 {
    let h = splitmix64(a ^ b.wrapping_mul(0x517c_c1b7_2722_0a95));
    ((h >> 11) as f64) * (1.0 / ((1_u64 << 53) as f64))
}

fn is_round_part(pm: &PartMesh) -> bool {
    matches!(
        pm.part_kind,
        PartKind::Lathe
            | PartKind::Cylinder
            | PartKind::Band
            | PartKind::Rod
            | PartKind::Loft
            | PartKind::Tube
            | PartKind::Sweep
    )
}

/// Resolve the effective `MaterialSpec` for triangle `ti` of `pm`.
pub(crate) fn resolve_triangle_material(
    pm: &PartMesh,
    ti: usize,
    build_seed: i64,
) -> MaterialSpec {
    let tri = &pm.triangles[ti];
    let tri_mat_idx = if !pm.tri_material.is_empty() {
        pm.tri_material.get(ti).copied().flatten()
    } else if !pm.materials.is_empty() {
        Some(0)
    } else {
        None
    };

    let mut mat = if let Some(midx) = tri_mat_idx {
        if let Some(m) = pm.materials.get(midx) {
            m.clone()
        } else {
            MaterialSpec::from_plain_color(&pm.colors[tri.color_idx], build_seed)
        }
    } else if let Some(tex_idx) = tri.texture_idx {
        MaterialSpec::from_texture_spec(&pm.textures[tex_idx])
    } else {
        MaterialSpec::from_plain_color(&pm.colors[tri.color_idx], build_seed)
    };

    // Preserve part-level glow when triangle material has none.
    if mat.glow.is_none() {
        if let Some(ref g) = pm.glow {
            mat.glow = Some(g.clone());
        }
    }
    mat
}

fn tile_material_key(mat: &MaterialSpec, is_painted: bool, painted_cfg: &PaintedConfig) -> u64 {
    let mut h = 0x711e_d001_5345_5431_u64;
    mat.hash_into(&mut h);
    h = (h ^ (is_painted as u64)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    if is_painted {
        h = (h ^ ((painted_cfg.strokes * 10000.0).round() as i64 as u64))
            .wrapping_mul(0x9e37_79b9_7f4a_7c15);
        h = (h ^ ((painted_cfg.warmth * 10000.0).round() as i64 as u64))
            .wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    h
}

fn tile_material_base_name(mat: &MaterialSpec) -> String {
    if let Some(ref n) = mat.name {
        if !n.trim().is_empty() {
            return n.trim().to_string();
        }
    }
    if let Some(ref img) = mat.image_base {
        return img.name.clone();
    }
    if mat.is_plain_color_fallback {
        if let Some(ref t) = mat.tint {
            return t.material_name();
        }
    }
    let mut name = mat.base_name().to_string();
    if let Some(coat) = mat.coating {
        name.push('_');
        name.push_str(coat.as_str());
    }
    if let Some(ref t) = mat.tint {
        if let Some(ref tn) = t.name {
            if !tn.is_empty() && tn != &name {
                name = format!("{name}_{tn}");
            }
        }
    }
    name
}

/// Project triangle corners into true surface-metre `(u_m, v_m)` for world-scale repeating tiles.
/// - Round meshes keep perimeter/arc-length UVs (swapping u/v for wood grain along axis).
/// - Sloped faces (pitched roofs, ramps) project onto `(horizontal_ridge, down_slope)` so
///   1 UV unit = 1 true surface metre with zero foreshortening.
/// - Wood-aligned box/planar parts align `+u` with the part's longest axis (`wood_project_tri`).
/// - All other box/planar parts use asset-frame `box_project_tri` so neighbouring faces and
///   `tile=` kit pieces meet continuously without seams.
fn project_triangle_metres(
    pm: &PartMesh,
    ti: usize,
    mat: &MaterialSpec,
    is_round: bool,
    longest_axis: usize,
) -> [[f64; 2]; 3] {
    let tri = &pm.triangles[ti];
    if is_round {
        if mat.is_wood_aligned() && tri.normal.y.abs() <= 0.92 {
            [
                [tri.uv[0][1], tri.uv[0][0]],
                [tri.uv[1][1], tri.uv[1][0]],
                [tri.uv[2][1], tri.uv[2][0]],
            ]
        } else {
            tri.uv
        }
    } else if !matches!(pm.part_kind, PartKind::Terrain { .. })
        && tri.normal.y.abs() > 0.05
        && tri.normal.y.abs() < 0.985
    {
        // Sloped roof / ramp face: project onto (horizontal along slope, down-slope) in true metres.
        let ridge_raw = Vec3::new(0.0, 1.0, 0.0).cross(tri.normal);
        let r_len = ridge_raw.length();
        if r_len > 1e-6 {
            let ridge_dir = ridge_raw.scale(1.0 / r_len);
            let slope_dir = tri.normal.cross(ridge_dir).normalize();
            let mut out = [[0.0_f64; 2]; 3];
            for k in 0..3 {
                out[k] = [tri.v[k].dot(ridge_dir), tri.v[k].dot(slope_dir)];
            }
            out
        } else {
            box_project_tri(tri.v, tri.normal)
        }
    } else if mat.is_wood_aligned() {
        wood_project_tri(tri.v, tri.normal, longest_axis).0
    } else {
        box_project_tri(tri.v, tri.normal)
    }
}

fn parent_path(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some((p, _)) => p,
        None => "",
    }
}

fn is_sloped_mesh(pm: &PartMesh) -> bool {
    if pm.triangles.is_empty() {
        return false;
    }
    let mut sloped_area = 0.0_f64;
    let mut total_area = 0.0_f64;
    for t in &pm.triangles {
        let a = t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).length() * 0.5;
        total_area += a;
        if t.normal.y.abs() > 0.08 && t.normal.y.abs() < 0.96 {
            sloped_area += a;
        }
    }
    total_area > 1e-6 && sloped_area / total_area > 0.35
}

fn part_touches_kit_seam(pm: &PartMesh, tile_len: Option<f64>) -> bool {
    let Some(t) = tile_len else { return false };
    let half = t * 0.5;
    pm.bounds.min.x <= -half + 0.02 || pm.bounds.max.x >= half - 0.02
}

// ---------------------------------------------------------------------------
// Tile dimension & macro-tile selection
// ---------------------------------------------------------------------------

fn choose_tile_spec(
    mat: &MaterialSpec,
    target_ppm: f64,
    max_u_span_m: f64,
    max_v_span_m: f64,
    scene_tile_x: Option<f64>,
) -> (f64, f64, u32, u32, (u32, u32)) {
    let max_px = MAX_TEXTURE_SIZE as f64;
    if let Some(ref img) = mat.image_base {
        let base_w = (img.size_m * mat.scale).max(1e-4);
        let aspect = img
            .data
            .as_ref()
            .map_or(1.0, |d| (d.height as f64) / (d.width.max(1) as f64));
        let base_h = (base_w * aspect).max(1e-4);

        let repeats_u = max_u_span_m / base_w;
        let repeats_v = max_v_span_m / base_h;
        let want_stochastic = match img.tile {
            ImageTileMode::Blend => true,
            ImageTileMode::Auto => repeats_u.max(repeats_v) >= REPEATS_AUTO_THRESHOLD,
            ImageTileMode::Plain | ImageTileMode::Mirror => false,
        };

        let (ku, kv) = if want_stochastic {
            let max_ku = (max_px / (base_w * target_ppm)).floor().clamp(1.0, 4.0) as u32;
            let max_kv = (max_px / (base_h * target_ppm)).floor().clamp(1.0, 4.0) as u32;
            let need_ku = (repeats_u.ceil() as u32).clamp(1, max_ku);
            let need_kv = (repeats_v.ceil() as u32).clamp(1, max_kv);
            // Ensure at least 2x2 breakup whenever it fits in 2048 px.
            let mut ku = need_ku.max(2).min(max_ku).max(1);
            let kv = need_kv.max(2).min(max_kv).max(1);
            if let Some(tx) = scene_tile_x {
                let ratio = tx / base_w;
                if ratio >= 1.0 - 1e-3 && (ratio - ratio.round()).abs() <= 1e-2 {
                    let m = ratio.round() as u32;
                    let mut best = 1_u32;
                    for cand in 1..=ku {
                        if m % cand == 0 {
                            best = cand;
                        }
                    }
                    ku = best;
                } else {
                    ku = 1;
                }
            }
            (ku, kv)
        } else if img.tile == ImageTileMode::Mirror {
            let max_ku = (max_px / (base_w * target_ppm)).floor().clamp(1.0, 2.0) as u32;
            let max_kv = (max_px / (base_h * target_ppm)).floor().clamp(1.0, 2.0) as u32;
            let ku = if scene_tile_x.is_some() { 1 } else { max_ku };
            (ku, max_kv)
        } else {
            (1, 1)
        };

        let tile_w = base_w * (ku as f64);
        let tile_h = base_h * (kv as f64);
        let px_w = round_tile_px(tile_w * target_ppm);
        let px_h = round_tile_px(tile_h * target_ppm);
        let macro_pair = if want_stochastic { (ku, kv) } else { (1, 1) };
        return (tile_w, tile_h, px_w, px_h, macro_pair);
    }

    // Procedural material tile size in metres.
    let (mut tile_w, mut tile_h) = if mat.base == BaseMaterial::Brick && mat.mortar {
        // 10 bricks (0.21 m) x 28 courses (0.075 m) = 2.10 m x 2.10 m exact integer running bond!
        let w = 2.10 * mat.scale;
        (w, w)
    } else {
        let m = BASE_REPEAT_M * mat.scale;
        (m, m)
    };

    if let Some(tx) = scene_tile_x {
        let fit = auto_tile_repeat(tx);
        tile_w = fit;
        if (tile_h - BASE_REPEAT_M * mat.scale).abs() < 1e-6 {
            tile_h = fit;
        }
    }

    // If requested texel_density exceeds 2048 px at 2.0 m, halve tile span so density stays accurate.
    while tile_w * target_ppm > max_px + 1.0 && tile_w > 0.25 && scene_tile_x.is_none() {
        tile_w *= 0.5;
    }
    while tile_h * target_ppm > max_px + 1.0 && tile_h > 0.25 {
        tile_h *= 0.5;
    }

    let px_w = round_tile_px(tile_w * target_ppm);
    let px_h = round_tile_px(tile_h * target_ppm);
    (tile_w, tile_h, px_w, px_h, (1, 1))
}

// ---------------------------------------------------------------------------
// Periodic painted brushwork synthesis (light-free, seamlessly repeating)
// ---------------------------------------------------------------------------

#[inline]
fn hash2_i32(x: i32, y: i32, seed: u32) -> f64 {
    let mut n = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(1_442_695_041));
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    n ^= n >> 16;
    (n as f64) * (1.0 / 4_294_967_296.0)
}

#[inline]
fn fade5(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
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
fn pnoise_2d(u01: f64, v01: f64, px: i32, py: i32, seed: u32) -> f64 {
    let px = px.max(1);
    let py = py.max(1);
    let x = u01.rem_euclid(1.0) * (px as f64);
    let y = v01.rem_euclid(1.0) * (py as f64);
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let fx = fade5(x - ix as f64);
    let fy = fade5(y - iy as f64);
    let x0 = ix.rem_euclid(px);
    let x1 = (ix + 1).rem_euclid(px);
    let y0 = iy.rem_euclid(py);
    let y1 = (iy + 1).rem_euclid(py);
    let v00 = hash2_i32(x0, y0, seed);
    let v10 = hash2_i32(x1, y0, seed);
    let v01 = hash2_i32(x0, y1, seed);
    let v11 = hash2_i32(x1, y1, seed);
    let a = v00 + (v10 - v00) * fx;
    let b = v01 + (v11 - v01) * fx;
    a + (b - a) * fy
}

#[inline]
fn pdab_2d(u01: f64, v01: f64, px: i32, py: i32, sharpness: f64, seed: u32) -> (f64, f64) {
    let px = px.max(2);
    let py = py.max(2);
    let x = u01.rem_euclid(1.0) * (px as f64);
    let y = v01.rem_euclid(1.0) * (py as f64);
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let mut w_sum = 0.0_f64;
    let mut val_sum = 0.0_f64;
    let mut temp_sum = 0.0_f64;
    for dy in -1..=1 {
        let cy_i = iy + dy;
        let wy = cy_i.rem_euclid(py);
        for dx in -1..=1 {
            let cx_i = ix + dx;
            let wx = cx_i.rem_euclid(px);
            let jx = hash2_i32(wx, wy, seed ^ 0x1357_9bdf) * 0.72 + 0.14;
            let jy = hash2_i32(wx, wy, seed ^ 0x2468_ace0) * 0.72 + 0.14;
            let ddx = x - ((cx_i as f64) + jx);
            let ddy = y - ((cy_i as f64) + jy);
            let w = (-sharpness * (ddx * ddx + ddy * ddy)).exp();
            let v = hash2_i32(wx, wy, seed ^ 0x55aa_33cc) * 2.0 - 1.0;
            let t = hash2_i32(wx, wy, seed ^ 0xaa55_cc33) * 2.0 - 1.0;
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

/// Softly quantize a signed signal `x` in `[-1, 1]` into `steps` painterly value bands
/// with brushy transitions (`softness` in `[0.08, 0.8]`).
#[inline]
fn posterize_soft(x: f32, steps: f32, softness: f32) -> f32 {
    let t = (x * 0.5 + 0.5).clamp(0.0, 1.0) * steps;
    let i = t.floor().min(steps - 1.0);
    let f = t - i;
    let half = (softness * 0.5).clamp(0.02, 0.48);
    let s = smoothstep_f32(0.5 - half, 0.5 + half, f);
    (((i + s) / steps) * 2.0 - 1.0).clamp(-1.0, 1.0)
}

#[derive(Clone, Copy)]
struct PeriodicVoronoi {
    d1: f32,
    edge: f32,
    border_dir: [f32; 2],
    rel: [f32; 2],
    cell_v: f32,
    cell_t: f32,
    cell_angle: f32,
}

/// Exact periodic 2D Voronoi with Inigo Quilez perpendicular bisector border distance,
/// outward border direction (for lit top bevels / dark undersides), and per-cell seeded traits.
fn pvoronoi_2d(
    u01: f64,
    v01: f64,
    px: i32,
    py: i32,
    jitter: f64,
    seed: u32,
) -> PeriodicVoronoi {
    let px = px.max(2);
    let py = py.max(2);
    let x = u01.rem_euclid(1.0) * (px as f64);
    let y = v01.rem_euclid(1.0) * (py as f64);
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let margin = (1.0 - jitter.clamp(0.1, 0.92)) * 0.5;

    let mut best_d2 = f64::INFINITY;
    let mut best_cx = ix;
    let mut best_cy = iy;
    let mut best_wx = 0_i32;
    let mut best_wy = 0_i32;
    let mut best_px = 0.0_f64;
    let mut best_py = 0.0_f64;

    for dy in -1..=1 {
        let cy_i = iy + dy;
        let wy = cy_i.rem_euclid(py);
        for dx in -1..=1 {
            let cx_i = ix + dx;
            let wx = cx_i.rem_euclid(px);
            let jx = margin + hash2_i32(wx, wy, seed ^ 0x1357_9bdf) * jitter;
            let jy = margin + hash2_i32(wx, wy, seed ^ 0x2468_ace0) * jitter;
            let fx = (cx_i as f64) + jx;
            let fy = (cy_i as f64) + jy;
            let ddx = x - fx;
            let ddy = y - fy;
            let d2 = ddx * ddx + ddy * ddy;
            if d2 < best_d2 {
                best_d2 = d2;
                best_cx = cx_i;
                best_cy = cy_i;
                best_wx = wx;
                best_wy = wy;
                best_px = fx;
                best_py = fy;
            }
        }
    }

    // Second pass around best cell to measure exact perpendicular distance to closest bisector.
    let mut min_edge = f64::INFINITY;
    let mut bdir = [0.0_f32, -1.0_f32];
    for dy in -1..=1 {
        let cy_i = best_cy + dy;
        let wy = cy_i.rem_euclid(py);
        for dx in -1..=1 {
            if dx == 0 && dy == 0 {
                continue;
            }
            let cx_i = best_cx + dx;
            let wx = cx_i.rem_euclid(px);
            let jx = margin + hash2_i32(wx, wy, seed ^ 0x1357_9bdf) * jitter;
            let jy = margin + hash2_i32(wx, wy, seed ^ 0x2468_ace0) * jitter;
            let nx = (cx_i as f64) + jx;
            let ny = (cy_i as f64) + jy;
            let abx = nx - best_px;
            let aby = ny - best_py;
            let ab_len = abx.hypot(aby);
            if ab_len > 1e-9 {
                let ux = abx / ab_len;
                let uy = aby / ab_len;
                let mx = 0.5 * (best_px + nx);
                let my = 0.5 * (best_py + ny);
                let ed = (mx - x) * ux + (my - y) * uy;
                if ed < min_edge {
                    min_edge = ed;
                    bdir = [ux as f32, uy as f32];
                }
            }
        }
    }

    let cell_v = (hash2_i32(best_wx, best_wy, seed ^ 0x55aa_33cc) * 2.0 - 1.0) as f32;
    let cell_t = (hash2_i32(best_wx, best_wy, seed ^ 0xaa55_cc33) * 2.0 - 1.0) as f32;
    let cell_angle = (hash2_i32(best_wx, best_wy, seed ^ 0x7711_ee44) * 2.0 * PI) as f32;

    PeriodicVoronoi {
        d1: best_d2.sqrt() as f32,
        edge: min_edge.max(0.0) as f32,
        border_dir: bdir,
        rel: [(x - best_px) as f32, (y - best_py) as f32],
        cell_v,
        cell_t,
        cell_angle,
    }
}

/// Evaluate one pixel of a seamlessly periodic, light-free painted material tile.
/// Returns `(srgb [0,1]^3, relief_height [0,1])`.
#[allow(clippy::too_many_arguments)]
fn eval_painted_tile_pixel(
    mat: &MaterialSpec,
    painted_cfg: &PaintedConfig,
    u01: f64,
    v01: f64,
    tile_w_m: f64,
    tile_h_m: f64,
    seed: u32,
) -> ([f32; 3], f32) {
    let sc = mat.scale.clamp(0.25, 4.0);
    let inv_scale = 1.0 / sc;
    let cells_u = |freq: f64| -> i32 { (tile_w_m * freq * inv_scale).round().max(2.0) as i32 };
    let cells_v = |freq: f64| -> i32 { (tile_h_m * freq * inv_scale).round().max(2.0) as i32 };

    // Base mid-tone colour in sRGB (with opaque film coating colour if present, no model light).
    let auto_blk = mat.auto_blacking_color();
    let mut base_lin = if let Some(ref ab) = auto_blk {
        ab.to_linear_rgb()
    } else if let Some(coat) = mat.coating {
        match coat {
            CoatingKind::Paint | CoatingKind::Enamel | CoatingKind::Blacking => mat
                .coating_tint
                .as_ref()
                .map(Color::to_linear_rgb)
                .or_else(|| {
                    coat.default_tint_hex()
                        .and_then(|hx| Color::parse(hx).ok())
                        .map(|c| c.to_linear_rgb())
                })
                .unwrap_or_else(|| mat.effective_base_linear()),
            _ => mat.effective_base_linear(),
        }
    } else {
        mat.effective_base_linear()
    };

    if mat.coating == Some(CoatingKind::Varnish) || mat.coating == Some(CoatingKind::Lacquer) {
        let s = [
            linear_to_srgb(base_lin[0]),
            linear_to_srgb(base_lin[1]),
            linear_to_srgb(base_lin[2]),
        ];
        let [h, sat, val] = rgb_to_hsv(s);
        let en = hsv_to_rgb([h, (sat * 1.12).min(0.96), (val * 0.91).max(0.02)]);
        base_lin = [
            srgb_u8_to_linear((en[0] * 255.0).round() as u8),
            srgb_u8_to_linear((en[1] * 255.0).round() as u8),
            srgb_u8_to_linear((en[2] * 255.0).round() as u8),
        ];
    }

    let base_srgb = [
        linear_to_srgb(base_lin[0]),
        linear_to_srgb(base_lin[1]),
        linear_to_srgb(base_lin[2]),
    ];

    let strokes_cfg = (painted_cfg.strokes as f32).clamp(0.0, 1.0);
    let warmth = (painted_cfg.warmth as f32).clamp(0.0, 1.0);

    // Periodic hand-painted shapes with bold stepped values + crisp relief height for normals.
    let (stroke_val, stroke_temp, seam_groove, seam_rim, height) = if mat.is_plain_color_fallback {
        let (v1, t1) = pdab_2d(u01, v01, cells_u(5.5), cells_v(14.0), 9.0, seed ^ 0x11);
        let (v2, _) = pdab_2d(u01, v01, cells_u(11.0), cells_v(26.0), 10.0, seed ^ 0x12);
        let v = posterize_soft((v1 * 0.65 + v2 * 0.35) as f32, 4.5, 0.34);
        (v, t1 as f32, 0.0_f32, 0.0_f32, (0.5 + 0.32 * v).clamp(0.05, 0.95))
    } else {
        match mat.base {
            BaseMaterial::Oak
            | BaseMaterial::Pine
            | BaseMaterial::WeatheredWood
            | BaseMaterial::Bark => {
                // Hand-painted wood: long stepped grain strokes along +U, a few readable ringed
                // knots that deflect surrounding grain, carved fiber grooves, and a lighter top
                // edge per board strip.
                let is_bark = mat.base == BaseMaterial::Bark;

                // 1. 3x3 periodic knot search (so knots never clip on cell edges) + grain deflection.
                let kx_p = (tile_w_m / (0.64 * sc)).round().max(2.0) as i32;
                let ky_p = (tile_h_m / (0.46 * sc)).round().max(2.0) as i32;
                let ku_f = u01.rem_euclid(1.0) * kx_p as f64;
                let kv_f = v01.rem_euclid(1.0) * ky_p as f64;
                let kcx_i = ku_f.floor() as i32;
                let kcy_i = kv_f.floor() as i32;
                let mut knot_sway = 0.0_f64;
                let mut knot_dark = 0.0_f32;
                let mut knot_rim = 0.0_f32;
                let mut knot_pit = 0.0_f32;
                for dy in -1..=1 {
                    let cy = kcy_i + dy;
                    let wy = cy.rem_euclid(ky_p);
                    for dx in -1..=1 {
                        let cx = kcx_i + dx;
                        let wx = cx.rem_euclid(kx_p);
                        let k_chance = hash2_i32(wx, wy, seed ^ 0x277);
                        if k_chance >= 0.24 {
                            continue;
                        }
                        let ox = 0.18 + 0.64 * hash2_i32(wx, wy, seed ^ 0x278);
                        let oy = 0.18 + 0.64 * hash2_i32(wx, wy, seed ^ 0x279);
                        let du_m = (ku_f - (cx as f64 + ox)) * (tile_w_m / kx_p as f64);
                        let dv_m = (kv_f - (cy as f64 + oy)) * (tile_h_m / ky_p as f64);
                        let rx = 0.072 * sc;
                        let ry = 0.030 * sc;
                        let r_def = (du_m / (rx * 2.3)).hypot(dv_m / (ry * 2.3));
                        if r_def < 1.0 {
                            let w_def = (1.0 - r_def) * (1.0 - r_def);
                            // Deflect grain smoothly up above knot and down below knot
                            let push_m = if dv_m.abs() > 1e-5 {
                                dv_m.signum() * w_def * 0.022 * sc
                            } else {
                                0.0
                            };
                            knot_sway += push_m / tile_h_m.max(0.2);
                        }
                        let r_k = (du_m / rx).hypot(dv_m / ry) as f32;
                        if r_k < 1.32 {
                            let core = smoothstep_f32(0.45, 0.14, r_k);
                            let rings = ((r_k * 11.0).cos() * 0.5 + 0.5)
                                * smoothstep_f32(1.30, 0.28, r_k);
                            let d_k = (core * 0.90 + rings * 0.52).clamp(0.0, 1.0);
                            knot_dark = knot_dark.max(d_k);
                            // Lit top edge around knot ring (dv_m < 0 is top edge)
                            if dv_m < 0.0 && r_k > 0.55 && r_k < 1.28 {
                                let top_w = ((-dv_m / (ry * r_k as f64).max(1e-5)).clamp(0.0, 1.0)) as f32;
                                knot_rim = knot_rim.max(
                                    top_w * smoothstep_f32(1.28, 0.85, r_k) * smoothstep_f32(0.55, 0.82, r_k) * 0.65,
                                );
                            }
                            let p_k = (core * 0.60 + rings * 0.28).clamp(0.0, 0.80);
                            knot_pit = knot_pit.max(p_k);
                        }
                    }
                }

                // 2. Periodic board strips across V with a lighter top edge per board & soft groove.
                // Offset by half a board so seams never straddle the v=0/1 wrap line.
                let n_boards = (tile_h_m / (0.28 * sc)).round().max(3.0);
                let b_wobble = (pnoise_2d(u01, v01, cells_u(4.0), cells_v(6.0), seed ^ 0x241) - 0.5) * 0.016;
                let by = (v01 + b_wobble + 0.5 / n_boards).rem_euclid(1.0) * n_boards;
                let b_idx = (by.floor() as i32).rem_euclid(n_boards as i32);
                let bf = (by - by.floor()) as f32; // 0 = top of board, 1 = bottom of board
                let b_var = (hash2_i32(b_idx, 17, seed ^ 0x244) * 2.0 - 1.0) as f32 * 0.14;
                let b_temp = (hash2_i32(b_idx, 31, seed ^ 0x245) * 2.0 - 1.0) as f32 * 0.35;
                let edge_break =
                    (0.50 + 0.50 * pnoise_2d(u01, v01, cells_u(9.0), cells_v(16.0), seed ^ 0x246)) as f32;
                // Keep board_groove gentle so physical mw.boards never look split down the middle
                let board_groove = if is_bark {
                    0.0
                } else {
                    smoothstep_f32(0.030, 0.006, bf).max(smoothstep_f32(0.974, 0.996, bf)) * 0.26
                };
                // Crisp warm lighter top edge along upper bevel of each painted board strip
                let board_top_edge = if is_bark {
                    0.0
                } else {
                    smoothstep_f32(0.020, 0.060, bf)
                        * smoothstep_f32(0.19, 0.070, bf)
                        * (0.58 + 0.42 * edge_break)
                        * 0.88
                };
                // Subtle underside shadow near bottom edge of each board strip
                let board_bot_shade = if is_bark {
                    0.0
                } else {
                    smoothstep_f32(0.86, 0.97, bf) * 0.16
                };

                // 3. Long painted wood grain strokes along +U with bold posterized value steps.
                let sway = (pnoise_2d(u01, v01, cells_u(3.0), cells_v(7.0), seed ^ 0x201) - 0.5)
                    * 0.015
                    / tile_h_m.max(0.2);
                let v_flow = v01 + sway + knot_sway;
                let (long_v, long_t) = pdab_2d(
                    u01,
                    v_flow,
                    cells_u(2.8),
                    cells_v(24.0),
                    11.0,
                    seed ^ 0x202,
                );
                let (mid_v, _) = pdab_2d(
                    u01,
                    v_flow,
                    cells_u(6.5),
                    cells_v(42.0),
                    12.0,
                    seed ^ 0x203,
                );
                let stepped_strokes = posterize_soft((long_v * 0.72 + mid_v * 0.28) as f32, 4.5, 0.28);

                // 4. Crisp painted grain ribbons & carved fiber grooves.
                let n_lines = (tile_h_m / (0.030 * sc)).round().max(8.0);
                let g_phase = (v_flow * n_lines) * 2.0 * PI;
                let g_wave = g_phase.sin() as f32;
                let g_break =
                    (0.45 + 0.55 * pnoise_2d(u01, v_flow, cells_u(5.5), cells_v(18.0), seed ^ 0x205))
                        as f32;
                let dark_groove = smoothstep_f32(0.68, 0.96, g_wave) * g_break;
                let light_ridge = smoothstep_f32(0.62, 0.94, -g_wave) * g_break;
                let grain_val = light_ridge * 0.56 - dark_groove * 0.54;

                let val = (0.08 + stepped_strokes * 0.62 + grain_val * 0.72 + b_var - board_bot_shade)
                    .clamp(-1.0, 1.0);
                let temp = (long_t as f32 * 0.65 + b_temp).clamp(-1.0, 1.0);
                let groove = (board_groove + knot_dark * 0.80 + dark_groove * 0.16).clamp(0.0, 1.0);
                let rim = (board_top_edge + knot_rim + light_ridge * 0.24).clamp(0.0, 1.0);

                // Deep, readable relief height: board bevels + carved grain grooves + knot rings.
                let board_profile = if is_bark {
                    0.5
                } else {
                    smoothstep_f32(0.0, 0.07, bf) * smoothstep_f32(1.0, 0.93, bf) * 0.26 + 0.38
                };
                let h = (board_profile
                    + 0.20 * stepped_strokes
                    + 0.18 * light_ridge
                    - 0.32 * dark_groove
                    - 0.42 * knot_pit
                    - 0.28 * board_groove)
                    .clamp(0.04, 0.96);
                (val, temp, groove, rim, h)
            }
            BaseMaterial::Granite
            | BaseMaterial::Sandstone
            | BaseMaterial::Limestone
            | BaseMaterial::Slate => {
                // Hand-painted stone: chunky organic faceted stones with lit tops, dark undersides,
                // deep mortar crevices, and chiseled pits.
                let w_u = (pnoise_2d(u01, v01, cells_u(8.0), cells_v(8.0), seed ^ 0x501) - 0.5)
                    * 0.016
                    / tile_w_m.max(0.2);
                let w_v = (pnoise_2d(u01, v01, cells_u(8.0), cells_v(8.0), seed ^ 0x502) - 0.5)
                    * 0.016
                    / tile_h_m.max(0.2);
                let vor = pvoronoi_2d(
                    u01 + w_u,
                    v01 + w_v,
                    cells_u(3.2),
                    cells_v(4.8),
                    0.84,
                    seed ^ 0x510,
                );

                // Per-stone stepped base tone & warm/cool shift.
                let stone_v = posterize_soft(vor.cell_v, 4.0, 0.14);
                let stone_t = vor.cell_t;

                // Chiseled flat facets inside each stone (bold planar splits, not fuzzy noise).
                let fa = vor.cell_angle;
                let proj1 = vor.rel[0] * fa.cos() + vor.rel[1] * fa.sin();
                let proj2 = -vor.rel[0] * fa.sin() + vor.rel[1] * fa.cos();
                let facet1 = posterize_soft((proj1 * 2.6).clamp(-1.0, 1.0), 3.0, 0.20);
                let facet2 = posterize_soft((proj2 * 2.2).clamp(-1.0, 1.0), 2.0, 0.24);
                let facet_v = facet1 * 0.65 + facet2 * 0.35;

                // Crisp mortar / stone crevice crack.
                let crack = smoothstep_f32(0.095, 0.028, vor.edge);

                // Bevel rim around each stone: -border_dir[1] > 0 is TOP edge (lit), < 0 is BOTTOM (dark).
                let bevel_band = smoothstep_f32(0.26, 0.065, vor.edge) * (1.0 - crack);
                let up_n = -vor.border_dir[1];
                let top_lit = smoothstep_f32(0.05, 0.85, up_n) * bevel_band;
                let bot_dark = smoothstep_f32(0.05, 0.85, -up_n) * bevel_band;
                // Gentle per-stone top-to-bottom dome tilt (zero-mean per stone -> light-free globally).
                let stone_tilt = (-vor.rel[1] * 0.38).clamp(-0.28, 0.28) * (1.0 - crack);

                // Chiseled stone pits & weathered chips (lit lower lip, dark upper interior).
                let pit_v = pvoronoi_2d(u01, v01, cells_u(10.0), cells_v(12.0), 0.82, seed ^ 0x529);
                let pit_active = pit_v.cell_v > 0.45;
                let mut pit_dark = 0.0_f32;
                let mut pit_rim = 0.0_f32;
                let mut pit_depth = 0.0_f32;
                if pit_active && crack < 0.4 {
                    let pr = pit_v.d1;
                    if pr < 0.32 {
                        let bowl = smoothstep_f32(0.30, 0.06, pr);
                        pit_depth = bowl;
                        let in_shadow = smoothstep_f32(-0.08, 0.22, -pit_v.rel[1]);
                        pit_dark = bowl * (0.45 + 0.55 * in_shadow);
                        let low_lip = smoothstep_f32(0.04, 0.24, pit_v.rel[1])
                            * smoothstep_f32(0.34, 0.18, pr)
                            * smoothstep_f32(0.08, 0.20, pr);
                        pit_rim = low_lip * 0.70;
                    }
                }

                let val = (stone_v * 0.54
                    + facet_v * 0.34
                    + stone_tilt
                    + top_lit * 0.44
                    - bot_dark * 0.56
                    - pit_dark * 0.46)
                    .clamp(-1.0, 1.0);
                let groove = (crack * 0.92 + bot_dark * 0.36 + pit_dark * 0.45).clamp(0.0, 1.0);
                let rim = (top_lit * 0.88 + pit_rim).clamp(0.0, 1.0);

                // Sculpted 3D height: steep beveled stone crowns + tilted chisel facets + recessed pits.
                let crown = smoothstep_f32(0.025, 0.25, vor.edge);
                let h = (0.05
                    + crown * (0.64 + 0.15 * facet_v + 0.09 * stone_v)
                    - 0.34 * pit_depth)
                    .clamp(0.03, 0.97);
                (val, (stone_t * 0.78 + facet1 * 0.22).clamp(-1.0, 1.0), groove, rim, h)
            }
            BaseMaterial::Steel
            | BaseMaterial::CastIron
            | BaseMaterial::Brass
            | BaseMaterial::Copper => {
                // Hand-painted forged iron/metal: bold hammered forge patches with flat-to-concave
                // stepped metallic facets and selective bright brushed edge streaks (no denim, no cobble net!).
                let w_u = (pnoise_2d(u01, v01, cells_u(8.0), cells_v(8.0), seed ^ 0x301) - 0.5)
                    * 0.010
                    / tile_w_m.max(0.2);
                let w_v = (pnoise_2d(u01, v01, cells_u(8.0), cells_v(8.0), seed ^ 0x302) - 0.5)
                    * 0.010
                    / tile_h_m.max(0.2);

                // Bold hand-forged hammer facets (~20-25 cm primary patches, ~10 cm secondary peen blows)
                let h1 = pvoronoi_2d(
                    u01 + w_u,
                    v01 + w_v,
                    cells_u(4.5),
                    cells_v(5.0),
                    0.82,
                    seed ^ 0x311,
                );
                let h2 = pvoronoi_2d(
                    u01 - w_u * 0.6,
                    v01 + w_v * 0.6,
                    cells_u(9.0),
                    cells_v(9.5),
                    0.84,
                    seed ^ 0x317,
                );

                // Broad forged hammer bowls (flat-ish centers with crisp hammered lips).
                let bowl1 = smoothstep_f32(0.10, 0.72, h1.d1);
                let bowl2 = smoothstep_f32(0.12, 0.75, h2.d1);
                let ridge1 = smoothstep_f32(0.10, 0.012, h1.edge);
                let ridge2 = smoothstep_f32(0.08, 0.012, h2.edge);

                // Bold stepped metallic value per hammered patch (deep forge charcoal -> cool gunmetal).
                let patch_v = posterize_soft(h1.cell_v * 0.74 + h2.cell_v * 0.26, 4.0, 0.16);
                let dish_sheen = ((h1.rel[1] * 0.45 - h1.rel[0] * 0.28) * (1.0 - ridge1 * 0.4))
                    .clamp(-0.48, 0.48);

                // Selective bright forged edge streaks: ONLY catching top-left oriented ridges & worn
                // brushed forge streaks (never a uniform cellular wireframe!).
                let catch_dir = (-h1.border_dir[1] * 0.78 - h1.border_dir[0] * 0.42).clamp(-1.0, 1.0);
                let lit_ridge = smoothstep_f32(0.12, 0.78, catch_dir) * ridge1;
                let dark_ridge = smoothstep_f32(0.12, 0.78, -catch_dir) * ridge1;
                let catch_dir2 = (-h2.border_dir[1] * 0.78 - h2.border_dir[0] * 0.42).clamp(-1.0, 1.0);
                let lit_ridge2 = smoothstep_f32(0.20, 0.82, catch_dir2) * ridge2;

                // Brushed directional metallic glints breaking up the edge streaks
                let streak_break = smoothstep_f32(
                    0.32,
                    0.78,
                    pnoise_2d(u01, v01, cells_u(4.5), cells_v(18.0), seed ^ 0x323) as f32,
                );
                let edge_streak =
                    ((lit_ridge * 0.95 + lit_ridge2 * 0.55) * (0.40 + 0.60 * streak_break)
                        + smoothstep_f32(0.72, 0.96, streak_break) * smoothstep_f32(0.30, 0.70, patch_v) * 0.22)
                        .clamp(0.0, 1.0);

                let val = (patch_v * 0.66 + dish_sheen * 0.55 + lit_ridge * 0.35 - dark_ridge * 0.48)
                    .clamp(-1.0, 1.0);
                let temp = (h1.cell_t * 0.68 + h2.cell_t * 0.32).clamp(-1.0, 1.0);
                let groove = (dark_ridge * 0.58 + (1.0 - bowl1) * 0.18).clamp(0.0, 0.72);
                let rim = edge_streak;

                // Bold forged hammer facets & concave peen dimples for strong lit=True relief normals.
                let h = (0.12
                    + 0.46 * bowl1
                    + 0.22 * bowl2
                    + 0.12 * patch_v * 0.5
                    + 0.14 * ridge1)
                    .clamp(0.04, 0.98);
                (val, temp, groove, rim, h)
            }
            BaseMaterial::Cloth
            | BaseMaterial::Linen
            | BaseMaterial::Leather
            | BaseMaterial::Silk
            | BaseMaterial::Wool
            | BaseMaterial::Canvas
            | BaseMaterial::Burlap => {
                let (p1, t1) = pdab_2d(u01, v01, cells_u(6.5), cells_v(20.0), 10.5, seed ^ 0x401);
                let (p2, t2) = pdab_2d(u01, v01, cells_u(20.0), cells_v(6.5), 10.5, seed ^ 0x402);
                let val = posterize_soft((p1 * 0.62 + p2 * 0.38) as f32, 4.5, 0.35);
                let temp = (t1 * 0.60 + t2 * 0.40) as f32;
                let h = (0.5 + 0.34 * val).clamp(0.06, 0.94);
                (val, temp.clamp(-1.0, 1.0), 0.0, 0.0, h)
            }
            BaseMaterial::Brick if mat.mortar => {
                // Exact integer periodic running-bond bricks (even number of rows!) with lit top lip.
                let rows = ((tile_h_m / (0.075 * sc)).round() as i32 / 2).max(2) * 2;
                let cols = (tile_w_m / (0.21 * sc)).round().max(2.0) as i32;
                let ry = v01.rem_euclid(1.0) * rows as f64;
                let row_idx = (ry.floor() as i32).rem_euclid(rows);
                let row_f = ry - ry.floor();
                let off = if (row_idx & 1) == 0 { 0.0 } else { 0.5 };
                let rx = u01.rem_euclid(1.0) * cols as f64 + off;
                let col_idx = (rx.floor() as i32).rem_euclid(cols);
                let col_f = rx - rx.floor();

                let dist_row = row_f.min(1.0 - row_f) as f32;
                let dist_col = col_f.min(1.0 - col_f) as f32;
                let mort = smoothstep_f32(0.10, 0.025, dist_row)
                    .max(smoothstep_f32(0.05, 0.012, dist_col));
                let top_rim = smoothstep_f32(0.06, 0.13, row_f as f32)
                    * smoothstep_f32(0.28, 0.13, row_f as f32)
                    * (1.0 - mort)
                    * 0.72;
                let bot_sh = smoothstep_f32(0.76, 0.92, row_f as f32) * (1.0 - mort) * 0.35;
                let (d1, t1) = pdab_2d(u01, v01, cells_u(6.0), cells_v(14.0), 8.5, seed ^ 0x502);
                let bv = posterize_soft((hash2_i32(col_idx, row_idx, seed ^ 0x506) * 2.0 - 1.0) as f32, 4.0, 0.18);
                let bt = (hash2_i32(col_idx, row_idx, seed ^ 0x507) * 2.0 - 1.0) as f32;
                let val = (posterize_soft(d1 as f32, 4.0, 0.30) * 0.45 + bv * 0.55 - bot_sh)
                    .clamp(-1.0, 1.0);
                let temp = (t1 as f32 * 0.55 + bt * 0.45).clamp(-1.0, 1.0);
                let crown = smoothstep_f32(0.02, 0.14, dist_row) * smoothstep_f32(0.01, 0.07, dist_col);
                let h = (0.06 + crown * (0.72 + 0.16 * val)).clamp(0.04, 0.96);
                (val, temp, (mort * 0.92 + bot_sh * 0.35).clamp(0.0, 1.0), top_rim, h)
            }
            _ => {
                // Plaster, daub, terracotta, soil, ceramic: overlapping hand-troweled planes
                // with bold soft-stepped values, crisp subtle trowel ridges, and occasional pits.
                let w_u = (pnoise_2d(u01, v01, cells_u(6.0), cells_v(6.0), seed ^ 0x601) - 0.5)
                    * 0.018
                    / tile_w_m.max(0.2);
                let w_v = (pnoise_2d(u01, v01, cells_u(6.0), cells_v(6.0), seed ^ 0x602) - 0.5)
                    * 0.018
                    / tile_h_m.max(0.2);
                let tr = pvoronoi_2d(
                    u01 + w_u,
                    v01 + w_v,
                    cells_u(4.5),
                    cells_v(5.5),
                    0.82,
                    seed ^ 0x610,
                );
                let (d2, t2) = pdab_2d(
                    u01 - w_u * 0.5,
                    v01 - w_v * 0.5,
                    cells_u(10.0),
                    cells_v(16.0),
                    9.5,
                    seed ^ 0x615,
                );
                // Stepped trowel-plane body (calm enough for architectural plaster, clearly painted up close)
                let plane_v = posterize_soft(tr.cell_v * 0.65 + d2 as f32 * 0.35, 4.0, 0.34);
                let trowel_lip = smoothstep_f32(0.14, 0.02, tr.edge);
                let up_n = -tr.border_dir[1];
                let lip_lit = smoothstep_f32(0.10, 0.85, up_n) * trowel_lip * 0.40;
                let lip_dark = smoothstep_f32(0.10, 0.85, -up_n) * trowel_lip * 0.28;

                // Sparse organic weathered plaster chips (not regular dots)
                let pit = pvoronoi_2d(u01 + w_u * 0.8, v01 - w_v * 0.8, cells_u(7.0), cells_v(8.0), 0.86, seed ^ 0x629);
                let mut pit_d = 0.0_f32;
                let mut pit_r = 0.0_f32;
                if pit.cell_v > 0.78 {
                    let pr_aniso = (pit.rel[0] * 0.75).hypot(pit.rel[1] * 1.45);
                    if pr_aniso < 0.20 {
                        let b = smoothstep_f32(0.19, 0.04, pr_aniso);
                        pit_d = b * 0.75;
                        pit_r = smoothstep_f32(0.02, 0.14, pit.rel[1]) * b * 0.38;
                    }
                }

                let val = (plane_v * 0.62 + lip_lit * 0.40 - lip_dark * 0.45 - pit_d * 0.42)
                    .clamp(-1.0, 1.0);
                let temp = (tr.cell_t * 0.60 + t2 as f32 * 0.40).clamp(-1.0, 1.0);
                let groove = (lip_dark * 0.42 + pit_d * 0.55).clamp(0.0, 0.85);
                let rim = (lip_lit * 0.55 + pit_r).clamp(0.0, 0.75);
                let h = (0.56 + 0.22 * plane_v + 0.10 * trowel_lip * up_n - 0.36 * pit_d)
                    .clamp(0.05, 0.95);
                (val, temp, groove, rim, h)
            }
        }
    };

    let mut col = base_srgb;
    if strokes_cfg > 1e-4 {
        let stroke_amp: f32 = if mat.base == BaseMaterial::Skin {
            0.09
        } else if mat.base.is_metallic() {
            0.22
        } else if mat.base.is_wood() || mat.base == BaseMaterial::Bark {
            0.29
        } else if matches!(
            mat.base,
            BaseMaterial::Granite
                | BaseMaterial::Sandstone
                | BaseMaterial::Limestone
                | BaseMaterial::Slate
                | BaseMaterial::Brick
        ) {
            0.24
        } else {
            0.17
        };
        let [h, s, v] = rgb_to_hsv(col);
        let dv = stroke_val * stroke_amp * strokes_cfg * (0.40 + 0.60 * v.sqrt());
        let new_v = (v + dv).clamp(0.02, 0.96);
        let hue_swing =
            (stroke_temp * 0.036 + stroke_val * 0.014) * strokes_cfg * (0.45 + 0.55 * warmth);
        let new_h = if s > 0.08 {
            (h + hue_swing).rem_euclid(1.0)
        } else {
            h
        };
        let new_s = if s > 0.08 {
            (s * (1.0 - dv * 0.18 + stroke_temp.abs() * 0.08 * strokes_cfg)).clamp(0.06, 0.96)
        } else {
            s
        };
        let stroked = hsv_to_rgb([new_h, new_s, new_v]);
        let t_shift = stroke_temp * 0.026 * strokes_cfg * warmth * v.sqrt();
        col = [
            (stroked[0] + t_shift).clamp(0.0, 0.97),
            (stroked[1] + t_shift * 0.35).clamp(0.0, 0.97),
            (stroked[2] - t_shift * 0.90).clamp(0.0, 0.97),
        ];
    }

    if seam_groove > 1e-3 {
        let g = (seam_groove * (0.50 + 0.50 * strokes_cfg)).clamp(0.0, 1.0);
        // Slightly cooler shadow tint in crevices/grooves
        col = [
            (col[0] * (1.0 - 0.64 * g)).clamp(0.0, 1.0),
            (col[1] * (1.0 - 0.61 * g)).clamp(0.0, 1.0),
            (col[2] * (1.0 - 0.52 * g)).clamp(0.0, 1.0),
        ];
    }
    if seam_rim > 1e-3 {
        let r_strength = if mat.base.is_metallic() {
            0.44
        } else {
            0.28
        };
        let r = (seam_rim * r_strength * (0.45 + 0.55 * strokes_cfg)).clamp(0.0, 0.72);
        if mat.base.is_metallic() {
            // Crisp cool silvery metallic edge highlight streaks on forged metal
            let target = [0.84_f32, 0.87, 0.92];
            col = [
                (col[0] + (target[0] - col[0]).max(0.0) * r).clamp(0.0, 0.98),
                (col[1] + (target[1] - col[1]).max(0.0) * r).clamp(0.0, 0.98),
                (col[2] + (target[2] - col[2]).max(0.0) * r).clamp(0.0, 0.98),
            ];
        } else {
            // Warm sunlit highlight tint on stone top bevels & board top edges
            let target = [
                (0.96 + 0.02 * warmth).min(0.99),
                (0.94 + 0.01 * warmth).min(0.98),
                (0.89 - 0.06 * warmth).max(0.80),
            ];
            col = [
                (col[0] + (target[0] - col[0]).max(0.0) * r).clamp(0.0, 0.98),
                (col[1] + (target[1] - col[1]).max(0.0) * r).clamp(0.0, 0.98),
                (col[2] + (target[2] - col[2]).max(0.0) * r).clamp(0.0, 0.98),
            ];
        }
    }

    (col, height)
}

/// Derive a seamless periodic tangent-space normal map (`RGB8`) from a scalar height buffer.
/// Scales physically with texel density (`w / tile_w_m`, `h / tile_h_m`) and combines 1 px
/// and 2 px periodic Sobel taps so grain grooves, stone bevels, pits and hammer dimples show
/// strong, clean 3D relief under `lit=True`.
fn normal_rgb_from_height_periodic(
    w: usize,
    h: usize,
    tile_w_m: f64,
    tile_h_m: f64,
    height_buf: &[f32],
    strength: f32,
) -> Vec<u8> {
    let mut out = vec![128_u8; w * h * 3];
    let idx = |x: isize, y: isize| -> usize {
        let cx = x.rem_euclid(w as isize) as usize;
        let cy = y.rem_euclid(h as isize) as usize;
        cy * w + cx
    };
    let ppm_x = (w as f32 / tile_w_m.max(0.1) as f32) / 256.0;
    let ppm_y = (h as f32 / tile_h_m.max(0.1) as f32) / 256.0;
    let kx = strength * ppm_x.clamp(0.5, 3.0);
    let ky = strength * ppm_y.clamp(0.5, 3.0);
    for y in 0..h {
        let yi = y as isize;
        for x in 0..w {
            let xi = x as isize;
            // 1 px periodic Sobel (crisp grooves & edges)
            let tl = height_buf[idx(xi - 1, yi - 1)];
            let t = height_buf[idx(xi, yi - 1)];
            let tr = height_buf[idx(xi + 1, yi - 1)];
            let l = height_buf[idx(xi - 1, yi)];
            let r = height_buf[idx(xi + 1, yi)];
            let bl = height_buf[idx(xi - 1, yi + 1)];
            let b = height_buf[idx(xi, yi + 1)];
            let br = height_buf[idx(xi + 1, yi + 1)];
            let dx1 = ((tr + 2.0 * r + br) - (tl + 2.0 * l + bl)) * 0.25;
            let dy1 = ((bl + 2.0 * b + br) - (tl + 2.0 * t + tr)) * 0.25;

            // 2 px periodic central tap (smooth broad bevels & hammer dimples)
            let dx2 = (height_buf[idx(xi + 2, yi)] - height_buf[idx(xi - 2, yi)]) * 0.5;
            let dy2 = (height_buf[idx(xi, yi + 2)] - height_buf[idx(xi, yi - 2)]) * 0.5;

            let dh_dx = dx1 * 0.62 + dx2 * 0.38;
            let dh_dy = dy1 * 0.62 + dy2 * 0.38;
            let nx = -dh_dx * kx;
            let ny = -dh_dy * ky;
            let nz = 1.0_f32;
            let inv = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
            let o = (y * w + x) * 3;
            out[o] = ((nx * inv * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
            out[o + 1] = ((ny * inv * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
            out[o + 2] = ((nz * inv * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// 3-pass separable periodic (toroidal) box blur approximating a circular Gaussian low-pass.
/// Strictly preserves wrap-around continuity across tile edges in O(w * h) time.
fn periodic_gaussian_blur_f32(src: &[f32], w: usize, h: usize, radius: usize) -> Vec<f32> {
    let n = w * h;
    if n == 0 || radius == 0 || w < 4 || h < 4 {
        return src.to_vec();
    }
    let rx = radius.min(w / 4).max(1);
    let ry = radius.min(h / 4).max(1);
    let mut a = src.to_vec();
    let mut b = vec![0.0_f32; n];
    let inv_wx = 1.0 / ((2 * rx + 1) as f64);
    let inv_wy = 1.0 / ((2 * ry + 1) as f64);

    for _pass in 0..3 {
        // Horizontal wrap-around sliding sum
        for y in 0..h {
            let row = y * w;
            let mut sum = 0.0_f64;
            for k in -(rx as isize)..=(rx as isize) {
                let cx = k.rem_euclid(w as isize) as usize;
                sum += a[row + cx] as f64;
            }
            for x in 0..w {
                b[row + x] = (sum * inv_wx) as f32;
                let add_x = (x + rx + 1) % w;
                let sub_x = (x + w - rx) % w;
                sum += a[row + add_x] as f64 - a[row + sub_x] as f64;
            }
        }
        // Vertical wrap-around sliding sum
        for x in 0..w {
            let mut sum = 0.0_f64;
            for k in -(ry as isize)..=(ry as isize) {
                let cy = k.rem_euclid(h as isize) as usize;
                sum += b[cy * w + x] as f64;
            }
            for y in 0..h {
                a[y * w + x] = (sum * inv_wy) as f32;
                let add_y = (y + ry + 1) % h;
                let sub_y = (y + h - ry) % h;
                sum += b[add_y * w + x] as f64 - b[sub_y * w + x] as f64;
            }
        }
    }
    a
}

/// Suppress macro low-frequency tonal & hue blotches on a periodic procedural tile while
/// keeping global mean colour and all grain/mid-scale features intact (strictly periodic).
/// Slow 0.5-3 m variation across the asset is carried instead by the model-wide UV2 overlay.
fn equalize_tile_low_frequencies(
    rgb: &mut [u8],
    w: usize,
    h: usize,
    radius_px: usize,
    lum_strength: f32,
    chroma_strength: f32,
) {
    let n = w * h;
    if n < 64 || radius_px < 2 || (lum_strength <= 1e-4 && chroma_strength <= 1e-4) {
        return;
    }
    let mut lr = vec![0.0_f32; n];
    let mut lg = vec![0.0_f32; n];
    let mut lb = vec![0.0_f32; n];
    let mut sum_r = 0.0_f64;
    let mut sum_g = 0.0_f64;
    let mut sum_b = 0.0_f64;
    for i in 0..n {
        let o = i * 3;
        let r = srgb_u8_to_linear(rgb[o]);
        let g = srgb_u8_to_linear(rgb[o + 1]);
        let b = srgb_u8_to_linear(rgb[o + 2]);
        lr[i] = r;
        lg[i] = g;
        lb[i] = b;
        sum_r += r as f64;
        sum_g += g as f64;
        sum_b += b as f64;
    }
    let mean_r = (sum_r / n as f64).max(1e-4) as f32;
    let mean_g = (sum_g / n as f64).max(1e-4) as f32;
    let mean_b = (sum_b / n as f64).max(1e-4) as f32;
    let mean_l = (0.2126 * mean_r + 0.7152 * mean_g + 0.0722 * mean_b).max(1e-4);

    let (br, bg, bb) = std::thread::scope(|s| {
        let lr_ref = &lr;
        let lg_ref = &lg;
        let lb_ref = &lb;
        let hr = s.spawn(move || periodic_gaussian_blur_f32(lr_ref, w, h, radius_px));
        let hg = s.spawn(move || periodic_gaussian_blur_f32(lg_ref, w, h, radius_px));
        let hb = s.spawn(move || periodic_gaussian_blur_f32(lb_ref, w, h, radius_px));
        (hr.join().unwrap(), hg.join().unwrap(), hb.join().unwrap())
    });

    let mr_ratio = mean_r / mean_l;
    let mg_ratio = mean_g / mean_l;
    let mb_ratio = mean_b / mean_l;

    let mut out_r = vec![0.0_f32; n];
    let mut out_g = vec![0.0_f32; n];
    let mut out_b = vec![0.0_f32; n];
    let mut new_sum_l = 0.0_f64;

    for i in 0..n {
        let bl = (0.2126 * br[i] + 0.7152 * bg[i] + 0.0722 * bb[i]).max(1e-4);
        let g_l = (mean_l / bl).powf(lum_strength).clamp(0.60, 1.65);
        let g_r = (mr_ratio / (br[i].max(1e-4) / bl)).powf(chroma_strength).clamp(0.82, 1.22);
        let g_g = (mg_ratio / (bg[i].max(1e-4) / bl)).powf(chroma_strength).clamp(0.82, 1.22);
        let g_b = (mb_ratio / (bb[i].max(1e-4) / bl)).powf(chroma_strength).clamp(0.82, 1.22);
        let nr = lr[i] * g_l * g_r;
        let ng = lg[i] * g_l * g_g;
        let nb = lb[i] * g_l * g_b;
        out_r[i] = nr;
        out_g[i] = ng;
        out_b[i] = nb;
        new_sum_l += (0.2126 * nr + 0.7152 * ng + 0.0722 * nb) as f64;
    }

    // Preserve exact global mean luminance.
    let new_mean_l = (new_sum_l / n as f64).max(1e-4) as f32;
    let renorm = (mean_l / new_mean_l).clamp(0.85, 1.18);
    for i in 0..n {
        let o = i * 3;
        rgb[o] = (linear_to_srgb((out_r[i] * renorm).clamp(0.0, 1.0)) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8;
        rgb[o + 1] = (linear_to_srgb((out_g[i] * renorm).clamp(0.0, 1.0)) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8;
        rgb[o + 2] = (linear_to_srgb((out_b[i] * renorm).clamp(0.0, 1.0)) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8;
    }
}

/// Synthesize one repeating tile set (`TiledMaterial`) for `mat`.
#[allow(clippy::too_many_arguments)]
fn bake_single_tile(
    name: String,
    key_hash: u64,
    mat: &MaterialSpec,
    is_painted: bool,
    painted_cfg: &PaintedConfig,
    tile_w_m: f64,
    tile_h_m: f64,
    px_w: u32,
    px_h: u32,
    macro_pair: (u32, u32),
    build_seed: i64,
) -> Result<TiledMaterial, String> {
    let w = px_w as usize;
    let h = px_h as usize;
    let n_px = w * h;
    let seed_u64 = (build_seed ^ mat.seed.wrapping_mul(0x9e37_79b9)) as u64;
    let seed_u32 = seed_u64 as u32;

    let mut base_color_rgb = vec![128_u8; n_px * 3];
    let mut orm_rgb = if !is_painted {
        Some(vec![255_u8; n_px * 3])
    } else {
        None
    };
    let mut normal_rgb = vec![128_u8; n_px * 3];
    for px in normal_rgb.chunks_exact_mut(3) {
        px[2] = 255;
    }

    let prepped: Option<std::sync::Arc<PreparedImageMaps>> = mat.image_base.as_ref().and_then(|img| {
        let m = get_or_prepare_image_maps(img)?;
        let _ = m.pbr();
        Some(m)
    });

    if let (Some(img_spec), Some(maps)) = (mat.image_base.as_ref(), prepped.as_deref()) {
        // Image-based tile: reuse `tile="auto"` seam repair, delight, derived periodic normal &
        // roughness maps, and periodic stochastic macro-tile blending when `macro_pair > (1, 1)`.
        let pbr = maps.pbr();
        let sw = maps.width as usize;
        let sh = maps.height as usize;
        let auto_blk = mat.auto_blacking_color();
        let effective_tint = if auto_blk.is_some() {
            None
        } else {
            mat.tint.as_ref()
        };
        let use_stochastic = macro_pair.0 > 1 || macro_pair.1 > 1;
        let use_mirror = img_spec.tile == ImageTileMode::Mirror && !use_stochastic;

        let n_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2)
            .clamp(1, TILED_MAX_THREADS)
            .min(h.max(1));
        let rows_per_chunk = (h + n_threads - 1) / n_threads;

        let bc_chunks: Vec<&mut [u8]> = base_color_rgb.chunks_mut(rows_per_chunk * w * 3).collect();
        let nrm_chunks: Vec<&mut [u8]> = normal_rgb.chunks_mut(rows_per_chunk * w * 3).collect();
        let mut orm_chunks: Vec<Option<&mut [u8]>> = match orm_rgb.as_mut() {
            Some(buf) => buf.chunks_mut(rows_per_chunk * w * 3).map(Some).collect(),
            None => (0..bc_chunks.len()).map(|_| None).collect(),
        };

        std::thread::scope(|scope| {
            for (ci, ((bc_c, nrm_c), mut orm_c)) in bc_chunks
                .into_iter()
                .zip(nrm_chunks)
                .zip(orm_chunks.drain(..))
                .enumerate()
            {
                let y0 = ci * rows_per_chunk;
                scope.spawn(move || {
                    let rows = bc_c.len() / (w * 3);
                    for dy in 0..rows {
                        let py = y0 + dy;
                        let v01 = (py as f64 + 0.5) / (h as f64);
                        let row_off = dy * w * 3;
                        for px in 0..w {
                            let u01 = (px as f64 + 0.5) / (w as f64);
                            let (mut col_lin, rough, mut nrm, micro_ao) = if use_stochastic {
                                sample_pbr_stochastic_periodic_2d(
                                    pbr,
                                    sw,
                                    sh,
                                    u01 * (macro_pair.0 as f64),
                                    v01 * (macro_pair.1 as f64),
                                    macro_pair.0 as i32,
                                    macro_pair.1 as i32,
                                    seed_u64,
                                )
                            } else if use_mirror {
                                let fu = u01 * 2.0;
                                let (mu, su) = if fu <= 1.0 { (fu, 1.0_f32) } else { (2.0 - fu, -1.0_f32) };
                                let fv = v01 * 2.0;
                                let (mv, sv) = if fv <= 1.0 { (fv, 1.0_f32) } else { (2.0 - fv, -1.0_f32) };
                                let (c, r, mut n, ao) = sample_pbr_bilinear(pbr, sw, sh, mu, mv);
                                n[0] *= su;
                                n[1] *= sv;
                                (c, r, n, ao)
                            } else {
                                sample_pbr_bilinear(pbr, sw, sh, u01, v01)
                            };

                            if let Some(t_col) = effective_tint {
                                col_lin = apply_image_tint(col_lin, maps.mean_lin, t_col.to_linear_rgb());
                            }

                            let o = row_off + px * 3;
                            bc_c[o] = (linear_to_srgb(col_lin[0]) * 255.0).round().clamp(0.0, 255.0) as u8;
                            bc_c[o + 1] = (linear_to_srgb(col_lin[1]) * 255.0).round().clamp(0.0, 255.0) as u8;
                            bc_c[o + 2] = (linear_to_srgb(col_lin[2]) * 255.0).round().clamp(0.0, 255.0) as u8;

                            let nlen = (nrm[0] * nrm[0] + nrm[1] * nrm[1] + nrm[2] * nrm[2])
                                .sqrt()
                                .max(1e-6);
                            nrm[0] /= nlen;
                            nrm[1] /= nlen;
                            nrm[2] /= nlen;
                            nrm_c[o] = ((nrm[0] * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
                            nrm_c[o + 1] = ((nrm[1] * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
                            nrm_c[o + 2] = ((nrm[2] * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;

                            if let Some(ref mut oc) = orm_c {
                                oc[o] = (micro_ao.clamp(0.0, 1.0) * 255.0).round() as u8;
                                oc[o + 1] = (rough.clamp(0.04, 1.0) * 255.0).round() as u8;
                                oc[o + 2] = (maps.metalness.clamp(0.0, 1.0) * 255.0).round() as u8;
                            }
                        }
                    }
                });
            }
        });

        // For non-painted photographic tiles in painted mode, derive a clean periodic normal from
        // the synthesized tile (already done above) and apply gentle painterly tonal cohesion
        // without crushing high-res detail.
        if is_painted && img_spec.kind != Some(ImageKind::Painted) {
            let (_, _, _, _) = (0, 0, 0, 0); // preserve sharp tile brushwork; overlay adds painted light
        }
    } else if is_painted {
        // Procedural painted tile: periodic brushwork without model light + periodic normal map.
        let mut height_buf = vec![0.5_f32; n_px];
        let n_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2)
            .clamp(1, TILED_MAX_THREADS)
            .min(h.max(1));
        let rows_per_chunk = (h + n_threads - 1) / n_threads;
        let bc_chunks: Vec<&mut [u8]> = base_color_rgb.chunks_mut(rows_per_chunk * w * 3).collect();
        let h_chunks: Vec<&mut [f32]> = height_buf.chunks_mut(rows_per_chunk * w).collect();

        std::thread::scope(|scope| {
            for (ci, (bc_c, h_c)) in bc_chunks.into_iter().zip(h_chunks).enumerate() {
                let y0 = ci * rows_per_chunk;
                scope.spawn(move || {
                    let rows = h_c.len() / w;
                    for dy in 0..rows {
                        let py = y0 + dy;
                        let v01 = (py as f64 + 0.5) / (h as f64);
                        let row_off = dy * w;
                        for px in 0..w {
                            let u01 = (px as f64 + 0.5) / (w as f64);
                            let (srgb, hv) = eval_painted_tile_pixel(
                                mat,
                                painted_cfg,
                                u01,
                                v01,
                                tile_w_m,
                                tile_h_m,
                                seed_u32,
                            );
                            let o = (row_off + px) * 3;
                            bc_c[o] = (srgb[0] * 255.0).round().clamp(0.0, 255.0) as u8;
                            bc_c[o + 1] = (srgb[1] * 255.0).round().clamp(0.0, 255.0) as u8;
                            bc_c[o + 2] = (srgb[2] * 255.0).round().clamp(0.0, 255.0) as u8;
                            h_c[row_off + px] = hv;
                        }
                    }
                });
            }
        });

        // Suppress large-scale (~0.5-2 m) blotch drift inside the repeating tile so 2 m tiles
        // carry grain, stones, hammer marks & mid-scale brushwork without a diamond cadence.
        // Model-wide slow variation lives in the UV2 overlay instead.
        let eq_radius = ((w.min(h) as f32) * 0.08).round().max(6.0) as usize;
        equalize_tile_low_frequencies(&mut base_color_rgb, w, h, eq_radius, 0.90, 0.78);

        let nrm_strength = match mat.base {
            BaseMaterial::Granite
            | BaseMaterial::Sandstone
            | BaseMaterial::Limestone
            | BaseMaterial::Slate
            | BaseMaterial::Brick
            | BaseMaterial::Bark => 9.5,
            BaseMaterial::CastIron
            | BaseMaterial::Steel
            | BaseMaterial::Brass
            | BaseMaterial::Copper => 8.2,
            BaseMaterial::Oak | BaseMaterial::Pine | BaseMaterial::WeatheredWood => 6.8,
            BaseMaterial::Plaster
            | BaseMaterial::Terracotta
            | BaseMaterial::Soil => 5.2,
            _ => 4.2,
        };
        normal_rgb = normal_rgb_from_height_periodic(
            w,
            h,
            tile_w_m,
            tile_h_m,
            &height_buf,
            nrm_strength,
        );
    } else {
        // Procedural realistic PBR tile: periodic base material + coating base -> albedo, ORM, normal.
        let period_m = tile_w_m.max(tile_h_m);
        let auto_blk = mat.auto_blacking_color();
        let auto_blk_lin: Option<[f32; 3]> = auto_blk.as_ref().map(Color::to_linear_rgb);
        let eff_tint = if auto_blk.is_some() { None } else { mat.tint.as_ref() };

        let n_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2)
            .clamp(1, TILED_MAX_THREADS)
            .min(h.max(1));
        let rows_per_chunk = (h + n_threads - 1) / n_threads;
        let bc_chunks: Vec<&mut [u8]> = base_color_rgb.chunks_mut(rows_per_chunk * w * 3).collect();
        let nrm_chunks: Vec<&mut [u8]> = normal_rgb.chunks_mut(rows_per_chunk * w * 3).collect();
        let orm_buf = orm_rgb.as_mut().expect("realistic tile always has ORM");
        let orm_chunks: Vec<&mut [u8]> = orm_buf.chunks_mut(rows_per_chunk * w * 3).collect();

        std::thread::scope(|scope| {
            for (ci, ((bc_c, orm_c), nrm_c)) in bc_chunks
                .into_iter()
                .zip(orm_chunks)
                .zip(nrm_chunks)
                .enumerate()
            {
                let y0 = ci * rows_per_chunk;
                scope.spawn(move || {
                    let rows = bc_c.len() / (w * 3);
                    for dy in 0..rows {
                        let py = y0 + dy;
                        let v01 = (py as f64 + 0.5) / (h as f64);
                        let v_m = v01 * tile_h_m;
                        let row_off = dy * w * 3;
                        for px in 0..w {
                            let u01 = (px as f64 + 0.5) / (w as f64);
                            let u_m = u01 * tile_w_m;

                            let mut sample = if mat.is_plain_color_fallback {
                                let n = pnoise_2d(u01, v01, 16, 16, seed_u32 ^ 0x7711);
                                let sh = (0.97 + 0.06 * (n - 0.5)) as f32;
                                let c = mat.effective_base_linear();
                                crate::material::PbrSample {
                                    base_color: [
                                        (c[0] * sh).clamp(0.0, 1.0),
                                        (c[1] * sh).clamp(0.0, 1.0),
                                        (c[2] * sh).clamp(0.0, 1.0),
                                    ],
                                    roughness: (0.76 + 0.06 * (1.0 - n as f32)).clamp(0.65, 0.90),
                                    metalness: 0.0,
                                    micro_normal: [0.0, 0.0, 1.0],
                                }
                            } else if let Some(ref p) = mat.principled {
                                crate::principled::sample_base(
                                    p,
                                    eff_tint,
                                    u_m,
                                    v_m,
                                    period_m,
                                    mat.scale,
                                    mat.seed,
                                )
                            } else {
                                sample_base_material_ex(
                                    mat.base,
                                    eff_tint,
                                    u_m,
                                    v_m,
                                    false,
                                    period_m,
                                    mat.scale,
                                    mat.seed,
                                    mat.mortar,
                                )
                            };

                            // Apply intact opaque film coating in the tile (edge wear & grime live in overlay).
                            if let Some(blk) = auto_blk_lin {
                                sample.base_color = [
                                    sample.base_color[0] * 0.15 + blk[0] * 0.85,
                                    sample.base_color[1] * 0.15 + blk[1] * 0.85,
                                    sample.base_color[2] * 0.15 + blk[2] * 0.85,
                                ];
                                sample.roughness = (sample.roughness * 0.5 + 0.30).clamp(0.25, 0.85);
                                sample.metalness = (sample.metalness * 0.55).clamp(0.15, 0.80);
                            } else if let Some(coat) = mat.coating {
                                match coat {
                                    CoatingKind::Paint | CoatingKind::Enamel => {
                                        let is_enamel = coat == CoatingKind::Enamel;
                                        let c_lin = mat
                                            .coating_tint
                                            .as_ref()
                                            .map(Color::to_linear_rgb)
                                            .or_else(|| {
                                                coat.default_tint_hex()
                                                    .and_then(|hx| Color::parse(hx).ok())
                                                    .map(|c| c.to_linear_rgb())
                                            })
                                            .unwrap_or([0.45, 0.15, 0.12]);
                                        let peel = (pnoise_2d(u01, v01, 24, 24, seed_u32 ^ 0x2202) as f32 - 0.5)
                                            * if is_enamel { 0.03 } else { 0.08 };
                                        sample.base_color = [
                                            (c_lin[0] * (1.0 + peel)).clamp(0.0, 1.0),
                                            (c_lin[1] * (1.0 + peel)).clamp(0.0, 1.0),
                                            (c_lin[2] * (1.0 + peel)).clamp(0.0, 1.0),
                                        ];
                                        sample.roughness = if is_enamel { 0.18 } else { 0.46 };
                                        sample.metalness = 0.0;
                                    }
                                    CoatingKind::Blacking => {
                                        let blk = mat
                                            .coating_tint
                                            .as_ref()
                                            .map(Color::to_linear_rgb)
                                            .unwrap_or([0.03, 0.032, 0.036]);
                                        sample.base_color = [
                                            sample.base_color[0] * 0.15 + blk[0] * 0.85,
                                            sample.base_color[1] * 0.15 + blk[1] * 0.85,
                                            sample.base_color[2] * 0.15 + blk[2] * 0.85,
                                        ];
                                        sample.roughness = (sample.roughness * 0.5 + 0.30).clamp(0.25, 0.85);
                                        sample.metalness = (sample.metalness * 0.55).clamp(0.15, 0.80);
                                    }
                                    CoatingKind::Varnish => {
                                        sample.base_color = [
                                            (sample.base_color[0] * 0.86).clamp(0.0, 1.0),
                                            (sample.base_color[1] * 0.84).clamp(0.0, 1.0),
                                            (sample.base_color[2] * 0.80).clamp(0.0, 1.0),
                                        ];
                                        sample.roughness = (sample.roughness * 0.45).clamp(0.12, 0.55);
                                    }
                                    _ => {}
                                }
                            }

                            let o = row_off + px * 3;
                            bc_c[o] = (linear_to_srgb(sample.base_color[0]) * 255.0).round().clamp(0.0, 255.0) as u8;
                            bc_c[o + 1] = (linear_to_srgb(sample.base_color[1]) * 255.0).round().clamp(0.0, 255.0) as u8;
                            bc_c[o + 2] = (linear_to_srgb(sample.base_color[2]) * 255.0).round().clamp(0.0, 255.0) as u8;

                            orm_c[o] = 255; // model-wide AO lives in overlay occlusionTexture (TEXCOORD_1)
                            orm_c[o + 1] = (sample.roughness.clamp(0.04, 1.0) * 255.0).round() as u8;
                            orm_c[o + 2] = (sample.metalness.clamp(0.0, 1.0) * 255.0).round() as u8;

                            let n = sample.micro_normal;
                            nrm_c[o] = ((n[0] * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
                            nrm_c[o + 1] = ((n[1] * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
                            nrm_c[o + 2] = ((n[2] * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
                        }
                    }
                });
            }
        });

        // Suppress large-scale blotch cadence on procedural realistic tiles too (skip plain fallback).
        if !mat.is_plain_color_fallback {
            let eq_radius = ((w.min(h) as f32) * 0.065).round().max(6.0) as usize;
            equalize_tile_low_frequencies(&mut base_color_rgb, w, h, eq_radius, 0.78, 0.65);
        }
    }

    // Optional alpha cutout mask.
    let (base_color_rgba_png, alpha_mips) = if let Some(ref cutout) = mat.cutout {
        let mut alpha = vec![255_u8; n_px];
        for py in 0..h {
            let nv_up = 1.0 - (py as f64 + 0.5) / (h as f64);
            let v_m = nv_up * tile_h_m;
            for px in 0..w {
                let nu = (px as f64 + 0.5) / (w as f64);
                let u_m = nu * tile_w_m;
                alpha[py * w + px] = cutout.alpha_u8_for(u_m, v_m, nu, nv_up, mat.scale, is_painted);
            }
        }
        let png = encode_rgba8_png(px_w, px_h, &base_color_rgb, &alpha)?;
        let amips = AlphaMipChain::from_u8(px_w, px_h, &alpha);
        (Some(png), Some(amips))
    } else {
        (None, None)
    };

    // Encode maps and build mip chains in parallel.
    let (bc_jpeg, orm_jpeg, normal_png, bc_mips, orm_mips, normal_mips) = std::thread::scope(|s| {
        let bc_ref = &base_color_rgb;
        let orm_ref = orm_rgb.as_deref();
        let nrm_ref = &normal_rgb;
        let h_bc_j = s.spawn(move || encode_rgb8_jpeg(px_w, px_h, bc_ref, 90));
        let h_orm_j = s.spawn(move || orm_ref.map(|b| encode_rgb8_jpeg(px_w, px_h, b, 90)));
        let h_nrm_p = s.spawn(move || encode_rgb8_png(px_w, px_h, nrm_ref));
        let h_bc_m = s.spawn(move || MipChain::from_srgb_rgb8(px_w, px_h, bc_ref));
        let h_orm_m = s.spawn(move || orm_ref.map(|b| MipChain::from_linear_rgb8(px_w, px_h, b, false)));
        let h_nrm_m = s.spawn(move || MipChain::from_linear_rgb8(px_w, px_h, nrm_ref, true));
        (
            h_bc_j.join().unwrap(),
            h_orm_j.join().unwrap(),
            h_nrm_p.join().unwrap(),
            h_bc_m.join().unwrap(),
            h_orm_m.join().unwrap(),
            h_nrm_m.join().unwrap(),
        )
    });

    let orm_jpeg = match orm_jpeg {
        Some(res) => Some(res?),
        None => None,
    };

    let px_per_m = ((px_w as f64 * px_h as f64) / (tile_w_m * tile_h_m).max(1e-9)).sqrt();

    Ok(TiledMaterial {
        name,
        key_hash,
        tile_w_m,
        tile_h_m,
        px_w,
        px_h,
        px_per_m,
        base_color_rgb,
        base_color_jpeg: bc_jpeg?,
        base_color_rgba_png,
        base_color_mips: bc_mips,
        orm_rgb,
        orm_jpeg,
        orm_mips,
        normal_rgb,
        normal_png: normal_png?,
        normal_mips,
        alpha_mips,
        is_image: mat.image_base.is_some(),
        image_tile_mode: mat.image_base.as_ref().map(|i| i.tile),
        stochastic_macro: macro_pair,
        base_material: mat.base,
        is_metallic: mat.is_metallic_effective(),
        is_transparent: mat.is_transparent(),
        is_cutout: mat.is_cutout(),
        clarity: mat.effective_clarity(),
        ior: mat.ior(),
        has_clearcoat: mat.has_clearcoat(),
        clearcoat_factor: mat.clearcoat_factor(),
        clearcoat_roughness: mat.clearcoat_roughness(),
        glow: mat.glow.clone(),
    })
}

/// Measure per-part tile texel density & stretch directly on `tile_uvs` (`TEXCOORD_0`).
fn compute_tiled_part_metrics(
    scene: &SceneMesh,
    tiles: &[TiledMaterial],
    tri_tile_idx: &[Vec<usize>],
    tile_uvs: &[Vec<[[f64; 2]; 3]>],
) -> Vec<PartUvMetrics> {
    let mut out = Vec::with_capacity(scene.meshes.len());
    for (mi, pm) in scene.meshes.iter().enumerate() {
        let mut world_area = 0.0_f64;
        let mut weighted_ppm = 0.0_f64;
        let mut max_stretch = 1.0_f64;

        for (ti, tri) in pm.triangles.iter().enumerate() {
            let e1 = tri.v[1].sub(tri.v[0]);
            let e2 = tri.v[2].sub(tri.v[0]);
            let a_world = 0.5 * e1.cross(e2).length();
            if a_world <= 1e-10 {
                continue;
            }
            let tile = &tiles[tri_tile_idx[mi][ti]];
            let uv = tile_uvs[mi][ti];
            let du1 = (uv[1][0] - uv[0][0]) * tile.px_w as f64;
            let dv1 = (uv[1][1] - uv[0][1]) * tile.px_h as f64;
            let du2 = (uv[2][0] - uv[0][0]) * tile.px_w as f64;
            let dv2 = (uv[2][1] - uv[0][1]) * tile.px_h as f64;
            let a_px = 0.5 * (du1 * dv2 - dv1 * du2).abs();
            let tri_ppm = (a_px / a_world).sqrt();

            // Estimate anisotropy / stretch on this triangle
            let u1_m = (uv[1][0] - uv[0][0]) * tile.tile_w_m;
            let v1_m = (uv[1][1] - uv[0][1]) * tile.tile_h_m;
            let l1_w = e1.length().max(1e-8);
            let l1_uv = u1_m.hypot(v1_m).max(1e-8);
            let s1 = (l1_w / l1_uv).max(l1_uv / l1_w);
            if s1.is_finite() && a_world > 1e-4 {
                max_stretch = max_stretch.max(s1.min(10.0));
            }

            world_area += a_world;
            weighted_ppm += a_world * tri_ppm;
        }

        let eff_ppm = if world_area > 1e-9 {
            weighted_ppm / world_area
        } else {
            tiles.first().map_or(256.0, |t| t.px_per_m)
        };
        out.push(PartUvMetrics {
            mesh_idx: mi,
            part_name: pm.name.clone(),
            texel_density_ppm: eff_ppm,
            max_stretch,
            world_area_m2: world_area,
            charts: 1,
        });
    }
    out
}

/// Bake all repeating tile sets, world-scale `TEXCOORD_0` UVs, and MikkTSpace tangents for `scene`.
pub fn bake_tiled_texture_set(
    scene: &SceneMesh,
    is_painted: bool,
    lit: bool,
    painted_cfg: &PaintedConfig,
    quality: BakeQuality,
    build_seed: i64,
) -> Result<(TiledTextureSet, f64, Vec<(String, f64)>), String> {
    let t0 = Instant::now();
    let mut stage_timings_ms: Vec<(String, f64)> = Vec::new();

    let target_ppm = match scene.large.texel_density {
        Some(d) => d,
        None => match quality {
            BakeQuality::Draft => 128.0,
            BakeQuality::Standard => 256.0,
            BakeQuality::Final => 512.0,
        },
    };

    // 1. Resolve per-triangle MaterialSpec, deduplicate into unique tile slots, and collect
    //    metre-scale UVs + per-tile max face spans.
    let t_plan = Instant::now();
    let n_meshes = scene.meshes.len();
    let is_round_vec: Vec<bool> = scene.meshes.iter().map(is_round_part).collect();
    let longest_vec: Vec<usize> = scene
        .meshes
        .iter()
        .map(|pm| longest_aabb_axis(pm.bounds))
        .collect();

    let mut key_to_idx: HashMap<u64, usize> = HashMap::new();
    let mut specs: Vec<(u64, MaterialSpec)> = Vec::new();
    let mut tri_tile_idx: Vec<Vec<usize>> = Vec::with_capacity(n_meshes);
    let mut metre_uvs: Vec<Vec<[[f64; 2]; 3]>> = Vec::with_capacity(n_meshes);
    // Track per-tile maximum (u_span_m, v_span_m) across any mesh using that tile.
    let mut tile_max_spans: Vec<(f64, f64)> = Vec::new();

    for (mi, pm) in scene.meshes.iter().enumerate() {
        let n_tris = pm.triangles.len();
        let mut t_ids = Vec::with_capacity(n_tris);
        let mut m_uvs = Vec::with_capacity(n_tris);
        let mut part_tile_bounds: HashMap<usize, (f64, f64, f64, f64)> = HashMap::new();

        for ti in 0..n_tris {
            let mat = resolve_triangle_material(pm, ti, build_seed);
            let kh = tile_material_key(&mat, is_painted, painted_cfg);
            let tid = match key_to_idx.get(&kh) {
                Some(&id) => id,
                None => {
                    let id = specs.len();
                    key_to_idx.insert(kh, id);
                    specs.push((kh, mat.clone()));
                    tile_max_spans.push((0.0, 0.0));
                    id
                }
            };
            let uv_m = project_triangle_metres(pm, ti, &specs[tid].1, is_round_vec[mi], longest_vec[mi]);
            let b = part_tile_bounds
                .entry(tid)
                .or_insert((f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY));
            for c in &uv_m {
                b.0 = b.0.min(c[0]);
                b.1 = b.1.max(c[0]);
                b.2 = b.2.min(c[1]);
                b.3 = b.3.max(c[1]);
            }
            t_ids.push(tid);
            m_uvs.push(uv_m);
        }
        for (tid, (u0, u1, v0, v1)) in part_tile_bounds {
            if u0.is_finite() && v0.is_finite() {
                tile_max_spans[tid].0 = tile_max_spans[tid].0.max(u1 - u0);
                tile_max_spans[tid].1 = tile_max_spans[tid].1.max(v1 - v0);
            }
        }
        tri_tile_idx.push(t_ids);
        metre_uvs.push(m_uvs);
    }

    // Assign unique human-readable names to tile slots.
    let mut name_counts: HashMap<String, usize> = HashMap::new();
    let mut tile_names: Vec<String> = Vec::with_capacity(specs.len());
    for (_, mat) in &specs {
        let base = tile_material_base_name(mat);
        let cnt = name_counts.entry(base.clone()).or_insert(0);
        *cnt += 1;
        if *cnt == 1 {
            tile_names.push(base);
        } else {
            tile_names.push(format!("{base}_{cnt}"));
        }
    }
    stage_timings_ms.push(("tile_plan".to_string(), t_plan.elapsed().as_secs_f64() * 1000.0));

    // 2. Bake each unique repeating tile set.
    let t_tiles = Instant::now();
    let mut tiles = Vec::with_capacity(specs.len());
    for (tid, (kh, mat)) in specs.iter().enumerate() {
        let (max_u, max_v) = tile_max_spans[tid];
        let (tile_w_m, tile_h_m, px_w, px_h, macro_pair) =
            choose_tile_spec(mat, target_ppm, max_u, max_v, scene.tile);
        let tile = bake_single_tile(
            tile_names[tid].clone(),
            *kh,
            mat,
            is_painted,
            painted_cfg,
            tile_w_m,
            tile_h_m,
            px_w,
            px_h,
            macro_pair,
            build_seed,
        )?;
        tiles.push(tile);
    }
    stage_timings_ms.push(("tile_bake".to_string(), t_tiles.elapsed().as_secs_f64() * 1000.0));

    // 3. Identify multi-piece groups (boards, roof courses, blocks, repeated pieces) and assign
    //    seeded per-piece UV offsets / flips so planks and shingles never line up twice.
    let t_uv = Instant::now();
    let mut group_tile_counts: HashMap<(String, usize), usize> = HashMap::new();
    for (mi, pm) in scene.meshes.iter().enumerate() {
        if let Some(&first_tid) = tri_tile_idx[mi].first() {
            let pp = parent_path(&pm.path);
            if !pp.is_empty() && pp != scene.asset_name {
                *group_tile_counts.entry((pp.to_string(), first_tid)).or_insert(0) += 1;
            }
        }
    }

    let mut piece_uv_offsets: Vec<Option<(f64, f64, i32)>> = vec![None; n_meshes];
    let mut tile_uvs: Vec<Vec<[[f64; 2]; 3]>> = Vec::with_capacity(n_meshes);

    for (mi, pm) in scene.meshes.iter().enumerate() {
        let n_tris = pm.triangles.len();
        let first_tid = tri_tile_idx[mi].first().copied();
        let pp = parent_path(&pm.path);
        let sibling_count = first_tid
            .map(|tid| {
                group_tile_counts
                    .get(&(pp.to_string(), tid))
                    .copied()
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        let touches_seam = part_touches_kit_seam(pm, scene.tile);
        let is_piece = !touches_seam && !is_round_vec[mi] && sibling_count >= 2;

        let piece_xform = if is_piece {
            let tid = first_tid.unwrap_or(0);
            let mat = &specs[tid].1;
            let c = pm.bounds.center();
            let ch = ((c.x * 1000.0).round() as i64 as u64)
                .wrapping_mul(73856093)
                ^ ((c.y * 1000.0).round() as i64 as u64).wrapping_mul(19349663)
                ^ ((c.z * 1000.0).round() as i64 as u64).wrapping_mul(83492791)
                ^ ((mi as u64).wrapping_mul(0x9e37_79b9))
                ^ (build_seed as u64);
            let off_u = hash_u01(ch, 0x1111_2222);
            let off_v = hash_u01(ch, 0x3333_4444);
            let sloped = is_sloped_mesh(pm);
            let rot_code = if mat.is_wood_aligned() || sloped {
                // Preserve grain / shingle run axis; 50% get 180-deg / U-flip.
                if hash_u01(ch, 0x5555_6666) >= 0.5 { 2 } else { 0 }
            } else if mat.base == BaseMaterial::Brick && mat.mortar {
                0
            } else {
                // Isotropic stone/plaster blocks: 0 / 90 / 180 / 270 deg.
                (hash_u01(ch, 0x5555_6666) * 4.0).floor().clamp(0.0, 3.0) as i32
            };
            piece_uv_offsets[mi] = Some((off_u, off_v, rot_code));
            Some((off_u, off_v, rot_code))
        } else {
            None
        };

        let mut out_tris = Vec::with_capacity(n_tris);
        for ti in 0..n_tris {
            let tid = tri_tile_idx[mi][ti];
            let tile = &tiles[tid];
            let mat = &specs[tid].1;
            let rot_deg = mat.image_base.as_ref().map_or(0.0, |i| i.rotate_deg);
            let uv_m = metre_uvs[mi][ti];
            let mut uv_out = [[0.0_f64; 2]; 3];
            for k in 0..3 {
                let (mut um, mut vm) = (uv_m[k][0], uv_m[k][1]);
                if rot_deg.abs() > 1e-6 {
                    let rad = rot_deg.to_radians();
                    let (c, s) = (rad.cos(), rad.sin());
                    let ru = um * c - vm * s;
                    let rv = um * s + vm * c;
                    um = ru;
                    vm = rv;
                }
                let mut u = um / tile.tile_w_m;
                let mut v = vm / tile.tile_h_m;
                if let Some((du, dv, rcode)) = piece_xform {
                    let (ru, rv) = match rcode {
                        1 => (-v, u),
                        2 => (-u, -v),
                        3 => (v, -u),
                        _ => (u, v),
                    };
                    u = ru + du;
                    v = rv + dv;
                }
                uv_out[k] = [u, v];
            }
            out_tris.push(uv_out);
        }
        tile_uvs.push(out_tris);
    }

    // 4. Compute MikkTSpace tangents on TEXCOORD_0 and geometry-scale COLOR_0
    //    (per-piece colors=/seeded hue-value variation, gap/crevice occlusion, convex edges).
    let mut tangents: Vec<Vec<[[f32; 4]; 3]>> = Vec::with_capacity(n_meshes);
    for (mi, pm) in scene.meshes.iter().enumerate() {
        tangents.push(compute_mikktspace_tangents(pm, &tile_uvs[mi]));
    }
    stage_timings_ms.push(("tile_uv_tangents".to_string(), t_uv.elapsed().as_secs_f64() * 1000.0));

    let t_vc = Instant::now();
    let vertex_colors = compute_tiled_vertex_colors(
        scene,
        &group_tile_counts,
        &tri_tile_idx,
        is_painted,
        lit,
        painted_cfg,
        build_seed,
    );
    stage_timings_ms.push(("tile_vertex_colors".to_string(), t_vc.elapsed().as_secs_f64() * 1000.0));

    let part_metrics = compute_tiled_part_metrics(scene, &tiles, &tri_tile_idx, &tile_uvs);
    let part_thickness_m: Vec<f64> = scene.meshes.iter().map(estimate_part_thickness_m).collect();

    // 5. Bake low-resolution model-wide overlay (TEXCOORD_1, ~16-32 px/m):
    //    unlit painted -> top-down warmth, cool crevice shadow, AO, edge highlights, wear & grime;
    //    lit painted / realistic -> occlusion, wear & grime only (no baked sun).
    let t_ov = Instant::now();
    let overlay = bake_tiled_overlay(
        scene,
        is_painted,
        lit,
        painted_cfg,
        quality,
        build_seed,
    )?;
    stage_timings_ms.push(("overlay_bake".to_string(), t_ov.elapsed().as_secs_f64() * 1000.0));

    let total_ms = t0.elapsed().as_secs_f64() * 1000.0;
    Ok((
        TiledTextureSet {
            is_painted,
            lit,
            target_ppm,
            tiles,
            tri_tile_idx,
            tile_uvs,
            tangents,
            vertex_colors,
            piece_uv_offsets,
            part_metrics,
            part_thickness_m,
            overlay: Some(overlay),
            stage_timings_ms: stage_timings_ms.clone(),
        },
        total_ms,
        stage_timings_ms,
    ))
}

#[inline]
fn q3_key_m(v: Vec3) -> (i64, i64, i64) {
    (
        (v.x * 2000.0).round() as i64,
        (v.y * 2000.0).round() as i64,
        (v.z * 2000.0).round() as i64,
    )
}

/// Build an orthonormal tangent basis `(t, b)` around unit normal `n`.
#[inline]
fn ortho_basis_f32(n: Vec3) -> (Vec3, Vec3) {
    let up = if n.y.abs() < 0.9 {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        Vec3::new(1.0, 0.0, 0.0)
    };
    let t = up.cross(n).normalize();
    let b = n.cross(t).normalize();
    (t, b)
}

/// Stratified 10-ray hemisphere occlusion probe against `bvh` up to `max_dist` metres.
fn trace_near_occlusion(bvh: &Bvh, origin: Vec3, n: Vec3, max_dist: f32, rot: f64) -> f32 {
    const DIRS_LOCAL: [(f64, f64); 10] = [
        (0.0, 0.14),
        (0.628, 0.42),
        (1.885, 0.42),
        (3.142, 0.42),
        (4.398, 0.42),
        (5.655, 0.42),
        (0.314, 0.72),
        (1.885, 0.72),
        (3.456, 0.72),
        (5.027, 0.72),
    ];
    let (t_ax, b_ax) = ortho_basis_f32(n);
    let orig = [origin.x as f32, origin.y as f32, origin.z as f32];
    let mut occ = 0.0_f32;
    let mut w_sum = 0.0_f32;
    for &(az, sin_t) in &DIRS_LOCAL {
        let a = az + rot;
        let cos_t = (1.0 - sin_t * sin_t).max(0.0).sqrt();
        let d = t_ax
            .scale(sin_t * a.cos())
            .add(b_ax.scale(sin_t * a.sin()))
            .add(n.scale(cos_t))
            .normalize();
        let dir = [d.x as f32, d.y as f32, d.z as f32];
        let w = cos_t as f32;
        w_sum += w;
        if let Some(hit_t) = bvh.trace_closest(orig, dir, 0.0012, max_dist, None) {
            let falloff = (1.0 - (hit_t / max_dist)).clamp(0.0, 1.0);
            // Very close hits (e.g. 8 mm gap between boards) block near 100%.
            occ += w * (0.45 + 0.55 * falloff);
        }
    }
    (1.0 - occ / w_sum.max(1e-5)).clamp(0.0, 1.0)
}

/// Compute per-triangle-corner linear `COLOR_0` multipliers for tiled mode:
/// - Preserves per-piece `colors=` list variation in multi-piece groups (`mw.boards`, `mw.roof`,
///   `mw.blocks`) even when `material=` carries an explicit `tint=`.
/// - Adds seeded per-piece value & hue shift (matching `painted.rs` `part_seed`).
/// - Evaluates geometry-scale BVH gap/crevice occlusion and open convex edge highlights where a
///   20 px/m UV2 overlay cannot resolve 8 mm board gaps or thin course edges.
#[allow(clippy::too_many_arguments)]
fn compute_tiled_vertex_colors(
    scene: &SceneMesh,
    group_tile_counts: &HashMap<(String, usize), usize>,
    tri_tile_idx: &[Vec<usize>],
    is_painted: bool,
    lit: bool,
    painted_cfg: &PaintedConfig,
    build_seed: i64,
) -> Vec<Vec<[[f32; 3]; 3]>> {
    let n_meshes = scene.meshes.len();
    let bvh = Bvh::build(scene);

    // 1. For multi-piece groups sharing a tile, compute the group's mean piece colour in linear
    //    space and whether siblings carry 2+ distinct explicit `colors=` values.
    let mut group_color_acc: HashMap<(String, usize), ([f64; 3], usize, Vec<String>)> =
        HashMap::new();
    for (mi, pm) in scene.meshes.iter().enumerate() {
        let Some(&first_tid) = tri_tile_idx[mi].first() else {
            continue;
        };
        let pp = parent_path(&pm.path);
        if pp.is_empty() || pp == scene.asset_name {
            continue;
        }
        let Some(col) = pm.colors.first() else {
            continue;
        };
        let lin = col.to_linear_rgb();
        let entry = group_color_acc
            .entry((pp.to_string(), first_tid))
            .or_insert(([0.0; 3], 0, Vec::new()));
        entry.0[0] += lin[0] as f64;
        entry.0[1] += lin[1] as f64;
        entry.0[2] += lin[2] as f64;
        entry.1 += 1;
        if !entry.2.contains(&col.hex) {
            entry.2.push(col.hex.clone());
        }
    }

    let light_dir = painted_cfg.light_dir.normalize();
    let warmth = (painted_cfg.warmth as f32).clamp(0.0, 1.0);
    let edge_strength = (painted_cfg.edges as f32).clamp(0.0, 1.0);

    // 2. Per-part piece shade multiplier (preserving `colors=` + seeded hue/value shift).
    let mut part_shade: Vec<[f32; 3]> = vec![[1.0; 3]; n_meshes];
    for (mi, pm) in scene.meshes.iter().enumerate() {
        let touches_seam = part_touches_kit_seam(pm, scene.tile);
        if touches_seam {
            continue;
        }
        let first_tid = tri_tile_idx[mi].first().copied();
        let pp = parent_path(&pm.path);
        let sibling_count = first_tid
            .map(|tid| {
                group_tile_counts
                    .get(&(pp.to_string(), tid))
                    .copied()
                    .unwrap_or(0)
            })
            .unwrap_or(0);

        let mut base_ratio = [1.0_f32; 3];
        if let Some(tid) = first_tid {
            if let Some((sum_lin, cnt, hexes)) = group_color_acc.get(&(pp.to_string(), tid)) {
                if *cnt >= 2 && hexes.len() >= 2 {
                    if let Some(col) = pm.colors.first() {
                        let c_lin = col.to_linear_rgb();
                        let inv_n = 1.0 / (*cnt as f64);
                        for ch in 0..3 {
                            let mean_c = (sum_lin[ch] * inv_n).max(0.03) as f32;
                            base_ratio[ch] = (c_lin[ch] / mean_c).clamp(0.55, 1.48);
                        }
                    }
                }
            }
        }

        // Seeded per-piece value + hue + saturation shift (stronger on boards/courses/blocks).
        let c = pm.bounds.center();
        let ch = ((c.x * 1000.0).round() as i64 as u64)
            .wrapping_mul(73856093)
            ^ ((c.y * 1000.0).round() as i64 as u64).wrapping_mul(19349663)
            ^ ((c.z * 1000.0).round() as i64 as u64).wrapping_mul(83492791)
            ^ ((mi as u64).wrapping_mul(0x9e37_79b9))
            ^ (build_seed as u64);
        let u_val = (hash_u01(ch, 0xA101_0001) * 2.0 - 1.0) as f32;
        let u_hue = (hash_u01(ch, 0xA101_0002) * 2.0 - 1.0) as f32;
        let u_sat = (hash_u01(ch, 0xA101_0003) * 2.0 - 1.0) as f32;

        let is_multi = sibling_count >= 2;
        let val_amp = if is_painted {
            if is_multi { 0.14 } else { 0.06 }
        } else if is_multi {
            0.09
        } else {
            0.04
        };
        let hue_amp = if is_painted {
            if is_multi { 0.07 } else { 0.03 }
        } else if is_multi {
            0.04
        } else {
            0.02
        };

        let v_mul = 1.0 + u_val * val_amp;
        // Subtle warm/cool hue tilt + saturation jitter in linear RGB.
        let r_tilt = 1.0 + u_hue * hue_amp + u_sat * 0.03;
        let g_tilt = 1.0 + u_hue * (hue_amp * 0.25);
        let b_tilt = 1.0 - u_hue * (hue_amp * 1.15) - u_sat * 0.03;
        part_shade[mi] = [
            (base_ratio[0] * v_mul * r_tilt).clamp(0.45, 1.55),
            (base_ratio[1] * v_mul * g_tilt).clamp(0.45, 1.55),
            (base_ratio[2] * v_mul * b_tilt).clamp(0.45, 1.55),
        ];
    }

    // 3. Evaluate geometry-scale per-face & per-corner gap occlusion and convex edge highlights
    //    in parallel across meshes.
    let mut out: Vec<Vec<[[f32; 3]; 3]>> = (0..n_meshes)
        .map(|mi| vec![[[1.0; 3]; 3]; scene.meshes[mi].triangles.len()])
        .collect();

    let n_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, TILED_MAX_THREADS)
        .min(n_meshes.max(1));
    let chunk_len = (n_meshes + n_threads - 1) / n_threads;

    {
        let out_chunks: Vec<&mut [Vec<[[f32; 3]; 3]>]> = out.chunks_mut(chunk_len).collect();
        let bvh_ref = &bvh;
        let shade_ref = &part_shade;
        let meshes_ref = &scene.meshes;
        let tile_x = scene.tile;

        std::thread::scope(|scope| {
            for (ci, out_c) in out_chunks.into_iter().enumerate() {
                let m0 = ci * chunk_len;
                scope.spawn(move || {
                    for (local_i, mesh_out) in out_c.iter_mut().enumerate() {
                        let mi = m0 + local_i;
                        let pm = &meshes_ref[mi];
                        let n_tris = pm.triangles.len();
                        if n_tris == 0 {
                            continue;
                        }
                        let occ_bvh = bvh_ref.occluders_for(mi);
                        let p_shade = shade_ref[mi];

                        // Build vertex-position -> list of incident face normals for convex/gap edge analysis.
                        let mut vert_faces: HashMap<(i64, i64, i64), Vec<(Vec3, usize)>> =
                            HashMap::with_capacity(n_tris * 2);
                        for (ti, tri) in pm.triangles.iter().enumerate() {
                            for k in 0..3 {
                                vert_faces
                                    .entry(q3_key_m(tri.v[k]))
                                    .or_default()
                                    .push((tri.normal, ti));
                            }
                        }

                        // Precompute face-center short-range occlusion (catches narrow gap side faces
                        // like 4 cm board edges inside an 8 mm slot, and backs tucked against walls).
                        let mut face_ao: Vec<f32> = vec![1.0; n_tris];
                        for (ti, tri) in pm.triangles.iter().enumerate() {
                            let c = tri.v[0].add(tri.v[1]).add(tri.v[2]).scale(1.0 / 3.0);
                            let n = tri.normal;
                            let p = c.add(n.scale(0.002));
                            let rot = ((mi * 131 + ti * 17) as f64) * 1.61803398875;
                            let near_06 = trace_near_occlusion(occ_bvh, p, n, 0.08, rot);
                            let near_24 = trace_near_occlusion(occ_bvh, p, n, 0.28, rot + 0.7);
                            face_ao[ti] = (0.55 * near_06 + 0.45 * near_24).clamp(0.0, 1.0);
                        }

                        for (ti, tri) in pm.triangles.iter().enumerate() {
                            let centroid = tri.v[0].add(tri.v[1]).add(tri.v[2]).scale(1.0 / 3.0);
                            let n_face = tri.normal;
                            let f_ao = face_ao[ti];

                            for k in 0..3 {
                                let vk = tri.v[k];
                                // Inset slightly from the corner so rays don't graze the adjacent face.
                                let p_in = vk
                                    .add(centroid.sub(vk).scale(0.05))
                                    .add(n_face.scale(0.0022));
                                let rot = ((mi * 97 + ti * 31 + k * 7) as f64) * 1.61803398875;
                                let c_ao_short = trace_near_occlusion(occ_bvh, p_in, n_face, 0.09, rot);
                                let c_ao_med = trace_near_occlusion(occ_bvh, p_in, n_face, 0.28, rot + 0.5);
                                let corner_ao = (0.55 * c_ao_short + 0.45 * c_ao_med).clamp(0.0, 1.0);
                                let eff_ao = corner_ao.min(0.65 * f_ao + 0.35 * corner_ao);

                                // Inspect incident sharp edges at this vertex:
                                // - If an adjacent face sharing this vertex is deeply occluded (f_ao < 0.38,
                                //   e.g. a board's side face inside an 8 mm gap), darken the edge border
                                //   slightly so board gaps read crisp from straight on.
                                // - Otherwise, if an adjacent face forms a sharp convex corner (>= 50 deg)
                                //   and is open to air, add a crisp convex edge highlight.
                                let mut has_sharp_convex = false;
                                let mut borders_dark_gap = false;
                                let vkey = q3_key_m(vk);
                                if let Some(inc) = vert_faces.get(&vkey) {
                                    for &(other_n, other_ti) in inc {
                                        if other_ti == ti {
                                            continue;
                                        }
                                        let d = n_face.dot(other_n);
                                        if d < 0.64 {
                                            // Check convexity: other triangle centroid lies behind our face plane.
                                            let other_c = pm.triangles[other_ti]
                                                .v[0]
                                                .add(pm.triangles[other_ti].v[1])
                                                .add(pm.triangles[other_ti].v[2])
                                                .scale(1.0 / 3.0);
                                            if other_c.sub(vk).dot(n_face) < -1e-4 {
                                                has_sharp_convex = true;
                                                if face_ao[other_ti] < 0.38 {
                                                    borders_dark_gap = true;
                                                }
                                            }
                                        }
                                    }
                                }

                                // Deep occlusion shaping: narrow 8 mm board gaps drop cleanly to dark shadow
                                // while open faces stay at 1.0.
                                let ao_shaped = if eff_ao < 0.50 {
                                    (eff_ao / 0.50).powf(1.45) * 0.50
                                } else {
                                    eff_ao
                                };
                                let mut occ_mul = (0.14 + 0.86 * ao_shaped).clamp(0.12, 1.0);
                                if borders_dark_gap && eff_ao > 0.35 {
                                    // Subtle edge darkening right along an 8 mm board gap lip
                                    occ_mul *= if is_painted { 0.80 } else { 0.86 };
                                }

                                let mut edge_boost = [0.0_f32; 3];
                                // Skip convex edge boost right at kit seam x = +-tile/2
                                let at_kit_edge = tile_x.is_some_and(|t| {
                                    let half = t * 0.5;
                                    (vk.x.abs() - half).abs() < 0.02
                                });
                                if has_sharp_convex && !borders_dark_gap && !at_kit_edge && eff_ao > 0.60 {
                                    if is_painted && !lit {
                                        let ndotl = (n_face.dot(light_dir) as f32 * 0.5 + 0.5)
                                            .clamp(0.25, 1.0);
                                        let lift = (0.09 + 0.09 * edge_strength) * ndotl;
                                        edge_boost = [
                                            lift * (1.0 + 0.14 * warmth),
                                            lift * (1.0 + 0.04 * warmth),
                                            lift * (1.0 - 0.10 * warmth),
                                        ];
                                    } else {
                                        // Lit painted / realistic: light-free symmetric edge highlight.
                                        let lift = if is_painted { 0.06 } else { 0.03 };
                                        edge_boost = [lift, lift, lift];
                                    }
                                }

                                let raw = [
                                    p_shade[0] * occ_mul + edge_boost[0],
                                    p_shade[1] * occ_mul + edge_boost[1],
                                    p_shade[2] * occ_mul + edge_boost[2],
                                ];
                                mesh_out[ti][k] = [
                                    (raw[0] / TILED_VC_HEADROOM).clamp(0.06, 1.0),
                                    (raw[1] / TILED_VC_HEADROOM).clamp(0.06, 1.0),
                                    (raw[2] / TILED_VC_HEADROOM).clamp(0.06, 1.0),
                                ];
                            }
                        }
                    }
                });
            }
        });
    }

    out
}

/// Choose a power-of-two overlay atlas size in `[128, 1024]` targeting ~16-32 px/m.
fn choose_overlay_size(scene: &SceneMesh, quality: BakeQuality) -> (u32, u32) {
    let mut total_area = 0.0_f64;
    for pm in &scene.meshes {
        for t in &pm.triangles {
            let e1 = t.v[1].sub(t.v[0]);
            let e2 = t.v[2].sub(t.v[0]);
            total_area += 0.5 * e1.cross(e2).length();
        }
    }
    let target_ppm = match quality {
        BakeQuality::Draft => 18.0_f64,
        BakeQuality::Standard | BakeQuality::Final => 24.0_f64,
    };
    let est_side = (total_area.max(0.25) / 0.65).sqrt() * target_ppm;
    let size = if est_side <= 181.0 {
        128
    } else if est_side <= 362.0 {
        256
    } else if est_side <= 724.0 {
        512
    } else {
        1024
    };
    let gutter = if size <= 256 {
        4
    } else if size <= 512 {
        6
    } else {
        8
    };
    (size, gutter)
}

/// Bake the low-resolution model-wide overlay (`TEXCOORD_1`) and occlusion map.
pub fn bake_tiled_overlay(
    scene: &SceneMesh,
    is_painted: bool,
    lit: bool,
    painted_cfg: &PaintedConfig,
    quality: BakeQuality,
    build_seed: i64,
) -> Result<TiledOverlay, String> {
    let mut ov_scene = scene.clone();
    // Every part gets unique world-space UV2 so contact shadows, eaves and painted light are
    // baked at each part's actual world position (keep `tile` intact for seamless kit flanks).
    ov_scene.unique_uv = true;

    let (overlay_size, gutter_px) = choose_overlay_size(&ov_scene, quality);
    let edge_rounding_m = 0.004;
    let BakedAtlasMasks {
        layout,
        gbuf,
        mask_ao,
        mask_edge_wear,
        mask_cavity,
        mask_crevice_line,
        mask_height,
        rounded_normal_w,
        mask_chart_id,
        ..
    } = bake_atlas_masks(&ov_scene, overlay_size, gutter_px, edge_rounding_m, true)?;

    let s = overlay_size as usize;
    let n_px = s * s;

    // Neutral multiply-2x sRGB value (linear 0.5 -> sRGB ~188) for unfilled texels before dilation.
    let neutral_srgb = (linear_to_srgb(0.5_f32) * 255.0).round().clamp(0.0, 255.0) as u8;
    let mut overlay_rgb = vec![neutral_srgb; n_px * 3];
    let mut occlusion_rgb = vec![255_u8; n_px * 3];
    for px in occlusion_rgb.chunks_exact_mut(3) {
        px[0] = 255;
        px[1] = 0;
        px[2] = 0;
    }

    let light_dir = painted_cfg.light_dir.normalize();
    let lx = light_dir.x as f32;
    let ly = light_dir.y as f32;
    let lz = light_dir.z as f32;

    let warmth = (painted_cfg.warmth as f32).clamp(0.0, 1.0);
    let edge_hi = (painted_cfg.edges as f32).clamp(0.0, 1.0);
    let tile_x = scene.tile;
    let seed_u64 = (build_seed as u64) ^ 0x7302_4F56_u64;
    let bounds_sz = scene.bounds.size();
    let max_world_span = bounds_sz.0.max(bounds_sz.1).max(bounds_sz.2) as f32;
    // Scale 0.5-3 m wall-scale blotches cleanly by asset span so 4-16 m walls/roofs get full
    // macro variation while tiny props (< 2.2 m) stay evenly lit and balanced.
    let macro_scale = 0.05 + 0.95 * smoothstep_f32(2.1, 3.8, max_world_span);

    // Precompute per-part average material wear/grime so lookup per texel is O(1).
    let part_wg: Vec<(f32, f32)> = scene
        .meshes
        .iter()
        .map(|pm| {
            if let Some(m) = pm.materials.first() {
                (m.wear as f32, m.grime as f32)
            } else {
                (0.15_f32, 0.15_f32)
            }
        })
        .collect();

    let n_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, TILED_MAX_THREADS)
        .min(s.max(1));
    let rows_per_chunk = (s + n_threads - 1) / n_threads;

    {
        let ov_chunks: Vec<&mut [u8]> = overlay_rgb.chunks_mut(rows_per_chunk * s * 3).collect();
        let occ_chunks: Vec<&mut [u8]> = occlusion_rgb.chunks_mut(rows_per_chunk * s * 3).collect();
        let gbuf_ref = &gbuf;
        let ao_ref = &mask_ao;
        let ew_ref = &mask_edge_wear;
        let cav_ref = &mask_cavity;
        let crev_ref = &mask_crevice_line;
        let ht_ref = &mask_height;
        let rn_ref = &rounded_normal_w;
        let meshes_ref = &ov_scene.meshes;
        let wg_ref = &part_wg;

        std::thread::scope(|scope| {
            for (ci, (ov_c, occ_c)) in ov_chunks.into_iter().zip(occ_chunks).enumerate() {
                let y0 = ci * rows_per_chunk;
                scope.spawn(move || {
                    let rows = ov_c.len() / (s * 3);
                    for dy in 0..rows {
                        let py = y0 + dy;
                        let row_off = py * s;
                        let local_row = dy * s;
                        for px in 0..s {
                            let idx = row_off + px;
                            let tex = gbuf_ref[idx];
                            if tex.chart_id < 0 {
                                continue;
                            }
                            let mi = tex.mesh_idx as usize;
                            let ti = tex.tri_idx as usize;
                            let pm = &meshes_ref[mi];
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

                            let ao = ao_ref[idx].clamp(0.0, 1.0);
                            let ew = ew_ref[idx].clamp(0.0, 1.0);
                            let cav = cav_ref[idx].clamp(0.0, 1.0);
                            let crev = crev_ref[idx].clamp(0.0, 1.0);
                            let ht = ht_ref[idx].clamp(0.0, 1.0);
                            let rn = rn_ref[idx];

                            let (mat_wear, mat_grime): (f32, f32) =
                                if let Some(Some(midx)) = pm.tri_material.get(ti) {
                                    pm.materials
                                        .get(*midx)
                                        .map_or(wg_ref[mi], |m| (m.wear as f32, m.grime as f32))
                                } else {
                                    wg_ref[mi]
                                };

                            // Periodic-in-X low-frequency organic world noise for wear, grime & macro blotches.
                            let n_grime = world_fbm_3d(
                                [pos.x, pos.y, pos.z],
                                0.55,
                                3,
                                tile_x,
                                seed_u64 ^ 0x1111,
                            ) as f32;
                            let n_wear = world_fbm_3d(
                                [pos.x, pos.y, pos.z],
                                1.15,
                                2,
                                tile_x,
                                seed_u64 ^ 0x2222,
                            ) as f32;

                            // Slow seeded variation across the model (0.5 to 3.0 m blotches):
                            // breaks up repeating 2 m tiles across large walls, plaster & roofs.
                            let b_wide = world_fbm_3d(
                                [pos.x, pos.y, pos.z],
                                0.36,
                                2,
                                tile_x,
                                seed_u64 ^ 0x3333,
                            ) as f32;
                            let b_mid = world_fbm_3d(
                                [pos.x, pos.y, pos.z],
                                1.15,
                                2,
                                tile_x,
                                seed_u64 ^ 0x4444,
                            ) as f32;
                            let b_temp = world_fbm_3d(
                                [pos.x, pos.y, pos.z],
                                0.48,
                                3,
                                tile_x,
                                seed_u64 ^ 0x5555,
                            ) as f32;
                            let raw_blotch =
                                ((b_wide - 0.5) * 2.1 + (b_mid - 0.5) * 1.45).clamp(-1.0, 1.0);
                            let blotch_v = raw_blotch * (0.75 + 0.25 * raw_blotch.abs());
                            let blotch_t = ((b_temp - 0.5) * 2.6).clamp(-1.0, 1.0);
                            let (bv_amp, bt_amp) = if is_painted {
                                (0.20 * macro_scale, (0.50 + 0.50 * warmth) * macro_scale)
                            } else {
                                (0.13 * macro_scale, 0.45 * macro_scale)
                            };
                            let blotch_l = (1.0 + bv_amp * blotch_v).clamp(0.76, 1.24);
                            let blotch_rgb = [
                                blotch_l * (1.0 + 0.075 * bt_amp * blotch_t),
                                blotch_l * (1.0 + 0.015 * bt_amp * blotch_t),
                                blotch_l * (1.0 - 0.085 * bt_amp * blotch_t),
                            ];

                            // Deep contact-occlusion curve for glTF `occlusionTexture` (R channel) and overlay:
                            // backing behind cladding boards and 8 mm slots (ao ~ 0..0.15) must read
                            // deep dark shadow (~0.07-0.14 linear), never pale cream.
                            let ao_shaped = if ao < 0.45 {
                                (ao / 0.45).powf(1.6) * 0.45
                            } else {
                                ao
                            };
                            let ao_term = 0.08 + 0.92 * ao_shaped;
                            let cav_term = (1.0 - 0.36 * cav - 0.30 * crev).clamp(0.24, 1.0);
                            let occ_val = (ao_term * cav_term).clamp(0.06, 1.0);

                            // Grime mask: ground splash + concave crevices + organic breakup.
                            let ground_splash = (1.0 - (pos.y as f32 / 0.65).clamp(0.0, 1.0)).powf(1.6);
                            let grime_base = (0.55 * ground_splash + 0.50 * cav + 0.35 * crev).clamp(0.0, 1.0);
                            let grime_amt = (mat_grime.max(0.14)) * grime_base * (0.65 + 0.70 * n_grime);
                            let grime_mask = grime_amt.clamp(0.0, 1.0);

                            // Wear mask: convex edges broken up organically.
                            let wear_mask = (ew * (0.65 + 0.70 * n_wear) * mat_wear.max(0.18)).clamp(0.0, 1.0);

                            let mul: [f32; 3] = if is_painted && !lit {
                                // Unlit painted: top-down warmth, cool crevice shadow, AO, edge highlights, wear & grime.
                                let ndotl = (rn[0] * lx + rn[1] * ly + rn[2] * lz).clamp(-1.0, 1.0);
                                let wrap_l = (ndotl * 0.5 + 0.5).clamp(0.0, 1.0);
                                let up_t = (rn[1] * 0.5 + 0.5).clamp(0.0, 1.0);
                                let ht_grad = 0.88 + 0.24 * ht;
                                let raw_lit = (0.74 + 0.46 * wrap_l + 0.12 * up_t) * ht_grad;
                                // Deeply occluded slots/backings stay dark rather than getting lifted by sun.
                                let deep_open = smoothstep_f32(0.04, 0.35, ao);
                                let lit_val = 0.42 + (raw_lit - 0.42) * deep_open;

                                // Warm sunlit lift vs cool crevice/shadow tint.
                                let sun_w = smoothstep_f32(0.42, 0.92, wrap_l) * warmth * deep_open;
                                let sh_w = (1.0 - wrap_l).max(1.0 - ao).max(cav).clamp(0.0, 1.0) * warmth;
                                let tint = [
                                    1.0 + 0.18 * sun_w - 0.15 * sh_w,
                                    1.0 + 0.05 * sun_w - 0.06 * sh_w,
                                    1.0 - 0.14 * sun_w + 0.18 * sh_w,
                                ];

                                // Convex edge highlight strokes.
                                let edge_lift = ew * (0.18 + 0.24 * edge_hi) * (0.72 + 0.55 * n_wear) * deep_open;
                                let edge_rgb = [
                                    edge_lift * (1.0 + 0.14 * warmth),
                                    edge_lift * (1.0 + 0.05 * warmth),
                                    edge_lift * (1.0 - 0.10 * warmth),
                                ];

                                // Grime darkens & warms subtly toward earthy mud/soot.
                                let g_mul = [
                                    1.0 - 0.34 * grime_mask,
                                    1.0 - 0.38 * grime_mask,
                                    1.0 - 0.44 * grime_mask,
                                ];

                                // Compensate for COLOR_0 headroom so neutral tile * COLOR_0 * overlay == 1.0x.
                                [
                                    ((lit_val * occ_val * tint[0] * g_mul[0] * blotch_rgb[0] + edge_rgb[0]) * TILED_VC_HEADROOM).clamp(0.06, 1.96),
                                    ((lit_val * occ_val * tint[1] * g_mul[1] * blotch_rgb[1] + edge_rgb[1]) * TILED_VC_HEADROOM).clamp(0.06, 1.96),
                                    ((lit_val * occ_val * tint[2] * g_mul[2] * blotch_rgb[2] + edge_rgb[2]) * TILED_VC_HEADROOM).clamp(0.06, 1.96),
                                ]
                            } else {
                                // Lit painted OR realistic: occlusion, wear, grime & seeded macro blotches (NO baked sun!).
                                let sh_cool = if is_painted {
                                    (1.0 - occ_val) * warmth * 0.45
                                } else {
                                    0.0
                                };
                                let occ_tint = [
                                    occ_val * (1.0 - 0.12 * sh_cool),
                                    occ_val * (1.0 - 0.04 * sh_cool),
                                    occ_val * (1.0 + 0.14 * sh_cool),
                                ];
                                let g_mul = [
                                    1.0 - 0.32 * grime_mask,
                                    1.0 - 0.36 * grime_mask,
                                    1.0 - 0.42 * grime_mask,
                                ];
                                let wear_lift = wear_mask * if is_painted { 0.14 } else { 0.10 };
                                [
                                    ((occ_tint[0] * g_mul[0] * blotch_rgb[0] + wear_lift) * TILED_VC_HEADROOM).clamp(0.06, 1.65),
                                    ((occ_tint[1] * g_mul[1] * blotch_rgb[1] + wear_lift) * TILED_VC_HEADROOM).clamp(0.06, 1.65),
                                    ((occ_tint[2] * g_mul[2] * blotch_rgb[2] + wear_lift) * TILED_VC_HEADROOM).clamp(0.06, 1.65),
                                ]
                            };

                            let out_i = (local_row + px) * 3;
                            ov_c[out_i] = (linear_to_srgb((mul[0] * 0.5).clamp(0.0, 1.0)) * 255.0)
                                .round()
                                .clamp(0.0, 255.0) as u8;
                            ov_c[out_i + 1] =
                                (linear_to_srgb((mul[1] * 0.5).clamp(0.0, 1.0)) * 255.0)
                                    .round()
                                    .clamp(0.0, 255.0) as u8;
                            ov_c[out_i + 2] =
                                (linear_to_srgb((mul[2] * 0.5).clamp(0.0, 1.0)) * 255.0)
                                    .round()
                                    .clamp(0.0, 255.0) as u8;

                            occ_c[out_i] = (occ_val * 255.0).round().clamp(0.0, 255.0) as u8;
                            occ_c[out_i + 1] = (wear_mask * 255.0).round().clamp(0.0, 255.0) as u8;
                            occ_c[out_i + 2] = (grime_mask * 255.0).round().clamp(0.0, 255.0) as u8;
                        }
                    }
                });
            }
        });
    }

    // Smooth seams across continuous overlay charts before gutter dilation.
    crate::atlas_seam_blend::blend_atlas_seams(&ov_scene, &layout, &mut overlay_rgb, &mask_chart_id, s);
    crate::atlas_seam_blend::blend_atlas_seams(&ov_scene, &layout, &mut occlusion_rgb, &mask_chart_id, s);

    let dilate_px = (gutter_px as usize).max(4);
    dilate_gutters_single_rgb(&mut overlay_rgb, &mask_chart_id, s, dilate_px);
    dilate_gutters_single_rgb(&mut occlusion_rgb, &mask_chart_id, s, dilate_px);

    let (overlay_jpeg, occlusion_jpeg, overlay_mips, occlusion_mips) = std::thread::scope(|scope| {
        let ov_ref = &overlay_rgb;
        let occ_ref = &occlusion_rgb;
        let h_ov_j = scope.spawn(move || encode_rgb8_jpeg(overlay_size, overlay_size, ov_ref, 90));
        let h_occ_j =
            scope.spawn(move || encode_rgb8_jpeg(overlay_size, overlay_size, occ_ref, 88));
        let h_ov_m =
            scope.spawn(move || MipChain::from_srgb_rgb8(overlay_size, overlay_size, ov_ref));
        let h_occ_m = scope
            .spawn(move || MipChain::from_linear_rgb8(overlay_size, overlay_size, occ_ref, false));
        (
            h_ov_j.join().unwrap(),
            h_occ_j.join().unwrap(),
            h_ov_m.join().unwrap(),
            h_occ_m.join().unwrap(),
        )
    });

    let px_per_m = layout.texel_density_ppm;
    Ok(TiledOverlay {
        size: overlay_size,
        px_per_m,
        lit,
        includes_occlusion: true,
        layout,
        overlay_rgb,
        overlay_jpeg: overlay_jpeg?,
        overlay_mips,
        occlusion_rgb,
        occlusion_jpeg: occlusion_jpeg?,
        occlusion_mips,
        mask_ao,
        mask_edge_wear,
        mask_cavity,
        mask_chart_id,
    })
}

/// Render a flat 2x2 repeat sheet of one tile (`base_color` on the left, `normal` on the right)
/// for inspection pictures.
pub fn render_tile_repeat_sheet(tile: &TiledMaterial, panel_px: u32) -> crate::render::RenderedImage {
    let p = panel_px.max(128) as usize;
    let w = p * 2 + 12;
    let h = p;
    let mut rgb = vec![34_u8; w * h * 3];
    let sw = tile.px_w as usize;
    let sh = tile.px_h as usize;
    for y in 0..p {
        let sy = ((y * 2 * sh) / p) % sh;
        for x in 0..p {
            let sx = ((x * 2 * sw) / p) % sw;
            let src = (sy * sw + sx) * 3;
            let dl = (y * w + x) * 3;
            rgb[dl..dl + 3].copy_from_slice(&tile.base_color_rgb[src..src + 3]);
            let dr = (y * w + p + 12 + x) * 3;
            rgb[dr..dr + 3].copy_from_slice(&tile.normal_rgb[src..src + 3]);
        }
    }
    crate::render::RenderedImage {
        width: w as u32,
        height: h as u32,
        rgb,
    }
}

/// Populate `report["tiled"]`, per-part tile density, and run tiled-mode checks:
/// - `texel_density` measures the repeating tiles (never the low-res overlay).
/// - `tile_repeats` warns when the same tile visibly lines up across a large unbroken face.
pub fn apply_tiled_checks(
    check: &mut CheckOutput,
    scene: &SceneMesh,
    tiled: &TiledTextureSet,
    _quality: BakeQuality,
) {
    check.tiled = Some(tiled.to_report());
    check.texture_bytes = tiled.total_bytes();

    for (part, m) in check.parts.iter_mut().zip(tiled.part_metrics.iter()) {
        if m.texel_density_ppm.is_finite() && m.texel_density_ppm > 0.0 {
            part.px_per_m = Some((m.texel_density_ppm * 10.0).round() / 10.0);
        }
        part.uv_charts = Some(m.charts);
        part.uv_stretch = Some(round4(m.max_stretch));
    }

    // 1. `texel_density` check measured on the repeating tiles (not the overlay).
    let target = tiled.target_ppm;
    let mean_ppm = tiled.mean_texel_density_ppm();
    let explicit_target = scene.large.texel_density.is_some();
    if explicit_target && mean_ppm < target * 0.85 {
        let mut issue = ReportIssue::new(
            "texel_density",
            format!(
                "Tiled materials average {:.1} px/m, below the requested texel_density={:.0} px/m (tile textures are capped at {} px/side). Lower tile size or scale, or reduce texel_density=.",
                mean_ppm, target, MAX_TEXTURE_SIZE
            ),
        );
        issue.texel_density_ppm = Some((mean_ppm * 100.0).round() / 100.0);
        issue.issue_class = Some("fixable".to_string());
        check.warnings.push(issue);
    } else {
        // Per-part check for any substantial part whose tile density collapsed below 75% of target.
        for m in &tiled.part_metrics {
            if m.world_area_m2 > 0.05
                && m.texel_density_ppm.is_finite()
                && m.texel_density_ppm > 0.0
                && m.texel_density_ppm < target * 0.75
            {
                let mut issue = ReportIssue::new(
                    "texel_density",
                    format!(
                        "Part '{}' has tile texel density {:.1} px/m, below target {:.0} px/m (capped at {} px/side).",
                        m.part_name, m.texel_density_ppm, target, MAX_TEXTURE_SIZE
                    ),
                );
                issue.part = Some(m.part_name.clone());
                issue.texel_density_ppm = Some((m.texel_density_ppm * 100.0).round() / 100.0);
                issue.issue_class = Some("advice".to_string());
                check.warnings.push(issue);
            }
        }
    }

    // 2. `tile_repeats`: warn when the same tile visibly lines up across a large unbroken face.
    for (mi, pm) in scene.meshes.iter().enumerate() {
        // Multi-piece groups with seeded per-piece UV offsets already break up repetition.
        if tiled.piece_uv_offsets.get(mi).and_then(|o| *o).is_some() {
            continue;
        }
        let Some(tri_tids) = tiled.tri_tile_idx.get(mi) else {
            continue;
        };
        let Some(tri_uvs) = tiled.tile_uvs.get(mi) else {
            continue;
        };
        if tri_tids.is_empty() {
            continue;
        }

        // Track UV bounds per tile on this part.
        let mut tile_bounds: HashMap<usize, (f64, f64, f64, f64)> = HashMap::new();
        for (ti, &tid) in tri_tids.iter().enumerate() {
            let b = tile_bounds.entry(tid).or_insert((
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            ));
            for c in &tri_uvs[ti] {
                b.0 = b.0.min(c[0]);
                b.1 = b.1.max(c[0]);
                b.2 = b.2.min(c[1]);
                b.3 = b.3.max(c[1]);
            }
        }

        for (tid, (u0, u1, v0, v1)) in tile_bounds {
            let Some(tile) = tiled.tiles.get(tid) else {
                continue;
            };
            let u_rep = (u1 - u0).abs();
            let v_rep = (v1 - v0).abs();
            let u_m = u_rep * tile.tile_w_m;
            let v_m = v_rep * tile.tile_h_m;
            if u_m.max(v_m) < 3.0 {
                continue;
            }
            let max_rep = u_rep.max(v_rep);
            let min_tile_m = tile.tile_w_m.min(tile.tile_h_m);

            let repeats_visibly = if tile.is_image {
                // Plain (unblended) image tile repeating 3+ times across a large face.
                tile.stochastic_macro == (1, 1)
                    && tile.image_tile_mode != Some(ImageTileMode::Auto)
                    && max_rep >= 3.0
            } else {
                // Small procedural tile repeating many times across a large unbroken face.
                (min_tile_m < 0.75 && max_rep >= 8.0) || max_rep >= 12.0
            };

            if repeats_visibly {
                let mut issue = ReportIssue::new(
                    "tile_repeats",
                    format!(
                        "Tile '{}' ({:.2} x {:.2} m) repeats {:.1}x across part '{}' ({:.1} x {:.1} m) and may visibly line up. Use tile=\"auto\" on tiled images, a larger tile size/scale, or break big faces into mw.boards/mw.blocks.",
                        tile.name, tile.tile_w_m, tile.tile_h_m, max_rep, pm.name, u_m, v_m
                    ),
                );
                issue.part = Some(pm.name.clone());
                issue.issue_class = Some("advice".to_string());
                check.warnings.push(issue);
                break;
            }
        }
    }
}
