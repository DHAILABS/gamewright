use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::checks::FarMetrics;
use crate::decal::SimpleColorAtlas;
use crate::glow::{apply_bloom_hdr, toon_hdr_to_srgb_u8};
use crate::material::{BaseMaterial, MaterialSpec};
use crate::math::{round4, Color, Vec3};
use crate::outline::{build_outline_scene, total_outline_triangles, OutlineMesh};
use crate::pbr::{draw_label_rgb, PbrCameraKind, ShadowMap, KEY_LIGHT_DIR};
use crate::render::{
    compose_lineup_strip, render_far_column_tiles, render_parts_tile, BesideConfig, LineupView,
    RenderMode, RenderedImage, SceneFrame, SheetRenderOutput, SoftwareRenderer, TileKind,
};
use crate::scene::{PartMesh, SceneMesh};
use crate::tiling::build_tiled_scene;
use crate::transparent::{part_is_cutout, part_is_transparent, scene_has_cutout, scene_has_transparent};

/// Version of the `extras.meshwright.toon` glTF material contract.
pub const TOON_CONTRACT_VERSION: u32 = 1;

/// Default number of cel-shading bands in `style="toon"`.
pub const DEFAULT_TOON_BANDS: u8 = 3;
/// Default shadow tint colour (`#3a4a6a`, cool blue-slate).
pub const DEFAULT_TOON_SHADOW_HEX: &str = "#3a4a6a";
/// Default shadow tint blend factor `[0.0, 1.0]`.
pub const DEFAULT_TOON_SHADOW_AMOUNT: f64 = 0.35;
/// Default silhouette rim light strength `[0.0, 1.0]`.
pub const DEFAULT_TOON_RIM: f64 = 0.30;
/// Default inverted-hull outline thickness in metres (`12 mm`, reference for ~1 m assets).
pub const DEFAULT_TOON_OUTLINE_M: f64 = 0.012;
/// Default scale-proportional outline thickness as a fraction of the scene's bounding radius
/// (`~3.2 px` at 512 px / `~4.8 px` at 768 px; matches `~12 mm` on a 1 m cube and scales
/// cleanly down to `~1.7 mm` on a 0.22 m tea tin or up on multi-metre structures).
pub const DEFAULT_TOON_OUTLINE_RATIO: f64 = 0.014;
/// Default outline ink colour (`#1d1b22`).
pub const DEFAULT_TOON_OUTLINE_COLOR_HEX: &str = "#1d1b22";

/// Default smooth crease angle (degrees) applied to curved parts in `style="toon"` (matches Slice 5b).
pub const TOON_DEFAULT_CURVED_CREASE_DEG: f64 = 40.0;

const TOON_MAX_THREADS: usize = 6;
const TOON_BLOOM_INTENSITY: f32 = 0.85;
const OUTLINE_ID_OFFSET: i32 = 1_000_000;

thread_local! {
    static IN_TOON_SHEET_POOL: Cell<bool> = const { Cell::new(false) };
}

/// Detail size tag attached to a `Part` or `Group` via `shape.detail("fine" | "mid" | "main")`.
///
/// The `toon` style profile omits `Fine` parts (rivets, nails, seams) so outlines do not become
/// ink noise, and records omitted parts in `report.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DetailTag {
    #[default]
    Main,
    Mid,
    Fine,
}

impl DetailTag {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "main" => Ok(Self::Main),
            "mid" => Ok(Self::Mid),
            "fine" => Ok(Self::Fine),
            _ => Err(format!(
                "detail: unknown detail tag {raw:?}; valid tags are 'fine', 'mid', 'main'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Mid => "mid",
            Self::Fine => "fine",
        }
    }
}

/// Configuration for `style="toon"` created by `mw.toon(...)`.
#[derive(Debug, Clone, PartialEq)]
pub struct ToonConfig {
    /// Number of discrete cel bands: `2` or `3` (default `3`).
    pub bands: u8,
    /// Cool/tinted colour that shadowed bands shift toward (default `#3a4a6a`).
    pub shadow: Color,
    /// Strength of shadow tinting in `[0.0, 1.0]` (default `0.35`).
    pub shadow_amount: f64,
    /// Silhouette rim light intensity in `[0.0, 1.0]` (default `0.30`).
    pub rim: f64,
    /// Default inverted-hull outline thickness in metres (`>= 0.0`, default `0.012`).
    pub outline: f64,
    /// When `false` (default when `outline=` is omitted), the outline thickness scales
    /// automatically with the scene's bounding radius (`DEFAULT_TOON_OUTLINE_RATIO * radius`)
    /// so toon outlines keep the same visual weight at any asset size. When `true` (caller
    /// passed an explicit `outline=` in metres), `outline` is used verbatim.
    pub outline_explicit: bool,
    /// Unlit outline ink colour (default `#1d1b22`).
    pub outline_color: Color,
}

impl Default for ToonConfig {
    fn default() -> Self {
        Self {
            bands: DEFAULT_TOON_BANDS,
            shadow: Color::parse(DEFAULT_TOON_SHADOW_HEX).expect("valid default shadow hex"),
            shadow_amount: DEFAULT_TOON_SHADOW_AMOUNT,
            rim: DEFAULT_TOON_RIM,
            outline: DEFAULT_TOON_OUTLINE_M,
            outline_explicit: false,
            outline_color: Color::parse(DEFAULT_TOON_OUTLINE_COLOR_HEX)
                .expect("valid default outline hex"),
        }
    }
}

impl ToonConfig {
    pub fn new(
        bands: u8,
        shadow: Color,
        shadow_amount: f64,
        rim: f64,
        outline: f64,
        outline_color: Color,
    ) -> Result<Self, String> {
        if bands != 2 && bands != 3 {
            return Err(format!(
                "bands: invalid value {bands}; toon cel ramp supports 2 or 3 bands"
            ));
        }
        if !shadow_amount.is_finite() || !(0.0..=1.0).contains(&shadow_amount) {
            return Err(format!(
                "shadow_amount: invalid value {shadow_amount}; must be in [0.0, 1.0]"
            ));
        }
        if !rim.is_finite() || !(0.0..=1.0).contains(&rim) {
            return Err(format!(
                "rim: invalid value {rim}; must be in [0.0, 1.0]"
            ));
        }
        if !outline.is_finite() || outline < 0.0 {
            return Err(format!(
                "outline: invalid value {outline}; must be a finite number >= 0"
            ));
        }
        Ok(Self {
            bands,
            shadow,
            shadow_amount,
            rim,
            outline,
            outline_explicit: true,
            outline_color,
        })
    }

    pub fn with_outline_explicit(mut self, explicit: bool) -> Self {
        self.outline_explicit = explicit;
        self
    }

    /// Resolve the actual world-space outline thickness in metres for `scene`.
    /// Explicit widths are honoured verbatim; default (auto) outlines scale proportionally
    /// to the scene's bounding sphere radius so small and large assets share identical ink weight.
    pub fn effective_outline_m(&self, scene: &SceneMesh) -> f64 {
        if self.outline <= 0.0 {
            return 0.0;
        }
        if self.outline_explicit {
            return self.outline;
        }
        let target = scene.bounds.center();
        let mut radius_sq = 0.0_f64;
        for mesh in &scene.meshes {
            for tri in &mesh.triangles {
                for v in &tri.v {
                    let d = v.sub(target).length_sq();
                    if d > radius_sq {
                        radius_sq = d;
                    }
                }
            }
        }
        let r = radius_sq.sqrt();
        let radius = if r.is_finite() && r > 1e-4 {
            r
        } else {
            let (sx, sy, sz) = scene.bounds.size();
            let ext = (sx * sx + sy * sy + sz * sz).sqrt() * 0.5;
            if ext.is_finite() && ext > 1e-4 {
                ext
            } else {
                0.866
            }
        };
        (radius * DEFAULT_TOON_OUTLINE_RATIO).max(1e-5)
    }

    /// Return a copy whose `outline` is locked to `self.effective_outline_m(scene)` so moved
    /// poses, far forms, and `report.json` share the exact same world-space outline thickness.
    pub fn resolved_for_scene(&self, scene: &SceneMesh) -> Self {
        let mut out = self.clone();
        out.outline = self.effective_outline_m(scene);
        out.outline_explicit = true;
        out
    }
}

/// Summary of a part omitted by a style profile (e.g., `fine` parts omitted in `toon`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OmittedPartReport {
    pub name: String,
    pub path: String,
    pub detail: String,
    pub style: String,
}

/// Toon style metadata emitted in `report.json` when `style="toon"`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToonReport {
    pub contract_version: u32,
    pub bands: u8,
    pub shadow_color: String,
    pub shadow_amount: f64,
    pub rim: f64,
    pub outline_m: f64,
    pub outline_color: String,
    pub outline_triangles: usize,
    pub inner_lines: bool,
    /// Slice 11b: the triangles that contact lines at joints would have taken when they were left
    /// out to keep the asset within its budget (absent when they were drawn or there were none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact_lines_left_out: Option<usize>,
}

impl ToonReport {
    pub fn from_config(config: &ToonConfig, outline_triangles: usize) -> Self {
        Self {
            contract_version: TOON_CONTRACT_VERSION,
            bands: config.bands,
            shadow_color: config.shadow.hex.clone(),
            shadow_amount: round4(config.shadow_amount),
            rim: round4(config.rim),
            outline_m: round4(config.outline),
            outline_color: config.outline_color.hex.clone(),
            outline_triangles,
            inner_lines: false,
            contact_lines_left_out: None,
        }
    }
}

/// Diagnostic measurements collected from toon views for `hidden_parts`, `glow_unlit`,
/// `toon_banding`, and `outline_gap`.
#[derive(Debug, Clone)]
pub struct ToonViewDiagnostics {
    pub visible: Vec<bool>,
    /// Visible surface pixel counts per part per cel band `[band0, band1, band2]`.
    pub band_pixels: Vec<[usize; 3]>,
    /// Per part: count of outlined surface silhouette pixels directly 8-adjacent to background.
    pub outline_gap_pixels: Vec<usize>,
    /// Per part: total outlined surface silhouette pixels (8-adjacent to background or own outline).
    pub outline_silhouette_pixels: Vec<usize>,
}

impl ToonViewDiagnostics {
    pub fn new(n_parts: usize) -> Self {
        Self {
            visible: vec![false; n_parts],
            band_pixels: vec![[0; 3]; n_parts],
            outline_gap_pixels: vec![0; n_parts],
            outline_silhouette_pixels: vec![0; n_parts],
        }
    }

    pub fn merge(&mut self, other: &Self) {
        let n = self.visible.len().min(other.visible.len());
        for i in 0..n {
            self.visible[i] |= other.visible[i];
            for b in 0..3 {
                self.band_pixels[i][b] += other.band_pixels[i][b];
            }
            self.outline_gap_pixels[i] += other.outline_gap_pixels[i];
            self.outline_silhouette_pixels[i] += other.outline_silhouette_pixels[i];
        }
    }
}

/// Output of `render_toon_mode`, extending `SheetRenderOutput` with toon diagnostics.
pub struct ToonRenderOutput {
    pub render: SheetRenderOutput,
    pub diagnostics: Option<ToonViewDiagnostics>,
}

/// Determine whether a triangle on `pm` should receive hard metallic toon specular highlights.
#[inline]
pub fn part_triangle_is_metal(pm: &PartMesh, tri_idx: usize) -> bool {
    if let Some(&(cw, _)) = pm.tri_cover_blend.get(tri_idx) {
        if (cw[0] + cw[1] + cw[2]) > 1.5 {
            return false;
        }
    }
    if let Some(mat) = pm.triangle_material(tri_idx) {
        if !mat.base.is_metallic() {
            return false;
        }
        use crate::material::CoatingKind;
        match mat.coating {
            Some(CoatingKind::Blacking) => {
                // Stove-black / gun-bluing is a thin satin dark film that wears back to bright
                // metal at higher wear; at low wear it reads as dark charcoal cel bands.
                return mat.wear >= 0.35;
            }
            Some(CoatingKind::Varnish | CoatingKind::Lacquer) => return true,
            Some(coat) if !coat.is_crevice_deposit() && mat.wear < 0.65 => return false,
            None if mat.auto_blacking_color().is_some() => return mat.wear >= 0.35,
            _ => {}
        }
        true
    } else {
        false
    }
}

/// Resolve the representative flat linear RGB base colour for a triangle in `style="toon"`.
#[inline]
pub fn part_triangle_toon_base_linear(pm: &PartMesh, tri_idx: usize) -> [f32; 3] {
    if let Some(mat) = pm.triangle_material(tri_idx) {
        if let Some(ref p) = mat.principled {
            let film = mat.coating.is_some_and(|c| !c.is_crevice_deposit());
            if !film {
                return crate::principled::toon_base_linear(p, mat.tint.as_ref());
            }
        }
        let mut lin = mat.preview_color().to_linear_rgb();
        let has_opaque_film = mat
            .coating
            .is_some_and(|c| !c.is_crevice_deposit() && !matches!(c, crate::material::CoatingKind::Varnish | crate::material::CoatingKind::Lacquer));
        // Brick walls (`mortar=True`) carry a subtle 10% warm-mortar average into their flat cel
        // colour, whereas individual 3D-modelled bricks (`mortar=False`) keep pure fired clay.
        if mat.base == BaseMaterial::Brick && mat.mortar && !has_opaque_film {
            const MORTAR_LIN: [f32; 3] = [0.625, 0.552, 0.434];
            const W: f32 = 0.10;
            for c in 0..3 {
                lin[c] = (lin[c] * (1.0 - W) + MORTAR_LIN[c] * W).clamp(0.0, 1.0);
            }
        }
        return lin;
    }
    let tri = &pm.triangles[tri_idx];
    pm.colors[tri.color_idx].to_linear_rgb()
}

