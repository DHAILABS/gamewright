//! Slice 11: Optical surfaces — glass, frosted glass, liquids, lacquer clearcoat, and alpha cut-outs.
//!
//! Kept in a dedicated module so parallel worktrees merge cleanly and non-optical assets remain
//! byte-for-byte identical to Slice 8.

use std::collections::BTreeSet;

use serde_json::{json, Value};

use crate::atlas::AtlasLayout;
use crate::bake::PbrTextureSet;
use crate::checks::{CheckOutput, ReportIssue};
use crate::material::{BaseMaterial, MaterialSpec};
use crate::math::{round4, validate_and_triangulate_polygon, Vec3};
use crate::pbr::{aces_filmic_rgb, StudioIbl, KEY_LIGHT_DIR, KEY_LIGHT_RADIANCE, PBR_EXPOSURE};
use crate::scene::{PartMesh, SceneMesh};

/// Minimum allowed thickness for `glass` and `frosted_glass` parts (2 mm).
pub const GLASS_MIN_THICKNESS_M: f64 = 0.002;

/// Maximum allowed sRGB RMS deviation between cutout edge texels and interior solid texels.
pub const CUTOUT_FRINGE_MAX_DIFF: f64 = 0.12;

/// Minimum fraction of a tile's pixel area for a transparent part to be considered "large"
/// by `transparent_inside`.
pub const TRANSPARENT_LARGE_FRAC: f64 = 0.015;

/// Minimum fraction of a large transparent part's pixels that must have another part behind them
/// in at least one view where it is large.
pub const TRANSPARENT_BEHIND_MIN_FRAC: f64 = 0.03;

// ---------------------------------------------------------------------------
// Cut-out patterns (`alphaMode: MASK`, `doubleSided: true`)
// ---------------------------------------------------------------------------

/// Procedural or custom-polygon alpha cut-out pattern baked into `baseColorTexture` alpha.
#[derive(Debug, Clone, PartialEq)]
pub enum CutoutPattern {
    /// Circular perforations on a regular grid (`holes`).
    Holes,
    /// Staggered rounded ventilation slots (`slots`).
    Slots,
    /// Orthogonal bar grille with open square apertures (`grille`).
    Grille,
    /// Diagonal 45-degree crisscross diamond fretwork (`lattice`).
    Lattice,
    /// User-supplied 2D simple polygon mapped onto `[0, 1] x [0, 1]` (`mw.cutout_from(...)`).
    Custom {
        /// Normalized polygon vertices in `[0, 1] x [0, 1]` (`y` pointing up).
        points: Vec<[f64; 2]>,
        /// When `false` (default), inside the polygon is solid (`alpha = 1`) and outside is cut out.
        /// When `true`, inside the polygon is punched out as a hole (`alpha = 0`).
        invert: bool,
        /// When `true`, tiles in world-metre space; when `false` (default), maps across each face.
        tile: bool,
    },
    /// Slice 24: fur, hair or feather strands drawn into a card part's chart (`body.fur(...)`).
    Strands(Box<crate::cards::StrandSheet>),
}

impl CutoutPattern {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "holes" => Ok(Self::Holes),
            "slots" => Ok(Self::Slots),
            "grille" => Ok(Self::Grille),
            "lattice" => Ok(Self::Lattice),
            _ => Err(format!(
                "cutout: unknown cutout pattern {raw:?}; valid patterns are 'holes', 'slots', 'grille', 'lattice' or mw.cutout_from(outline_points)"
            )),
        }
    }

    /// Build a validated custom cutout pattern from a 2D simple polygon.
    ///
    /// Coordinates already inside `[0, 1] x [0, 1]` are preserved directly; centred coordinates
    /// containing negative values (such as `mw.circle(0.35)` or `mw.rect(0.6, 0.6)`) are shifted
    /// by `(+0.5, +0.5)` and scaled only if they exceed `[0, 1]`.
    pub fn from_outline(
        outline: &[(f64, f64)],
        invert: bool,
        tile: bool,
    ) -> Result<Self, String> {
        // Reuse core simple-polygon validator (checks >= 3 points, finite, non-zero area, no crossings).
        let _ = validate_and_triangulate_polygon(outline)?;

        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for &(x, y) in outline {
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }

        let in_unit = min_x >= 0.0 && max_x <= 1.0 && min_y >= 0.0 && max_y <= 1.0;
        let points: Vec<[f64; 2]> = if in_unit {
            outline.iter().map(|&(x, y)| [x, y]).collect()
        } else {
            let max_abs = min_x
                .abs()
                .max(max_x.abs())
                .max(min_y.abs())
                .max(max_y.abs());
            if min_x < 0.0 || min_y < 0.0 {
                // Centred coordinates (e.g. mw.circle / mw.rect): map (0, 0) -> (0.5, 0.5).
                let s = if max_abs > 0.5 { 0.45 / max_abs } else { 1.0 };
                outline
                    .iter()
                    .map(|&(x, y)| [0.5 + x * s, 0.5 + y * s])
                    .collect()
            } else {
                // Positive coordinates larger than 1.0: fit into [0.05, 0.95] preserving aspect.
                let span = (max_x - min_x).max(max_y - min_y).max(1e-9);
                let cx = 0.5 * (min_x + max_x);
                let cy = 0.5 * (min_y + max_y);
                let s = 0.90 / span;
                outline
                    .iter()
                    .map(|&(x, y)| [0.5 + (x - cx) * s, 0.5 + (y - cy) * s])
                    .collect()
            }
        };

        Ok(Self::Custom {
            points,
            invert,
            tile,
        })
    }

    pub fn kind_str(&self) -> &'static str {
        match self {
            Self::Holes => "holes",
            Self::Slots => "slots",
            Self::Grille => "grille",
            Self::Lattice => "lattice",
            Self::Custom { .. } => "custom",
            Self::Strands(_) => "strands",
        }
    }

    /// Alpha in `[0, 255]`: strands are graded at their edges (and drawn as broader strokes when
    /// `painted`); every other pattern is 255 where solid and 0 where cut out.
    pub fn alpha_u8_for(&self, u_m: f64, v_m: f64, nu: f64, nv_up: f64, scale: f64, painted: bool) -> u8 {
        match self {
            Self::Strands(sheet) => sheet.alpha_u8(nu, nv_up, painted),
            _ => {
                if self.is_solid(u_m, v_m, nu, nv_up, scale) {
                    255
                } else {
                    0
                }
            }
        }
    }

    /// Evaluate alpha mask at world-metre UV `(u_m, v_m)` and chart-normalized `(nu, nv_up)` in `[0, 1]^2`.
    /// Returns `true` for solid opaque material (`alpha = 255`) and `false` for cut-out hole (`alpha = 0`).
    pub fn is_solid(&self, u_m: f64, v_m: f64, nu: f64, nv_up: f64, scale: f64) -> bool {
        let s = scale.max(1e-3);
        match self {
            Self::Holes => {
                // Repeating circular holes on a 24 mm * scale pitch (hole radius = 31% of pitch).
                let cell = 0.024 * s;
                let gx = (u_m / cell).rem_euclid(1.0) - 0.5;
                let gy = (v_m / cell).rem_euclid(1.0) - 0.5;
                gx * gx + gy * gy >= 0.31 * 0.31
            }
            Self::Slots => {
                // Staggered rounded ventilation slots (pitch 44 mm x 20 mm * scale).
                let cell_u = 0.044 * s;
                let cell_v = 0.020 * s;
                let row = (v_m / cell_v).floor() as i64;
                let stagger = if row.rem_euclid(2) != 0 { 0.5 } else { 0.0 };
                let fx = ((u_m / cell_u) + stagger).rem_euclid(1.0) - 0.5;
                let fy = (v_m / cell_v).rem_euclid(1.0) - 0.5;
                // Capsule SDF in normalized cell coordinates: half-len 0.24 along U, radius 0.22 along V.
                let px = fx * (cell_u / cell_v);
                let py = fy;
                let half_seg = 0.26 * (cell_u / cell_v);
                let rad = 0.23;
                let clamped_x = px.clamp(-half_seg, half_seg);
                let dist_sq = (px - clamped_x).powi(2) + py * py;
                dist_sq >= rad * rad
            }
            Self::Grille => {
                // Crisp orthogonal bar grille (28 mm * scale cell, solid bars 26% of cell width).
                let cell = 0.028 * s;
                let fx = (u_m / cell).rem_euclid(1.0);
                let fy = (v_m / cell).rem_euclid(1.0);
                let half_bar = 0.13;
                let on_u_bar = fx < half_bar || fx > 1.0 - half_bar;
                let on_v_bar = fy < half_bar || fy > 1.0 - half_bar;
                on_u_bar || on_v_bar
            }
            Self::Lattice => {
                // 45-degree crisscross diamond fretwork (36 mm * scale diagonal spacing).
                let cell = 0.036 * s;
                let d1 = ((u_m + v_m) / cell).rem_euclid(1.0);
                let d2 = ((u_m - v_m) / cell).rem_euclid(1.0);
                let half_bar = 0.14;
                let on_d1 = d1 < half_bar || d1 > 1.0 - half_bar;
                let on_d2 = d2 < half_bar || d2 > 1.0 - half_bar;
                on_d1 || on_d2
            }
            Self::Custom {
                points,
                invert,
                tile,
            } => {
                let (qx, qy) = if *tile {
                    let cell = 0.060 * s;
                    ((u_m / cell).rem_euclid(1.0), (v_m / cell).rem_euclid(1.0))
                } else {
                    // Map across the face, applying optional scale around (0.5, 0.5).
                    let inv_s = 1.0 / s;
                    (0.5 + (nu - 0.5) * inv_s, 0.5 + (nv_up - 0.5) * inv_s)
                };
                let inside = point_in_polygon_2d(qx, qy, points);
                if *invert {
                    !inside
                } else {
                    inside
                }
            }
            Self::Strands(sheet) => sheet.alpha_u8(nu, nv_up, false) >= 128,
        }
    }

    pub fn hash_into(&self, h: &mut u64) {
        fn mix(h: &mut u64, v: u64) {
            *h = (*h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            *h ^= *h >> 30;
        }
        match self {
            Self::Holes => mix(h, 0xC001),
            Self::Slots => mix(h, 0xC002),
            Self::Grille => mix(h, 0xC003),
            Self::Lattice => mix(h, 0xC004),
            Self::Custom {
                points,
                invert,
                tile,
            } => {
                mix(h, 0xC005);
                mix(h, *invert as u64);
                mix(h, *tile as u64);
                mix(h, points.len() as u64);
                for p in points {
                    mix(h, (p[0] * 100000.0).round() as i64 as u64);
                    mix(h, (p[1] * 100000.0).round() as i64 as u64);
                }
            }
            Self::Strands(sheet) => sheet.hash_into(h),
        }
    }
}

/// Deterministic ray-casting point-in-polygon test in 2D.
fn point_in_polygon_2d(px: f64, py: f64, poly: &[[f64; 2]]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let xi = poly[i][0];
        let yi = poly[i][1];
        let xj = poly[j][0];
        let yj = poly[j][1];
        let intersects =
            ((yi > py) != (yj > py)) && (px < (xj - xi) * (py - yi) / (yj - yi) + xi);
        if intersects {
            inside = !inside;
        }
        j = i;
    }
    inside
}

// ---------------------------------------------------------------------------
// Optical material properties & part thickness estimation
// ---------------------------------------------------------------------------

/// Resolved optical parameters for a transparent/lacquered/cutout material on a specific part.
#[derive(Debug, Clone, Copy)]
pub struct OpticalMaterialProps {
    pub is_transparent: bool,
    pub is_frosted: bool,
    pub is_liquid: bool,
    pub is_cutout: bool,
    pub ior: f32,
    pub clarity: f32,
    pub thickness_m: f32,
    pub fallback_alpha: f32,
    pub transmission_factor: f32,
    pub attenuation_distance: f32,
    pub attenuation_color: [f32; 3],
    pub clearcoat_factor: f32,
    pub clearcoat_roughness: f32,
}

impl OpticalMaterialProps {
    pub fn from_material(mat: &MaterialSpec, thickness_m: f64) -> Self {
        let is_transparent = mat.is_transparent();
        let is_frosted = mat.base == BaseMaterial::FrostedGlass;
        let is_liquid = mat.base == BaseMaterial::Liquid;
        let is_cutout = mat.is_cutout();
        let clarity = mat.effective_clarity().clamp(0.0, 1.0) as f32;
        let ior = mat.ior();
        let thick = thickness_m.clamp(0.0005, 2.0) as f32;
        let base_lin = mat.effective_base_linear();

        // Colour saturation / absorption measure: darker or strongly coloured tints raise alpha fallback slightly.
        let min_ch = base_lin[0].min(base_lin[1]).min(base_lin[2]).clamp(0.0, 1.0);
        let tint_abs = (1.0 - min_ch).clamp(0.0, 1.0);

        let fallback_alpha = if !is_transparent {
            1.0
        } else if is_frosted {
            ((1.0 - clarity) * 0.65 + 0.30 + tint_abs * 0.10).clamp(0.28, 0.90)
        } else if is_liquid {
            ((1.0 - clarity) * 0.72 + 0.28 + tint_abs * 0.16).clamp(0.24, 0.95)
        } else {
            // Clear / tinted glass: translucent fallback readable in Godot Compatibility renderer
            ((1.0 - clarity) * 0.68 + 0.18 + tint_abs * 0.14).clamp(0.16, 0.88)
        };

        let transmission_factor = if !is_transparent {
            0.0
        } else if is_frosted {
            (0.45 + 0.45 * clarity).clamp(0.15, 0.90)
        } else if is_liquid {
            (0.08 + 0.88 * clarity).clamp(0.05, 0.96)
        } else {
            (0.35 + 0.63 * clarity).clamp(0.20, 0.98)
        };

        // Attenuation colour & distance for KHR_materials_volume (Beer-Lambert tinting by thickness).
        let atten_color = [
            base_lin[0].clamp(0.06, 0.99),
            base_lin[1].clamp(0.06, 0.99),
            base_lin[2].clamp(0.06, 0.99),
        ];
        let atten_dist = if is_liquid {
            (thick * (0.35 + 2.6 * clarity)).clamp(0.008, 1.5)
        } else {
            (thick * (1.2 + 8.0 * clarity)).clamp(0.015, 2.5)
        };

        let clearcoat_factor = mat.clearcoat_factor();
        let clearcoat_roughness = mat.clearcoat_roughness();

        // Slice 32: a parametric base states its own transmission, thickness and attenuation.
        if let Some(p) = mat.principled.as_ref().filter(|_| is_transparent) {
            let thick_p = if p.thickness > 0.0 { (p.thickness as f32).clamp(0.0005, 2.0) } else { thick };
            let att = p.attenuation_linear();
            return Self {
                is_transparent,
                is_frosted,
                is_liquid,
                is_cutout,
                ior,
                clarity,
                thickness_m: thick_p,
                fallback_alpha,
                transmission_factor: (p.transmission as f32).clamp(0.0, 1.0),
                attenuation_distance: (thick_p * (1.0 + 6.0 * clarity)).clamp(0.005, 2.5),
                attenuation_color: [att[0].clamp(0.06, 0.99), att[1].clamp(0.06, 0.99), att[2].clamp(0.06, 0.99)],
                clearcoat_factor,
                clearcoat_roughness,
            };
        }

        Self {
            is_transparent,
            is_frosted,
            is_liquid,
            is_cutout,
            ior,
            clarity,
            thickness_m: thick,
            fallback_alpha,
            transmission_factor,
            attenuation_distance: atten_dist,
            attenuation_color: atten_color,
            clearcoat_factor,
            clearcoat_roughness,
        }
    }
}

/// Estimate the physical wall/volume thickness (in metres) of a part mesh by casting inward rays
/// along `-tri.normal` from triangle centroids against the part's own triangles.
///
/// Handles both solid panes/volumes (e.g. a 5 mm glass pane or a liquid cylinder) and hollow
/// shelled vessels (e.g. `lathe(..., wall=0.004)` where AABB width is large but wall is 4 mm).
pub fn estimate_part_thickness_m(pm: &PartMesh) -> f64 {
    let (sx, sy, sz) = pm.bounds.size();
    let min_aabb = sx.min(sy).min(sz).max(0.0);
    if pm.triangles.is_empty() {
        return min_aabb;
    }

    // Sample up to 96 evenly spaced triangles (fast even on high-detail smooth lathes).
    let n = pm.triangles.len();
    let step = (n / 96).max(1);
    let mut samples: Vec<(f64, f64)> = Vec::with_capacity(n.min(96)); // (thickness, area)

    for ti in (0..n).step_by(step) {
        let tri = &pm.triangles[ti];
        let e1 = tri.v[1].sub(tri.v[0]);
        let e2 = tri.v[2].sub(tri.v[0]);
        let area = 0.5 * e1.cross(e2).length();
        if area < 1e-10 {
            continue;
        }
        let centroid = tri.v[0].add(tri.v[1]).add(tri.v[2]).scale(1.0 / 3.0);
        let dir = tri.normal.scale(-1.0);
        let eps = 1e-5;
        let orig = centroid.add(dir.scale(eps));

        let mut best_t = f64::INFINITY;
        for (oi, other) in pm.triangles.iter().enumerate() {
            if oi == ti {
                continue;
            }
            // Only accept an opposing wall/back face (normal pointing roughly opposite to start face).
            if other.normal.dot(tri.normal) > -0.25 {
                continue;
            }
            if let Some(t) = ray_tri_hit_f64(orig, dir, other.v) {
                let total_t = t + eps;
                if total_t > 5e-5 && total_t < best_t {
                    best_t = total_t;
                }
            }
        }
        if best_t.is_finite() {
            samples.push((best_t, area));
        }
    }

    if samples.is_empty() {
        return min_aabb;
    }

    // Area-weighted 20th percentile: catches thin walls of hollow bottles and main flat faces of panes
    // without being skewed by side-edge rays spanning the length of a pane or degenerate slivers.
    samples.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total_area: f64 = samples.iter().map(|s| s.1).sum();
    let target = total_area * 0.20;
    let mut acc = 0.0;
    for &(thick, area) in &samples {
        acc += area;
        if acc >= target {
            return thick;
        }
    }
    samples[0].0
}