/// Resolve optional per-vertex linear RGB colours for `style="toon"`, incorporating soft cover
/// blends over both layered materials and flat/gradient parts as well as feathered cover shells
/// and localized `mw.near` deposit bands.
#[inline]
pub fn part_triangle_toon_vertex_colors(pm: &PartMesh, tri_idx: usize) -> Option<[[f32; 3]; 3]> {
    let tri = &pm.triangles[tri_idx];
    if let Some(&(cw, cc)) = pm.tri_cover_blend.get(tri_idx) {
        if cw[0] > 1e-6 || cw[1] > 1e-6 || cw[2] > 1e-6 {
            if pm.triangle_material(tri_idx).is_some() {
                let base_flat = part_triangle_toon_base_linear(pm, tri_idx);
                let base_v = tri.vertex_colors.unwrap_or([base_flat, base_flat, base_flat]);
                let mut out = [[0.0_f32; 3]; 3];
                for k in 0..3 {
                    let w = cw[k].clamp(0.0, 1.0);
                    out[k] = [
                        base_v[k][0] + (cc[k][0] - base_v[k][0]) * w,
                        base_v[k][1] + (cc[k][1] - base_v[k][1]) * w,
                        base_v[k][2] + (cc[k][2] - base_v[k][2]) * w,
                    ];
                }
                return Some(out);
            }
            if tri.vertex_colors.is_some() {
                return tri.vertex_colors;
            }
        }
    }
    // Slice 32: sheen and thin film read in toon as hard per-corner bands by the corner's normal.
    if tri.vertex_colors.is_none() {
        if let Some(p) = pm.triangle_material(tri_idx).and_then(|m| m.principled.as_ref()) {
            if p.iridescence > 1e-3 || p.sheen > 1e-3 {
                let base = part_triangle_toon_base_linear(pm, tri_idx);
                let mut out = [[0.0_f32; 3]; 3];
                for (k, o) in out.iter_mut().enumerate() {
                    let n = if pm.is_smooth { tri.v_normals[k] } else { tri.normal };
                    *o = crate::principled::toon_corner_linear(p, base, [n.x, n.y, n.z]);
                }
                return Some(out);
            }
        }
    }
    tri.vertex_colors
}

/// Resolve the linear HDR emissive radiance for a triangle, if glowing.
#[inline]
pub fn part_triangle_glow(pm: &PartMesh, tri_idx: usize) -> Option<&crate::glow::GlowSpec> {
    if pm.glow.is_some() {
        return pm.glow.as_ref();
    }
    pm.triangle_material(tri_idx)
        .and_then(|m| m.glow.as_ref())
}

/// Compute flat-tinted toon alpha for transparent optical bases (`glass`, `frosted_glass`, `liquid`).
#[inline]
pub fn toon_transparent_alpha(mat: &MaterialSpec, ndotv: f32) -> f32 {
    let clarity = mat.effective_clarity() as f32;
    let fresnel = (1.0 - ndotv.clamp(0.0, 1.0)).powi(3);
    match mat.base {
        BaseMaterial::Glass => ((1.0 - clarity * 0.80) + 0.32 * fresnel).clamp(0.14, 0.78),
        BaseMaterial::FrostedGlass => ((1.0 - clarity * 0.62) + 0.28 * fresnel).clamp(0.28, 0.86),
        BaseMaterial::Liquid => ((1.0 - clarity * 0.45) + 0.22 * fresnel).clamp(0.42, 0.92),
        _ => 1.0,
    }
}

/// Compute world-scale UV bounding box `(u_min, u_max, v_min, v_max)` for a part mesh
/// (used to evaluate non-tiled custom cut-out polygons identically to `bake.rs`).
pub fn part_uv_bounds(pm: &PartMesh) -> (f64, f64, f64, f64) {
    let mut u_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut v_min = f64::INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    for tri in &pm.triangles {
        for uv in &tri.uv {
            u_min = u_min.min(uv[0]);
            u_max = u_max.max(uv[0]);
            v_min = v_min.min(uv[1]);
            v_max = v_max.max(uv[1]);
        }
    }
    if !u_min.is_finite() {
        (0.0, 1.0, 0.0, 1.0)
    } else {
        (
            u_min,
            if (u_max - u_min) > 1e-6 { u_max } else { u_min + 1.0 },
            v_min,
            if (v_max - v_min) > 1e-6 { v_max } else { v_min + 1.0 },
        )
    }
}

/// True if a triangle on `pm` has a transparent optical base (`glass`, `frosted_glass`, `liquid`).
#[inline]
pub fn part_triangle_is_transparent(pm: &PartMesh, tri_idx: usize) -> bool {
    pm.triangle_material(tri_idx)
        .is_some_and(|m| m.is_transparent())
}

/// True if any triangle in `pm` has emissive glow.
pub fn part_has_glow(pm: &PartMesh) -> bool {
    if pm.glow.is_some() {
        return true;
    }
    pm.materials.iter().any(|m| m.glow.is_some())
}

/// Shade a single toon surface pixel, returning `(linear_hdr_rgb, discrete_band_index)`.
///
/// - Key light direction matches `KEY_LIGHT_DIR` (`[0.480, 0.720, 0.501]`).
/// - 2-band or 3-band cel ramp with cool shadow tinting toward `config.shadow` by
///   `config.shadow_amount`.
/// - Crisp silhouette rim light controlled by `config.rim`.
/// - Tight hard specular dot for metallic bases (`is_metal == true`).
/// - Optional emissive `glow_hdr` added in linear space (values > 1.0 feed bloom).
#[inline]
pub fn shade_toon_pixel(
    base_lin: [f32; 3],
    n: [f32; 3],
    v: [f32; 3],
    is_metal: bool,
    glow_hdr: Option<[f32; 3]>,
    shadow_vis: f32,
    config: &ToonConfig,
) -> ([f32; 3], u8) {
    let l = normalize3(KEY_LIGHT_DIR);
    let ndotl_raw = dot3(n, l);
    let ndotl = ndotl_raw.max(0.0);
    let lit = ndotl * (0.20 + 0.80 * shadow_vis);

    let shadow_lin = config.shadow.to_linear_rgb();
    let s_amt = config.shadow_amount as f32;
    let base_luma = (0.2126 * base_lin[0] + 0.7152 * base_lin[1] + 0.0722 * base_lin[2]).clamp(0.0, 1.0);

    // Shadow band: darkened base tinted toward `config.shadow` scaled by base lightness
    let shadow_scale = 0.35 + 0.65 * base_luma;
    let mut shadow_col = [0.0_f32; 3];
    for c in 0..3 {
        let dark_base = base_lin[c] * 0.46;
        let tinted = shadow_lin[c] * shadow_scale;
        shadow_col[c] = dark_base + (tinted - dark_base) * s_amt;
    }

    // Lit highlight band: clean base with gentle warm studio key lift
    let lit_col = [
        (base_lin[0] * 1.05).min(1.0),
        (base_lin[1] * 1.03).min(1.0),
        (base_lin[2] * 1.00).min(1.0),
    ];

    let (mut col, band_id) = if config.bands <= 2 {
        // 2-band cel ramp (slice 11b: a narrow ramp, so the band edge stays hard where the
        // light changes slowly across a gently curved or smooth-shaded surface)
        let t = smoothstep_f32(0.272, 0.288, lit);
        let band = if lit >= 0.28 { 1_u8 } else { 0_u8 };
        let c = [
            shadow_col[0] + (lit_col[0] - shadow_col[0]) * t,
            shadow_col[1] + (lit_col[1] - shadow_col[1]) * t,
            shadow_col[2] + (lit_col[2] - shadow_col[2]) * t,
        ];
        (c, band)
    } else {
        // 3-band cel ramp: shadow (< 0.16), midtone ([0.16, 0.56)), lit (>= 0.56)
        let mid_col = [
            shadow_col[0] + (lit_col[0] - shadow_col[0]) * 0.56,
            shadow_col[1] + (lit_col[1] - shadow_col[1]) * 0.56,
            shadow_col[2] + (lit_col[2] - shadow_col[2]) * 0.56,
        ];
        let t1 = smoothstep_f32(0.152, 0.168, lit);
        let t2 = smoothstep_f32(0.552, 0.568, lit);
        let band = if lit >= 0.56 {
            2_u8
        } else if lit >= 0.16 {
            1_u8
        } else {
            0_u8
        };
        let mut c = [0.0_f32; 3];
        for ch in 0..3 {
            let low_mid = shadow_col[ch] + (mid_col[ch] - shadow_col[ch]) * t1;
            c[ch] = low_mid + (lit_col[ch] - low_mid) * t2;
        }
        (c, band)
    };

    // Silhouette rim light (crisp cartoon Fresnel highlight)
    let rim_strength = config.rim as f32;
    if rim_strength > 1e-4 {
        let ndotv = dot3(n, v).clamp(0.0, 1.0);
        let rim_raw = (1.0 - ndotv).powf(2.4);
        let rim_step = smoothstep_f32(0.46, 0.50, rim_raw);
        let hemi = 0.40 + 0.60 * (0.5 + 0.5 * ndotl_raw.clamp(-1.0, 1.0));
        let r_amt = rim_strength * rim_step * hemi * 0.72;
        col[0] = (col[0] + 0.94 * r_amt).min(1.0);
        col[1] = (col[1] + 0.96 * r_amt).min(1.0);
        col[2] = (col[2] + 1.00 * r_amt).min(1.0);
    }

    // Small hard specular spot for metallic bases
    if is_metal && ndotl > 0.0 {
        let h = normalize3([v[0] + l[0], v[1] + l[1], v[2] + l[2]]);
        let ndoth = dot3(n, h).max(0.0);
        let spec = smoothstep_f32(0.955, 0.972, ndoth) * shadow_vis * 0.75;
        if spec > 1e-4 {
            let sr = 0.65 * 0.96 + 0.35 * (base_lin[0] * 1.35).min(1.0);
            let sg = 0.65 * 0.97 + 0.35 * (base_lin[1] * 1.35).min(1.0);
            let sb = 0.65 * 1.00 + 0.35 * (base_lin[2] * 1.35).min(1.0);
            col[0] = (col[0] + sr * spec).min(1.0);
            col[1] = (col[1] + sg * spec).min(1.0);
            col[2] = (col[2] + sb * spec).min(1.0);
        }
    }

    // Emissive glow radiance (may exceed 1.0 and feed bloom)
    if let Some(g) = glow_hdr {
        col[0] += g[0];
        col[1] += g[1];
        col[2] += g[2];
    }

    (col, band_id)
}

// ---------------------------------------------------------------------------
// Toon view rasterizer
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct ToonCam {
    eye: Vec3,
    forward: Vec3,
    right: Vec3,
    up: Vec3,
    is_ortho: bool,
    tan_half_fov_x: f64,
    tan_half_fov_y: f64,
    near: f64,
    half_w: f64,
    half_h: f64,
}

impl ToonCam {
    fn from_kind(frame: SceneFrame, kind: PbrCameraKind, aspect: f64) -> Self {
        match kind {
            PbrCameraKind::Perspective {
                azimuth_deg,
                elevation_deg,
            } => {
                let dist = frame.distance;
                let (azimuth_deg, elevation_deg, near) = crate::focus_view::perspective_angles(
                    azimuth_deg,
                    elevation_deg,
                    (dist * 0.01).clamp(1e-4, 0.1),
                );
                let az = azimuth_deg.to_radians();
                let el = elevation_deg.to_radians();
                let offset_dir = Vec3::new(el.cos() * az.sin(), el.sin(), el.cos() * az.cos());
                let eye = frame.target.add(offset_dir.scale(dist));
                let forward = frame.target.sub(eye).normalize();
                let right = forward.cross(Vec3::new(0.0, 1.0, 0.0)).normalize();
                let up = right.cross(forward).normalize();
                Self {
                    eye,
                    forward,
                    right,
                    up,
                    is_ortho: false,
                    tan_half_fov_x: frame.tan_half_fov * aspect,
                    tan_half_fov_y: frame.tan_half_fov,
                    near,
                    half_w: 0.0,
                    half_h: 0.0,
                }
            }
            PbrCameraKind::OrthoFront => {
                let forward = Vec3::new(0.0, 0.0, -1.0);
                let right = Vec3::new(1.0, 0.0, 0.0);
                let up = Vec3::new(0.0, 1.0, 0.0);
                let eye = frame.target.sub(forward.scale(frame.distance));
                Self {
                    eye,
                    forward,
                    right,
                    up,
                    is_ortho: true,
                    tan_half_fov_x: 0.0,
                    tan_half_fov_y: 0.0,
                    near: 0.0,
                    half_w: frame.ortho_half_extent * aspect,
                    half_h: frame.ortho_half_extent,
                }
            }
            PbrCameraKind::OrthoLeft => {
                let forward = Vec3::new(-1.0, 0.0, 0.0);
                let right = Vec3::new(0.0, 0.0, -1.0);
                let up = Vec3::new(0.0, 1.0, 0.0);
                let eye = frame.target.sub(forward.scale(frame.distance));
                Self {
                    eye,
                    forward,
                    right,
                    up,
                    is_ortho: true,
                    tan_half_fov_x: 0.0,
                    tan_half_fov_y: 0.0,
                    near: 0.0,
                    half_w: frame.ortho_half_extent * aspect,
                    half_h: frame.ortho_half_extent,
                }
            }
            PbrCameraKind::OrthoTop => {
                let forward = Vec3::new(0.0, -1.0, 0.0);
                let right = Vec3::new(1.0, 0.0, 0.0);
                let up = Vec3::new(0.0, 0.0, -1.0);
                let eye = frame.target.sub(forward.scale(frame.distance));
                Self {
                    eye,
                    forward,
                    right,
                    up,
                    is_ortho: true,
                    tan_half_fov_x: 0.0,
                    tan_half_fov_y: 0.0,
                    near: 0.0,
                    half_w: frame.ortho_half_extent * aspect,
                    half_h: frame.ortho_half_extent,
                }
            }
        }
    }