#[inline]
fn ray_tri_hit_f64(orig: Vec3, dir: Vec3, v: [Vec3; 3]) -> Option<f64> {
    let e1 = v[1].sub(v[0]);
    let e2 = v[2].sub(v[0]);
    let pvec = dir.cross(e2);
    let det = e1.dot(pvec);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv_det = 1.0 / det;
    let tvec = orig.sub(v[0]);
    let u = tvec.dot(pvec) * inv_det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let qvec = tvec.cross(e1);
    let v_bary = dir.dot(qvec) * inv_det;
    if v_bary < 0.0 || u + v_bary > 1.0 {
        return None;
    }
    let t = e2.dot(qvec) * inv_det;
    if t >= 0.0 {
        Some(t)
    } else {
        None
    }
}

/// Quick scene-level query helpers for zero-overhead fast paths on non-optical assets.
pub fn scene_has_transparent(scene: &SceneMesh) -> bool {
    scene
        .meshes
        .iter()
        .any(|pm| pm.materials.iter().any(|m| m.is_transparent()))
}

pub fn scene_has_cutout(scene: &SceneMesh) -> bool {
    scene
        .meshes
        .iter()
        .any(|pm| pm.materials.iter().any(|m| m.is_cutout()))
}

pub fn scene_has_lacquer(scene: &SceneMesh) -> bool {
    scene
        .meshes
        .iter()
        .any(|pm| pm.materials.iter().any(|m| m.has_clearcoat()))
}

pub fn scene_has_optical_features(scene: &SceneMesh) -> bool {
    scene_has_transparent(scene) || scene_has_cutout(scene) || scene_has_lacquer(scene)
}

pub fn part_is_transparent(pm: &PartMesh) -> bool {
    pm.materials.iter().any(|m| m.is_transparent())
}

pub fn part_is_glass(pm: &PartMesh) -> bool {
    pm.materials.iter().any(|m| m.base.is_glass())
}

pub fn part_is_cutout(pm: &PartMesh) -> bool {
    pm.materials.iter().any(|m| m.is_cutout())
}

// ---------------------------------------------------------------------------
// Alpha mip pyramid & cut-out RGB dilation under alpha (zero edge fringe!)
// ---------------------------------------------------------------------------

/// Single-channel mipmap pyramid for cut-out alpha (`0.0..=1.0`).
#[derive(Debug, Clone)]
pub struct AlphaMipLevel {
    pub width: u32,
    pub height: u32,
    pub data: Vec<f32>,
}

#[derive(Debug, Clone)]
pub struct AlphaMipChain {
    pub levels: Vec<AlphaMipLevel>,
}

impl AlphaMipChain {
    pub fn from_u8(width: u32, height: u32, alpha: &[u8]) -> Self {
        let inv = 1.0 / 255.0_f32;
        let mut cur: Vec<f32> = alpha.iter().map(|&a| a as f32 * inv).collect();
        let mut w = width;
        let mut h = height;
        let mut levels = vec![AlphaMipLevel {
            width: w,
            height: h,
            data: cur.clone(),
        }];
        while w > 1 || h > 1 {
            let nw = (w / 2).max(1);
            let nh = (h / 2).max(1);
            let mut next = vec![0.0_f32; (nw as usize) * (nh as usize)];
            for y in 0..nh {
                let sy0 = (y * 2).min(h - 1) as usize;
                let sy1 = (y * 2 + 1).min(h - 1) as usize;
                for x in 0..nw {
                    let sx0 = (x * 2).min(w - 1) as usize;
                    let sx1 = (x * 2 + 1).min(w - 1) as usize;
                    let a00 = cur[sy0 * (w as usize) + sx0];
                    let a10 = cur[sy0 * (w as usize) + sx1];
                    let a01 = cur[sy1 * (w as usize) + sx0];
                    let a11 = cur[sy1 * (w as usize) + sx1];
                    next[(y as usize) * (nw as usize) + (x as usize)] =
                        0.25 * (a00 + a10 + a01 + a11);
                }
            }
            w = nw;
            h = nh;
            cur = next;
            levels.push(AlphaMipLevel {
                width: w,
                height: h,
                data: cur.clone(),
            });
        }
        Self { levels }
    }

    #[inline]
    pub fn sample_trilinear(&self, u: f64, v: f64, lod: f32) -> f32 {
        let max_lod = (self.levels.len().saturating_sub(1)) as f32;
        let clamped_lod = if lod.is_finite() {
            lod.clamp(0.0, max_lod)
        } else {
            0.0
        };
        let l0 = clamped_lod.floor() as usize;
        let l1 = (l0 + 1).min(self.levels.len() - 1);
        let frac = clamped_lod - (l0 as f32);
        let a0 = sample_alpha_bilinear(&self.levels[l0], u, v);
        if l0 == l1 || frac <= 1e-4 {
            a0
        } else {
            let a1 = sample_alpha_bilinear(&self.levels[l1], u, v);
            a0 + (a1 - a0) * frac
        }
    }

    #[inline]
    pub fn sample_trilinear_repeat(&self, u: f64, v: f64, lod: f32) -> f32 {
        let max_lod = (self.levels.len().saturating_sub(1)) as f32;
        let clamped_lod = if lod.is_finite() {
            lod.clamp(0.0, max_lod)
        } else {
            0.0
        };
        let l0 = clamped_lod.floor() as usize;
        let l1 = (l0 + 1).min(self.levels.len() - 1);
        let frac = clamped_lod - (l0 as f32);
        let a0 = sample_alpha_bilinear_repeat(&self.levels[l0], u, v);
        if l0 == l1 || frac <= 1e-4 {
            a0
        } else {
            let a1 = sample_alpha_bilinear_repeat(&self.levels[l1], u, v);
            a0 + (a1 - a0) * frac
        }
    }
}

#[inline]
fn sample_alpha_bilinear_repeat(lvl: &AlphaMipLevel, u: f64, v: f64) -> f32 {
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

    let a00 = lvl.data[y0 * w + x0];
    let a10 = lvl.data[y0 * w + x1];
    let a01 = lvl.data[y1 * w + x0];
    let a11 = lvl.data[y1 * w + x1];

    let top = a00 + (a10 - a00) * tx;
    let bot = a01 + (a11 - a01) * tx;
    top + (bot - top) * ty
}

#[inline]
fn sample_alpha_bilinear(lvl: &AlphaMipLevel, u: f64, v: f64) -> f32 {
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

    let a00 = lvl.data[y0 * w + x0];
    let a10 = lvl.data[y0 * w + x1];
    let a01 = lvl.data[y1 * w + x0];
    let a11 = lvl.data[y1 * w + x1];

    let top = a00 + (a10 - a00) * tx;
    let bot = a01 + (a11 - a01) * tx;
    top + (bot - top) * ty
}

/// Dilate solid surface RGB (and ORM/normal) outward into `alpha < 128` cutout texels within each
/// chart so bilinear filtering and mipmaps across cutout boundaries never produce a white or black
/// fringe.
pub fn dilate_cutout_rgb_under_alpha(
    base_color: &mut [u8],
    orm: &mut [u8],
    normal: &mut [u8],
    alpha: &[u8],
    chart_ids: &[i32],
    s: usize,
    iterations: usize,
) {
    dilate_cutout_rgb_under_alpha_opt(
        base_color,
        Some(orm),
        Some(normal),
        alpha,
        chart_ids,
        s,
        iterations,
    );
}

/// Dilate solid surface RGB outward into `alpha < 128` cutout texels for single-map painted atlases.
pub fn dilate_cutout_single_rgb_under_alpha(
    base_color: &mut [u8],
    alpha: &[u8],
    chart_ids: &[i32],
    s: usize,
    iterations: usize,
) {
    dilate_cutout_rgb_under_alpha_opt(base_color, None, None, alpha, chart_ids, s, iterations);
}