    #[inline]
    fn project(&self, world: Vec3, width: f64, height: f64) -> Option<(f64, f64, f64, f64)> {
        let rel = world.sub(self.eye);
        let cz = rel.dot(self.forward);
        if !self.is_ortho && cz <= self.near {
            return None;
        }
        let cx = rel.dot(self.right);
        let cy = rel.dot(self.up);
        let (ndc_x, ndc_y, inv_w) = if self.is_ortho {
            (cx / self.half_w, cy / self.half_h, 1.0)
        } else {
            (
                cx / (cz * self.tan_half_fov_x),
                cy / (cz * self.tan_half_fov_y),
                1.0 / cz,
            )
        };
        let sx = (ndc_x * 0.5 + 0.5) * width;
        let sy = (0.5 - ndc_y * 0.5) * height;
        Some((sx, sy, cz, inv_w))
    }

    #[inline]
    fn pixel_ray(&self, px: f64, py: f64, width: f64, height: f64) -> (Vec3, Vec3) {
        let ndc_x = (px / width) * 2.0 - 1.0;
        let ndc_y = 1.0 - (py / height) * 2.0;
        if self.is_ortho {
            let orig = self
                .eye
                .add(self.right.scale(ndc_x * self.half_w))
                .add(self.up.scale(ndc_y * self.half_h));
            (orig, self.forward)
        } else {
            let dir = self
                .forward
                .add(self.right.scale(ndc_x * self.tan_half_fov_x))
                .add(self.up.scale(ndc_y * self.tan_half_fov_y))
                .normalize();
            (self.eye, dir)
        }
    }
}

/// Render a cel-shaded toon view of `scene` with real-geometry inverted-hull outlines and bloom.
#[allow(clippy::too_many_arguments)]
pub fn render_toon_view(
    scene: &SceneMesh,
    config: &ToonConfig,
    frame: SceneFrame,
    cam_kind: PbrCameraKind,
    width: u32,
    height: u32,
    supersample: u32,
    cut_y: Option<f64>,
    x_shifts: &[f64],
    show_grid: bool,
    collect_diag: bool,
) -> (RenderedImage, Option<ToonViewDiagnostics>) {
    let outlines = build_outline_scene(scene, config);
    render_toon_view_with_outlines(
        scene,
        &outlines,
        config,
        frame,
        cam_kind,
        width,
        height,
        supersample,
        cut_y,
        x_shifts,
        show_grid,
        collect_diag,
    )
}