fn dilate_cutout_rgb_under_alpha_opt(
    base_color: &mut [u8],
    mut orm: Option<&mut [u8]>,
    mut normal: Option<&mut [u8]>,
    alpha: &[u8],
    chart_ids: &[i32],
    s: usize,
    iterations: usize,
) {
    let n = s * s;
    let mut filled: Vec<bool> = (0..n).map(|i| chart_ids[i] >= 0 && alpha[i] >= 128).collect();
    let mut next_filled = filled.clone();
    let mut next_bc = base_color.to_vec();
    let mut next_orm = orm.as_deref().map(|b| b.to_vec());
    let mut next_nrm = normal.as_deref().map(|b| b.to_vec());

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
                let cid = chart_ids[idx];
                if cid < 0 || filled[idx] {
                    continue;
                }
                let mut bc_acc = [0_u32; 3];
                let mut orm_acc = [0_u32; 3];
                let mut nrm_acc = [0_u32; 3];
                let mut count = 0_u32;
                for &(dx, dy) in &offsets {
                    let nx = x as isize + dx;
                    let ny = y as isize + dy;
                    if nx < 0 || nx >= s as isize || ny < 0 || ny >= s as isize {
                        continue;
                    }
                    let nidx = (ny as usize) * s + (nx as usize);
                    if chart_ids[nidx] == cid && filled[nidx] {
                        let p = nidx * 3;
                        for c in 0..3 {
                            bc_acc[c] += base_color[p + c] as u32;
                        }
                        if let Some(ref orm_buf) = orm {
                            for c in 0..3 {
                                orm_acc[c] += orm_buf[p + c] as u32;
                            }
                        }
                        if let Some(ref nrm_buf) = normal {
                            for c in 0..3 {
                                nrm_acc[c] += nrm_buf[p + c] as u32;
                            }
                        }
                        count += 1;
                    }
                }
                if count > 0 {
                    let p = idx * 3;
                    for c in 0..3 {
                        next_bc[p + c] = ((bc_acc[c] + count / 2) / count) as u8;
                    }
                    if let Some(ref mut n_orm) = next_orm {
                        for c in 0..3 {
                            n_orm[p + c] = ((orm_acc[c] + count / 2) / count) as u8;
                        }
                    }
                    if let Some(ref mut n_nrm) = next_nrm {
                        for c in 0..3 {
                            n_nrm[p + c] = ((nrm_acc[c] + count / 2) / count) as u8;
                        }
                    }
                    next_filled[idx] = true;
                    changed = true;
                }
            }
        }
        base_color.copy_from_slice(&next_bc);
        if let (Some(ref mut orm_buf), Some(ref n_orm)) = (&mut orm, &next_orm) {
            orm_buf.copy_from_slice(n_orm);
        }
        if let (Some(ref mut nrm_buf), Some(ref n_nrm)) = (&mut normal, &next_nrm) {
            nrm_buf.copy_from_slice(n_nrm);
        }
        filled.copy_from_slice(&next_filled);
        if !changed {
            break;
        }
    }
}

/// Encode an RGBA8 PNG (used as `baseColorTexture` when cut-outs require per-texel alpha).
pub fn encode_rgba8_png(width: u32, height: u32, rgb: &[u8], alpha: &[u8]) -> Result<Vec<u8>, String> {
    let n = (width as usize) * (height as usize);
    let mut rgba = Vec::with_capacity(n * 4);
    for i in 0..n {
        let p = i * 3;
        rgba.push(rgb[p]);
        rgba.push(rgb[p + 1]);
        rgba.push(rgb[p + 2]);
        rgba.push(alpha[i]);
    }
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder.set_filter(png::FilterType::Sub);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("RGBA PNG header error: {e}"))?;
        writer
            .write_image_data(&rgba)
            .map_err(|e| format!("RGBA PNG write error: {e}"))?;
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// glTF 2.0 optical material partitioning & extension generation
// ---------------------------------------------------------------------------

/// Deduplication key for glTF PBR materials when optical features are present.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PbrGltfMatKey {
    Opaque,
    Lacquer {
        clearcoat_q: u16,
        rough_q: u16,
    },
    Cutout,
    CutoutLacquer {
        clearcoat_q: u16,
        rough_q: u16,
    },
    Transparent {
        base_tag: &'static str,
        alpha_q: u16,
        trans_q: u16,
        ior_q: u16,
        thick_q: u16,
        atten_d_q: u16,
        atten_rgb_q: [u16; 3],
    },
    /// Slice 24: fur, hair or feather cards made with `alpha="blend"` (soft strand edges, sorted).
    StrandBlend,
    /// Slice 32: any of the above plus a parametric base's Khronos extensions.
    Ext(Box<PbrGltfMatKey>, Box<crate::principled::ExtKey>),
}

impl PbrGltfMatKey {
    /// Slice 32: the key for one triangle in the realistic export, carrying a parametric base's
    /// extensions (anisotropy turned with the triangle's atlas chart). Without a parametric base
    /// this is exactly `from_material_opt`.
    pub fn from_material_tri(mat: Option<&MaterialSpec>, thickness_m: f64, chart_rotated: bool) -> Self {
        let inner = Self::from_material_opt(mat, thickness_m);
        match mat.and_then(|m| m.principled.as_ref()) {
            Some(p) if p.has_extensions() => Self::Ext(
                Box::new(inner),
                Box::new(crate::principled::ExtKey::from_params(p, chart_rotated)),
            ),
            _ => inner,
        }
    }

    pub fn from_material_opt(mat: Option<&MaterialSpec>, thickness_m: f64) -> Self {
        let Some(m) = mat else {
            return Self::Opaque;
        };
        let props = OpticalMaterialProps::from_material(m, thickness_m);
        if props.is_transparent {
            let base_tag = match m.base {
                BaseMaterial::Glass => "glass",
                BaseMaterial::FrostedGlass => "frosted_glass",
                BaseMaterial::Liquid => "liquid",
                _ => "glass",
            };
            Self::Transparent {
                base_tag,
                alpha_q: (props.fallback_alpha * 1000.0).round() as u16,
                trans_q: (props.transmission_factor * 1000.0).round() as u16,
                ior_q: (props.ior * 1000.0).round() as u16,
                thick_q: (props.thickness_m * 10000.0).round().min(65535.0) as u16,
                atten_d_q: (props.attenuation_distance * 1000.0).round().min(65535.0) as u16,
                atten_rgb_q: [
                    (props.attenuation_color[0] * 1000.0).round() as u16,
                    (props.attenuation_color[1] * 1000.0).round() as u16,
                    (props.attenuation_color[2] * 1000.0).round() as u16,
                ],
            }
        } else if props.is_cutout {
            if let Some(CutoutPattern::Strands(ref sheet)) = m.cutout {
                if sheet.alpha == crate::cards::CardAlpha::Blend {
                    return Self::StrandBlend;
                }
            }
            if props.clearcoat_factor > 0.0 {
                Self::CutoutLacquer {
                    clearcoat_q: (props.clearcoat_factor * 1000.0).round() as u16,
                    rough_q: (props.clearcoat_roughness * 1000.0).round() as u16,
                }
            } else {
                Self::Cutout
            }
        } else if props.clearcoat_factor > 0.0 {
            Self::Lacquer {
                clearcoat_q: (props.clearcoat_factor * 1000.0).round() as u16,
                rough_q: (props.clearcoat_roughness * 1000.0).round() as u16,
            }
        } else {
            Self::Opaque
        }
    }

    /// Build the glTF 2.0 material JSON object and record any used Khronos extensions.
    pub fn to_gltf_material(
        &self,
        asset_name: &str,
        mat_ordinal: usize,
        extensions_used: &mut BTreeSet<&'static str>,
    ) -> Value {
        match *self {
            Self::Ext(ref inner, ref ext) => {
                let mut v = inner.to_gltf_material(asset_name, mat_ordinal, extensions_used);
                ext.attach(&mut v, extensions_used);
                v
            }
            Self::Opaque => json!({
                "name": format!("{asset_name}_pbr"),
                "pbrMetallicRoughness": {
                    "baseColorFactor": [1.0_f32, 1.0_f32, 1.0_f32, 1.0_f32],
                    "baseColorTexture": { "index": 0 },
                    "metallicFactor": 1.0_f32,
                    "roughnessFactor": 1.0_f32,
                    "metallicRoughnessTexture": { "index": 1 }
                },
                "occlusionTexture": { "index": 1, "strength": 1.0_f32 },
                "normalTexture": { "index": 2, "scale": 1.0_f32 }
            }),
            Self::Lacquer {
                clearcoat_q,
                rough_q,
            } => {
                extensions_used.insert("KHR_materials_clearcoat");
                let cf = (clearcoat_q as f32) / 1000.0;
                let cr = (rough_q as f32) / 1000.0;
                json!({
                    "name": format!("{asset_name}_lacquer_{mat_ordinal}"),
                    "pbrMetallicRoughness": {
                        "baseColorFactor": [1.0_f32, 1.0_f32, 1.0_f32, 1.0_f32],
                        "baseColorTexture": { "index": 0 },
                        "metallicFactor": 1.0_f32,
                        "roughnessFactor": 1.0_f32,
                        "metallicRoughnessTexture": { "index": 1 }
                    },
                    "occlusionTexture": { "index": 1, "strength": 1.0_f32 },
                    "normalTexture": { "index": 2, "scale": 1.0_f32 },
                    "extensions": {
                        "KHR_materials_clearcoat": {
                            "clearcoatFactor": cf,
                            "clearcoatRoughnessFactor": cr
                        }
                    }
                })
            }
            Self::Cutout => json!({
                "name": format!("{asset_name}_cutout_{mat_ordinal}"),
                "alphaMode": "MASK",
                "alphaCutoff": 0.5_f32,
                "doubleSided": true,
                "pbrMetallicRoughness": {
                    "baseColorFactor": [1.0_f32, 1.0_f32, 1.0_f32, 1.0_f32],
                    "baseColorTexture": { "index": 0 },
                    "metallicFactor": 1.0_f32,
                    "roughnessFactor": 1.0_f32,
                    "metallicRoughnessTexture": { "index": 1 }
                },
                "occlusionTexture": { "index": 1, "strength": 1.0_f32 },
                "normalTexture": { "index": 2, "scale": 1.0_f32 }
            }),
            Self::StrandBlend => json!({
                "name": format!("{asset_name}_strands_{mat_ordinal}"),
                "alphaMode": "BLEND",
                "doubleSided": true,
                "pbrMetallicRoughness": {
                    "baseColorFactor": [1.0_f32, 1.0_f32, 1.0_f32, 1.0_f32],
                    "baseColorTexture": { "index": 0 },
                    "metallicFactor": 1.0_f32,
                    "roughnessFactor": 1.0_f32,
                    "metallicRoughnessTexture": { "index": 1 }
                },
                "occlusionTexture": { "index": 1, "strength": 1.0_f32 },
                "normalTexture": { "index": 2, "scale": 1.0_f32 },
                "extras": { "meshwright_strands": "blend" }
            }),
            Self::CutoutLacquer {
                clearcoat_q,
                rough_q,
            } => {
                extensions_used.insert("KHR_materials_clearcoat");
                let cf = (clearcoat_q as f32) / 1000.0;
                let cr = (rough_q as f32) / 1000.0;
                json!({
                    "name": format!("{asset_name}_cutout_lacquer_{mat_ordinal}"),
                    "alphaMode": "MASK",
                    "alphaCutoff": 0.5_f32,
                    "doubleSided": true,
                    "pbrMetallicRoughness": {
                        "baseColorFactor": [1.0_f32, 1.0_f32, 1.0_f32, 1.0_f32],
                        "baseColorTexture": { "index": 0 },
                        "metallicFactor": 1.0_f32,
                        "roughnessFactor": 1.0_f32,
                        "metallicRoughnessTexture": { "index": 1 }
                    },
                    "occlusionTexture": { "index": 1, "strength": 1.0_f32 },
                    "normalTexture": { "index": 2, "scale": 1.0_f32 },
                    "extensions": {
                        "KHR_materials_clearcoat": {
                            "clearcoatFactor": cf,
                            "clearcoatRoughnessFactor": cr
                        }
                    }
                })
            }
            Self::Transparent {
                base_tag,
                alpha_q,
                trans_q,
                ior_q,
                thick_q,
                atten_d_q,
                atten_rgb_q,
            } => {
                extensions_used.insert("KHR_materials_transmission");
                extensions_used.insert("KHR_materials_ior");
                extensions_used.insert("KHR_materials_volume");
                let alpha = (alpha_q as f32) / 1000.0;
                let trans = (trans_q as f32) / 1000.0;
                let ior = (ior_q as f32) / 1000.0;
                let thick = (thick_q as f32) / 10000.0;
                let atten_d = (atten_d_q as f32) / 1000.0;
                let atten_col = [
                    (atten_rgb_q[0] as f32) / 1000.0,
                    (atten_rgb_q[1] as f32) / 1000.0,
                    (atten_rgb_q[2] as f32) / 1000.0,
                ];
                json!({
                    "name": format!("{asset_name}_{base_tag}_{mat_ordinal}"),
                    "alphaMode": "BLEND",
                    "doubleSided": true,
                    "pbrMetallicRoughness": {
                        "baseColorFactor": [1.0_f32, 1.0_f32, 1.0_f32, alpha],
                        "baseColorTexture": { "index": 0 },
                        "metallicFactor": 1.0_f32,
                        "roughnessFactor": 1.0_f32,
                        "metallicRoughnessTexture": { "index": 1 }
                    },
                    "occlusionTexture": { "index": 1, "strength": 1.0_f32 },
                    "normalTexture": { "index": 2, "scale": 1.0_f32 },
                    "extensions": {
                        "KHR_materials_transmission": {
                            "transmissionFactor": trans
                        },
                        "KHR_materials_ior": {
                            "ior": ior
                        },
                        "KHR_materials_volume": {
                            "thicknessFactor": thick,
                            "attenuationDistance": atten_d,
                            "attenuationColor": atten_col
                        }
                    }
                })
            }
        }
    }

    /// Build a hand-painted glTF 2.0 material JSON object (unlit or matte lit) carrying
    /// optical alpha modes (`MASK` + `doubleSided` for cutouts; `BLEND` + alpha for painted glass/liquids).
    pub fn to_painted_gltf_material(
        &self,
        asset_name: &str,
        mat_ordinal: usize,
        lit: bool,
        extensions_used: &mut BTreeSet<&'static str>,
    ) -> Value {
        if let Self::Ext(ref inner, _) = *self {
            return inner.to_painted_gltf_material(asset_name, mat_ordinal, lit, extensions_used);
        }
        if !lit {
            extensions_used.insert("KHR_materials_unlit");
        }
        let mut mat_map = serde_json::Map::new();
        let (name, alpha_factor, alpha_mode, double_sided) = match *self {
            Self::Opaque | Self::Lacquer { .. } => {
                (format!("{asset_name}_painted"), 1.0_f32, None, false)
            }
            Self::Cutout | Self::CutoutLacquer { .. } => (
                format!("{asset_name}_painted_cutout_{mat_ordinal}"),
                1.0_f32,
                Some("MASK"),
                true,
            ),
            Self::StrandBlend => (
                format!("{asset_name}_painted_strands_{mat_ordinal}"),
                1.0_f32,
                Some("BLEND"),
                true,
            ),
            Self::Transparent {
                base_tag, alpha_q, ..
            } => (
                format!("{asset_name}_painted_{base_tag}_{mat_ordinal}"),
                ((alpha_q as f32) / 1000.0).clamp(0.18, 0.88),
                Some("BLEND"),
                true,
            ),
            Self::Ext(..) => unreachable!("handled above"),
        };
        mat_map.insert("name".to_string(), json!(name));
        if let Some(mode) = alpha_mode {
            mat_map.insert("alphaMode".to_string(), json!(mode));
            if mode == "MASK" {
                mat_map.insert("alphaCutoff".to_string(), json!(0.5_f32));
            }
        }
        if double_sided {
            mat_map.insert("doubleSided".to_string(), json!(true));
        }
        if *self == Self::StrandBlend {
            mat_map.insert("extras".to_string(), json!({ "meshwright_strands": "blend" }));
        }
        mat_map.insert(
            "pbrMetallicRoughness".to_string(),
            json!({
                "baseColorFactor": [1.0_f32, 1.0_f32, 1.0_f32, alpha_factor],
                "baseColorTexture": { "index": 0 },
                "metallicFactor": 0.0_f32,
                "roughnessFactor": 1.0_f32
            }),
        );
        if !lit {
            mat_map.insert(
                "extensions".to_string(),
                json!({ "KHR_materials_unlit": {} }),
            );
        }
        Value::Object(mat_map)
    }
}

// ---------------------------------------------------------------------------
// PBR shading: clearcoat GGX second lobe & transparent surface shading
// ---------------------------------------------------------------------------