/// Render a cel-shaded toon view using pre-built `OutlineMesh`es (also allows tests to inject
/// custom or intentionally broken outline hulls to test `outline_gap`).
#[allow(clippy::too_many_arguments)]
pub fn render_toon_view_with_outlines(
    scene: &SceneMesh,
    outlines: &[OutlineMesh],
    config: &ToonConfig,
    frame: SceneFrame,
    cam_kind: PbrCameraKind,
    width: u32,
    height: u32,
    supersample: u32,
    cut_y: Option<f64>,
    x_shifts: &[f64],
    show_grid: bool,
    collect_diag: bool,
) -> (RenderedImage, Option<ToonViewDiagnostics>) {
    render_toon_view_with_outlines_and_atlas(
        scene,
        outlines,
        config,
        frame,
        cam_kind,
        width,
        height,
        supersample,
        cut_y,
        x_shifts,
        show_grid,
        collect_diag,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
/// Compute heavily smoothed vertex normals for `BaseMaterial::Skin` triangles on smooth meshes
/// (Slice 61 stage 2d / REVIEW-0636-2b5 item 2) so toon cel-shading follows the broad form of
/// each limb and the torso with one clean shadow shape instead of wandering over small dents.
/// Returns `None` immediately for any non-skin or flat-shaded mesh (zero effect outside skin).
fn compute_skin_toon_normals(pm: &PartMesh) -> Option<Vec<[Vec3; 3]>> {
    if !pm.is_smooth || pm.triangles.is_empty() {
        return None;
    }
    let has_skin = (0..pm.triangles.len())
        .any(|ti| pm.triangle_material(ti).is_some_and(|m| m.base == BaseMaterial::Skin));
    if !has_skin {
        return None;
    }
    // Weld coincident vertices (1e-5 m quantization) across UV seams so smoothing flows cleanly.
    let mut pos_to_id: HashMap<(i64, i64, i64), usize> =
        HashMap::with_capacity(pm.triangles.len());
    let mut tri_vids: Vec<[usize; 3]> = Vec::with_capacity(pm.triangles.len());
    let mut norms: Vec<Vec3> = Vec::new();
    let mut adj: Vec<Vec<usize>> = Vec::new();

    for tri in &pm.triangles {
        let mut ids = [0usize; 3];
        for c in 0..3 {
            let p = tri.v[c];
            let key = (
                (p.x * 1e5).round() as i64,
                (p.y * 1e5).round() as i64,
                (p.z * 1e5).round() as i64,
            );
            let id = *pos_to_id.entry(key).or_insert_with(|| {
                let nid = norms.len();
                norms.push(Vec3::ZERO);
                adj.push(Vec::new());
                nid
            });
            ids[c] = id;
            norms[id] = norms[id].add(tri.v_normals[c]);
        }
        tri_vids.push(ids);
        for k in 0..3 {
            let a = ids[k];
            let b = ids[(k + 1) % 3];
            if a != b {
                if !adj[a].contains(&b) {
                    adj[a].push(b);
                }
                if !adj[b].contains(&a) {
                    adj[b].push(a);
                }
            }
        }
    }
    for n in &mut norms {
        let l = n.length();
        if l > 1e-12 {
            *n = n.scale(1.0 / l);
        }
    }
    // 48 passes of neighbor normal smoothing erase small anatomical dents & ripples while keeping
    // the clean cylindrical/ellipsoidal lighting of torso, head, arms, and legs.
    let mut scratch = vec![Vec3::ZERO; norms.len()];
    for _ in 0..48 {
        for (i, nbs) in adj.iter().enumerate() {
            if nbs.is_empty() {
                scratch[i] = norms[i];
                continue;
            }
            let mut avg = Vec3::ZERO;
            for &j in nbs {
                avg = avg.add(norms[j]);
            }
            avg = avg.scale(1.0 / (nbs.len() as f64));
            let blended = norms[i].scale(0.30).add(avg.scale(0.70));
            let l = blended.length();
            scratch[i] = if l > 1e-12 {
                blended.scale(1.0 / l)
            } else {
                norms[i]
            };
        }
        std::mem::swap(&mut norms, &mut scratch);
    }

    let mut out = Vec::with_capacity(pm.triangles.len());
    for ids in tri_vids {
        out.push([norms[ids[0]], norms[ids[1]], norms[ids[2]]]);
    }
    Some(out)
}

pub fn render_toon_view_with_outlines_and_atlas(
    scene: &SceneMesh,
    outlines: &[OutlineMesh],
    config: &ToonConfig,
    frame: SceneFrame,
    cam_kind: PbrCameraKind,
    width: u32,
    height: u32,
    supersample: u32,
    cut_y: Option<f64>,
    x_shifts: &[f64],
    show_grid: bool,
    collect_diag: bool,
    simple_atlas: Option<&SimpleColorAtlas>,
) -> (RenderedImage, Option<ToonViewDiagnostics>) {
    // Slice 11b: a finer, continuously filtered map banded at half way (clean cel shadow edges).
    let shadow_map: ShadowMap = crate::cel::toon_shadow_map(scene, frame, x_shifts);
    let ss = supersample.clamp(1, 2) as usize;
    let rw = (width as usize) * ss;
    let rh = (height as usize) * ss;
    let aspect = (width as f64) / (height as f64);
    let cam = ToonCam::from_kind(frame, cam_kind, aspect);

    let mut fb_lin = vec![[0.0_f32; 3]; rw * rh];
    let mut fb_z = vec![f64::INFINITY; rw * rh];
    let mut fb_id = vec![-1_i32; rw * rh];
    let mut fb_band = vec![255_u8; rw * rh];

    let is_ortho_side = matches!(cam_kind, PbrCameraKind::OrthoFront | PbrCameraKind::OrthoLeft);
    let bounds = scene.bounds;
    let n_threads = if IN_TOON_SHEET_POOL.with(|c| c.get()) {
        1
    } else {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2)
            .clamp(1, TOON_MAX_THREADS)
    };
    let rows_per_chunk = (rh + n_threads - 1) / n_threads;

    // 1. Background + ground plane with soft cel-style ground shadow (linear RGB)
    {
        let sm_ref = &shadow_map;
        let fill_bg = |y0: usize, lin_c: &mut [[f32; 3]], z_c: &mut [f64]| {
            let rows = z_c.len() / rw;
            for dy in 0..rows {
                let py = y0 + dy;
                let v_frac = (py as f32) / (rh as f32);
                // Clean neutral cartoon studio backdrop (linear values ~ 0.62 -> 0.44)
                let bg_l = 0.62 - 0.16 * v_frac;
                let bg_col = [bg_l * 0.99, bg_l, bg_l * 1.03];
                for px in 0..rw {
                    let idx = dy * rw + px;
                    let mut col = bg_col;
                    if show_grid && is_ortho_side {
                        let (ro, _) =
                            cam.pixel_ray(px as f64 + 0.5, py as f64 + 0.5, rw as f64, rh as f64);
                        col = ortho_grid_color_lin(ro, cam_kind, bg_col);
                    } else if !is_ortho_side {
                        let (ro, rd) =
                            cam.pixel_ray(px as f64 + 0.5, py as f64 + 0.5, rw as f64, rh as f64);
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
                                    let mut floor_col = [0.54_f32, 0.55, 0.57];
                                    let sh = crate::cel::toon_shadow_raw(sm_ref, gp, [0.0, 1.0, 0.0]);
                                    let sh_step = smoothstep_f32(0.35, 0.65, sh);
                                    let shadow_lin = config.shadow.to_linear_rgb();
                                    let s_amt = (config.shadow_amount as f32) * 0.35;
                                    let dx_b =
                                        (bounds.min.x - gp.x).max(0.0).max(gp.x - bounds.max.x);
                                    let dz_b =
                                        (bounds.min.z - gp.z).max(0.0).max(gp.z - bounds.max.z);
                                    let foot_dist = dx_b.hypot(dz_b) as f32;
                                    let contact_r = (frame.radius as f32 * 0.12).clamp(0.03, 0.20);
                                    let contact =
                                        0.82 + 0.18 * smoothstep_f32(0.0, contact_r, foot_dist);
                                    for c in 0..3 {
                                        let sh_floor = floor_col[c] * 0.64 * (1.0 - s_amt)
                                            + shadow_lin[c] * 0.45 * s_amt;
                                        floor_col[c] = (sh_floor + (floor_col[c] - sh_floor) * sh_step)
                                            * contact;
                                        col[c] = bg_col[c] + (floor_col[c] - bg_col[c]) * fade;
                                    }
                                }
                            }
                        }
                    }
                    lin_c[idx] = col;
                    z_c[idx] = f64::INFINITY;
                }
            }
        };
        if n_threads <= 1 {
            fill_bg(0, &mut fb_lin, &mut fb_z);
        } else {
            let lin_chunks: Vec<&mut [[f32; 3]]> = fb_lin.chunks_mut(rows_per_chunk * rw).collect();
            let z_chunks: Vec<&mut [f64]> = fb_z.chunks_mut(rows_per_chunk * rw).collect();
            std::thread::scope(|scope| {
                for (ci, (lc, zc)) in lin_chunks.into_iter().zip(z_chunks).enumerate() {
                    let y0 = ci * rows_per_chunk;
                    let fref = &fill_bg;
                    scope.spawn(move || fref(y0, lc, zc));
                }
            });
        }
    }

    // 2. Project surface triangles AND inverted-hull outline triangles
    let has_trans = scene_has_transparent(scene);
    let has_cut = scene_has_cutout(scene);
    let uv_bounds_per_part: Vec<(f64, f64, f64, f64)> = if has_cut {
        scene.meshes.iter().map(part_uv_bounds).collect()
    } else {
        Vec::new()
    };

    struct ProjToonTri {
        id: i32,
        part_idx: usize,
        tri_idx: usize,
        is_outline: bool,
        is_backface: bool,
        is_metal: bool,
        is_cutout: bool,
        use_atlas: bool,
        base_lin: [f32; 3],
        vertex_colors: Option<[[f32; 3]; 3]>,
        glow_hdr: Option<[f32; 3]>,
        sx: [f64; 3],
        sy: [f64; 3],
        cz: [f64; 3],
        inv_w: [f64; 3],
        world: [Vec3; 3],
        normals: [Vec3; 3],
        uv: [[f64; 2]; 3],
        min_x: usize,
        max_x: usize,
        min_y: usize,
        max_y: usize,
        inv_area: f64,
    }

    let total_tris =
        (scene.total_triangles() + total_outline_triangles(outlines)) * x_shifts.len();
    let mut proj_tris: Vec<ProjToonTri> = Vec::with_capacity(total_tris);
    let mut trans_tris: Vec<ProjToonTri> = Vec::new();
    let mut trans_outline_tris: Vec<ProjToonTri> = Vec::new();
    // Slice 11b: contact lines at joints draw in a second pass over the opaque surfaces, so the
    // band diagnostics can read the surfaces under them.
    let mut contact_tris: Vec<ProjToonTri> = Vec::new();
    let allow_cutaway_backfaces = cut_y.is_some();
    let outline_lin = config.outline_color.to_linear_rgb();
    // Slice 38: an inside or focus view clips at its near plane, as the realistic renderer does.
    let near_plane = crate::near_clip::plane(cam.is_ortho, cam.eye, cam.forward, cam.near);
    let skin_smooth_normals: Vec<Option<Vec<[Vec3; 3]>>> = scene
        .meshes
        .iter()
        .map(compute_skin_toon_normals)
        .collect();

    for &dx in x_shifts {
        // Surface triangles
        for (mi, pm) in scene.meshes.iter().enumerate() {
            for (ti, tri) in pm.triangles.iter().enumerate() {
                let tri_mat = pm.triangle_material(ti);
                let tri_is_trans = has_trans && tri_mat.is_some_and(|m| m.is_transparent());
                let tri_is_cut = has_cut && tri_mat.is_some_and(|m| m.is_cutout());
                let allow_back = allow_cutaway_backfaces || tri_is_cut;

                let raw_v = [
                    Vec3::new(tri.v[0].x + dx, tri.v[0].y, tri.v[0].z),
                    Vec3::new(tri.v[1].x + dx, tri.v[1].y, tri.v[1].z),
                    Vec3::new(tri.v[2].x + dx, tri.v[2].y, tri.v[2].z),
                ];
                let raw_n = if let Some(Some(sn)) = skin_smooth_normals.get(mi) {
                    if tri_mat.is_some_and(|m| m.base == BaseMaterial::Skin) {
                        sn[ti]
                    } else if pm.is_smooth {
                        tri.v_normals
                    } else {
                        [tri.normal, tri.normal, tri.normal]
                    }
                } else if pm.is_smooth {
                    tri.v_normals
                } else {
                    [tri.normal, tri.normal, tri.normal]
                };
                let base_lin = part_triangle_toon_base_linear(pm, ti);
                let is_metal = part_triangle_is_metal(pm, ti);
                let glow_hdr = part_triangle_glow(pm, ti).map(|g| g.hdr_radiance());
                let tri_vc = part_triangle_toon_vertex_colors(pm, ti);
                let use_atlas = !tri_is_cut
                    && simple_atlas.is_some_and(|sa| sa.mesh_uses_atlas.get(mi).copied().unwrap_or(false));
                let src_uv = if use_atlas {
                    simple_atlas.unwrap().layout.atlas_uvs[mi][ti]
                } else {
                    tri.uv
                };

                let clipped = if let Some(cy) = cut_y {
                    clip_tri_below_y_with_uv(raw_v, raw_n, tri_vc, src_uv, cy)
                } else {
                    vec![(raw_v, raw_n, tri_vc, src_uv)]
                };
                let clipped = match near_plane {
                    Some(np) => crate::near_clip::apply(
                        clipped,
                        &np,
                        |t| t.0,
                        |t, p| {
                            use crate::near_clip::{corners, mix, mix_n, mix_v3};
                            (
                                corners(p, |w| mix_v3(&t.0, w)),
                                corners(p, |w| mix_n(&t.1, w)),
                                t.2.map(|c| corners(p, |w| mix(&c, w))),
                                corners(p, |w| mix(&t.3, w)),
                            )
                        },
                    ),
                    None => clipped,
                };

                for (vs, ns, vcs, uvs) in clipped {
                    let Some(p0) = cam.project(vs[0], rw as f64, rh as f64) else {
                        continue;
                    };
                    let Some(p1) = cam.project(vs[1], rw as f64, rh as f64) else {
                        continue;
                    };
                    let Some(p2) = cam.project(vs[2], rw as f64, rh as f64) else {
                        continue;
                    };
                    let area = (p1.0 - p0.0) * (p2.1 - p0.1) - (p1.1 - p0.1) * (p2.0 - p0.0);
                    if area.abs() < 1e-6 {
                        continue;
                    }
                    let is_backface = area > 0.0;
                    if is_backface && !allow_back {
                        continue;
                    }
                    let min_x = p0.0.min(p1.0).min(p2.0).floor().max(0.0) as usize;
                    let max_x = p0.0.max(p1.0).max(p2.0).ceil().min((rw - 1) as f64) as usize;
                    let min_y = p0.1.min(p1.1).min(p2.1).floor().max(0.0) as usize;
                    let max_y = p0.1.max(p1.1).max(p2.1).ceil().min((rh - 1) as f64) as usize;
                    if min_x > max_x || min_y > max_y || min_x >= rw || min_y >= rh {
                        continue;
                    }
                    let pt = ProjToonTri {
                        id: mi as i32,
                        part_idx: mi,
                        tri_idx: ti,
                        is_outline: false,
                        is_backface,
                        is_metal,
                        is_cutout: tri_is_cut,
                        use_atlas,
                        base_lin,
                        vertex_colors: vcs,
                        glow_hdr,
                        sx: [p0.0, p1.0, p2.0],
                        sy: [p0.1, p1.1, p2.1],
                        cz: [p0.2, p1.2, p2.2],
                        inv_w: [p0.3, p1.3, p2.3],
                        world: vs,
                        normals: ns,
                        uv: uvs,
                        min_x,
                        max_x,
                        min_y,
                        max_y,
                        inv_area: 1.0 / area,
                    };
                    if tri_is_trans {
                        trans_tris.push(pt);
                    } else {
                        proj_tris.push(pt);
                    }
                }
            }
        }

        // Inverted-hull outline triangles (ordinary back-face culling: area < 0 is front-facing
        // of the ALREADY-FLIPPED hull, which is the visible outer silhouette rim!)
        for om in outlines {
            let host_pm = scene.meshes.get(om.part_idx);
            let host_is_trans = has_trans && host_pm.is_some_and(part_is_transparent);
            let host_is_cut = has_cut && host_pm.is_some_and(part_is_cutout);
            for (ti, tri) in om.triangles.iter().enumerate() {
                let raw_v = [
                    Vec3::new(tri.v[0].x + dx, tri.v[0].y, tri.v[0].z),
                    Vec3::new(tri.v[1].x + dx, tri.v[1].y, tri.v[1].z),
                    Vec3::new(tri.v[2].x + dx, tri.v[2].y, tri.v[2].z),
                ];
                let clipped = if let Some(cy) = cut_y {
                    clip_tri_below_y_with_uv(raw_v, tri.v_normals, None, tri.uv, cy)
                } else {
                    vec![(raw_v, tri.v_normals, None, tri.uv)]
                };
                let clipped = match near_plane {
                    Some(np) => crate::near_clip::apply(
                        clipped,
                        &np,
                        |t| t.0,
                        |t, p| {
                            use crate::near_clip::{corners, mix, mix_n, mix_v3};
                            (
                                corners(p, |w| mix_v3(&t.0, w)),
                                corners(p, |w| mix_n(&t.1, w)),
                                None,
                                corners(p, |w| mix(&t.3, w)),
                            )
                        },
                    ),
                    None => clipped,
                };
                for (vs, ns, _, uvs) in clipped {
                    let Some(p0) = cam.project(vs[0], rw as f64, rh as f64) else {
                        continue;
                    };
                    let Some(p1) = cam.project(vs[1], rw as f64, rh as f64) else {
                        continue;
                    };
                    let Some(p2) = cam.project(vs[2], rw as f64, rh as f64) else {
                        continue;
                    };
                    let area = (p1.0 - p0.0) * (p2.1 - p0.1) - (p1.1 - p0.1) * (p2.0 - p0.0);
                    if area.abs() < 1e-6 {
                        continue;
                    }
                    // Standard back-face culling: skip back faces of the flipped hull
                    // (which are the front-facing outer faces covering the object!)
                    if area > 0.0 {
                        continue;
                    }
                    let min_x = p0.0.min(p1.0).min(p2.0).floor().max(0.0) as usize;
                    let max_x = p0.0.max(p1.0).max(p2.0).ceil().min((rw - 1) as f64) as usize;
                    let min_y = p0.1.min(p1.1).min(p2.1).floor().max(0.0) as usize;
                    let max_y = p0.1.max(p1.1).max(p2.1).ceil().min((rh - 1) as f64) as usize;
                    if min_x > max_x || min_y > max_y || min_x >= rw || min_y >= rh {
                        continue;
                    }
                    let pt = ProjToonTri {
                        id: OUTLINE_ID_OFFSET + (om.part_idx as i32),
                        part_idx: om.part_idx,
                        tri_idx: ti,
                        is_outline: true,
                        is_backface: false,
                        is_metal: false,
                        is_cutout: host_is_cut,
                        use_atlas: false,
                        base_lin: outline_lin,
                        vertex_colors: None,
                        glow_hdr: None,
                        sx: [p0.0, p1.0, p2.0],
                        sy: [p0.1, p1.1, p2.1],
                        cz: [p0.2, p1.2, p2.2],
                        inv_w: [p0.3, p1.3, p2.3],
                        world: vs,
                        normals: ns,
                        uv: uvs,
                        min_x,
                        max_x,
                        min_y,
                        max_y,
                        inv_area: 1.0 / area,
                    };
                    if host_is_trans {
                        trans_outline_tris.push(pt);
                    } else if ti >= om.hull_triangles {
                        contact_tris.push(pt);
                    } else {
                        proj_tris.push(pt);
                    }
                }
            }
        }
    }

    // Helper: evaluate cutout hole mask for any surface or outline triangle pixel.
    let cutout_is_solid = |part_idx: usize, tri_idx: usize, u_m: f64, v_m: f64| -> bool {
        let Some(pm) = scene.meshes.get(part_idx) else {
            return true;
        };
        let Some(mat) = pm.triangle_material(tri_idx).or_else(|| pm.materials.first()) else {
            return true;
        };
        let Some(ref pat) = mat.cutout else {
            return true;
        };
        let (u_min, u_max, v_min, v_max) = uv_bounds_per_part[part_idx];
        let nu = ((u_m - u_min) / (u_max - u_min)).clamp(0.0, 1.0);
        let nv_up = ((v_m - v_min) / (v_max - v_min)).clamp(0.0, 1.0);
        pat.is_solid(u_m, v_m, nu, nv_up, mat.scale)
    };

    // 3. Rasterize horizontal bands (deterministic across thread counts)
    let mut surface_bands: Option<(Vec<i32>, Vec<u8>)> = None;
    {
        let sm_ref = &shadow_map;
        let raster_band = |tris_ref: &[ProjToonTri],
                           band_y0: usize,
                           lin_c: &mut [[f32; 3]],
                           z_c: &mut [f64],
                           id_c: &mut [i32],
                           band_c: &mut [u8]| {
            let band_rows = z_c.len() / rw;
            let band_y1 = band_y0 + band_rows - 1;
            for tri in tris_ref {
                if tri.max_y < band_y0 || tri.min_y > band_y1 {
                    continue;
                }
                let y_lo = tri.min_y.max(band_y0);
                let y_hi = tri.max_y.min(band_y1);
                for y in y_lo..=y_hi {
                    let cy = y as f64 + 0.5;
                    let local_row = (y - band_y0) * rw;
                    for x in tri.min_x..=tri.max_x {
                        let cx = x as f64 + 0.5;
                        let w0 = ((tri.sx[1] - cx) * (tri.sy[2] - cy)
                            - (tri.sy[1] - cy) * (tri.sx[2] - cx))
                            * tri.inv_area;
                        let w1 = ((tri.sx[2] - cx) * (tri.sy[0] - cy)
                            - (tri.sy[2] - cy) * (tri.sx[0] - cx))
                            * tri.inv_area;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < -1e-6 || w1 < -1e-6 || w2 < -1e-6 {
                            continue;
                        }
                        let pw0 = w0 * tri.inv_w[0];
                        let pw1 = w1 * tri.inv_w[1];
                        let pw2 = w2 * tri.inv_w[2];
                        let pw_sum = pw0 + pw1 + pw2;
                        if pw_sum <= 1e-12 {
                            continue;
                        }
                        let inv_pw = 1.0 / pw_sum;
                        let b0 = pw0 * inv_pw;
                        let b1 = pw1 * inv_pw;
                        let b2 = pw2 * inv_pw;

                        let depth = b0 * tri.cz[0] + b1 * tri.cz[1] + b2 * tri.cz[2];
                        let idx = local_row + x;
                        if depth >= z_c[idx] {
                            continue;
                        }
                        // Alpha cut-out hole discard BEFORE depth write for both surface and outline hull
                        // so holes stay open and cut-out outlines never plug perforations!
                        if tri.is_cutout {
                            let u_m = b0 * tri.uv[0][0] + b1 * tri.uv[1][0] + b2 * tri.uv[2][0];
                            let v_m = b0 * tri.uv[0][1] + b1 * tri.uv[1][1] + b2 * tri.uv[2][1];
                            if !cutout_is_solid(tri.part_idx, tri.tri_idx, u_m, v_m) {
                                continue;
                            }
                        }
                        z_c[idx] = depth;
                        id_c[idx] = tri.id;

                        if tri.is_outline {
                            lin_c[idx] = tri.base_lin;
                            band_c[idx] = 255;
                            continue;
                        }
                        if tri.is_backface && !tri.is_cutout {
                            lin_c[idx] = [0.06, 0.06, 0.08];
                            band_c[idx] = 255;
                            continue;
                        }

                        let wp = Vec3::new(
                            b0 * tri.world[0].x + b1 * tri.world[1].x + b2 * tri.world[2].x,
                            b0 * tri.world[0].y + b1 * tri.world[1].y + b2 * tri.world[2].y,
                            b0 * tri.world[0].z + b1 * tri.world[1].z + b2 * tri.world[2].z,
                        );
                        let mut n_interp = normalize3([
                            (b0 * tri.normals[0].x + b1 * tri.normals[1].x + b2 * tri.normals[2].x)
                                as f32,
                            (b0 * tri.normals[0].y + b1 * tri.normals[1].y + b2 * tri.normals[2].y)
                                as f32,
                            (b0 * tri.normals[0].z + b1 * tri.normals[1].z + b2 * tri.normals[2].z)
                                as f32,
                        ]);
                        if tri.is_backface && tri.is_cutout {
                            n_interp = [-n_interp[0], -n_interp[1], -n_interp[2]];
                        }
                        let view_dir = if cam.is_ortho {
                            [
                                -cam.forward.x as f32,
                                -cam.forward.y as f32,
                                -cam.forward.z as f32,
                            ]
                        } else {
                            normalize3([
                                (cam.eye.x - wp.x) as f32,
                                (cam.eye.y - wp.y) as f32,
                                (cam.eye.z - wp.z) as f32,
                            ])
                        };
                        let base_lin = if tri.use_atlas {
                            if let Some(sa) = simple_atlas {
                                let au = b0 * tri.uv[0][0] + b1 * tri.uv[1][0] + b2 * tri.uv[2][0];
                                let av = b0 * tri.uv[0][1] + b1 * tri.uv[1][1] + b2 * tri.uv[2][1];
                                sa.base_color_mips.sample_trilinear(au, av, 0.0)
                            } else {
                                tri.base_lin
                            }
                        } else {
                            match tri.vertex_colors {
                                Some(vc) => [
                                    (b0 as f32 * vc[0][0] + b1 as f32 * vc[1][0] + b2 as f32 * vc[2][0])
                                        .clamp(0.0, 1.0),
                                    (b0 as f32 * vc[0][1] + b1 as f32 * vc[1][1] + b2 as f32 * vc[2][1])
                                        .clamp(0.0, 1.0),
                                    (b0 as f32 * vc[0][2] + b1 as f32 * vc[1][2] + b2 as f32 * vc[2][2])
                                        .clamp(0.0, 1.0),
                                ],
                                None => tri.base_lin,
                            }
                        };
                        let sh = crate::cel::toon_shadow_visibility(sm_ref, wp, n_interp);
                        let (col, band) = shade_toon_pixel(
                            base_lin,
                            n_interp,
                            view_dir,
                            tri.is_metal,
                            tri.glow_hdr,
                            sh,
                            config,
                        );
                        lin_c[idx] = col;
                        band_c[idx] = band;
                    }
                }
            }
        };

        for (pass, tris) in [proj_tris.as_slice(), contact_tris.as_slice()].into_iter().enumerate() {
            if pass == 1 {
                if tris.is_empty() {
                    break;
                }
                if collect_diag {
                    surface_bands = Some((fb_id.clone(), fb_band.clone()));
                }
            }
            if n_threads <= 1 {
                raster_band(tris, 0, &mut fb_lin, &mut fb_z, &mut fb_id, &mut fb_band);
            } else {
                let lin_chunks: Vec<&mut [[f32; 3]]> = fb_lin.chunks_mut(rows_per_chunk * rw).collect();
                let z_chunks: Vec<&mut [f64]> = fb_z.chunks_mut(rows_per_chunk * rw).collect();
                let id_chunks: Vec<&mut [i32]> = fb_id.chunks_mut(rows_per_chunk * rw).collect();
                let band_chunks: Vec<&mut [u8]> = fb_band.chunks_mut(rows_per_chunk * rw).collect();
                std::thread::scope(|scope| {
                    for (ci, (((lc, zc), ic), bc)) in lin_chunks
                        .into_iter()
                        .zip(z_chunks)
                        .zip(id_chunks)
                        .zip(band_chunks)
                        .enumerate()
                    {
                        let y0 = ci * rows_per_chunk;
                        let rref = &raster_band;
                        scope.spawn(move || rref(tris, y0, lc, zc, ic, bc));
                    }
                });
            }
        }
    }

    // 3b. Transparent part outer-silhouette outlines (self-occluded by each transparent part's own
    //     front faces so glass bottles, panes, and liquids get crisp rim outlines without opaque
    //     black back-walls plugging their see-through interiors!).
    if !trans_outline_tris.is_empty() {
        let mut trans_part_ids: Vec<usize> = trans_outline_tris.iter().map(|t| t.part_idx).collect();
        trans_part_ids.sort_unstable();
        trans_part_ids.dedup();
        for part_idx in trans_part_ids {
            let mut bx0 = rw;
            let mut bx1 = 0_usize;
            let mut by0 = rh;
            let mut by1 = 0_usize;
            for tri in trans_outline_tris.iter().filter(|t| t.part_idx == part_idx) {
                bx0 = bx0.min(tri.min_x);
                bx1 = bx1.max(tri.max_x);
                by0 = by0.min(tri.min_y);
                by1 = by1.max(tri.max_y);
            }
            if bx0 > bx1 || by0 > by1 {
                continue;
            }
            let bw = bx1 - bx0 + 1;
            let bh = by1 - by0 + 1;
            let mut own_front_z = vec![f64::INFINITY; bw * bh];
            for tri in trans_tris.iter().filter(|t| t.part_idx == part_idx && !t.is_backface) {
                let y_lo = tri.min_y.max(by0);
                let y_hi = tri.max_y.min(by1);
                let x_lo = tri.min_x.max(bx0);
                let x_hi = tri.max_x.min(bx1);
                for y in y_lo..=y_hi {
                    let cy = y as f64 + 0.5;
                    let lrow = (y - by0) * bw;
                    for x in x_lo..=x_hi {
                        let cx = x as f64 + 0.5;
                        let w0 = ((tri.sx[1] - cx) * (tri.sy[2] - cy)
                            - (tri.sy[1] - cy) * (tri.sx[2] - cx))
                            * tri.inv_area;
                        let w1 = ((tri.sx[2] - cx) * (tri.sy[0] - cy)
                            - (tri.sy[2] - cy) * (tri.sx[0] - cx))
                            * tri.inv_area;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < -1e-6 || w1 < -1e-6 || w2 < -1e-6 {
                            continue;
                        }
                        let pw0 = w0 * tri.inv_w[0];
                        let pw1 = w1 * tri.inv_w[1];
                        let pw2 = w2 * tri.inv_w[2];
                        let pw_sum = pw0 + pw1 + pw2;
                        if pw_sum <= 1e-12 {
                            continue;
                        }
                        let inv_pw = 1.0 / pw_sum;
                        let depth = (pw0 * tri.cz[0] + pw1 * tri.cz[1] + pw2 * tri.cz[2]) * inv_pw;
                        let li = lrow + (x - bx0);
                        if depth < own_front_z[li] {
                            own_front_z[li] = depth;
                        }
                    }
                }
            }
            for tri in trans_outline_tris.iter().filter(|t| t.part_idx == part_idx) {
                for y in tri.min_y..=tri.max_y {
                    let cy = y as f64 + 0.5;
                    let row = y * rw;
                    let lrow = (y - by0) * bw;
                    for x in tri.min_x..=tri.max_x {
                        let cx = x as f64 + 0.5;
                        let w0 = ((tri.sx[1] - cx) * (tri.sy[2] - cy)
                            - (tri.sy[1] - cy) * (tri.sx[2] - cx))
                            * tri.inv_area;
                        let w1 = ((tri.sx[2] - cx) * (tri.sy[0] - cy)
                            - (tri.sy[2] - cy) * (tri.sx[0] - cx))
                            * tri.inv_area;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < -1e-6 || w1 < -1e-6 || w2 < -1e-6 {
                            continue;
                        }
                        let pw0 = w0 * tri.inv_w[0];
                        let pw1 = w1 * tri.inv_w[1];
                        let pw2 = w2 * tri.inv_w[2];
                        let pw_sum = pw0 + pw1 + pw2;
                        if pw_sum <= 1e-12 {
                            continue;
                        }
                        let inv_pw = 1.0 / pw_sum;
                        let depth = (pw0 * tri.cz[0] + pw1 * tri.cz[1] + pw2 * tri.cz[2]) * inv_pw;
                        let idx = row + x;
                        let li = lrow + (x - bx0);
                        // Draw outline strictly outside the part's own see-through front silhouette
                        if depth < fb_z[idx] && own_front_z[li].is_infinite() {
                            fb_z[idx] = depth;
                            fb_id[idx] = tri.id;
                            fb_lin[idx] = tri.base_lin;
                            fb_band[idx] = 255;
                        }
                    }
                }
            }
        }
    }

    // 3c. Transparent toon pass (glass, frosted_glass, liquid): sorted deterministically
    //     back-to-front by view-space centroid depth, flat-tinted cel shaded + glossy rim/spec,
    //     alpha-blended over opaque geometry & deeper liquids without writing to `fb_z`.
    let mut trans_visible = vec![false; scene.meshes.len()];
    let mut trans_band_pixels = vec![[0_usize; 3]; scene.meshes.len()];
    if !trans_tris.is_empty() {
        trans_tris.sort_by(|a, b| {
            let za = (a.cz[0] + a.cz[1] + a.cz[2]) / 3.0;
            let zb = (b.cz[0] + b.cz[1] + b.cz[2]) / 3.0;
            zb.total_cmp(&za)
                .then_with(|| a.part_idx.cmp(&b.part_idx))
                .then_with(|| a.tri_idx.cmp(&b.tri_idx))
        });
        // Prevent double-alpha seam lines along shared interior edges of the same transparent part.
        let mut trans_last_part = vec![-1_i32; rw * rh];
        let mut trans_last_z = vec![f64::INFINITY; rw * rh];
        // Slice 11b: per-pixel order. Rasterise every transparent triangle into fragments,
        // sort each pixel's fragments far to near, then composite them in that order.
        let mut frags: Vec<crate::oit::Frag> = Vec::new();
        for (ti, tri) in trans_tris.iter().enumerate() {
            for y in tri.min_y..=tri.max_y {
                let cy = y as f64 + 0.5;
                let row = y * rw;
                for x in tri.min_x..=tri.max_x {
                    let cx = x as f64 + 0.5;
                    let w0 = ((tri.sx[1] - cx) * (tri.sy[2] - cy)
                        - (tri.sy[1] - cy) * (tri.sx[2] - cx))
                        * tri.inv_area;
                    let w1 = ((tri.sx[2] - cx) * (tri.sy[0] - cy)
                        - (tri.sy[2] - cy) * (tri.sx[0] - cx))
                        * tri.inv_area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < -1e-6 || w1 < -1e-6 || w2 < -1e-6 {
                        continue;
                    }
                    let pw0 = w0 * tri.inv_w[0];
                    let pw1 = w1 * tri.inv_w[1];
                    let pw2 = w2 * tri.inv_w[2];
                    let pw_sum = pw0 + pw1 + pw2;
                    if pw_sum <= 1e-12 {
                        continue;
                    }
                    let inv_pw = 1.0 / pw_sum;
                    let b0 = pw0 * inv_pw;
                    let b1 = pw1 * inv_pw;
                    let b2 = pw2 * inv_pw;
                    let depth = b0 * tri.cz[0] + b1 * tri.cz[1] + b2 * tri.cz[2];
                    let idx = row + x;
                    if depth >= fb_z[idx] {
                        continue;
                    }
                    frags.push(crate::oit::Frag { idx: idx as u32, tri: ti as u32, depth, b0: b0 as f32, b1: b1 as f32 });
                }
            }
        }
        let layers = crate::oit::sort_far_to_near(&mut frags, rw * rh);
        for layer in &layers {
            for &fi in layer {
            let frag = frags[fi as usize];
            let tri = &trans_tris[frag.tri as usize];
            let Some(pm) = scene.meshes.get(tri.part_idx) else {
                continue;
            };
            let Some(mat) = pm.triangle_material(tri.tri_idx).or_else(|| pm.materials.first()) else {
                continue;
            };
            let is_gloss_glass = matches!(mat.base, BaseMaterial::Glass | BaseMaterial::Liquid);
            {
                {
                    let idx = frag.idx as usize;
                    let b0 = frag.b0 as f64;
                    let b1 = frag.b1 as f64;
                    let b2 = 1.0 - b0 - b1;
                    let depth = frag.depth;
                    let pid = tri.part_idx as i32;
                    if trans_last_part[idx] == pid && (depth - trans_last_z[idx]).abs() < 2e-3 {
                        continue;
                    }
                    trans_last_part[idx] = pid;
                    trans_last_z[idx] = depth;
                    let wp = Vec3::new(
                        b0 * tri.world[0].x + b1 * tri.world[1].x + b2 * tri.world[2].x,
                        b0 * tri.world[0].y + b1 * tri.world[1].y + b2 * tri.world[2].y,
                        b0 * tri.world[0].z + b1 * tri.world[1].z + b2 * tri.world[2].z,
                    );
                    let n_interp = normalize3([
                        (b0 * tri.normals[0].x + b1 * tri.normals[1].x + b2 * tri.normals[2].x)
                            as f32,
                        (b0 * tri.normals[0].y + b1 * tri.normals[1].y + b2 * tri.normals[2].y)
                            as f32,
                        (b0 * tri.normals[0].z + b1 * tri.normals[1].z + b2 * tri.normals[2].z)
                            as f32,
                    ]);
                    let view_dir = if cam.is_ortho {
                        [
                            -cam.forward.x as f32,
                            -cam.forward.y as f32,
                            -cam.forward.z as f32,
                        ]
                    } else {
                        normalize3([
                            (cam.eye.x - wp.x) as f32,
                            (cam.eye.y - wp.y) as f32,
                            (cam.eye.z - wp.z) as f32,
                        ])
                    };
                    let base_lin = match tri.vertex_colors {
                        Some(vc) => [
                            (b0 as f32 * vc[0][0] + b1 as f32 * vc[1][0] + b2 as f32 * vc[2][0])
                                .clamp(0.0, 1.0),
                            (b0 as f32 * vc[0][1] + b1 as f32 * vc[1][1] + b2 as f32 * vc[2][1])
                                .clamp(0.0, 1.0),
                            (b0 as f32 * vc[0][2] + b1 as f32 * vc[1][2] + b2 as f32 * vc[2][2])
                                .clamp(0.0, 1.0),
                        ],
                        None => tri.base_lin,
                    };
                    let sh = crate::cel::toon_shadow_visibility(&shadow_map, wp, n_interp);
                    let (mut col, band) = shade_toon_pixel(
                        base_lin,
                        n_interp,
                        view_dir,
                        is_gloss_glass,
                        tri.glow_hdr,
                        sh,
                        config,
                    );
                    let ndotv = dot3(n_interp, view_dir).abs();
                    let alpha = toon_transparent_alpha(mat, ndotv);
                    // Subtle white cartoon specular glint on glass panes/bottles for clear readability
                    if matches!(mat.base, BaseMaterial::Glass) {
                        let l = normalize3(KEY_LIGHT_DIR);
                        let h = normalize3([l[0] + view_dir[0], l[1] + view_dir[1], l[2] + view_dir[2]]);
                        let spec = smoothstep_f32(0.955, 0.975, dot3(n_interp, h).max(0.0));
                        for c in 0..3 {
                            col[c] = (col[c] + spec * 0.65).min(1.0);
                        }
                    }
                    let bg = fb_lin[idx];
                    fb_lin[idx] = [
                        bg[0] * (1.0 - alpha) + col[0] * alpha,
                        bg[1] * (1.0 - alpha) + col[1] * alpha,
                        bg[2] * (1.0 - alpha) + col[2] * alpha,
                    ];
                    if tri.part_idx < trans_visible.len() {
                        trans_visible[tri.part_idx] = true;
                        if (band as usize) < 3 {
                            trans_band_pixels[tri.part_idx][band as usize] += 1;
                        }
                    }
                }
            }
            }
        }
    }

    // 4. Collect visibility, cel band counts, and outline_gap silhouette diagnostics from ID pass
    let diag = if collect_diag {
        let n_parts = scene.meshes.len();
        let mut d = ToonViewDiagnostics::new(n_parts);
        let mut has_outline = vec![false; n_parts];
        for om in outlines {
            if om.part_idx < n_parts && !om.triangles.is_empty() {
                // Alpha cut-out parts intentionally omit outlines inside their holes, so bar edges
                // adjacent to background through open perforations are not outline gaps.
                if !part_is_cutout(&scene.meshes[om.part_idx]) {
                    has_outline[om.part_idx] = true;
                }
            }
        }
        let check_outline_gaps = cut_y.is_none();

        // Slice 11b: cel bands are counted on the surfaces as drawn before the contact lines.
        let (band_ids, band_vals): (&[i32], &[u8]) = match &surface_bands {
            Some((ids, bands)) => (ids, bands),
            None => (&fb_id, &fb_band),
        };
        for y in 0..rh {
            let row = y * rw;
            for x in 0..rw {
                let sid = band_ids[row + x];
                if sid >= 0 && sid < OUTLINE_ID_OFFSET && (sid as usize) < n_parts {
                    let b = band_vals[row + x] as usize;
                    if b < 3 {
                        d.band_pixels[sid as usize][b] += 1;
                    }
                }
                let id = fb_id[row + x];
                if id >= 0 && id < OUTLINE_ID_OFFSET {
                    let pi = id as usize;
                    if pi >= n_parts {
                        continue;
                    }
                    d.visible[pi] = true;
                    if check_outline_gaps && has_outline[pi] && x > 0 && x + 1 < rw && y > 0 && y + 1 < rh {
                        let own_outline = OUTLINE_ID_OFFSET + id;
                        let mut touches_bg = false;
                        let mut touches_outline = false;
                        // 8-connected neighborhood catches diagonal corner splits cleanly!
                        for ny in (y - 1)..=(y + 1) {
                            let nrow = ny * rw;
                            for nx in (x - 1)..=(x + 1) {
                                if nx == x && ny == y {
                                    continue;
                                }
                                let nid = fb_id[nrow + nx];
                                if nid == -1 {
                                    touches_bg = true;
                                } else if nid == own_outline {
                                    touches_outline = true;
                                }
                            }
                        }
                        if touches_bg || touches_outline {
                            d.outline_silhouette_pixels[pi] += 1;
                            if touches_bg {
                                d.outline_gap_pixels[pi] += 1;
                            }
                        }
                    }
                }
            }
        }
        for pi in 0..n_parts {
            if trans_visible[pi] {
                d.visible[pi] = true;
                for b in 0..3 {
                    d.band_pixels[pi][b] += trans_band_pixels[pi][b];
                }
            }
        }
        Some(d)
    } else {
        None
    };

    // 5. Downsample linear HDR ss x ss -> width x height
    let w = width as usize;
    let h = height as usize;
    let mut hdr = vec![[0.0_f32; 3]; w * h];
    let inv_ss2 = 1.0 / ((ss * ss) as f32);
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0_f32; 3];
            for sy in 0..ss {
                for sx in 0..ss {
                    let c = fb_lin[(y * ss + sy) * rw + (x * ss + sx)];
                    acc[0] += c[0];
                    acc[1] += c[1];
                    acc[2] += c[2];
                }
            }
            hdr[y * w + x] = [acc[0] * inv_ss2, acc[1] * inv_ss2, acc[2] * inv_ss2];
        }
    }

    // 6. Separable bloom for pixels brighter than white (> 1.0)
    apply_bloom_hdr(&mut hdr, w, h, TOON_BLOOM_INTENSITY);

    // 7. Convert linear HDR -> sRGB RGB8
    let mut rgb = vec![0_u8; w * h * 3];
    for (i, lin) in hdr.iter().enumerate() {
        let px = toon_hdr_to_srgb_u8(*lin);
        let p = i * 3;
        rgb[p] = px[0];
        rgb[p + 1] = px[1];
        rgb[p + 2] = px[2];
    }

    (RenderedImage { width, height, rgb }, diag)
}