/// Shade an opaque pixel in linear HDR (before ACES) with an optional second GGX clearcoat lobe
/// (`lacquer` coating) and RGB colored shadow attenuation (for tinted shadows through glass).
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn shade_pbr_linear_with_clearcoat(
    base_color: [f32; 3],
    roughness: f32,
    metallic: f32,
    ao: f32,
    n_world: [f32; 3],
    n_coat: [f32; 3],
    v: [f32; 3],
    shadow_rgb: [f32; 3],
    clearcoat_factor: f32,
    clearcoat_roughness: f32,
    ibl: &StudioIbl,
) -> [f32; 3] {
    let rough = roughness.clamp(0.04, 1.0);
    let metal = metallic.clamp(0.0, 1.0);
    let alpha = (rough * rough).max(0.002);
    let a2 = alpha * alpha;

    let ndotv = dot3(n_world, v).max(1e-4);
    let f0 = [
        0.04 * (1.0 - metal) + base_color[0] * metal,
        0.04 * (1.0 - metal) + base_color[1] * metal,
        0.04 * (1.0 - metal) + base_color[2] * metal,
    ];

    // 1. Base Cook-Torrance GGX direct light
    let l = normalize3(KEY_LIGHT_DIR);
    let ndotl = dot3(n_world, l).max(0.0);
    let mut direct = [0.0_f32; 3];
    if ndotl > 0.0 {
        let h = normalize3([v[0] + l[0], v[1] + l[1], v[2] + l[2]]);
        let ndoth = dot3(n_world, h).max(0.0);
        let vdoth = dot3(v, h).max(0.0);

        let denom = ndoth * ndoth * (a2 - 1.0) + 1.0;
        let d_ggx = a2 / (std::f32::consts::PI * denom * denom).max(1e-6);

        let gv = ndotl * (ndotv * ndotv * (1.0 - a2) + a2).sqrt();
        let gl = ndotv * (ndotl * ndotl * (1.0 - a2) + a2).sqrt();
        let vis = 0.5 / (gv + gl + 1e-5);

        let fresnel_t = (1.0 - vdoth).powi(5);
        for c in 0..3 {
            let f = f0[c] + (1.0 - f0[c]) * fresnel_t;
            let kd = (1.0 - f) * (1.0 - metal);
            let diff = kd * base_color[c] / std::f32::consts::PI;
            let spec = d_ggx * vis * f * crate::studio_reflect::KEY_SPECULAR;
            direct[c] = (diff + spec) * KEY_LIGHT_RADIANCE[c] * ndotl * shadow_rgb[c];
        }
    }

    // 2. Base Studio IBL
    let r = normalize3([
        2.0 * ndotv * n_world[0] - v[0],
        2.0 * ndotv * n_world[1] - v[1],
        2.0 * ndotv * n_world[2] - v[2],
    ]);
    let irr = ibl.sample_irradiance(n_world);
    let pref = ibl.sample_specular(r, rough);
    let brdf = ibl.sample_brdf(ndotv, rough);

    let f_ibl_t = (1.0 - ndotv).powi(5);
    let spec_ao = ((ndotv + ao).powi(2) - 1.0 + ao).clamp(0.10, 1.0);
    let rough_diel_damp = 1.0 - (1.0 - metal) * (rough * rough) * 0.68;
    // Slice 11b: under an intact clear coat a dielectric base reflects the studio far less
    // (coat-to-base interface); the coat's own lobe below carries the gloss.
    let cc_in = clearcoat_factor.clamp(0.0, 1.0);
    let undercoat = 1.0 - cc_in * (1.0 - metal) * (1.0 - crate::coat::UNDERCOAT_SPECULAR);
    let mut base_lin = [0.0_f32; 3];
    for c in 0..3 {
        let f_max = f0[c].max(1.0 - rough);
        let f_ibl = f0[c] + (f_max - f0[c]) * f_ibl_t;
        let kd_ibl = (1.0 - f_ibl) * (1.0 - metal);
        let diff_ibl = kd_ibl * base_color[c] * irr[c] * ao;
        let spec_ibl = pref[c] * (f0[c] * brdf[0] + brdf[1]) * spec_ao * rough_diel_damp * undercoat;
        base_lin[c] = direct[c] + diff_ibl + spec_ibl;
    }

    // 3. Second GGX clearcoat lobe (`lacquer` coating) using smooth macro normal `n_coat`
    let cc = clearcoat_factor.clamp(0.0, 1.0);
    if cc <= 1e-4 {
        return [
            base_lin[0] * PBR_EXPOSURE,
            base_lin[1] * PBR_EXPOSURE,
            base_lin[2] * PBR_EXPOSURE,
        ];
    }

    let cc_rough = clearcoat_roughness.clamp(0.04, 0.50);
    let cc_alpha = (cc_rough * cc_rough).max(0.0016);
    let cc_a2 = cc_alpha * cc_alpha;
    let ndotv_c = dot3(n_coat, v).max(1e-4);
    let ndotl_c = dot3(n_coat, l).max(0.0);

    let mut cc_direct = [0.0_f32; 3];
    let mut f_coat_dir = 0.04_f32;
    if ndotl_c > 0.0 {
        let h = normalize3([v[0] + l[0], v[1] + l[1], v[2] + l[2]]);
        let ndoth_c = dot3(n_coat, h).max(0.0);
        let vdoth_c = dot3(v, h).max(0.0);

        let denom = ndoth_c * ndoth_c * (cc_a2 - 1.0) + 1.0;
        let d_cc = cc_a2 / (std::f32::consts::PI * denom * denom).max(1e-6);

        let gv = ndotl_c * (ndotv_c * ndotv_c * (1.0 - cc_a2) + cc_a2).sqrt();
        let gl = ndotv_c * (ndotl_c * ndotl_c * (1.0 - cc_a2) + cc_a2).sqrt();
        let vis_cc = 0.5 / (gv + gl + 1e-5);

        f_coat_dir = 0.04 + 0.96 * (1.0 - vdoth_c).powi(5);
        let spec_cc = cc * d_cc * vis_cc * f_coat_dir * ndotl_c;
        for c in 0..3 {
            cc_direct[c] = spec_cc * KEY_LIGHT_RADIANCE[c] * shadow_rgb[c];
        }
    }

    let r_coat = normalize3([
        2.0 * ndotv_c * n_coat[0] - v[0],
        2.0 * ndotv_c * n_coat[1] - v[1],
        2.0 * ndotv_c * n_coat[2] - v[2],
    ]);
    // Slice 11b: the coat mirrors a dim studio with small sharp softboxes (crisp highlights,
    // no pale veil across flat lacquered faces).
    let pref_coat = crate::coat::coat_env(r_coat, cc_rough);
    let brdf_coat = ibl.sample_brdf(ndotv_c, cc_rough);
    let f_coat_ibl = 0.04 + 0.96 * (1.0 - ndotv_c).powi(5);
    let coat_atten = (1.0 - cc * f_coat_ibl.max(f_coat_dir * 0.5)).clamp(0.15, 1.0);

    let mut out = [0.0_f32; 3];
    for c in 0..3 {
        let cc_ibl = cc * pref_coat[c] * (0.04 * brdf_coat[0] + brdf_coat[1]) * spec_ao;
        out[c] = (base_lin[c] * coat_atten + cc_direct[c] + cc_ibl) * PBR_EXPOSURE;
    }
    out
}

/// Convenience ACES-mapped wrapper for unit tests and direct clearcoat evaluation.
#[allow(clippy::too_many_arguments)]
pub fn shade_pbr_pixel_with_clearcoat(
    base_color: [f32; 3],
    roughness: f32,
    metallic: f32,
    ao: f32,
    n_world: [f32; 3],
    n_coat: [f32; 3],
    v: [f32; 3],
    shadow: f32,
    clearcoat_factor: f32,
    clearcoat_roughness: f32,
    ibl: &StudioIbl,
) -> [f32; 3] {
    let lin = shade_pbr_linear_with_clearcoat(
        base_color,
        roughness,
        metallic,
        ao,
        n_world,
        n_coat,
        v,
        [shadow, shadow, shadow],
        clearcoat_factor,
        clearcoat_roughness,
        ibl,
    );
    aces_filmic_rgb(lin)
}

/// Compute screen-space refraction offset `(dx_px, dy_px)` from surface normal, IOR, and thickness.
#[inline]
pub fn compute_refraction_offset_px(
    n_world: [f32; 3],
    cam_right: Vec3,
    cam_up: Vec3,
    ior: f32,
    thickness_m: f32,
    scene_radius: f64,
    render_width: usize,
) -> (f64, f64) {
    let nx_cam = (n_world[0] as f64) * cam_right.x
        + (n_world[1] as f64) * cam_right.y
        + (n_world[2] as f64) * cam_right.z;
    let ny_cam = (n_world[0] as f64) * cam_up.x
        + (n_world[1] as f64) * cam_up.y
        + (n_world[2] as f64) * cam_up.z;

    let ior_delta = (ior - 1.0).max(0.0) as f64;
    let eff_thick = (thickness_m as f64).clamp(0.002, 0.08);
    let strength = (ior_delta * (eff_thick / scene_radius.max(0.04)) * (render_width as f64) * 1.15)
        .min((render_width as f64) * 0.032);
    // Screen X increases along cam_right; screen Y increases downward (-cam_up).
    (-nx_cam * strength, ny_cam * strength)
}

/// Shade a transparent surface (`glass`, `frosted_glass`, `liquid`) in linear HDR space,
/// compositing Fresnel studio environment reflection, direct key specular highlight,
/// thickness-tinted Beer-Lambert transmission, and optional frosted/turbid scatter over `bg_linear`.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn shade_transparent_linear(
    base_color: [f32; 3],
    roughness: f32,
    props: OpticalMaterialProps,
    n_world: [f32; 3],
    v: [f32; 3],
    bg_linear: [f32; 3],
    shadow_rgb: [f32; 3],
    is_backface: bool,
    ibl: &StudioIbl,
) -> [f32; 3] {
    let rough = roughness.clamp(0.04, 1.0);
    let ndotv = dot3(n_world, v).clamp(0.02, 1.0);

    // Physical dielectric Fresnel from IOR (glass: 0.04, liquid: 0.02)
    let f0_r = (props.ior - 1.0) / (props.ior + 1.0);
    let f0 = (f0_r * f0_r).clamp(0.02, 0.08);
    let fresnel_raw = f0 + (1.0 - f0) * (1.0 - ndotv).powi(5);
    // Back faces inside a hollow vessel have softer internal reflection so the outer wall reads cleanly.
    let refl_scale = if is_backface { 0.30_f32 } else { 1.0_f32 };
    let fresnel = (fresnel_raw * refl_scale).clamp(0.0, 0.96);

    // Effective optical path length increases at grazing angles (giving real glass rims their tint!)
    let wall_scale = if is_backface { 0.55_f32 } else { 1.0_f32 };
    let path_m = (props.thickness_m * wall_scale) / ndotv.max(0.28);

    // Beer-Lambert transmission tinted by base_color and thickness
    let atten_d = props.attenuation_distance.max(0.005);
    let mut trans = [0.0_f32; 3];
    for c in 0..3 {
        let ch = base_color[c].clamp(0.04, 0.992);
        let sigma = -ch.ln() / atten_d;
        let beer = (-sigma * path_m).exp().clamp(0.02, 1.0);
        trans[c] = if props.is_liquid {
            // Liquids absorb strongly through their body and scatter when clarity < 1
            let clarity_pass = (0.08 + 0.92 * props.clarity).clamp(0.05, 1.0);
            (beer * clarity_pass).clamp(0.02, 0.96)
        } else if props.is_frosted {
            let clarity_pass = (0.48 + 0.48 * props.clarity).clamp(0.30, 0.94);
            (beer * clarity_pass).clamp(0.15, 0.94)
        } else {
            // Clear/tinted glass: very clear face-on, softly deepening at grazing rims
            let clarity_pass = (0.35 + 0.65 * props.clarity).clamp(0.20, 0.98);
            (beer * clarity_pass).clamp(0.12, 0.97)
        };
    }
    if props.is_liquid {
        // Slice 23b: a clear liquid's tint reads as its own colour, deeper where it is thicker.
        trans = crate::liquid_tint::liquid_transmission(trans, base_color, props.clarity, ndotv, is_backface);
    }

    // Internal diffuse/volume scatter (for frosted glass haze or cloudy/colored liquids)
    let l = normalize3(KEY_LIGHT_DIR);
    let ndotl = dot3(n_world, l).max(0.0);
    let scatter_amt = if props.is_liquid {
        let turbidity = (1.0 - props.clarity).clamp(0.0, 1.0);
        // Slice 11b: a clear liquid (clarity above about 0.6) shows what is behind it, tinted by
        // depth; only cloudy liquids keep the milky body scatter.
        let cloudy = crate::coat::liquid_cloudiness(props.clarity);
        (turbidity * 0.85 + 0.22 * (1.0 - base_color[0].min(base_color[1]).min(base_color[2]))).clamp(0.0, 0.92)
            * cloudy
            * if is_backface { 0.45 } else { 1.0 }
    } else if props.is_frosted {
        // Slice 32b: etched glass scatters light mostly forward (the blur of `sample_bg_frosted`);
        // its own white haze is faint, so what stands behind keeps its colour, softened.
        crate::studio_reflect::frosted_haze(props.clarity) * if is_backface { 0.40 } else { 1.0 }
    } else {
        // Clear glass has minimal diffuse scatter (only when clarity < 0.85)
        ((1.0 - props.clarity) * 0.35).clamp(0.0, 0.35) * if is_backface { 0.35 } else { 1.0 }
    };

    let mut scatter = [0.0_f32; 3];
    if scatter_amt > 1e-4 {
        let irr = ibl.sample_irradiance(n_world);
        for c in 0..3 {
            let direct_diff =
                (base_color[c] / std::f32::consts::PI) * KEY_LIGHT_RADIANCE[c] * ndotl * shadow_rgb[c];
            let ibl_diff = base_color[c] * irr[c] * 0.75;
            scatter[c] = scatter_amt * (direct_diff + ibl_diff) * PBR_EXPOSURE;
        }
    }

    // Specular reflection of the built-in studio environment (gives glass crisp softbox reflections!)
    let r = normalize3([
        2.0 * ndotv * n_world[0] - v[0],
        2.0 * ndotv * n_world[1] - v[1],
        2.0 * ndotv * n_world[2] - v[2],
    ]);
    // Slice 11b: clear glass and liquids mirror the studio crisply (small sharp softboxes on a
    // dim room: sharp highlights and a crisp edge where Fresnel rises), frosted glass stays soft.
    let pref = if props.is_frosted {
        ibl.sample_specular(r, rough)
    } else {
        crate::coat::coat_env(r, rough)
    };

    // Direct GGX key-light specular highlight
    let alpha = (rough * rough).max(0.002);
    let a2 = alpha * alpha;
    let mut spec_direct = [0.0_f32; 3];
    if ndotl > 0.0 {
        let h = normalize3([v[0] + l[0], v[1] + l[1], v[2] + l[2]]);
        let ndoth = dot3(n_world, h).max(0.0);
        let vdoth = dot3(v, h).max(0.0);

        let denom = ndoth * ndoth * (a2 - 1.0) + 1.0;
        let d_ggx = a2 / (std::f32::consts::PI * denom * denom).max(1e-6);

        let gv = ndotl * (ndotv * ndotv * (1.0 - a2) + a2).sqrt();
        let gl = ndotv * (ndotl * ndotl * (1.0 - a2) + a2).sqrt();
        let vis = 0.5 / (gv + gl + 1e-5);

        let f_spec = (f0 + (1.0 - f0) * (1.0 - vdoth).powi(5)) * refl_scale;
        let spec_term = (d_ggx * vis * f_spec * ndotl).min(12.0);
        for c in 0..3 {
            spec_direct[c] = spec_term * KEY_LIGHT_RADIANCE[c] * shadow_rgb[c] * PBR_EXPOSURE;
        }
    }

    // Slice 23b: a clear liquid's own faint, deep tint (zero for glass and cloudy liquids).
    let body = if props.is_liquid {
        crate::liquid_tint::clear_liquid_body(base_color, props.clarity, ibl.sample_irradiance(n_world), is_backface)
    } else {
        [0.0; 3]
    };
    let mut out = [0.0_f32; 3];
    for c in 0..3 {
        let transmitted = bg_linear[c] * trans[c] * (1.0 - fresnel);
        let reflected = pref[c] * fresnel * PBR_EXPOSURE + spec_direct[c];
        out[c] = transmitted + (scatter[c] + body[c] * PBR_EXPOSURE) * (1.0 - fresnel) + reflected;
    }
    out
}

/// Shadow transmission tint RGB `[0, 1]^3` cast by a transparent material onto surfaces behind it.
/// Clear glass casts a very light shadow (`~0.85`); colored liquid casts a lighter tinted shadow.
#[inline]
pub fn transparent_shadow_transmittance(base_color: [f32; 3], props: OpticalMaterialProps) -> [f32; 3] {
    let clarity = props.clarity.clamp(0.0, 1.0);
    let strength = if props.is_liquid {
        (0.42 + 0.50 * clarity).clamp(0.32, 0.92)
    } else if props.is_frosted {
        (0.55 + 0.32 * clarity).clamp(0.45, 0.88)
    } else {
        (0.68 + 0.26 * clarity).clamp(0.56, 0.94)
    };
    // Preserve hue saturation in tinted glass/liquid shadows while staying lighter than opaque shadows.
    let max_c = base_color[0].max(base_color[1]).max(base_color[2]).max(0.05);
    let boost = (0.95 / max_c).clamp(1.0, 2.2);
    [
        (strength * (0.12 + 0.88 * (base_color[0] * boost).clamp(0.04, 1.0))).clamp(0.16, 0.95),
        (strength * (0.12 + 0.88 * (base_color[1] * boost).clamp(0.04, 1.0))).clamp(0.16, 0.95),
        (strength * (0.12 + 0.88 * (base_color[2] * boost).clamp(0.04, 1.0))).clamp(0.16, 0.95),
    ]
}