/// Render `mode` (`sheet`, `view`, single tile, or `none`) in `style="toon"`.
#[allow(clippy::too_many_arguments)]
pub fn render_toon_mode(
    scene: &SceneMesh,
    moved_scene: Option<&SceneMesh>,
    far_scene: Option<&SceneMesh>,
    far_metrics: Option<FarMetrics>,
    config: &ToonConfig,
    outlines: &[OutlineMesh],
    mode: RenderMode,
    beside: Option<&BesideConfig>,
) -> Result<ToonRenderOutput, String> {
    render_toon_mode_with_atlas(
        scene,
        moved_scene,
        far_scene,
        far_metrics,
        config,
        outlines,
        mode,
        beside,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_toon_mode_with_atlas(
    scene: &SceneMesh,
    moved_scene: Option<&SceneMesh>,
    far_scene: Option<&SceneMesh>,
    far_metrics: Option<FarMetrics>,
    config: &ToonConfig,
    outlines: &[OutlineMesh],
    mode: RenderMode,
    beside: Option<&BesideConfig>,
    simple_atlas: Option<&SimpleColorAtlas>,
) -> Result<ToonRenderOutput, String> {
    if matches!(mode, RenderMode::None) {
        return Ok(ToonRenderOutput {
            render: SheetRenderOutput {
                view: None,
                sheet: None,
                visible_parts: None,
                tile_timings_ms: Vec::new(),
            },
            diagnostics: None,
        });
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

    let moved_outlines = moved_scene.map(|ms| build_outline_scene(ms, config));
    let frame = SceneFrame::from_scenes(scene, moved_scene, 30.0, 1.12);
    let n_parts = scene.meshes.len();
    let mut timings: Vec<(String, f64)> = Vec::new();

    match mode {
        RenderMode::None => unreachable!(),
        RenderMode::View => {
            let t0 = Instant::now();
            let (mut img, _) = render_toon_view_with_outlines_and_atlas(
                scene,
                outlines,
                config,
                frame,
                PbrCameraKind::Perspective {
                    azimuth_deg: 35.0,
                    elevation_deg: 30.0,
                },
                768,
                768,
                2,
                None,
                &[0.0],
                false,
                false,
                simple_atlas,
            );
            if let Some(b) = beside {
                img = b.prepend_beside(&img);
            }
            timings.push(("view".to_string(), t0.elapsed().as_secs_f64() * 1000.0));
            Ok(ToonRenderOutput {
                render: SheetRenderOutput {
                    view: Some(img),
                    sheet: None,
                    visible_parts: None,
                    tile_timings_ms: timings,
                },
                diagnostics: None,
            })
        }
        RenderMode::Tile(kind) => {
            let t0 = Instant::now();
            let (mut img, _) = render_single_toon_tile(
                scene,
                moved_scene,
                far_scene,
                far_metrics,
                config,
                outlines,
                moved_outlines.as_deref(),
                frame,
                kind,
                1024,
                1024,
                false,
                simple_atlas,
            )?;
            if let Some(b) = beside {
                img = b.prepend_beside(&img);
            }
            timings.push((kind.label().to_string(), t0.elapsed().as_secs_f64() * 1000.0));
            Ok(ToonRenderOutput {
                render: SheetRenderOutput {
                    view: Some(img),
                    sheet: None,
                    visible_parts: None,
                    tile_timings_ms: timings,
                },
                diagnostics: None,
            })
        }
        RenderMode::Focus(part_name) => {
            let t0 = Instant::now();
            let fv = crate::focus_view::resolve_focus_view(scene, &part_name)?;
            let (raw, _) = fv.with(|| {
                render_single_toon_tile(
                    scene,
                    moved_scene,
                    far_scene,
                    far_metrics,
                    config,
                    outlines,
                    moved_outlines.as_deref(),
                    fv.frame,
                    TileKind::FrontLeft,
                    1024,
                    1024,
                    false,
                    simple_atlas,
                )
            })?;
            let img = fv.finish(raw, beside);
            timings.push((format!("focus: {part_name}"), t0.elapsed().as_secs_f64() * 1000.0));
            Ok(ToonRenderOutput {
                render: SheetRenderOutput {
                    view: Some(img),
                    sheet: None,
                    visible_parts: None,
                    tile_timings_ms: timings,
                },
                diagnostics: None,
            })
        }
        RenderMode::Film(_) | RenderMode::Films(_) | RenderMode::Clips => Ok(ToonRenderOutput {
            render: SheetRenderOutput {
                view: None,
                sheet: None,
                visible_parts: None,
                tile_timings_ms: Vec::new(),
            },
            diagnostics: None,
        }),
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
            }
            let mut jobs: Vec<SheetJob> = Vec::with_capacity(specs.len() + 2);
            jobs.push(SheetJob::View);
            for (si, &kind) in specs.iter().enumerate() {
                jobs.push(SheetJob::Spec(si, kind));
            }
            if let Some(tl) = tile_len {
                jobs.push(SheetJob::TiledBot(tl));
            }

            let view_slot: Mutex<Option<(RenderedImage, f64)>> = Mutex::new(None);
            let tiles_slots: Mutex<
                Vec<Option<(TileKind, Result<RenderedImage, String>, Option<ToonViewDiagnostics>, f64)>>,
            > = Mutex::new((0..specs.len()).map(|_| None).collect());
            let tiled_bot_slot: Mutex<Option<RenderedImage>> = Mutex::new(None);

            let next_job = AtomicUsize::new(0);
            let n_workers = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(2)
                .clamp(1, TOON_MAX_THREADS)
                .min(jobs.len());

            std::thread::scope(|s| {
                let jobs_ref = &jobs;
                let next_ref = &next_job;
                let view_ref = &view_slot;
                let tiles_ref = &tiles_slots;
                let tiled_bot_ref = &tiled_bot_slot;
                let moved_out_ref = moved_outlines.as_deref();

                for _ in 0..n_workers {
                    s.spawn(move || {
                        IN_TOON_SHEET_POOL.with(|c| c.set(true));
                        loop {
                            let ji = next_ref.fetch_add(1, Ordering::Relaxed);
                            if ji >= jobs_ref.len() {
                                break;
                            }
                            match jobs_ref[ji] {
                                SheetJob::View => {
                                    let t0 = Instant::now();
                                    let (img, _) = render_toon_view_with_outlines_and_atlas(
                                        scene,
                                        outlines,
                                        config,
                                        frame,
                                        PbrCameraKind::Perspective {
                                            azimuth_deg: 35.0,
                                            elevation_deg: 30.0,
                                        },
                                        768,
                                        768,
                                        2,
                                        None,
                                        &[0.0],
                                        false,
                                        false,
                                        simple_atlas,
                                    );
                                    *view_ref.lock().unwrap() =
                                        Some((img, t0.elapsed().as_secs_f64() * 1000.0));
                                }
                                SheetJob::Spec(si, kind) => {
                                    let t0 = Instant::now();
                                    // Track diagnostics across the 5 geometry views + moved + cut
                                    let collect_diag = matches!(
                                        kind,
                                        TileKind::FrontLeft
                                            | TileKind::Front
                                            | TileKind::Left
                                            | TileKind::BackRight
                                            | TileKind::Top
                                            | TileKind::MovedFrontLeft
                                            | TileKind::MovedLeft
                                            | TileKind::CutFrontLeft
                                            | TileKind::CutTop
                                    );
                                    let res = render_single_toon_tile(
                                        scene,
                                        moved_scene,
                                        far_scene,
                                        far_metrics,
                                        config,
                                        outlines,
                                        moved_out_ref,
                                        frame,
                                        kind,
                                        512,
                                        512,
                                        collect_diag,
                                        simple_atlas,
                                    );
                                    let (img_res, diag) = match res {
                                        Ok((img, d)) => (Ok(img), d),
                                        Err(e) => (Err(e), None),
                                    };
                                    tiles_ref.lock().unwrap()[si] = Some((
                                        kind,
                                        img_res,
                                        diag,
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
                                    let (mut bot, _) = render_toon_view_with_outlines_and_atlas(
                                        scene,
                                        outlines,
                                        config,
                                        tiled_frame,
                                        PbrCameraKind::OrthoFront,
                                        512,
                                        512,
                                        2,
                                        None,
                                        &[-tl, 0.0, tl],
                                        true,
                                        false,
                                        simple_atlas,
                                    );
                                    draw_badge_label(&mut bot.rgb, 512, 512, 8, 8, "tiled: front");
                                    *tiled_bot_ref.lock().unwrap() = Some(bot);
                                }
                            }
                        }
                        IN_TOON_SHEET_POOL.with(|c| c.set(false));
                    });
                }
            });

            let (view_img, view_ms) = view_slot.into_inner().unwrap().unwrap();
            timings.push(("view".to_string(), view_ms));

            let tiles_res: Vec<_> = tiles_slots
                .into_inner()
                .unwrap()
                .into_iter()
                .map(|o| o.unwrap())
                .collect();
            let tiled_bot_res = tiled_bot_slot.into_inner().unwrap();

            let mut total_diag = ToonViewDiagnostics::new(n_parts);
            let mut tile_imgs: Vec<RenderedImage> = Vec::with_capacity(tiles_res.len());
            for (kind, img_res, diag, ms) in tiles_res {
                let img = img_res?;
                if let Some(d) = diag {
                    // Visibility merges across all geometry + moved + cut views.
                    // Banding & outline_gap merge across the 5 standard views (and moved views).
                    let merge_bands_and_gaps = matches!(
                        kind,
                        TileKind::FrontLeft
                            | TileKind::Front
                            | TileKind::Left
                            | TileKind::BackRight
                            | TileKind::Top
                    );
                    if merge_bands_and_gaps {
                        total_diag.merge(&d);
                    } else {
                        for i in 0..n_parts {
                            total_diag.visible[i] |= d.visible[i];
                        }
                    }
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

            let mut cols_data: Vec<(RenderedImage, RenderedImage)> = vec![
                (t_fl, t_br),
                (t_f, t_top),
                (t_l, t_parts),
            ];
            if has_moved {
                let mt = it.next().unwrap();
                let mb = it.next().unwrap();
                cols_data.push((mt, mb));
            }
            if has_cut {
                let ct = it.next().unwrap();
                let cb = it.next().unwrap();
                cols_data.push((ct, cb));
            }
            if has_tiled {
                let tt = it.next().unwrap();
                let tb = tiled_bot_res.unwrap();
                cols_data.push((tt, tb));
            }
            if let (Some(fs), Some(fm)) = (far_scene, far_metrics) {
                let t_far = Instant::now();
                let (far_top, far_bot) = render_far_column_tiles(scene, fs, None, fm, 512);
                timings.push(("far".to_string(), t_far.elapsed().as_secs_f64() * 1000.0));
                cols_data.push((far_top, far_bot));
            }
            if crate::cloth::scene_has_cloth_pattern(scene) {
                let t0 = Instant::now();
                let (p_top, p_bot) = crate::cloth::render_pattern_column_tiles(scene, 512);
                timings.push(("pattern".to_string(), t0.elapsed().as_secs_f64() * 1000.0));
                cols_data.push((p_top, p_bot));
            }
            if let Some(b) = beside {
                let mut ref_tile = b.fit_to_tile(512, 512);
                draw_badge_label(&mut ref_tile.rgb, 512, 512, 8, 8, "reference");
                let (match_tile, _) = render_single_toon_tile(
                    scene,
                    moved_scene,
                    far_scene,
                    far_metrics,
                    config,
                    outlines,
                    moved_outlines.as_deref(),
                    frame,
                    b.view,
                    512,
                    512,
                    false,
                    simple_atlas,
                )?;
                cols_data.push((ref_tile, match_tile));
            }

            let num_cols = cols_data.len();
            let sheet_w = (num_cols * 512) as u32;
            let sheet_h = 1024_u32;
            let mut sheet_rgb = vec![42_u8; (sheet_w as usize) * (sheet_h as usize) * 3];
            for (ci, (top, bot)) in cols_data.into_iter().enumerate() {
                blit_image(&mut sheet_rgb, sheet_w as usize, sheet_h as usize, ci * 512, 0, &top);
                blit_image(
                    &mut sheet_rgb,
                    sheet_w as usize,
                    sheet_h as usize,
                    ci * 512,
                    512,
                    &bot,
                );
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

            let vis_clone = total_diag.visible.clone();
            Ok(ToonRenderOutput {
                render: SheetRenderOutput {
                    view: Some(view_img),
                    sheet: Some(RenderedImage {
                        width: sheet_w,
                        height: sheet_h,
                        rgb: sheet_rgb,
                    }),
                    visible_parts: Some(vis_clone),
                    tile_timings_ms: timings,
                },
                diagnostics: Some(total_diag),
            })
        }
        RenderMode::Dial(_) | RenderMode::Looks => Err(
            "render: dial/looks strips are handled by the look pipeline".to_string(),
        ),
    }
}

#[allow(clippy::too_many_arguments)]
/// Slice 27c: the toon checks' diagnostics (`toon_banding`, `outline_gap`) merged over the
/// five standard sheet tiles, as the toon sheet collects them, for the dial pipeline's toon family.
#[allow(clippy::too_many_arguments)]
pub fn toon_sheet_diagnostics(
    scene: &SceneMesh,
    config: &ToonConfig,
    outlines: &[OutlineMesh],
    frame: SceneFrame,
    simple_atlas: Option<&SimpleColorAtlas>,
) -> ToonViewDiagnostics {
    let mut total = ToonViewDiagnostics::new(scene.meshes.len());
    for kind in [TileKind::FrontLeft, TileKind::Front, TileKind::Left, TileKind::BackRight, TileKind::Top] {
        if let Ok((_, Some(d))) = render_single_toon_tile(
            scene, None, None, None, config, outlines, None, frame, kind, 512, 512, true, simple_atlas,
        ) {
            total.merge(&d);
        }
    }
    total
}

fn render_single_toon_tile(
    scene: &SceneMesh,
    moved_scene: Option<&SceneMesh>,
    far_scene: Option<&SceneMesh>,
    far_metrics: Option<FarMetrics>,
    config: &ToonConfig,
    outlines: &[OutlineMesh],
    moved_outlines: Option<&[OutlineMesh]>,
    frame: SceneFrame,
    kind: TileKind,
    w: u32,
    h: u32,
    collect_diag: bool,
    simple_atlas: Option<&SimpleColorAtlas>,
) -> Result<(RenderedImage, Option<ToonViewDiagnostics>), String> {
    let ss = 2;
    let (mut img, diag) = match kind {
        TileKind::Parts => {
            let (p_img, _label) = render_parts_tile(scene, frame, w, h, ss);
            return Ok((p_img, None));
        }
        TileKind::Pattern => {
            return Ok((crate::cloth::render_pattern_single_tile(scene, w, h), None));
        }
        TileKind::Materials => {
            return Ok((crate::neutral::render_materials_tile(scene, w, h), None));
        }
        TileKind::Collision => {
            let cols = crate::collision::resolve_scene_colliders(scene);
            return Ok((crate::collision::render_collision_tile(scene, &cols, w, false), None));
        }
        TileKind::Lod => {
            let levels = scene
                .lod
                .as_ref()
                .map(|c| crate::lod::build_lod_chain(scene, c, far_scene))
                .unwrap_or_default();
            return Ok((crate::lod::render_lod_tile(&levels, w), None));
        }
        TileKind::Morphs => {
            return Ok((crate::morph::render_morphs_tile(scene, w, false), None));
        }
        TileKind::Atlas => {
            let (pbr, _) = crate::bake::bake_pbr_texture_set(
                scene,
                crate::style::BakeQuality::Draft,
                0.0,
                0,
            )?;
            let a_img = crate::painted::render_atlas_outline_tile(
                scene,
                &pbr.layout,
                &pbr.base_color_rgb,
                &pbr.mask_chart_id,
                pbr.size,
                w,
                h,
            );
            return Ok((a_img, None));
        }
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
            return Ok((flat.view.expect("single tile returns view"), None));
        }
        TileKind::Maps
        | TileKind::PbrFrontLeft
        | TileKind::PbrFront
        | TileKind::PbrLeft
        | TileKind::PbrBackRight
        | TileKind::PbrTop => {
            return Err(format!(
                "render: tile '{}' is only available in realistic PBR mode",
                kind.label()
            ));
        }
        TileKind::FrontLeft => render_toon_view_with_outlines_and_atlas(
            scene,
            outlines,
            config,
            frame,
            PbrCameraKind::Perspective {
                azimuth_deg: 35.0,
                elevation_deg: 30.0,
            },
            w,
            h,
            ss,
            None,
            &[0.0],
            false,
            collect_diag,
            simple_atlas,
        ),
        TileKind::Front => render_toon_view_with_outlines_and_atlas(
            scene,
            outlines,
            config,
            frame,
            PbrCameraKind::OrthoFront,
            w,
            h,
            ss,
            None,
            &[0.0],
            true,
            collect_diag,
            simple_atlas,
        ),
        TileKind::Left => render_toon_view_with_outlines_and_atlas(
            scene,
            outlines,
            config,
            frame,
            PbrCameraKind::OrthoLeft,
            w,
            h,
            ss,
            None,
            &[0.0],
            true,
            collect_diag,
            simple_atlas,
        ),
        TileKind::BackRight => render_toon_view_with_outlines_and_atlas(
            scene,
            outlines,
            config,
            frame,
            PbrCameraKind::Perspective {
                azimuth_deg: 215.0,
                elevation_deg: 30.0,
            },
            w,
            h,
            ss,
            None,
            &[0.0],
            false,
            collect_diag,
            simple_atlas,
        ),
        TileKind::Top => render_toon_view_with_outlines_and_atlas(
            scene,
            outlines,
            config,
            frame,
            PbrCameraKind::OrthoTop,
            w,
            h,
            ss,
            None,
            &[0.0],
            false,
            collect_diag,
            simple_atlas,
        ),
        TileKind::MovedFrontLeft => {
            let mscene = moved_scene.unwrap_or(scene);
            let mout = moved_outlines.unwrap_or(outlines);
            render_toon_view_with_outlines_and_atlas(
                mscene,
                mout,
                config,
                frame,
                PbrCameraKind::Perspective {
                    azimuth_deg: 35.0,
                    elevation_deg: 30.0,
                },
                w,
                h,
                ss,
                None,
                &[0.0],
                false,
                collect_diag,
                simple_atlas,
            )
        }
        TileKind::MovedLeft => {
            let mscene = moved_scene.unwrap_or(scene);
            let mout = moved_outlines.unwrap_or(outlines);
            render_toon_view_with_outlines_and_atlas(
                mscene,
                mout,
                config,
                frame,
                PbrCameraKind::OrthoLeft,
                w,
                h,
                ss,
                None,
                &[0.0],
                true,
                collect_diag,
                simple_atlas,
            )
        }
        TileKind::CutFrontLeft => render_toon_view_with_outlines_and_atlas(
            scene,
            outlines,
            config,
            frame,
            PbrCameraKind::Perspective {
                azimuth_deg: 35.0,
                elevation_deg: 30.0,
            },
            w,
            h,
            ss,
            scene.cutaway,
            &[0.0],
            false,
            collect_diag,
            simple_atlas,
        ),
        TileKind::CutTop => render_toon_view_with_outlines_and_atlas(
            scene,
            outlines,
            config,
            frame,
            PbrCameraKind::OrthoTop,
            w,
            h,
            ss,
            scene.cutaway,
            &[0.0],
            false,
            collect_diag,
            simple_atlas,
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
            render_toon_view_with_outlines_and_atlas(
                scene,
                outlines,
                config,
                tiled_frame,
                PbrCameraKind::Perspective {
                    azimuth_deg: 35.0,
                    elevation_deg: 28.0,
                },
                w,
                h,
                ss,
                None,
                &[-tl, 0.0, tl],
                false,
                false,
                simple_atlas,
            )
        }
    };

    draw_badge_label(&mut img.rgb, w as usize, h as usize, 8, 8, kind.label());
    Ok((img, diag))
}

// ---------------------------------------------------------------------------
// Internal math & drawing helpers
// ---------------------------------------------------------------------------

fn clip_tri_below_y_with_uv(
    v: [Vec3; 3],
    n: [Vec3; 3],
    vc: Option<[[f32; 3]; 3]>,
    uv: [[f64; 2]; 3],
    cut_y: f64,
) -> Vec<([Vec3; 3], [Vec3; 3], Option<[[f32; 3]; 3]>, [[f64; 2]; 3])> {
    let inside = [v[0].y <= cut_y, v[1].y <= cut_y, v[2].y <= cut_y];
    let count = inside.iter().filter(|&&b| b).count();
    if count == 0 {
        return Vec::new();
    }
    if count == 3 {
        return vec![(v, n, vc, uv)];
    }
    let lerp_v = |a: usize, b: usize| -> (Vec3, Vec3, Option<[f32; 3]>, [f64; 2]) {
        let dy = v[b].y - v[a].y;
        let t = if dy.abs() > 1e-12 {
            ((cut_y - v[a].y) / dy).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let pv = v[a].add(v[b].sub(v[a]).scale(t));
        let pn = n[a].add(n[b].sub(n[a]).scale(t)).normalize();
        let pc = vc.map(|arr| {
            let tf = t as f32;
            [
                arr[a][0] + (arr[b][0] - arr[a][0]) * tf,
                arr[a][1] + (arr[b][1] - arr[a][1]) * tf,
                arr[a][2] + (arr[b][2] - arr[a][2]) * tf,
            ]
        });
        let puv = [
            uv[a][0] + (uv[b][0] - uv[a][0]) * t,
            uv[a][1] + (uv[b][1] - uv[a][1]) * t,
        ];
        (pv, pn, pc, puv)
    };

    let mut poly_v = Vec::with_capacity(4);
    let mut poly_n = Vec::with_capacity(4);
    let mut poly_c = Vec::with_capacity(4);
    let mut poly_uv = Vec::with_capacity(4);
    for i in 0..3 {
        let j = (i + 1) % 3;
        if inside[i] {
            poly_v.push(v[i]);
            poly_n.push(n[i]);
            poly_uv.push(uv[i]);
            if let Some(arr) = vc {
                poly_c.push(arr[i]);
            }
            if !inside[j] {
                let (iv, in_, ic, iuv) = lerp_v(i, j);
                poly_v.push(iv);
                poly_n.push(in_);
                poly_uv.push(iuv);
                if let Some(c) = ic {
                    poly_c.push(c);
                }
            }
        } else if inside[j] {
            let (iv, in_, ic, iuv) = lerp_v(i, j);
            poly_v.push(iv);
            poly_n.push(in_);
            poly_uv.push(iuv);
            if let Some(c) = ic {
                poly_c.push(c);
            }
        }
    }

    if poly_v.len() == 3 {
        let c3 = if vc.is_some() {
            Some([poly_c[0], poly_c[1], poly_c[2]])
        } else {
            None
        };
        vec![(
            [poly_v[0], poly_v[1], poly_v[2]],
            [poly_n[0], poly_n[1], poly_n[2]],
            c3,
            [poly_uv[0], poly_uv[1], poly_uv[2]],
        )]
    } else if poly_v.len() == 4 {
        let (c0, c1) = if vc.is_some() {
            (
                Some([poly_c[0], poly_c[1], poly_c[2]]),
                Some([poly_c[0], poly_c[2], poly_c[3]]),
            )
        } else {
            (None, None)
        };
        vec![
            (
                [poly_v[0], poly_v[1], poly_v[2]],
                [poly_n[0], poly_n[1], poly_n[2]],
                c0,
                [poly_uv[0], poly_uv[1], poly_uv[2]],
            ),
            (
                [poly_v[0], poly_v[2], poly_v[3]],
                [poly_n[0], poly_n[2], poly_n[3]],
                c1,
                [poly_uv[0], poly_uv[2], poly_uv[3]],
            ),
        ]
    } else {
        Vec::new()
    }
}

fn ortho_grid_color_lin(ro: Vec3, cam_kind: PbrCameraKind, bg: [f32; 3]) -> [f32; 3] {
    let u = match cam_kind {
        PbrCameraKind::OrthoFront => ro.x,
        PbrCameraKind::OrthoLeft => ro.z,
        _ => 0.0,
    };
    let y = ro.y;
    if y.abs() < 0.008 {
        return [0.16, 0.17, 0.20];
    }
    let du1 = (u - u.round()).abs();
    let dy1 = (y - y.round()).abs();
    if du1 < 0.006 || dy1 < 0.006 {
        return [bg[0] * 0.72, bg[1] * 0.73, bg[2] * 0.75];
    }
    let du10 = (u * 10.0 - (u * 10.0).round()).abs() * 0.1;
    let dy10 = (y * 10.0 - (y * 10.0).round()).abs() * 0.1;
    if du10 < 0.004 || dy10 < 0.004 {
        return [bg[0] * 0.88, bg[1] * 0.88, bg[2] * 0.90];
    }
    bg
}

fn blit_image(
    dst: &mut [u8],
    dst_w: usize,
    dst_h: usize,
    x0: usize,
    y0: usize,
    src: &RenderedImage,
) {
    let sw = src.width as usize;
    let sh = src.height as usize;
    for y in 0..sh {
        let dy = y0 + y;
        if dy >= dst_h {
            break;
        }
        let copy_w = sw.min(dst_w.saturating_sub(x0));
        let s_off = y * sw * 3;
        let d_off = (dy * dst_w + x0) * 3;
        dst[d_off..d_off + copy_w * 3].copy_from_slice(&src.rgb[s_off..s_off + copy_w * 3]);
    }
}

fn draw_badge_label(rgb: &mut [u8], w: usize, h: usize, x0: usize, y0: usize, text: &str) {
    let bw = text.len() * 8 + 8;
    let bh = 14;
    for dy in 0..bh {
        let y = y0 + dy;
        if y >= h {
            break;
        }
        for dx in 0..bw {
            let x = x0 + dx;
            if x >= w {
                break;
            }
            let p = (y * w + x) * 3;
            rgb[p] = ((rgb[p] as u16) * 2 + 28 * 3) as u8 / 5;
            rgb[p + 1] = ((rgb[p + 1] as u16) * 2 + 30 * 3) as u8 / 5;
            rgb[p + 2] = ((rgb[p + 2] as u16) * 2 + 34 * 3) as u8 / 5;
        }
    }
    draw_label_rgb(rgb, w, h, x0 + 4, y0 + 3, text, [240, 242, 245]);
}

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn normalize3(a: [f32; 3]) -> [f32; 3] {
    let len = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    if len > 1e-8 {
        [a[0] / len, a[1] / len, a[2] / len]
    } else {
        [0.0, 1.0, 0.0]
    }
}

#[inline]
fn smoothstep_f32(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Render a cel-shaded toon labelled lineup image for seeds or forms from `view` (`Front`,
/// `FrontLeft`, or `Top`), optionally flanking each cell with copies of `tiled_flank` at
/// `-tile_len` and `+tile_len`.
pub fn render_toon_labeled_lineup_with_view(
    items: &[(String, &SceneMesh)],
    tiled_flank: Option<(&SceneMesh, f64)>,
    view: LineupView,
) -> Result<RenderedImage, String> {
    if items.is_empty() {
        return Err("render_lineup: at least one scene is required".to_string());
    }

    let owned_tiled: Option<Vec<(String, SceneMesh)>> =
        tiled_flank.map(|(flank_scene, tile_len)| {
            items
                .iter()
                .map(|(label, sc)| (label.clone(), build_tiled_scene(sc, flank_scene, tile_len)))
                .collect()
        });
    let effective_items: Vec<(String, &SceneMesh)> = match owned_tiled.as_ref() {
        Some(ts) => ts.iter().map(|(l, s)| (l.clone(), s)).collect(),
        None => items.to_vec(),
    };

    let configs: Vec<ToonConfig> = effective_items
        .iter()
        .map(|(_, sc)| sc.toon.clone().unwrap_or_default())
        .collect();
    let outlines_per_cell: Vec<Vec<OutlineMesh>> = effective_items
        .iter()
        .zip(configs.iter())
        .map(|((_, sc), cfg)| build_outline_scene(sc, cfg))
        .collect();

    let has_any_dep = effective_items.iter().any(|(_, sc)| {
        sc.meshes
            .iter()
            .any(|pm| pm.materials.iter().any(|m| !m.deposits.is_empty() || !m.layers.is_empty()))
    });
    let owned_deposited: Option<Vec<(String, SceneMesh)>> = if has_any_dep {
        Some(
            effective_items
                .iter()
                .map(|(label, sc)| {
                    let mut cloned = (*sc).clone();
                    crate::deposits::apply_toon_deposits_to_scene(&mut cloned);
                    crate::layers::apply_layers_to_scene(&mut cloned, true);
                    (label.clone(), cloned)
                })
                .collect(),
        )
    } else {
        None
    };
    let effective_items: Vec<(String, &SceneMesh)> = match owned_deposited.as_ref() {
        Some(ds) => ds.iter().map(|(l, s)| (l.clone(), s)).collect(),
        None => effective_items,
    };

    // Compute one shared SceneFrame across all cells so scale and ground line match cleanly.
    let mut combined_bounds = effective_items[0].1.bounds;
    let mut min_y = 0.0_f64;
    let mut max_y = 0.25_f64;
    let mut max_w = 0.25_f64;
    let mut max_d = 0.25_f64;
    for (_, sc) in &effective_items {
        let b = sc.bounds;
        combined_bounds = combined_bounds.union(b);
        let (w, _, d) = b.size();
        if b.min.y < min_y {
            min_y = b.min.y;
        }
        if b.max.y > max_y {
            max_y = b.max.y;
        }
        if w > max_w {
            max_w = w;
        }
        if d > max_d {
            max_d = d;
        }
    }

    let cell_w: u32 = 512;
    let cell_h: u32 = 512;
    let half_fov = (30.0_f64 * 0.5).to_radians();
    let tan_half_fov = half_fov.tan();

    let (shared_frame, cam_kind, show_grid) = match view {
        LineupView::Front => {
            let cy = 0.5 * (min_y + max_y);
            let span = (max_y - min_y).max(max_w).max(0.25);
            let half_ext = (span * 0.5 * 1.16).max(0.15);
            let radius = (0.5 * span).max(0.10);
            let distance = (half_ext / tan_half_fov).max(radius * 2.5);
            (
                SceneFrame {
                    target: Vec3::new(0.0, cy, 0.0),
                    radius,
                    distance,
                    tan_half_fov,
                    ortho_half_extent: half_ext,
                },
                PbrCameraKind::OrthoFront,
                true,
            )
        }
        LineupView::Top => {
            let cx = 0.5 * (combined_bounds.min.x + combined_bounds.max.x);
            let cz = 0.5 * (combined_bounds.min.z + combined_bounds.max.z);
            let span = max_w.max(max_d).max(0.25);
            let half_ext = (span * 0.5 * 1.16).max(0.15);
            let radius = (0.5 * span).max(0.10);
            let distance = (half_ext / tan_half_fov).max(radius * 2.5);
            (
                SceneFrame {
                    target: Vec3::new(cx, 0.5 * (min_y + max_y), cz),
                    radius,
                    distance,
                    tan_half_fov,
                    ortho_half_extent: half_ext,
                },
                PbrCameraKind::OrthoTop,
                true,
            )
        }
        LineupView::FrontLeft => {
            let target = Vec3::new(
                0.5 * (combined_bounds.min.x + combined_bounds.max.x),
                0.5 * (min_y + max_y),
                0.5 * (combined_bounds.min.z + combined_bounds.max.z),
            );
            let mut radius_sq = 0.0_f64;
            for (_, sc) in &effective_items {
                for m in &sc.meshes {
                    for tri in &m.triangles {
                        for v in &tri.v {
                            let d2 = v.sub(target).length_sq();
                            if d2 > radius_sq {
                                radius_sq = d2;
                            }
                        }
                    }
                }
            }
            let radius = radius_sq.sqrt().max(0.05);
            let distance = (radius / half_fov.sin()) * 1.12;
            (
                SceneFrame {
                    target,
                    radius,
                    distance,
                    tan_half_fov,
                    ortho_half_extent: distance * tan_half_fov,
                },
                PbrCameraKind::Perspective {
                    azimuth_deg: 35.0,
                    elevation_deg: 30.0,
                },
                false,
            )
        }
    };

    let n_cells = effective_items.len();
    let slots: Mutex<Vec<Option<(String, RenderedImage)>>> =
        Mutex::new((0..n_cells).map(|_| None).collect());
    let next_idx = AtomicUsize::new(0);
    let n_workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, TOON_MAX_THREADS)
        .min(n_cells);

    std::thread::scope(|s| {
        let items_ref = &effective_items;
        let cfgs_ref = &configs;
        let outlines_ref = &outlines_per_cell;
        let slots_ref = &slots;
        let next_ref = &next_idx;
        for _ in 0..n_workers {
            s.spawn(move || loop {
                let idx = next_ref.fetch_add(1, Ordering::Relaxed);
                if idx >= n_cells {
                    break;
                }
                let (label, sc) = &items_ref[idx];
                let (img, _) = render_toon_view_with_outlines(
                    sc,
                    &outlines_ref[idx],
                    &cfgs_ref[idx],
                    shared_frame,
                    cam_kind,
                    cell_w,
                    cell_h,
                    2,
                    None,
                    &[0.0],
                    show_grid,
                    false,
                );
                slots_ref.lock().unwrap()[idx] = Some((label.clone(), img));
            });
        }
    });

    let rendered: Vec<(String, RenderedImage)> = slots
        .into_inner()
        .unwrap()
        .into_iter()
        .map(|opt| opt.expect("all lineup cells rendered"))
        .collect();
    Ok(compose_lineup_strip(&rendered, cell_w, cell_h))
}