// ---------------------------------------------------------------------------
// Optical checks: `glass_thin`, `transparent_inside`, `cutout_fringe`
// ---------------------------------------------------------------------------

/// Per-view coverage statistics collected for transparent parts during rendering.
#[derive(Debug, Clone, Default)]
pub struct TransparentPartViewStat {
    pub visible_pixels: u64,
    pub behind_pixels: u64,
    pub total_view_pixels: u64,
}

impl TransparentPartViewStat {
    pub fn is_large(&self) -> bool {
        if self.total_view_pixels == 0 {
            return false;
        }
        (self.visible_pixels as f64) / (self.total_view_pixels as f64) >= TRANSPARENT_LARGE_FRAC
    }

    pub fn behind_fraction(&self) -> f64 {
        if self.visible_pixels == 0 {
            return 0.0;
        }
        (self.behind_pixels as f64) / (self.visible_pixels as f64)
    }
}

/// Emit `glass_thin` warning for any `glass` or `frosted_glass` part thinner than 2 mm.
pub fn apply_glass_thin_check(check: &mut CheckOutput, scene: &SceneMesh) {
    for pm in &scene.meshes {
        if !part_is_glass(pm) {
            continue;
        }
        let thick = estimate_part_thickness_m(pm);
        if thick < GLASS_MIN_THICKNESS_M - 1e-6 {
            let thick_mm = thick * 1000.0;
            let mut issue = ReportIssue::new(
                "glass_thin",
                format!(
                    "Glass part '{}' is {:.2} mm thick (minimum 2.0 mm); thin glass will z-fight or vanish. Increase wall/thickness to at least 0.002 m.",
                    pm.name, thick_mm
                ),
            );
            issue.part = Some(pm.name.clone());
            issue.distance_m = Some(round4(thick));
            check.warnings.push(issue);
        }
    }
}

/// Emit `transparent_inside` warning for any transparent part that is large in at least one view
/// yet has nothing behind it in any view where it is large.
pub fn apply_transparent_inside_check(
    check: &mut CheckOutput,
    scene: &SceneMesh,
    per_view_stats: &[Vec<TransparentPartViewStat>],
) {
    if per_view_stats.is_empty() {
        return;
    }
    for (mi, pm) in scene.meshes.iter().enumerate() {
        if !part_is_transparent(pm) {
            continue;
        }
        let mut saw_large = false;
        let mut best_behind_frac = 0.0_f64;
        for view_stats in per_view_stats {
            if let Some(st) = view_stats.get(mi) {
                if st.is_large() {
                    saw_large = true;
                    let bf = st.behind_fraction();
                    if bf > best_behind_frac {
                        best_behind_frac = bf;
                    }
                }
            }
        }
        if saw_large && best_behind_frac < TRANSPARENT_BEHIND_MIN_FRAC {
            let mut issue = ReportIssue::new(
                "transparent_inside",
                format!(
                    "Transparent part '{}' has nothing behind it in any view where it is large (max behind coverage {:.1}%); check for a missing liquid or interior.",
                    pm.name,
                    best_behind_frac * 100.0
                ),
            );
            issue.part = Some(pm.name.clone());
            check.warnings.push(issue);
        }
    }
}

/// Emit `cutout_fringe` warning for any masked (cutout) part whose `alpha < 128` edge texels
/// adjacent to solid texels deviate from the solid surface colour (which causes white/black fringe).
pub fn apply_cutout_fringe_check(check: &mut CheckOutput, scene: &SceneMesh, pbr: &PbrTextureSet) {
    let Some(ref alpha) = pbr.base_color_alpha else {
        return;
    };
    apply_cutout_fringe_check_raw(
        check,
        scene,
        &pbr.layout,
        pbr.size as usize,
        &pbr.mask_chart_id,
        &pbr.base_color_rgb,
        alpha,
    );
}

/// Shared `cutout_fringe` check over any baked RGBA atlas (used by both realistic PBR and painted styles).
pub fn apply_cutout_fringe_check_raw(
    check: &mut CheckOutput,
    scene: &SceneMesh,
    layout: &AtlasLayout,
    s: usize,
    mask_chart_id: &[i32],
    base_color_rgb: &[u8],
    alpha: &[u8],
) {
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

    for (mi, pm) in scene.meshes.iter().enumerate() {
        if !part_is_cutout(pm) {
            continue;
        }
        // Slice 24b: strand cards colour every texel, opaque or not, from their strand's root-to-tip
        // ramp, so a transparent texel already matches the strand beside it; the part-wide average
        // this check compares (a dark root against light tips) does not describe a fringe.
        if crate::cards::is_card_mesh(pm) {
            continue;
        }
        // Gather chart IDs belonging to this part.
        let mut part_charts: BTreeSet<i32> = BTreeSet::new();
        for &cid in &layout.tri_chart_id[mi] {
            part_charts.insert(cid as i32);
        }
        if part_charts.is_empty() {
            continue;
        }

        let mut solid_sum = [0.0_f64; 3];
        let mut solid_count = 0_u64;
        let mut edge_sum = [0.0_f64; 3];
        let mut edge_count = 0_u64;

        for &cid in &part_charts {
            let chart = &layout.charts[cid as usize];
            let x0 = chart.px_x as usize;
            let y0 = chart.px_y as usize;
            let x1 = (x0 + chart.px_w as usize).min(s);
            let y1 = (y0 + chart.px_h as usize).min(s);
            for y in y0..y1 {
                for x in x0..x1 {
                    let idx = y * s + x;
                    if mask_chart_id[idx] != cid {
                        continue;
                    }
                    let p = idx * 3;
                    if alpha[idx] >= 128 {
                        solid_sum[0] += base_color_rgb[p] as f64 / 255.0;
                        solid_sum[1] += base_color_rgb[p + 1] as f64 / 255.0;
                        solid_sum[2] += base_color_rgb[p + 2] as f64 / 255.0;
                        solid_count += 1;
                    } else {
                        // Check if 8-adjacent to a solid texel in the same chart.
                        let mut touches_solid = false;
                        for &(dx, dy) in &offsets {
                            let nx = x as isize + dx;
                            let ny = y as isize + dy;
                            if nx < 0 || nx >= s as isize || ny < 0 || ny >= s as isize {
                                continue;
                            }
                            let nidx = (ny as usize) * s + (nx as usize);
                            if mask_chart_id[nidx] == cid && alpha[nidx] >= 128 {
                                touches_solid = true;
                                break;
                            }
                        }
                        if touches_solid {
                            edge_sum[0] += base_color_rgb[p] as f64 / 255.0;
                            edge_sum[1] += base_color_rgb[p + 1] as f64 / 255.0;
                            edge_sum[2] += base_color_rgb[p + 2] as f64 / 255.0;
                            edge_count += 1;
                        }
                    }
                }
            }
        }

        if solid_count == 0 || edge_count == 0 {
            continue;
        }
        let solid_avg = [
            solid_sum[0] / (solid_count as f64),
            solid_sum[1] / (solid_count as f64),
            solid_sum[2] / (solid_count as f64),
        ];
        let edge_avg = [
            edge_sum[0] / (edge_count as f64),
            edge_sum[1] / (edge_count as f64),
            edge_sum[2] / (edge_count as f64),
        ];
        let dr = edge_avg[0] - solid_avg[0];
        let dg = edge_avg[1] - solid_avg[1];
        let db = edge_avg[2] - solid_avg[2];
        let rms = ((dr * dr + dg * dg + db * db) / 3.0).sqrt();

        if rms > CUTOUT_FRINGE_MAX_DIFF {
            let mut issue = ReportIssue::new(
                "cutout_fringe",
                format!(
                    "Masked cutout part '{}' has edge texels averaging far from its surface colour (sRGB RMS {:.3}, limit {:.2}), which can show a white or black fringe.",
                    pm.name, rms, CUTOUT_FRINGE_MAX_DIFF
                ),
            );
            issue.part = Some(pm.name.clone());
            check.warnings.push(issue);
        }
    }
}

// ---------------------------------------------------------------------------
// Parts-tile optical classification helpers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartOpticalKind {
    Opaque,
    Transparent,
    Masked,
    TransparentMasked,
}

impl PartOpticalKind {
    pub fn of_mesh(pm: &PartMesh) -> Self {
        match (part_is_transparent(pm), part_is_cutout(pm)) {
            (false, false) => Self::Opaque,
            (true, false) => Self::Transparent,
            (false, true) => Self::Masked,
            (true, true) => Self::TransparentMasked,
        }
    }

    pub fn legend_suffix(self) -> &'static str {
        match self {
            Self::Opaque => "",
            Self::Transparent => " [T]",
            Self::Masked => " [M]",
            Self::TransparentMasked => " [TM]",
        }
    }
}

// ---------------------------------------------------------------------------
// Internal vector helpers
// ---------------------------------------------------------------------------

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
