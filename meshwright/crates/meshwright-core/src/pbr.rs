use std::cell::Cell;
use std::f64::consts::PI;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

thread_local! {
    /// True while executing inside `render_pbr_mode(Sheet)`'s bounded worker pool so nested
    /// `render_pbr_view` calls run single-threaded instead of spawning 6x12=72 OS threads
    /// (which would exhaust Linux glibc virtual address space under the 2 GiB worker RLIMIT_AS).
    static IN_SHEET_POOL: Cell<bool> = const { Cell::new(false) };
}

use font8x8::{UnicodeFonts, BASIC_FONTS};

use crate::atlas::{compute_mikktspace_tangents, AtlasLayout};
use crate::bake::{bake_pbr_texture_set, MipChain, PbrTextureSet};
use crate::checks::FarMetrics;
use crate::glow::apply_bloom_hdr;
use crate::math::{linear_to_srgb, srgb_u8_to_linear, Vec3};
use crate::painted::render_atlas_outline_tile;
use crate::render::{
    compose_lineup_strip, render_far_column_tiles, render_parts_tile, BesideConfig, LineupView,
    RenderMode, RenderedImage,
    SceneFrame, SheetRenderOutput, SoftwareRenderer, TileKind,
};
use crate::scene::SceneMesh;
use crate::style::BakeQuality;
use crate::tiling::build_tiled_scene;
use crate::transparent::{
    compute_refraction_offset_px, part_is_cutout, part_is_transparent, scene_has_cutout,
    scene_has_optical_features, scene_has_transparent, shade_pbr_linear_with_clearcoat,
    shade_transparent_linear, transparent_shadow_transmittance, AlphaMipChain,
    OpticalMaterialProps, TransparentPartViewStat,
};

/// Normalized direction toward the studio key light (matches `tools/godot/meshwright_studio.tres`).
pub const KEY_LIGHT_DIR: [f32; 3] = [0.480, 0.720, 0.501];
/// Linear radiance of the studio key directional light.
pub const KEY_LIGHT_RADIANCE: [f32; 3] = [2.35, 2.26, 2.12];
/// Filmic exposure multiplier applied before ACES tone mapping.
pub const PBR_EXPOSURE: f32 = 1.05;

const SHADOW_MAP_SIZE: usize = 512;
const RENDER_MAX_THREADS: usize = 6;

/// Which PBR channel to visualize in a render pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PbrChannel {
    Shaded,
    BaseColor,
    MatteLit,
    Roughness,
    Metalness,
    Normal,
}

/// Borrowed atlas maps passed into the shared PBR/painted rasterizer (avoids cloning maps).
pub(crate) struct RenderMaps<'a> {
    pub size: u32,
    pub layout: &'a AtlasLayout,
    pub base_color_mips: &'a MipChain,
    pub orm_mips: Option<&'a MipChain>,
    pub normal_mips: Option<&'a MipChain>,
    pub alpha_mips: Option<&'a AlphaMipChain>,
    pub part_thickness_m: &'a [f64],
}

pub(crate) fn set_in_sheet_pool(active: bool) {
    IN_SHEET_POOL.with(|c| c.set(active));
}

/// Camera configuration matching `render.rs` conventions exactly.
#[derive(Debug, Clone, Copy)]
pub enum PbrCameraKind {
    Perspective { azimuth_deg: f64, elevation_deg: f64 },
    OrthoFront,
    OrthoLeft,
    OrthoTop,
}

/// Narkowicz fitted ACES filmic tone mapping (strictly monotonically increasing on `[0, inf)`).
#[inline]
pub fn aces_filmic_scalar(x: f32) -> f32 {
    let x = x.max(0.0);
    let num = x * (2.51 * x + 0.03);
    let den = x * (2.43 * x + 0.59) + 0.14;
    (num / den).clamp(0.0, 1.0)
}

#[inline]
pub fn aces_filmic_rgb(rgb: [f32; 3]) -> [f32; 3] {
    [
        aces_filmic_scalar(rgb[0]),
        aces_filmic_scalar(rgb[1]),
        aces_filmic_scalar(rgb[2]),
    ]
}

// ---------------------------------------------------------------------------
// Built-in studio environment + prefiltered IBL (computed once per process)
// ---------------------------------------------------------------------------

struct EquirectMap {
    width: usize,
    height: usize,
    data: Vec<[f32; 3]>,
}

impl EquirectMap {
    #[inline]
    fn sample_dir(&self, dir: [f32; 3]) -> [f32; 3] {
        let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2])
            .sqrt()
            .max(1e-6);
        let x = dir[0] / len;
        let y = (dir[1] / len).clamp(-1.0, 1.0);
        let z = dir[2] / len;
        let phi = z.atan2(x); // [-pi, pi]
        let theta = y.acos(); // [0, pi]
        let u = (phi / (2.0 * std::f32::consts::PI) + 0.5).rem_euclid(1.0);
        let v = (theta / std::f32::consts::PI).clamp(0.0, 1.0);

        let fx = u * (self.width as f32) - 0.5;
        let fy = v * (self.height as f32) - 0.5;
        let x0 = (fx.floor() as isize).rem_euclid(self.width as isize) as usize;
        let x1 = (x0 + 1) % self.width;
        let y0 = (fy.floor() as isize).clamp(0, (self.height as isize) - 1) as usize;
        let y1 = (y0 + 1).min(self.height - 1);
        let tx = (fx - fx.floor()).clamp(0.0, 1.0);
        let ty = (fy - fy.floor()).clamp(0.0, 1.0);

        let c00 = self.data[y0 * self.width + x0];
        let c10 = self.data[y0 * self.width + x1];
        let c01 = self.data[y1 * self.width + x0];
        let c11 = self.data[y1 * self.width + x1];

        let mut out = [0.0_f32; 3];
        for c in 0..3 {
            let top = c00[c] + (c10[c] - c00[c]) * tx;
            let bot = c01[c] + (c11[c] - c01[c]) * tx;
            out[c] = top + (bot - top) * ty;
        }
        out
    }
}

pub struct StudioIbl {
    irradiance: EquirectMap,
    specular_mips: Vec<EquirectMap>,
    brdf_lut_size: usize,
    /// `[scale, bias]` per `(NdotV, roughness)` entry.
    brdf_lut: Vec<[f32; 2]>,
}

static STUDIO_IBL: OnceLock<StudioIbl> = OnceLock::new();

/// Evaluate the analytic built-in studio light environment: a soft dark-to-bright horizon line,
/// structured negative-fill shadow zones, and crisp bright studio softboxes so flat metal plates
/// (brass, copper, steel) show a rich dark-to-bright metallic sheen from most viewing angles.
#[inline]
pub fn eval_studio_env(dir: [f32; 3]) -> [f32; 3] {
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2])
        .sqrt()
        .max(1e-6);
    let d = [dir[0] / len, dir[1] / len, dir[2] / len];
    let mut col = eval_studio_room(d);
    add_studio_softboxes(d, &mut col);
    col
}

/// The studio of [`eval_studio_env`] without its softboxes: sky dome, horizon band, floor and
/// negative fill (slice 11b: the clear-coat and glass reflections add crisp panels to it).
#[inline]
pub fn eval_studio_room(dir: [f32; 3]) -> [f32; 3] {
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2])
        .sqrt()
        .max(1e-6);
    let d = [dir[0] / len, dir[1] / len, dir[2] / len];

    let up = d[1];
    let phi = d[2].atan2(d[0]);

    // High-contrast studio cyclorama: dark neutral floor below horizon (`up < 0`) rising cleanly
    // across a soft horizon line into a bright studio horizon band, then settling into a darker
    // studio ceiling so overhead softboxes and reflections pop with crisp metallic contrast.
    let wall_panels = 0.72 + 0.28 * (2.0 * phi + 0.35).cos();
    let mut col = if up >= 0.0 {
        let horizon_band = smoothstep_f32(0.32, 0.02, up) * wall_panels;
        let dome_t = up.powf(0.60);
        let base_sky = 0.18 + (0.28 - 0.18) * dome_t;
        [
            base_sky + 0.62 * horizon_band,
            base_sky + 0.63 * horizon_band,
            base_sky + 0.65 * horizon_band,
        ]
    } else {
        // Soft horizon line just below y=0 transitioning to a dark studio floor (rich metal shadows)
        let drop = smoothstep_f32(0.02, -0.14, up);
        let floor_lum = 0.56 * wall_panels * (1.0 - drop) + (0.09 + 0.03 * (1.0 + up).max(0.0)) * drop;
        [floor_lum * 0.98, floor_lum, floor_lum * 1.04]
    };

    // Negative-fill studio flag (front-right-low): creates a rich dark reflection band beside the
    // front highlight strip so flat brass/copper/steel plaques show dark-to-bright metallic contrast.
    let neg_d = normalize3([-0.74, -0.26, 0.62]);
    let neg_mask = smoothstep_f32(0.76, 0.94, dot3(d, neg_d));
    let neg_scale = 1.0 - 0.55 * neg_mask;
    col[0] *= neg_scale;
    col[1] *= neg_scale;
    col[2] *= neg_scale;
    col
}

#[inline]
fn add_studio_softboxes(d: [f32; 3], col: &mut [f32; 3]) {
    // 1. Key softbox (front-left-above, warm neutral — aligned with KEY_LIGHT_DIR)
    let key_d = normalize3(KEY_LIGHT_DIR);
    let k_soft = smoothstep_f32(0.84, 0.965, dot3(d, key_d));
    col[0] += 3.30 * k_soft;
    col[1] += 3.15 * k_soft;
    col[2] += 2.92 * k_soft;

    // 2. Crisp bright studio strip slightly above the horizon on the front-left side:
    //    flat front and reclined metal plates (brass, copper, steel) catch its bright sheen along
    //    one side and bevels while reflecting the darker lower studio/negative-fill on the other,
    //    reading unmistakably as gleaming metal rather than flat paint.
    let strip_d = normalize3([0.08, 0.20, 0.975]);
    let s_soft = smoothstep_f32(0.88, 0.975, dot3(d, strip_d));
    col[0] += 3.25 * s_soft;
    col[1] += 3.16 * s_soft;
    col[2] += 3.00 * s_soft;

    // 3. Cool fill panel (right-front)
    let fill_d = normalize3([-0.78, 0.36, 0.51]);
    let f_soft = smoothstep_f32(0.78, 0.95, dot3(d, fill_d));
    col[0] += 1.15 * f_soft;
    col[1] += 1.24 * f_soft;
    col[2] += 1.38 * f_soft;

    // 4. Rim light (back-right-above) for crisp dark-metal silhouette & top-plate reflections
    let rim_d = normalize3([-0.42, 0.54, -0.73]);
    let r_soft = smoothstep_f32(0.85, 0.965, dot3(d, rim_d));
    col[0] += 2.40 * r_soft;
    col[1] += 2.45 * r_soft;
    col[2] += 2.58 * r_soft;

    // 5. Overhead soft strip (catches specular highlights on 3mm rounded top edges)
    let top_soft = smoothstep_f32(0.88, 0.98, d[1]);
    col[0] += 1.30 * top_soft;
    col[1] += 1.30 * top_soft;
    col[2] += 1.35 * top_soft;
}

impl StudioIbl {
    pub fn global() -> &'static Self {
        STUDIO_IBL.get_or_init(Self::build)
    }

    fn build() -> Self {
        // 1. Diffuse irradiance map (48 x 24)
        let irr_w = 48_usize;
        let irr_h = 24_usize;
        let mut irr_data = vec![[0.0_f32; 3]; irr_w * irr_h];
        for y in 0..irr_h {
            let theta = ((y as f32 + 0.5) / irr_h as f32) * std::f32::consts::PI;
            for x in 0..irr_w {
                let phi = (((x as f32 + 0.5) / irr_w as f32) - 0.5) * 2.0 * std::f32::consts::PI;
                let n = [theta.sin() * phi.cos(), theta.cos(), theta.sin() * phi.sin()];
                let (t, b) = make_basis(n);
                let mut acc = [0.0_f32; 3];
                const SAMPLES: u32 = 64;
                for i in 0..SAMPLES {
                    let (u1, u2) = hammersley(i, SAMPLES);
                    let r = u1.sqrt();
                    let a = 2.0 * std::f32::consts::PI * u2;
                    let lx = r * a.cos();
                    let ly = r * a.sin();
                    let lz = (1.0 - u1).max(0.0).sqrt();
                    let dir = [
                        t[0] * lx + b[0] * ly + n[0] * lz,
                        t[1] * lx + b[1] * ly + n[1] * lz,
                        t[2] * lx + b[2] * ly + n[2] * lz,
                    ];
                    let e = eval_studio_env(dir);
                    acc[0] += e[0];
                    acc[1] += e[1];
                    acc[2] += e[2];
                }
                // Diffuse ambient fill excludes double-counting the hot specular softboxes
                // (which remain full-strength in `specular_mips` for metals/glass) so dark
                // matte dielectrics read true to their base tint instead of lifting to chalk.
                const DIFFUSE_IBL_SCALE: f32 = 0.42;
                let inv = DIFFUSE_IBL_SCALE / (SAMPLES as f32);
                irr_data[y * irr_w + x] = [acc[0] * inv, acc[1] * inv, acc[2] * inv];
            }
        }
        let irradiance = EquirectMap {
            width: irr_w,
            height: irr_h,
            data: irr_data,
        };

        // 2. Specular prefiltered maps (slice 32b: from the reflection studio, a mirror level and
        //    seven roughness levels; see studio_reflect.rs).
        let mut specular_mips = Vec::with_capacity(crate::studio_reflect::SPECULAR_MIPS.len());
        for (mw, mh, rough, samples) in crate::studio_reflect::SPECULAR_MIPS {
            let mut data = vec![[0.0_f32; 3]; mw * mh];
            let alpha = (rough * rough).max(0.002);
            for y in 0..mh {
                let theta = ((y as f32 + 0.5) / mh as f32) * std::f32::consts::PI;
                for x in 0..mw {
                    let phi = (((x as f32 + 0.5) / mw as f32) - 0.5) * 2.0 * std::f32::consts::PI;
                    let r_dir = [theta.sin() * phi.cos(), theta.cos(), theta.sin() * phi.sin()];
                    if rough <= 0.0 {
                        data[y * mw + x] = crate::studio_reflect::eval_reflection_env(r_dir);
                        continue;
                    }
                    let (t, b) = make_basis(r_dir);
                    let mut acc = [0.0_f32; 3];
                    let mut w_sum = 0.0_f32;
                    for i in 0..samples {
                        let (u1, u2) = hammersley(i, samples);
                        let h = importance_sample_ggx(u1, u2, alpha, t, b, r_dir);
                        let v_dot_h = dot3(r_dir, h);
                        let l = normalize3([
                            2.0 * v_dot_h * h[0] - r_dir[0],
                            2.0 * v_dot_h * h[1] - r_dir[1],
                            2.0 * v_dot_h * h[2] - r_dir[2],
                        ]);
                        let ndotl = dot3(r_dir, l).max(0.0);
                        if ndotl > 0.0 {
                            let e = crate::studio_reflect::eval_reflection_env(l);
                            acc[0] += e[0] * ndotl;
                            acc[1] += e[1] * ndotl;
                            acc[2] += e[2] * ndotl;
                            w_sum += ndotl;
                        }
                    }
                    let inv = if w_sum > 1e-6 { 1.0 / w_sum } else { 0.0 };
                    data[y * mw + x] = [acc[0] * inv, acc[1] * inv, acc[2] * inv];
                }
            }
            specular_mips.push(EquirectMap {
                width: mw,
                height: mh,
                data,
            });
        }

        // 3. 2D Split-Sum BRDF LUT (48 x 48)
        let lut_n = 48_usize;
        let mut brdf_lut = vec![[0.0_f32; 2]; lut_n * lut_n];
        const LUT_SAMPLES: u32 = 48;
        for ry in 0..lut_n {
            let rough = ((ry as f32 + 0.5) / lut_n as f32).clamp(0.04, 1.0);
            let alpha = rough * rough;
            for vx in 0..lut_n {
                let ndotv = ((vx as f32 + 0.5) / lut_n as f32).clamp(0.01, 1.0);
                let v = [(1.0 - ndotv * ndotv).max(0.0).sqrt(), 0.0, ndotv];
                let mut a_acc = 0.0_f32;
                let mut b_acc = 0.0_f32;
                for i in 0..LUT_SAMPLES {
                    let (u1, u2) = hammersley(i, LUT_SAMPLES);
                    let h = importance_sample_ggx(u1, u2, alpha, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
                    let v_dot_h = dot3(v, h).max(0.0);
                    let l = normalize3([
                        2.0 * v_dot_h * h[0] - v[0],
                        2.0 * v_dot_h * h[1] - v[1],
                        2.0 * v_dot_h * h[2] - v[2],
                    ]);
                    let ndotl = l[2].max(0.0);
                    let ndoth = h[2].max(1e-5);
                    if ndotl > 0.0 {
                        let g = g_smith_ibl(ndotv, ndotl, rough);
                        let g_vis = (g * v_dot_h) / (ndoth * ndotv).max(1e-5);
                        let fc = (1.0 - v_dot_h).powi(5);
                        a_acc += (1.0 - fc) * g_vis;
                        b_acc += fc * g_vis;
                    }
                }
                let inv = 1.0 / (LUT_SAMPLES as f32);
                brdf_lut[ry * lut_n + vx] = [a_acc * inv, b_acc * inv];
            }
        }

        Self {
            irradiance,
            specular_mips,
            brdf_lut_size: lut_n,
            brdf_lut,
        }
    }

    #[inline]
    pub fn sample_irradiance(&self, n: [f32; 3]) -> [f32; 3] {
        self.irradiance.sample_dir(n)
    }

    #[inline]
    pub fn sample_specular(&self, r: [f32; 3], roughness: f32) -> [f32; 3] {
        // Slice 32b: the two levels whose roughness brackets this one.
        let (l0, l1, f) = crate::studio_reflect::mip_position(roughness);
        let c0 = self.specular_mips[l0].sample_dir(r);
        if l0 == l1 || f <= 1e-4 {
            c0
        } else {
            let c1 = self.specular_mips[l1].sample_dir(r);
            [
                c0[0] + (c1[0] - c0[0]) * f,
                c0[1] + (c1[1] - c0[1]) * f,
                c0[2] + (c1[2] - c0[2]) * f,
            ]
        }
    }

    #[inline]
    pub fn sample_brdf(&self, ndotv: f32, roughness: f32) -> [f32; 2] {
        let n = self.brdf_lut_size;
        let fx = ndotv.clamp(0.0, 1.0) * (n - 1) as f32;
        let fy = roughness.clamp(0.0, 1.0) * (n - 1) as f32;
        let x0 = (fx.floor() as usize).min(n - 1);
        let y0 = (fy.floor() as usize).min(n - 1);
        let x1 = (x0 + 1).min(n - 1);
        let y1 = (y0 + 1).min(n - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;

        let c00 = self.brdf_lut[y0 * n + x0];
        let c10 = self.brdf_lut[y0 * n + x1];
        let c01 = self.brdf_lut[y1 * n + x0];
        let c11 = self.brdf_lut[y1 * n + x1];

        [
            (c00[0] + (c10[0] - c00[0]) * tx) * (1.0 - ty)
                + (c01[0] + (c11[0] - c01[0]) * tx) * ty,
            (c00[1] + (c10[1] - c00[1]) * tx) * (1.0 - ty)
                + (c01[1] + (c11[1] - c01[1]) * tx) * ty,
        ]
    }
}

#[inline]
fn hammersley(i: u32, n: u32) -> (f32, f32) {
    let bits = i.reverse_bits();
    let u2 = (bits as f32) * 2.3283064e-10; // / 2^32
    ((i as f32 + 0.5) / (n as f32), u2)
}

#[inline]
fn importance_sample_ggx(
    u1: f32,
    u2: f32,
    alpha: f32,
    t: [f32; 3],
    b: [f32; 3],
    n: [f32; 3],
) -> [f32; 3] {
    let a2 = alpha * alpha;
    let phi = 2.0 * std::f32::consts::PI * u2;
    let cos_t = ((1.0 - u1) / (1.0 + (a2 - 1.0) * u1)).max(0.0).sqrt();
    let sin_t = (1.0 - cos_t * cos_t).max(0.0).sqrt();
    let hx = sin_t * phi.cos();
    let hy = sin_t * phi.sin();
    let hz = cos_t;
    normalize3([
        t[0] * hx + b[0] * hy + n[0] * hz,
        t[1] * hx + b[1] * hy + n[1] * hz,
        t[2] * hx + b[2] * hy + n[2] * hz,
    ])
}

#[inline]
fn g_smith_ibl(ndotv: f32, ndotl: f32, roughness: f32) -> f32 {
    let k = (roughness * roughness) * 0.5;
    let gv = ndotv / (ndotv * (1.0 - k) + k).max(1e-5);
    let gl = ndotl / (ndotl * (1.0 - k) + k).max(1e-5);
    gv * gl
}

// ---------------------------------------------------------------------------
// Cook-Torrance PBR direct + IBL evaluation
// ---------------------------------------------------------------------------

#[inline]
pub fn shade_pbr_pixel_hdr(
    base_color: [f32; 3],
    roughness: f32,
    metallic: f32,
    ao: f32,
    n: [f32; 3],
    v: [f32; 3],
    shadow: f32,
    ibl: &StudioIbl,
) -> [f32; 3] {
    let rough = roughness.clamp(0.04, 1.0);
    let metal = metallic.clamp(0.0, 1.0);
    let alpha = (rough * rough).max(0.002);
    let a2 = alpha * alpha;

    let ndotv = dot3(n, v).max(1e-4);
    let f0 = [
        0.04 * (1.0 - metal) + base_color[0] * metal,
        0.04 * (1.0 - metal) + base_color[1] * metal,
        0.04 * (1.0 - metal) + base_color[2] * metal,
    ];

    // 1. Direct key directional light (Cook-Torrance GGX + height-correlated Smith + Schlick)
    let l = normalize3(KEY_LIGHT_DIR);
    let ndotl = dot3(n, l).max(0.0);
    let mut direct = [0.0_f32; 3];
    if ndotl > 0.0 && shadow > 1e-4 {
        let h = normalize3([v[0] + l[0], v[1] + l[1], v[2] + l[2]]);
        let ndoth = dot3(n, h).max(0.0);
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
            direct[c] = (diff + spec) * KEY_LIGHT_RADIANCE[c] * ndotl * shadow;
        }
    }

    // 2. Indirect Studio IBL (diffuse irradiance + split-sum prefiltered specular)
    let r = normalize3([
        2.0 * ndotv * n[0] - v[0],
        2.0 * ndotv * n[1] - v[1],
        2.0 * ndotv * n[2] - v[2],
    ]);
    let irr = ibl.sample_irradiance(n);
    let pref = ibl.sample_specular(r, rough);
    let brdf = ibl.sample_brdf(ndotv, rough);

    let f_ibl_t = (1.0 - ndotv).powi(5);
    let spec_ao = ((ndotv + ao).powi(2) - 1.0 + ao).clamp(0.10, 1.0);
    // Damp broad mirror-softbox IBL haze on very rough matte dielectrics while keeping
    // glossy dielectrics and all metals at 100% specular strength.
    let rough_diel_damp = 1.0 - (1.0 - metal) * (rough * rough) * 0.68;
    let mut color = [0.0_f32; 3];
    for c in 0..3 {
        let f_max = f0[c].max(1.0 - rough);
        let f_ibl = f0[c] + (f_max - f0[c]) * f_ibl_t;
        let kd_ibl = (1.0 - f_ibl) * (1.0 - metal);
        let diff_ibl = kd_ibl * base_color[c] * irr[c] * ao;
        let spec_ibl = pref[c] * (f0[c] * brdf[0] + brdf[1]) * spec_ao * rough_diel_damp;
        color[c] = (direct[c] + diff_ibl + spec_ibl) * PBR_EXPOSURE;
    }

    color
}

#[inline]
pub fn shade_pbr_pixel(
    base_color: [f32; 3],
    roughness: f32,
    metallic: f32,
    ao: f32,
    n: [f32; 3],
    v: [f32; 3],
    shadow: f32,
    ibl: &StudioIbl,
) -> [f32; 3] {
    aces_filmic_rgb(shade_pbr_pixel_hdr(
        base_color, roughness, metallic, ao, n, v, shadow, ibl,
    ))
}

// ---------------------------------------------------------------------------
// Orthographic key-light shadow map with 3x3 PCF filtering
// ---------------------------------------------------------------------------

pub struct ShadowMap {
    size: usize,
    depth: Vec<f32>,
    /// Optional transparent caster shadow buffer (populated only when scene has transparent parts).
    trans_depth: Option<Vec<f32>>,
    trans_tint: Option<Vec<[f32; 3]>>,
    center: Vec3,
    right: Vec3,
    up: Vec3,
    forward: Vec3,
    half_extent: f64,
    z_span: f64,
    /// Slice 61: scenes with skin get a finer map read through a wide, continuous filter
    /// (`sample_soft`; 0 = the 3x3 nearest-texel taps every other scene keeps).
    soft_radius: usize,
}

/// Slice 61: a person's skin shows a shadow's edge as nothing else does: on the standard map
/// (5 mm texels on a standing figure, nearest-texel taps, a bias of 1 to 3 cm) the shadow one
/// part of the body casts on another was a grainy patch with stepped edges.
const SKIN_SHADOW_MAP_SIZE: usize = 1024;
/// Texels each side of the sample: a penumbra about 2 cm wide on a standing figure.
const SKIN_SHADOW_FILTER_RADIUS: usize = 4;
/// Depth bias as a fraction of the map's depth span; the receiver's own slope is followed tap by
/// tap, so this only has to cover the map's depth error.
const SKIN_SHADOW_BIAS: f32 = 0.0012;
/// Steepest receiver slope (depth per unit across the map) the taps follow.
const SKIN_SHADOW_MAX_SLOPE: f32 = 3.0;

fn scene_has_skin(scene: &SceneMesh) -> bool {
    scene
        .meshes
        .iter()
        .any(|pm| pm.materials.iter().any(|m| m.base == crate::material::BaseMaterial::Skin))
}

impl ShadowMap {
    pub fn build(scene: &SceneMesh, frame: SceneFrame, x_shifts: &[f64]) -> Self {
        Self::build_with_pbr(scene, None, frame, x_shifts)
    }

    pub fn build_with_pbr(
        scene: &SceneMesh,
        pbr: Option<&PbrTextureSet>,
        frame: SceneFrame,
        x_shifts: &[f64],
    ) -> Self {
        let maps = pbr.map(|p| RenderMaps {
            size: p.size,
            layout: &p.layout,
            base_color_mips: &p.base_color_mips,
            orm_mips: Some(&p.orm_mips),
            normal_mips: Some(&p.normal_mips),
            alpha_mips: p.alpha_mips.as_ref(),
            part_thickness_m: &p.part_thickness_m,
        });
        Self::build_with_maps(scene, maps.as_ref(), frame, x_shifts)
    }

    pub(crate) fn build_with_maps(
        scene: &SceneMesh,
        maps: Option<&RenderMaps<'_>>,
        frame: SceneFrame,
        x_shifts: &[f64],
    ) -> Self {
        Self::build_with_maps_sized(scene, maps, frame, x_shifts, SHADOW_MAP_SIZE)
    }

    /// Slice 11b: a shadow map of `size` texels a side (the toon preview uses a finer map with
    /// [`ShadowMap::sample_filtered`] for clean cel shadow edges).
    /// Slice 11b: the width of one shadow-map texel in metres.
    pub fn texel_m(&self) -> f64 {
        2.0 * self.half_extent / self.size as f64
    }

    pub fn build_sized(scene: &SceneMesh, frame: SceneFrame, x_shifts: &[f64], size: usize) -> Self {
        Self::build_with_maps_sized(scene, None, frame, x_shifts, size.clamp(64, 4096))
    }

    pub(crate) fn build_with_maps_sized(
        scene: &SceneMesh,
        maps: Option<&RenderMaps<'_>>,
        frame: SceneFrame,
        x_shifts: &[f64],
        size: usize,
    ) -> Self {
        let skin = size == SHADOW_MAP_SIZE && scene_has_skin(scene);
        let size = if skin { SKIN_SHADOW_MAP_SIZE } else { size };
        let l = Vec3::new(
            KEY_LIGHT_DIR[0] as f64,
            KEY_LIGHT_DIR[1] as f64,
            KEY_LIGHT_DIR[2] as f64,
        )
        .normalize();
        let forward = l.scale(-1.0);
        let world_up = Vec3::new(0.0, 1.0, 0.0);
        let right = forward.cross(world_up).normalize();
        let up = right.cross(forward).normalize();

        let extra_x = x_shifts
            .iter()
            .map(|s| s.abs())
            .fold(0.0_f64, f64::max);
        let half_extent = (frame.radius * 1.45 + extra_x).max(0.25);
        let z_span = half_extent * 3.0;
        let center = frame.target;
        let mut depth = vec![f32::INFINITY; size * size];

        let has_trans = scene_has_transparent(scene);
        let has_cut = scene_has_cutout(scene);
        let mut trans_depth = if has_trans {
            Some(vec![f32::INFINITY; size * size])
        } else {
            None
        };
        let mut trans_tint = if has_trans {
            Some(vec![[1.0_f32, 1.0, 1.0]; size * size])
        } else {
            None
        };
        // Track which transparent mesh last darkened each shadow texel so hollow double-walled
        // vessels don't over-darken the same texel twice.
        let mut trans_owner = if has_trans {
            vec![-1_i32; size * size]
        } else {
            Vec::new()
        };

        let scale_xy = (size as f64) / (2.0 * half_extent);

        for &dx in x_shifts {
            for (mi, pm) in scene.meshes.iter().enumerate() {
                let is_trans_part = has_trans && part_is_transparent(pm);
                let is_cut_part = has_cut && part_is_cutout(pm);
                let thick = maps
                    .and_then(|m| m.part_thickness_m.get(mi).copied())
                    .unwrap_or(0.01);

                for (ti, tri) in pm.triangles.iter().enumerate() {
                    let mut p = [[0.0_f64; 3]; 3];
                    for k in 0..3 {
                        let v = Vec3::new(tri.v[k].x + dx, tri.v[k].y, tri.v[k].z).sub(center);
                        let sx = (v.dot(right) + half_extent) * scale_xy;
                        let sy = (half_extent - v.dot(up)) * scale_xy;
                        let sz = v.dot(forward);
                        p[k] = [sx, sy, sz];
                    }
                    let area = (p[1][0] - p[0][0]) * (p[2][1] - p[0][1])
                        - (p[1][1] - p[0][1]) * (p[2][0] - p[0][0]);
                    if area.abs() < 1e-6 {
                        continue;
                    }
                    let inv_area = 1.0 / area;
                    let min_x = p[0][0].min(p[1][0]).min(p[2][0]).floor().max(0.0) as usize;
                    let max_x = p[0][0]
                        .max(p[1][0])
                        .max(p[2][0])
                        .ceil()
                        .min((size - 1) as f64) as usize;
                    let min_y = p[0][1].min(p[1][1]).min(p[2][1]).floor().max(0.0) as usize;
                    let max_y = p[0][1]
                        .max(p[1][1])
                        .max(p[2][1])
                        .ceil()
                        .min((size - 1) as f64) as usize;
                    if min_x > max_x || min_y > max_y {
                        continue;
                    }

                    let tri_mat = pm.triangle_material(ti);
                    let tri_is_trans = is_trans_part && tri_mat.is_some_and(|m| m.is_transparent());
                    let tri_is_cut = is_cut_part && tri_mat.is_some_and(|m| m.is_cutout());
                    let tri_uv = if (tri_is_cut || tri_is_trans) && maps.is_some() {
                        Some(maps.unwrap().layout.atlas_uvs[mi][ti])
                    } else {
                        None
                    };
                    let trans_tau = if tri_is_trans {
                        let m = tri_mat.unwrap();
                        let props = OpticalMaterialProps::from_material(m, thick);
                        Some(transparent_shadow_transmittance(m.effective_base_linear(), props))
                    } else {
                        None
                    };

                    for y in min_y..=max_y {
                        let cy = y as f64 + 0.5;
                        for x in min_x..=max_x {
                            let cx = x as f64 + 0.5;
                            let w0 = ((p[1][0] - cx) * (p[2][1] - cy)
                                - (p[1][1] - cy) * (p[2][0] - cx))
                                * inv_area;
                            let w1 = ((p[2][0] - cx) * (p[0][1] - cy)
                                - (p[2][1] - cy) * (p[0][0] - cx))
                                * inv_area;
                            let w2 = 1.0 - w0 - w1;
                            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                                if tri_is_cut {
                                    if let (Some(maps_ref), Some(uvs)) = (maps, tri_uv) {
                                        if let Some(amips) = maps_ref.alpha_mips {
                                            let u = w0 * uvs[0][0] + w1 * uvs[1][0] + w2 * uvs[2][0];
                                            let v = w0 * uvs[0][1] + w1 * uvs[1][1] + w2 * uvs[2][1];
                                            if amips.sample_trilinear(u, v, 0.0) < 0.5 {
                                                continue;
                                            }
                                        }
                                    }
                                }
                                let z = (w0 * p[0][2] + w1 * p[1][2] + w2 * p[2][2]) as f32;
                                let idx = y * size + x;
                                if let Some(tau) = trans_tau {
                                    let td = trans_depth.as_mut().unwrap();
                                    let tt = trans_tint.as_mut().unwrap();
                                    if z < td[idx] {
                                        td[idx] = z;
                                    }
                                    let owner_key = (mi as i32) + 1;
                                    if trans_owner[idx] != owner_key {
                                        trans_owner[idx] = owner_key;
                                        for c in 0..3 {
                                            tt[idx][c] = (tt[idx][c] * tau[c]).clamp(0.14, 1.0);
                                        }
                                    }
                                } else if z < depth[idx] {
                                    depth[idx] = z;
                                }
                            }
                        }
                    }
                }
            }
        }

        Self {
            size,
            depth,
            trans_depth,
            trans_tint,
            center,
            right,
            up,
            forward,
            half_extent,
            z_span,
            soft_radius: if skin { SKIN_SHADOW_FILTER_RADIUS } else { 0 },
        }
    }

    /// Sample soft shadow visibility in `[0.0, 1.0]` (1 = lit, 0 = shadowed) with 3x3 PCF.
    #[inline]
    pub fn sample_pcf(&self, world_pos: Vec3, normal: [f32; 3]) -> f32 {
        if self.soft_radius > 0 {
            return self.sample_soft(world_pos, normal, self.soft_radius);
        }
        let rel = world_pos.sub(self.center);
        let scale_xy = (self.size as f64) / (2.0 * self.half_extent);
        let fx = (rel.dot(self.right) + self.half_extent) * scale_xy;
        let fy = (self.half_extent - rel.dot(self.up)) * scale_xy;
        let z = rel.dot(self.forward) as f32;

        let ix = fx.floor() as isize;
        let iy = fy.floor() as isize;
        if ix < 1 || iy < 1 || ix >= (self.size as isize - 1) || iy >= (self.size as isize - 1) {
            return 1.0;
        }

        let ndotl = dot3(normal, normalize3(KEY_LIGHT_DIR)).clamp(0.0, 1.0);
        let bias = ((0.0025 + 0.0055 * (1.0 - ndotl)) * (self.z_span as f32)).max(0.002);

        let mut lit = 0.0_f32;
        for dy in -1_isize..=1 {
            let sy = (iy + dy) as usize;
            for dx in -1_isize..=1 {
                let sx = (ix + dx) as usize;
                let d_map = self.depth[sy * self.size + sx];
                if z - bias <= d_map {
                    lit += 1.0;
                }
            }
        }
        lit * (1.0 / 9.0)
    }

    /// Sample coloured soft shadow transmittance RGB in `[0.0, 1.0]^3` with 3x3 PCF:
    /// opaque/masked casters block to `0`, transparent casters transmit lighter tinted light.
    #[inline]
    pub fn sample_pcf_rgb(&self, world_pos: Vec3, normal: [f32; 3]) -> [f32; 3] {
        let Some(ref td) = self.trans_depth else {
            let s = self.sample_pcf(world_pos, normal);
            return [s, s, s];
        };
        let tt = self.trans_tint.as_ref().unwrap();

        let rel = world_pos.sub(self.center);
        let scale_xy = (self.size as f64) / (2.0 * self.half_extent);
        let fx = (rel.dot(self.right) + self.half_extent) * scale_xy;
        let fy = (self.half_extent - rel.dot(self.up)) * scale_xy;
        let z = rel.dot(self.forward) as f32;

        let ix = fx.floor() as isize;
        let iy = fy.floor() as isize;
        if ix < 1 || iy < 1 || ix >= (self.size as isize - 1) || iy >= (self.size as isize - 1) {
            return [1.0, 1.0, 1.0];
        }

        let ndotl = dot3(normal, normalize3(KEY_LIGHT_DIR)).clamp(0.0, 1.0);
        let bias = ((0.0025 + 0.0055 * (1.0 - ndotl)) * (self.z_span as f32)).max(0.002);

        let mut acc = [0.0_f32; 3];
        for dy in -1_isize..=1 {
            let sy = (iy + dy) as usize;
            for dx in -1_isize..=1 {
                let sx = (ix + dx) as usize;
                let idx = sy * self.size + sx;
                if z - bias > self.depth[idx] {
                    // Shadowed by opaque or solid cutout geometry
                } else if z - bias > td[idx] {
                    // Lighter tinted shadow through transparent glass/liquid
                    let tint = tt[idx];
                    acc[0] += tint[0];
                    acc[1] += tint[1];
                    acc[2] += tint[2];
                } else {
                    acc[0] += 1.0;
                    acc[1] += 1.0;
                    acc[2] += 1.0;
                }
            }
        }
        [acc[0] * (1.0 / 9.0), acc[1] * (1.0 / 9.0), acc[2] * (1.0 / 9.0)]
    }

    /// Slice 11b: shadow visibility in `[0.0, 1.0]` from a bilinearly weighted
    /// `(2 * radius + 1)`-texel box of depth tests. Unlike [`ShadowMap::sample_pcf`], whose
    /// nearest-texel taps step from texel to texel, the result varies continuously across the
    /// map, so a threshold of it (the toon cel ramp) draws a clean, unstepped shadow edge.
    #[inline]
    pub fn sample_filtered(&self, world_pos: Vec3, normal: [f32; 3], radius: usize) -> f32 {
        let rel = world_pos.sub(self.center);
        let scale_xy = (self.size as f64) / (2.0 * self.half_extent);
        // Continuous texel coordinates with texel centres on integers.
        let gx = (rel.dot(self.right) + self.half_extent) * scale_xy - 0.5;
        let gy = (self.half_extent - rel.dot(self.up)) * scale_xy - 0.5;
        let z = rel.dot(self.forward) as f32;
        let r = radius.clamp(1, 4) as isize;
        let ix = gx.floor() as isize;
        let iy = gy.floor() as isize;
        if ix - r < 0 || iy - r < 0 || ix + r + 1 >= self.size as isize || iy + r + 1 >= self.size as isize {
            return 1.0;
        }
        let tx = (gx - ix as f64) as f32;
        let ty = (gy - iy as f64) as f32;
        let ndotl = dot3(normal, normalize3(KEY_LIGHT_DIR)).clamp(0.0, 1.0);
        let bias = ((0.0025 + 0.0055 * (1.0 - ndotl)) * (self.z_span as f32)).max(0.002);
        let n = 2 * r + 2;
        let weight = |k: isize, t: f32| -> f32 {
            if k == 0 {
                1.0 - t
            } else if k == n - 1 {
                t
            } else {
                1.0
            }
        };
        let mut lit = 0.0_f32;
        for ky in 0..n {
            let wy = weight(ky, ty);
            let row = (iy - r + ky) as usize * self.size;
            for kx in 0..n {
                let d_map = self.depth[row + (ix - r + kx) as usize];
                if z - bias <= d_map {
                    lit += wy * weight(kx, tx);
                }
            }
        }
        let side = (2 * r + 1) as f32;
        (lit / (side * side)).clamp(0.0, 1.0)
    }

    /// Slice 61: the wide continuous filter for skin. Each tap compares against the receiver's
    /// own plane (its depth at that tap, from the surface normal) instead of one depth with a
    /// large constant bias, so a wide filter neither shadows a slope with itself nor needs a bias
    /// that lifts the shadow off the fold that casts it.
    #[inline]
    fn sample_soft(&self, world_pos: Vec3, normal: [f32; 3], radius: usize) -> f32 {
        let rel = world_pos.sub(self.center);
        let scale_xy = (self.size as f64) / (2.0 * self.half_extent);
        let gx = (rel.dot(self.right) + self.half_extent) * scale_xy - 0.5;
        let gy = (self.half_extent - rel.dot(self.up)) * scale_xy - 0.5;
        let z = rel.dot(self.forward) as f32;
        let r = radius.clamp(1, 8) as isize;
        let ix = gx.floor() as isize;
        let iy = gy.floor() as isize;
        if ix - r < 0 || iy - r < 0 || ix + r + 1 >= self.size as isize || iy + r + 1 >= self.size as isize {
            return 1.0;
        }
        let tx = (gx - ix as f64) as f32;
        let ty = (gy - iy as f64) as f32;
        // The receiver's plane in the light's frame: depth change per texel across and down.
        let n = Vec3::new(normal[0] as f64, normal[1] as f64, normal[2] as f64);
        let nz = n.dot(self.forward) as f32;
        let texel = (1.0 / scale_xy) as f32;
        let (dzdx, dzdy) = if nz < -1e-3 {
            let lim = SKIN_SHADOW_MAX_SLOPE;
            let sx = (-(n.dot(self.right) as f32) / nz).clamp(-lim, lim);
            let sy = (-(n.dot(self.up) as f32) / nz).clamp(-lim, lim);
            (sx * texel, -sy * texel)
        } else {
            (0.0, 0.0)
        };
        let bias = (SKIN_SHADOW_BIAS * self.z_span as f32).max(0.0015) + 0.75 * (dzdx.abs() + dzdy.abs());
        let taps = 2 * r + 2;
        let weight = |k: isize, t: f32| -> f32 {
            if k == 0 {
                1.0 - t
            } else if k == taps - 1 {
                t
            } else {
                1.0
            }
        };
        let mut lit = 0.0_f32;
        for ky in 0..taps {
            let wy = weight(ky, ty);
            let oy = (ky - r) as f32 - ty;
            let row = (iy - r + ky) as usize * self.size;
            for kx in 0..taps {
                let ox = (kx - r) as f32 - tx;
                let d_map = self.depth[row + (ix - r + kx) as usize];
                if z + dzdx * ox + dzdy * oy - bias <= d_map {
                    lit += wy * weight(kx, tx);
                }
            }
        }
        let side = (2 * r + 1) as f32;
        (lit / (side * side)).clamp(0.0, 1.0)
    }
}

// ---------------------------------------------------------------------------
// Real-geometry ground-plane contact occlusion grid (`y = 0`)
// ---------------------------------------------------------------------------

pub(crate) struct GroundContactGrid {
    res: usize,
    min_x: f64,
    min_z: f64,
    inv_span_x: f64,
    inv_span_z: f64,
    occ: Vec<f32>,
}

impl GroundContactGrid {
    pub(crate) fn build(scene: &SceneMesh, x_shifts: &[f64], frame_radius: f64) -> Self {
        const RES: usize = 96;
        let pad = (frame_radius * 0.42).clamp(0.14, 0.85);
        let min_dx = x_shifts.iter().copied().fold(0.0_f64, f64::min);
        let max_dx = x_shifts.iter().copied().fold(0.0_f64, f64::max);
        let min_x = scene.bounds.min.x + min_dx - pad;
        let max_x = scene.bounds.max.x + max_dx + pad;
        let min_z = scene.bounds.min.z - pad;
        let max_z = scene.bounds.max.z + pad;
        let span_x = (max_x - min_x).max(0.05);
        let span_z = (max_z - min_z).max(0.05);
        let inv_span_x = (RES as f64) / span_x;
        let inv_span_z = (RES as f64) / span_z;
        let contact_h = (frame_radius * 0.24).clamp(0.08, 0.36);

        let mut raw = vec![0.0_f32; RES * RES];
        for &dx in x_shifts {
            for pm in &scene.meshes {
                for (ti, tri) in pm.triangles.iter().enumerate() {
                    if pm.triangle_material(ti).is_some_and(|m| m.is_transparent()) {
                        continue;
                    }
                    let y_min = tri.v[0].y.min(tri.v[1].y).min(tri.v[2].y);
                    let y_max = tri.v[0].y.max(tri.v[1].y).max(tri.v[2].y);
                    if y_min > contact_h || y_max < -0.02 {
                        continue;
                    }
                    let p0 = ((tri.v[0].x + dx - min_x) * inv_span_x, (tri.v[0].z - min_z) * inv_span_z);
                    let p1 = ((tri.v[1].x + dx - min_x) * inv_span_x, (tri.v[1].z - min_z) * inv_span_z);
                    let p2 = ((tri.v[2].x + dx - min_x) * inv_span_x, (tri.v[2].z - min_z) * inv_span_z);
                    let gx0 = p0.0.min(p1.0).min(p2.0).floor().max(0.0) as usize;
                    let gx1 = (p0.0.max(p1.0).max(p2.0).ceil() as isize).clamp(0, (RES - 1) as isize) as usize;
                    let gz0 = p0.1.min(p1.1).min(p2.1).floor().max(0.0) as usize;
                    let gz1 = (p0.1.max(p1.1).max(p2.1).ceil() as isize).clamp(0, (RES - 1) as isize) as usize;
                    let area = (p1.0 - p0.0) * (p2.1 - p0.1) - (p2.0 - p0.0) * (p1.1 - p0.1);
                    let y_weight = if y_min <= 0.01 {
                        1.0_f32
                    } else {
                        (1.0 - (y_min / contact_h)).clamp(0.0, 1.0).powf(1.4) as f32
                    };
                    if area.abs() < 1e-6 {
                        // Nearly vertical triangle right on the contact contour: stamp its 2D edge footprint!
                        for gz in gz0..=gz1 {
                            for gx in gx0..=gx1 {
                                let idx = gz * RES + gx;
                                if y_weight > raw[idx] {
                                    raw[idx] = y_weight;
                                }
                            }
                        }
                        continue;
                    }
                    let inv_a = 1.0 / area;
                    for gz in gz0..=gz1 {
                        let cz = gz as f64 + 0.5;
                        for gx in gx0..=gx1 {
                            let cx = gx as f64 + 0.5;
                            let w0 = ((p1.0 - cx) * (p2.1 - cz) - (p2.0 - cx) * (p1.1 - cz)) * inv_a;
                            let w1 = ((p2.0 - cx) * (p0.1 - cz) - (p0.0 - cx) * (p2.1 - cz)) * inv_a;
                            let w2 = 1.0 - w0 - w1;
                            if w0 >= -0.05 && w1 >= -0.05 && w2 >= -0.05 {
                                let y_here = w0 * tri.v[0].y + w1 * tri.v[1].y + w2 * tri.v[2].y;
                                let w = if y_here <= 0.015 {
                                    1.0_f32
                                } else {
                                    (1.0 - (y_here / contact_h)).clamp(0.0, 1.0).powf(1.5) as f32
                                };
                                let idx = gz * RES + gx;
                                if w > raw[idx] {
                                    raw[idx] = w;
                                }
                            }
                        }
                    }
                }
            }
        }

        // Two passes of separable 7-tap box blur turn the exact contact footprint into a soft,
        // organic ambient-occlusion halo hugging where parts meet or enter the ground plane.
        let mut tmp = vec![0.0_f32; RES * RES];
        let mut cur = raw;
        for _ in 0..2 {
            for z in 0..RES {
                let row = z * RES;
                for x in 0..RES {
                    let mut sum = 0.0_f32;
                    let mut cnt = 0.0_f32;
                    let x0 = x.saturating_sub(3);
                    let x1 = (x + 3).min(RES - 1);
                    for nx in x0..=x1 {
                        sum += cur[row + nx];
                        cnt += 1.0;
                    }
                    tmp[row + x] = sum / cnt;
                }
            }
            for z in 0..RES {
                let z0 = z.saturating_sub(3);
                let z1 = (z + 3).min(RES - 1);
                for x in 0..RES {
                    let mut sum = 0.0_f32;
                    let mut cnt = 0.0_f32;
                    for nz in z0..=z1 {
                        sum += tmp[nz * RES + x];
                        cnt += 1.0;
                    }
                    cur[z * RES + x] = sum / cnt;
                }
            }
        }

        Self {
            res: RES,
            min_x,
            min_z,
            inv_span_x,
            inv_span_z,
            occ: cur,
        }
    }

    #[inline]
    pub(crate) fn sample(&self, x: f64, z: f64) -> f32 {
        let fx = (x - self.min_x) * self.inv_span_x - 0.5;
        let fz = (z - self.min_z) * self.inv_span_z - 0.5;
        if fx < 0.0 || fz < 0.0 || fx >= (self.res - 1) as f64 || fz >= (self.res - 1) as f64 {
            return 0.0;
        }
        let x0 = fx.floor() as usize;
        let z0 = fz.floor() as usize;
        let tx = (fx - x0 as f64) as f32;
        let tz = (fz - z0 as f64) as f32;
        let r0 = z0 * self.res;
        let r1 = (z0 + 1) * self.res;
        let a = self.occ[r0 + x0] * (1.0 - tx) + self.occ[r0 + x0 + 1] * tx;
        let b = self.occ[r1 + x0] * (1.0 - tx) + self.occ[r1 + x0 + 1] * tx;
        (a * (1.0 - tz) + b * tz).clamp(0.0, 1.0)
    }
}

// ---------------------------------------------------------------------------
// PBR view rasterizer (perspective & orthographic, ground shadows, cutaway, tiled)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub(crate) struct PbrCam {
    pub(crate) eye: Vec3,
    pub(crate) forward: Vec3,
    pub(crate) right: Vec3,
    pub(crate) up: Vec3,
    pub(crate) is_ortho: bool,
    pub(crate) tan_half_fov_x: f64,
    pub(crate) tan_half_fov_y: f64,
    pub(crate) near: f64,
    pub(crate) half_w: f64,
    pub(crate) half_h: f64,
}

impl PbrCam {
    pub(crate) fn from_kind(frame: SceneFrame, kind: PbrCameraKind, aspect: f64) -> Self {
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
    pub(crate) fn project(&self, world: Vec3, width: f64, height: f64) -> Option<(f64, f64, f64, f64)> {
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
    pub(crate) fn pixel_ray(&self, px: f64, py: f64, width: f64, height: f64) -> (Vec3, Vec3) {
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

/// Render a physically based view of `scene` using its baked `PbrTextureSet`.
/// Supports optional cutaway height `cut_y`, tiled `x_shifts`, and per-part visibility tracking.
#[allow(clippy::too_many_arguments)]
pub fn render_pbr_view(
    scene: &SceneMesh,
    pbr: &PbrTextureSet,
    frame: SceneFrame,
    cam_kind: PbrCameraKind,
    width: u32,
    height: u32,
    supersample: u32,
    channel: PbrChannel,
    cut_y: Option<f64>,
    x_shifts: &[f64],
    show_grid: bool,
    visible_out: Option<&mut [bool]>,
) -> RenderedImage {
    render_pbr_view_with_tangents(
        scene,
        pbr,
        None,
        frame,
        cam_kind,
        width,
        height,
        supersample,
        channel,
        cut_y,
        x_shifts,
        show_grid,
        visible_out,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_pbr_view_with_tangents(
    scene: &SceneMesh,
    pbr: &PbrTextureSet,
    custom_tangents: Option<&[Vec<[[f32; 4]; 3]>]>,
    frame: SceneFrame,
    cam_kind: PbrCameraKind,
    width: u32,
    height: u32,
    supersample: u32,
    channel: PbrChannel,
    cut_y: Option<f64>,
    x_shifts: &[f64],
    show_grid: bool,
    visible_out: Option<&mut [bool]>,
) -> RenderedImage {
    render_pbr_view_internal(
        scene,
        pbr,
        custom_tangents,
        frame,
        cam_kind,
        width,
        height,
        supersample,
        channel,
        cut_y,
        x_shifts,
        show_grid,
        visible_out,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_pbr_view_internal(
    scene: &SceneMesh,
    pbr: &PbrTextureSet,
    custom_tangents: Option<&[Vec<[[f32; 4]; 3]>]>,
    frame: SceneFrame,
    cam_kind: PbrCameraKind,
    width: u32,
    height: u32,
    supersample: u32,
    channel: PbrChannel,
    cut_y: Option<f64>,
    x_shifts: &[f64],
    show_grid: bool,
    visible_out: Option<&mut [bool]>,
    trans_stats_out: Option<&mut [TransparentPartViewStat]>,
) -> RenderedImage {
    let maps = RenderMaps {
        size: pbr.size,
        layout: &pbr.layout,
        base_color_mips: &pbr.base_color_mips,
        orm_mips: Some(&pbr.orm_mips),
        normal_mips: Some(&pbr.normal_mips),
        alpha_mips: pbr.alpha_mips.as_ref(),
        part_thickness_m: &pbr.part_thickness_m,
    };
    render_atlas_view_internal(
        scene,
        &maps,
        custom_tangents,
        frame,
        cam_kind,
        width,
        height,
        supersample,
        channel,
        cut_y,
        x_shifts,
        show_grid,
        visible_out,
        trans_stats_out,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_atlas_view(
    scene: &SceneMesh,
    maps: &RenderMaps<'_>,
    custom_tangents: Option<&[Vec<[[f32; 4]; 3]>]>,
    frame: SceneFrame,
    cam_kind: PbrCameraKind,
    width: u32,
    height: u32,
    supersample: u32,
    channel: PbrChannel,
    cut_y: Option<f64>,
    x_shifts: &[f64],
    show_grid: bool,
    visible_out: Option<&mut [bool]>,
) -> RenderedImage {
    render_atlas_view_internal(
        scene,
        maps,
        custom_tangents,
        frame,
        cam_kind,
        width,
        height,
        supersample,
        channel,
        cut_y,
        x_shifts,
        show_grid,
        visible_out,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_atlas_view_internal(
    scene: &SceneMesh,
    maps: &RenderMaps<'_>,
    custom_tangents: Option<&[Vec<[[f32; 4]; 3]>]>,
    frame: SceneFrame,
    cam_kind: PbrCameraKind,
    width: u32,
    height: u32,
    supersample: u32,
    channel: PbrChannel,
    cut_y: Option<f64>,
    x_shifts: &[f64],
    show_grid: bool,
    visible_out: Option<&mut [bool]>,
    trans_stats_out: Option<&mut [TransparentPartViewStat]>,
) -> RenderedImage {
    let ibl = StudioIbl::global();
    let has_optical = scene_has_optical_features(scene);
    let has_trans = has_optical && scene_has_transparent(scene);
    let has_cut = has_optical && scene_has_cutout(scene);
    let shadow_map = if matches!(channel, PbrChannel::Shaded | PbrChannel::MatteLit) {
        if has_optical {
            Some(ShadowMap::build_with_maps(scene, Some(maps), frame, x_shifts))
        } else {
            Some(ShadowMap::build(scene, frame, x_shifts))
        }
    } else {
        None
    };

    let ss = supersample.clamp(1, 2) as usize;
    let rw = (width as usize) * ss;
    let rh = (height as usize) * ss;
    let aspect = (width as f64) / (height as f64);
    let cam = PbrCam::from_kind(frame, cam_kind, aspect);
    let clip_near = !cam.is_ortho && crate::focus_view::clips_near();

    let mut fb_rgb = vec![0.0_f32; rw * rh * 3];
    let use_glow_bloom = matches!(
        channel,
        PbrChannel::Shaded | PbrChannel::BaseColor | PbrChannel::MatteLit
    ) && scene.has_glow();
    let mut fb_glow = if use_glow_bloom {
        vec![[0.0_f32; 3]; rw * rh]
    } else {
        Vec::new()
    };
    let mut fb_z = vec![f64::INFINITY; rw * rh];
    let mut fb_part = vec![-1_i32; rw * rh];

    // 1. Background & y=0 ground plane with soft key shadow + real-geometry contact occlusion (parallel bands)
    let is_ortho_side = matches!(cam_kind, PbrCameraKind::OrthoFront | PbrCameraKind::OrthoLeft);
    let bounds = scene.bounds;
    // Slice 35: an asset with its own ground (a slab with a moat dug below y = 0) is not "sunk":
    // the studio floor drops to its lowest point instead of hiding what lies below y = 0.
    let own_floor = crate::focus_view::own_ground_floor(scene);
    let floor_y = own_floor.unwrap_or(0.0);
    let has_sunk = bounds.min.y < -0.005 && own_floor.is_none();
    let ground_contact = if !is_ortho_side && shadow_map.is_some() {
        Some(GroundContactGrid::build(scene, x_shifts, frame.radius))
    } else {
        None
    };
    let gc_ref = ground_contact.as_ref();
    let n_threads = if IN_SHEET_POOL.with(|c| c.get()) {
        1
    } else {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2)
            .clamp(1, RENDER_MAX_THREADS)
    };
    let rows_per_chunk = (rh + n_threads - 1) / n_threads;

    {
        let sm_ref = shadow_map.as_ref();
        let fill_bg_band = |y0: usize, rgb_c: &mut [f32], z_c: &mut [f64]| {
            let rows = z_c.len() / rw;
            for dy in 0..rows {
                let py = y0 + dy;
                let v_frac = (py as f32) / (rh as f32);
                // Soft studio cyclorama gradient background
                let bg_l = 0.56 - 0.14 * v_frac;
                let bg_col = [bg_l * 0.99, bg_l, bg_l * 1.02];

                for px in 0..rw {
                    let idx = dy * rw + px;
                    let mut col = bg_col;
                    let mut depth_out = f64::INFINITY;

                    if show_grid && is_ortho_side {
                        let (ro, _) = cam.pixel_ray(px as f64 + 0.5, py as f64 + 0.5, rw as f64, rh as f64);
                        col = ortho_grid_color(ro, cam_kind, bg_col);
                    } else if !is_ortho_side {
                        // Intersect y=0 ground plane
                        let (ro, rd) = cam.pixel_ray(px as f64 + 0.5, py as f64 + 0.5, rw as f64, rh as f64);
                        if rd.y < -1e-6 {
                            let t = (floor_y - ro.y) / rd.y;
                            if t > 0.0 {
                                let gp = ro.add(rd.scale(t));
                                let dist = gp.sub(Vec3::new(frame.target.x, floor_y, frame.target.z)).length();
                                let fade = (1.0 - smoothstep_f32((frame.radius * 1.4) as f32, (frame.radius * 3.6) as f32, dist as f32)).clamp(0.0, 1.0);
                                if fade > 1e-3 {
                                    // When the asset is sunk into the ground, write real y=0 ground depth
                                    // so buried geometry below y=0 is occluded cleanly by the floor surface!
                                    if has_sunk {
                                        let cz_g = gp.sub(cam.eye).dot(cam.forward);
                                        if cz_g > cam.near {
                                            depth_out = cz_g + 0.0005;
                                        }
                                    }
                                    let mut floor_col = if has_sunk {
                                        // Subtle warm-neutral studio ground tone with gentle micro-grain so
                                        // the ground surface reads physically where a sunk stone enters it.
                                        let gn = crate::material::world_fbm_3d(
                                            [gp.x, 0.0, gp.z],
                                            10.0,
                                            2,
                                            None,
                                            0x6700_0D11,
                                        ) as f32;
                                        let g_var = 0.96 + 0.08 * (gn - 0.5);
                                        [0.485 * g_var, 0.480 * g_var, 0.468 * g_var]
                                    } else {
                                        [0.50_f32, 0.505, 0.515]
                                    };
                                    if let Some(sm) = sm_ref {
                                        // Real-geometry contact ambient occlusion hugging where parts meet or enter y=0.
                                        // On sunk assets, keep the floor contact shadow a soft darkening, never a black band.
                                        let occ = gc_ref.map_or(0.0, |gc| gc.sample(gp.x, gp.z));
                                        let contact_strength = if has_sunk { 0.26_f32 } else { 0.34_f32 };
                                        let contact_floor = if has_sunk { 0.68_f32 } else { 0.38_f32 };
                                        let contact = (1.0 - contact_strength * occ).clamp(contact_floor, 1.0);
                                        let mul_floor = if has_sunk { 0.38_f32 } else { 0.24_f32 };
                                        if has_trans {
                                            let sh_rgb = sm.sample_pcf_rgb(gp, [0.0, 1.0, 0.0]);
                                            for c in 0..3 {
                                                let shadow_mul = 0.54 + 0.46 * sh_rgb[c];
                                                let mul = (shadow_mul * contact).clamp(mul_floor, 1.0);
                                                floor_col[c] *= mul;
                                            }
                                        } else {
                                            let sh = sm.sample_pcf(gp, [0.0, 1.0, 0.0]);
                                            let shadow_mul = 0.54 + 0.46 * sh;
                                            let mul = (shadow_mul * contact).clamp(mul_floor, 1.0);
                                            floor_col[0] *= mul;
                                            floor_col[1] *= mul;
                                            floor_col[2] *= mul;
                                        }
                                    }
                                    for c in 0..3 {
                                        col[c] = bg_col[c] + (floor_col[c] - bg_col[c]) * fade;
                                    }
                                }
                            }
                        }
                    }

                    let p3 = idx * 3;
                    rgb_c[p3] = col[0];
                    rgb_c[p3 + 1] = col[1];
                    rgb_c[p3 + 2] = col[2];
                    z_c[idx] = depth_out;
                }
            }
        };
        if n_threads <= 1 {
            fill_bg_band(0, &mut fb_rgb, &mut fb_z);
        } else {
            let rgb_chunks: Vec<&mut [f32]> = fb_rgb.chunks_mut(rows_per_chunk * rw * 3).collect();
            let z_chunks: Vec<&mut [f64]> = fb_z.chunks_mut(rows_per_chunk * rw).collect();
            std::thread::scope(|scope| {
                for (ci, (rgb_c, z_c)) in rgb_chunks.into_iter().zip(z_chunks).enumerate() {
                    let y0 = ci * rows_per_chunk;
                    let fill_ref = &fill_bg_band;
                    scope.spawn(move || fill_ref(y0, rgb_c, z_c));
                }
            });
        }
    }

    // 2. Project scene triangles into opaque/masked pass and (when present) transparent second pass.
    struct ProjTri {
        mesh_idx: usize,
        glow_hdr: Option<[f32; 3]>,
        tri_idx: usize,
        shift_idx: usize,
        sx: [f64; 3],
        sy: [f64; 3],
        cz: [f64; 3],
        inv_w: [f64; 3],
        world: [Vec3; 3],
        normals: [Vec3; 3],
        tangents: [[f32; 4]; 3],
        uv: [[f64; 2]; 3],
        is_backface: bool,
        is_cutout: bool,
        has_deposits: bool,
        clearcoat_factor: f32,
        clearcoat_roughness: f32,
        optical_props: Option<OpticalMaterialProps>,
        ext: Option<crate::principled::ShadeExt>,
        min_x: usize,
        max_x: usize,
        min_y: usize,
        max_y: usize,
        inv_area: f64,
    }

    let mut proj_tris: Vec<ProjTri> = Vec::with_capacity(scene.total_triangles() * x_shifts.len());
    let mut trans_tris: Vec<ProjTri> = Vec::new();
    let allow_cutaway_backfaces = cut_y.is_some();
    // Slice 32: parametric bases get extra lobes (sheen, anisotropy, thin film, subsurface).
    let has_shade_ext = crate::principled::scene_has_shade_ext(scene);

    for (shift_idx, &dx) in x_shifts.iter().enumerate() {
        for (mi, pm) in scene.meshes.iter().enumerate() {
            let thick_m = maps
                .part_thickness_m
                .get(mi)
                .copied()
                .unwrap_or(0.01);
            for (ti, tri) in pm.triangles.iter().enumerate() {
                let tri_mat = if has_optical {
                    pm.triangle_material(ti)
                } else {
                    None
                };
                let tri_is_trans = tri_mat.is_some_and(|m| m.is_transparent());
                let tri_is_cut = has_cut && tri_mat.is_some_and(|m| m.is_cutout());
                let cc_cover_atten = pm
                    .tri_cover_blend
                    .get(ti)
                    .map_or(1.0, |(cw, _)| (1.0 - (cw[0] + cw[1] + cw[2]) / 3.0).clamp(0.0, 1.0));
                let cc_factor = tri_mat.map_or(0.0, |m| m.clearcoat_factor()) * cc_cover_atten;
                let cc_rough = tri_mat.map_or(0.0, |m| m.clearcoat_roughness());
                let opt_props = if tri_is_trans {
                    tri_mat.map(|m| OpticalMaterialProps::from_material(m, thick_m))
                } else {
                    None
                };
                let tri_ext = if has_shade_ext {
                    pm.triangle_material(ti)
                        .and_then(|m| m.principled.as_ref())
                        .map(|p| {
                            let rotated = maps
                                .layout
                                .tri_chart_id
                                .get(mi)
                                .and_then(|c| c.get(ti))
                                .and_then(|&cid| maps.layout.charts.get(cid))
                                .is_some_and(|c| c.rotated);
                            crate::principled::ShadeExt::from_params(p, rotated)
                        })
                } else {
                    None
                };

                let raw_v = [
                    Vec3::new(tri.v[0].x + dx, tri.v[0].y, tri.v[0].z),
                    Vec3::new(tri.v[1].x + dx, tri.v[1].y, tri.v[1].z),
                    Vec3::new(tri.v[2].x + dx, tri.v[2].y, tri.v[2].z),
                ];
                let raw_n = if pm.is_smooth {
                    tri.v_normals
                } else {
                    [tri.normal, tri.normal, tri.normal]
                };
                let raw_uv = maps.layout.atlas_uvs[mi][ti];
                let raw_tan = match custom_tangents {
                    Some(ct) => ct[mi][ti],
                    None => maps.layout.tangents[mi][ti],
                };

                // Clip against cutaway plane y <= cut_y if active
                let clipped = if let Some(cy) = cut_y {
                    clip_tri_below_y(raw_v, raw_n, raw_uv, raw_tan, cy)
                } else {
                    vec![(raw_v, raw_n, raw_uv, raw_tan)]
                };
                // Slice 35: an inside camera or focus direction draws up to its near plane.
                let clipped = if clip_near {
                    crate::focus_view::clip_near(clipped, cam.eye, cam.forward, cam.near)
                } else {
                    clipped
                };

                // Cutout panels are double-sided; transparent closed solids/shells cull backfaces so
                // thin glass panes and hollow walled vessels never double-refract or seam-fight
                // (hollow vessels still show their inner back wall because its normal faces inward).
                let allow_back = allow_cutaway_backfaces || tri_is_cut;
                for (vs, ns, uvs, tans) in clipped {
                    let Some(p0) = cam.project(vs[0], rw as f64, rh as f64) else {
                        continue;
                    };
                    let Some(p1) = cam.project(vs[1], rw as f64, rh as f64) else {
                        continue;
                    };
                    let Some(p2) = cam.project(vs[2], rw as f64, rh as f64) else {
                        continue;
                    };

                    // Screen-space signed area (y goes down, so CCW world front face has area < 0)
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

                    let pt = ProjTri {
                        mesh_idx: mi,
                        glow_hdr: pm.effective_glow(ti).map(|g| g.hdr_radiance()),
                        tri_idx: ti,
                        shift_idx,
                        sx: [p0.0, p1.0, p2.0],
                        sy: [p0.1, p1.1, p2.1],
                        cz: [p0.2, p1.2, p2.2],
                        inv_w: [p0.3, p1.3, p2.3],
                        world: vs,
                        normals: ns,
                        tangents: tans,
                        uv: uvs,
                        is_backface,
                        is_cutout: tri_is_cut,
                        has_deposits: tri_mat.is_some_and(|m| !m.deposits.is_empty()),
                        clearcoat_factor: cc_factor,
                        clearcoat_roughness: cc_rough,
                        optical_props: opt_props,
                        ext: tri_ext,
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
    }

    // 3. Opaque + alpha-masked pass over disjoint horizontal bands (strictly deterministic).
    {
        let tris_ref = &proj_tris;
        let sm_ref = shadow_map.as_ref();
        let atlas_sf = maps.size as f64;
        let alpha_mips_ref = maps.alpha_mips;
        let raster_band = |band_y0: usize,
                           rgb_c: &mut [f32],
                           glow_c: &mut [[f32; 3]],
                           z_c: &mut [f64],
                           p_c: &mut [i32]| {
            let band_rows = z_c.len() / rw;
            let band_y1 = band_y0 + band_rows - 1;
            for tri in tris_ref {
                if tri.max_y < band_y0 || tri.min_y > band_y1 {
                    continue;
                }
                let y_lo = tri.min_y.max(band_y0);
                let y_hi = tri.max_y.min(band_y1);

                // Approximate mip LOD from screen vs atlas pixel area ratio
                let tri_px_area = (0.5 / tri.inv_area.abs()).max(0.25);
                let du1 = (tri.uv[1][0] - tri.uv[0][0]) * atlas_sf;
                let dv1 = (tri.uv[1][1] - tri.uv[0][1]) * atlas_sf;
                let du2 = (tri.uv[2][0] - tri.uv[0][0]) * atlas_sf;
                let dv2 = (tri.uv[2][1] - tri.uv[0][1]) * atlas_sf;
                let tex_area = (0.5 * (du1 * dv2 - dv1 * du2).abs()).max(0.25);
                let lod = (0.5 * (tex_area / tri_px_area).log2()).max(0.0) as f32;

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

                        // Perspective-correct interpolation weights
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

                        let u = b0 * tri.uv[0][0] + b1 * tri.uv[1][0] + b2 * tri.uv[2][0];
                        let v_coord = b0 * tri.uv[0][1] + b1 * tri.uv[1][1] + b2 * tri.uv[2][1];

                        // Alpha-masked cut-out test BEFORE depth write so holes reveal what is behind!
                        if tri.is_cutout {
                            if let Some(amips) = alpha_mips_ref {
                                if amips.sample_trilinear(u, v_coord, lod) < 0.5 {
                                    continue;
                                }
                            }
                        }

                        z_c[idx] = depth;
                        p_c[idx] = tri.mesh_idx as i32;

                        if tri.is_backface && !tri.is_cutout {
                            // Dark interior cutaway band
                            let p3 = idx * 3;
                            rgb_c[p3] = 0.08;
                            rgb_c[p3 + 1] = 0.08;
                            rgb_c[p3 + 2] = 0.09;
                            if !glow_c.is_empty() {
                                glow_c[idx] = [0.0; 3];
                            }
                            continue;
                        }

                        let out_col = match channel {
                            PbrChannel::BaseColor => {
                                let lin = maps.base_color_mips.sample_trilinear(u, v_coord, lod);
                                if use_glow_bloom {
                                    if let Some(g) = tri.glow_hdr {
                                        let hdr = [lin[0] + g[0], lin[1] + g[1], lin[2] + g[2]];
                                        glow_c[idx] = hdr;
                                        let mapped = aces_filmic_rgb(hdr);
                                        [
                                            linear_to_srgb(mapped[0]),
                                            linear_to_srgb(mapped[1]),
                                            linear_to_srgb(mapped[2]),
                                        ]
                                    } else {
                                        glow_c[idx] = lin;
                                        [
                                            linear_to_srgb(lin[0]),
                                            linear_to_srgb(lin[1]),
                                            linear_to_srgb(lin[2]),
                                        ]
                                    }
                                } else {
                                    [
                                        linear_to_srgb(lin[0]),
                                        linear_to_srgb(lin[1]),
                                        linear_to_srgb(lin[2]),
                                    ]
                                }
                            }
                            PbrChannel::MatteLit => {
                                let bc = maps.base_color_mips.sample_trilinear(u, v_coord, lod);
                                let wp = Vec3::new(
                                    b0 * tri.world[0].x + b1 * tri.world[1].x + b2 * tri.world[2].x,
                                    b0 * tri.world[0].y + b1 * tri.world[1].y + b2 * tri.world[2].y,
                                    b0 * tri.world[0].z + b1 * tri.world[1].z + b2 * tri.world[2].z,
                                );
                                let mut n_interp = normalize3([
                                    (b0 * tri.normals[0].x + b1 * tri.normals[1].x + b2 * tri.normals[2].x) as f32,
                                    (b0 * tri.normals[0].y + b1 * tri.normals[1].y + b2 * tri.normals[2].y) as f32,
                                    (b0 * tri.normals[0].z + b1 * tri.normals[1].z + b2 * tri.normals[2].z) as f32,
                                ]);
                                if tri.is_backface && tri.is_cutout {
                                    n_interp = [-n_interp[0], -n_interp[1], -n_interp[2]];
                                }
                                let view_dir = if cam.is_ortho {
                                    [-cam.forward.x as f32, -cam.forward.y as f32, -cam.forward.z as f32]
                                } else {
                                    normalize3([
                                        (cam.eye.x - wp.x) as f32,
                                        (cam.eye.y - wp.y) as f32,
                                        (cam.eye.z - wp.z) as f32,
                                    ])
                                };
                                let mapped = if use_glow_bloom {
                                    let mut hdr = if has_trans {
                                        let sh_rgb = sm_ref
                                            .map_or([1.0, 1.0, 1.0], |sm| sm.sample_pcf_rgb(wp, n_interp));
                                        shade_pbr_linear_with_clearcoat(
                                            bc,
                                            1.0,
                                            0.0,
                                            1.0,
                                            n_interp,
                                            n_interp,
                                            view_dir,
                                            sh_rgb,
                                            0.0,
                                            1.0,
                                            ibl,
                                        )
                                    } else {
                                        let sh = sm_ref.map_or(1.0, |sm| sm.sample_pcf(wp, n_interp));
                                        shade_pbr_pixel_hdr(
                                            bc, 1.0, 0.0, 1.0, n_interp, view_dir, sh, ibl,
                                        )
                                    };
                                    if let Some(g) = tri.glow_hdr {
                                        hdr[0] += g[0];
                                        hdr[1] += g[1];
                                        hdr[2] += g[2];
                                    }
                                    glow_c[idx] = hdr;
                                    aces_filmic_rgb(hdr)
                                } else if has_trans {
                                    let sh_rgb = sm_ref
                                        .map_or([1.0, 1.0, 1.0], |sm| sm.sample_pcf_rgb(wp, n_interp));
                                    let lin = shade_pbr_linear_with_clearcoat(
                                        bc,
                                        1.0,
                                        0.0,
                                        1.0,
                                        n_interp,
                                        n_interp,
                                        view_dir,
                                        sh_rgb,
                                        0.0,
                                        1.0,
                                        ibl,
                                    );
                                    aces_filmic_rgb(lin)
                                } else {
                                    let sh = sm_ref.map_or(1.0, |sm| sm.sample_pcf(wp, n_interp));
                                    shade_pbr_pixel(bc, 1.0, 0.0, 1.0, n_interp, view_dir, sh, ibl)
                                };
                                let mut srgb_px = [
                                    linear_to_srgb(mapped[0]),
                                    linear_to_srgb(mapped[1]),
                                    linear_to_srgb(mapped[2]),
                                ];
                                // In ortho side diagnostic views of sunk assets, draw the y=0 ground
                                // line across the rock and gently veil the buried portion below y=0
                                // so it unmistakably reads as buried underground while remaining measurable.
                                if has_sunk && is_ortho_side && show_grid {
                                    let px_m = (2.0 * frame.ortho_half_extent) / (rh as f64).max(1.0);
                                    if wp.y.abs() <= px_m * 1.15 {
                                        srgb_px = [0.18, 0.20, 0.22];
                                    } else if wp.y < -px_m * 1.15 {
                                        let veil = [0.40_f32, 0.39, 0.37];
                                        srgb_px = [
                                            srgb_px[0] * 0.54 + veil[0] * 0.46,
                                            srgb_px[1] * 0.54 + veil[1] * 0.46,
                                            srgb_px[2] * 0.54 + veil[2] * 0.46,
                                        ];
                                    }
                                }
                                srgb_px
                            }
                            PbrChannel::Roughness => {
                                let orm = maps
                                    .orm_mips
                                    .expect("Roughness channel requires ORM mips")
                                    .sample_trilinear(u, v_coord, lod);
                                let g = orm[1].clamp(0.0, 1.0);
                                [g, g, g]
                            }
                            PbrChannel::Metalness => {
                                let orm = maps
                                    .orm_mips
                                    .expect("Metalness channel requires ORM mips")
                                    .sample_trilinear(u, v_coord, lod);
                                let m = orm[2].clamp(0.0, 1.0);
                                [m, m, m]
                            }
                            PbrChannel::Normal => {
                                let nts = maps
                                    .normal_mips
                                    .expect("Normal channel requires normal mips")
                                    .sample_trilinear(u, v_coord, lod);
                                [
                                    (nts[0] * 0.5 + 0.5).clamp(0.0, 1.0),
                                    (nts[1] * 0.5 + 0.5).clamp(0.0, 1.0),
                                    (nts[2] * 0.5 + 0.5).clamp(0.0, 1.0),
                                ]
                            }
                            PbrChannel::Shaded => {
                                let bc = maps.base_color_mips.sample_trilinear(u, v_coord, lod);
                                let orm = maps
                                    .orm_mips
                                    .expect("Shaded channel requires ORM mips")
                                    .sample_trilinear(u, v_coord, lod);
                                let nts = maps
                                    .normal_mips
                                    .expect("Shaded channel requires normal mips")
                                    .sample_trilinear(u, v_coord, lod);

                                let wp = Vec3::new(
                                    b0 * tri.world[0].x + b1 * tri.world[1].x + b2 * tri.world[2].x,
                                    b0 * tri.world[0].y + b1 * tri.world[1].y + b2 * tri.world[2].y,
                                    b0 * tri.world[0].z + b1 * tri.world[1].z + b2 * tri.world[2].z,
                                );
                                let mut n_interp = normalize3([
                                    (b0 * tri.normals[0].x + b1 * tri.normals[1].x + b2 * tri.normals[2].x) as f32,
                                    (b0 * tri.normals[0].y + b1 * tri.normals[1].y + b2 * tri.normals[2].y) as f32,
                                    (b0 * tri.normals[0].z + b1 * tri.normals[1].z + b2 * tri.normals[2].z) as f32,
                                ]);
                                let raw_t = [
                                    b0 as f32 * tri.tangents[0][0] + b1 as f32 * tri.tangents[1][0] + b2 as f32 * tri.tangents[2][0],
                                    b0 as f32 * tri.tangents[0][1] + b1 as f32 * tri.tangents[1][1] + b2 as f32 * tri.tangents[2][1],
                                    b0 as f32 * tri.tangents[0][2] + b1 as f32 * tri.tangents[1][2] + b2 as f32 * tri.tangents[2][2],
                                ];
                                // Slice 32b: the frame and the normal come from gltf_normals.rs (the
                                // same operations as before), which its tests hold to the glTF formula.
                                let (t_vec, b_vec) =
                                    crate::gltf_normals::renderer_frame(n_interp, raw_t, tri.tangents[0][3]);
                                let mut n_world = crate::gltf_normals::renderer_apply(t_vec, b_vec, n_interp, nts);
                                // Double-sided cutout backfaces flip normal toward the viewer
                                if tri.is_backface && tri.is_cutout {
                                    n_interp = [-n_interp[0], -n_interp[1], -n_interp[2]];
                                    n_world = [-n_world[0], -n_world[1], -n_world[2]];
                                }

                                let view_dir = if cam.is_ortho {
                                    [-cam.forward.x as f32, -cam.forward.y as f32, -cam.forward.z as f32]
                                } else {
                                    normalize3([
                                        (cam.eye.x - wp.x) as f32,
                                        (cam.eye.y - wp.y) as f32,
                                        (cam.eye.z - wp.z) as f32,
                                    ])
                                };
                                let mapped = if let Some(ref ext) = tri.ext {
                                    // Slice 32: parametric base: GGX + coat, then its extra lobes.
                                    let sh = sm_ref.map_or(1.0, |sm| sm.sample_pcf(wp, n_interp));
                                    let base_hdr = shade_pbr_linear_with_clearcoat(
                                        bc,
                                        orm[1],
                                        orm[2],
                                        orm[0],
                                        n_world,
                                        n_interp,
                                        view_dir,
                                        [sh, sh, sh],
                                        tri.clearcoat_factor,
                                        tri.clearcoat_roughness,
                                        ibl,
                                    );
                                    let mut hdr = crate::principled::shade_extras(
                                        base_hdr, bc, orm[1], orm[2], orm[0], n_world, t_vec, b_vec,
                                        view_dir, sh, ext, ibl,
                                    );
                                    if let Some(g) = tri.glow_hdr {
                                        hdr[0] += g[0];
                                        hdr[1] += g[1];
                                        hdr[2] += g[2];
                                    }
                                    if use_glow_bloom {
                                        glow_c[idx] = hdr;
                                    }
                                    aces_filmic_rgb(hdr)
                                } else if use_glow_bloom {
                                    let mut hdr = if tri.clearcoat_factor > 0.0 || has_trans {
                                        let sh_rgb = sm_ref
                                            .map_or([1.0, 1.0, 1.0], |sm| sm.sample_pcf_rgb(wp, n_interp));
                                        shade_pbr_linear_with_clearcoat(
                                            bc,
                                            orm[1],
                                            orm[2],
                                            orm[0],
                                            n_world,
                                            n_interp,
                                            view_dir,
                                            sh_rgb,
                                            tri.clearcoat_factor,
                                            tri.clearcoat_roughness,
                                            ibl,
                                        )
                                    } else {
                                        let sh = sm_ref.map_or(1.0, |sm| sm.sample_pcf(wp, n_interp));
                                        shade_pbr_pixel_hdr(
                                            bc,
                                            orm[1],
                                            orm[2],
                                            orm[0],
                                            n_world,
                                            view_dir,
                                            sh,
                                            ibl,
                                        )
                                    };
                                    if let Some(g) = tri.glow_hdr {
                                        hdr[0] += g[0];
                                        hdr[1] += g[1];
                                        hdr[2] += g[2];
                                    }
                                    glow_c[idx] = hdr;
                                    aces_filmic_rgb(hdr)
                                } else if tri.clearcoat_factor > 0.0 || has_trans {
                                    let sh_rgb = sm_ref
                                        .map_or([1.0, 1.0, 1.0], |sm| sm.sample_pcf_rgb(wp, n_interp));
                                    let eff_cc = if tri.has_deposits && tri.clearcoat_factor > 0.0 {
                                        let dep_atten = 1.0 - smoothstep_f32(0.76, 0.90, orm[1]);
                                        tri.clearcoat_factor * dep_atten
                                    } else {
                                        tri.clearcoat_factor
                                    };
                                    let lin = shade_pbr_linear_with_clearcoat(
                                        bc,
                                        orm[1],
                                        orm[2],
                                        orm[0],
                                        n_world,
                                        n_interp,
                                        view_dir,
                                        sh_rgb,
                                        eff_cc,
                                        tri.clearcoat_roughness,
                                        ibl,
                                    );
                                    aces_filmic_rgb(lin)
                                } else {
                                    let sh = sm_ref.map_or(1.0, |sm| sm.sample_pcf(wp, n_interp));
                                    shade_pbr_pixel(
                                        bc,
                                        orm[1],
                                        orm[2],
                                        orm[0],
                                        n_world,
                                        view_dir,
                                        sh,
                                        ibl,
                                    )
                                };
                                let mut srgb_px = [
                                    linear_to_srgb(mapped[0]),
                                    linear_to_srgb(mapped[1]),
                                    linear_to_srgb(mapped[2]),
                                ];
                                // In ortho side diagnostic views of sunk assets, draw the y=0 ground
                                // line across the rock and gently veil the buried portion below y=0
                                // so it unmistakably reads as buried underground while remaining measurable.
                                if has_sunk && is_ortho_side && show_grid {
                                    let px_m = (2.0 * frame.ortho_half_extent) / (rh as f64).max(1.0);
                                    if wp.y.abs() <= px_m * 1.15 {
                                        srgb_px = [0.18, 0.20, 0.22];
                                    } else if wp.y < -px_m * 1.15 {
                                        let veil = [0.40_f32, 0.39, 0.37];
                                        srgb_px = [
                                            srgb_px[0] * 0.54 + veil[0] * 0.46,
                                            srgb_px[1] * 0.54 + veil[1] * 0.46,
                                            srgb_px[2] * 0.54 + veil[2] * 0.46,
                                        ];
                                    }
                                }
                                srgb_px
                            }
                        };

                        let p3 = idx * 3;
                        rgb_c[p3] = out_col[0];
                        rgb_c[p3 + 1] = out_col[1];
                        rgb_c[p3 + 2] = out_col[2];
                    }
                }
            }
        };
        if n_threads <= 1 {
            raster_band(0, &mut fb_rgb, &mut fb_glow, &mut fb_z, &mut fb_part);
        } else {
            let rgb_chunks: Vec<&mut [f32]> = fb_rgb.chunks_mut(rows_per_chunk * rw * 3).collect();
            let z_chunks: Vec<&mut [f64]> = fb_z.chunks_mut(rows_per_chunk * rw).collect();
            let part_chunks: Vec<&mut [i32]> = fb_part.chunks_mut(rows_per_chunk * rw).collect();
            if use_glow_bloom {
                let glow_chunks: Vec<&mut [[f32; 3]]> =
                    fb_glow.chunks_mut(rows_per_chunk * rw).collect();
                std::thread::scope(|scope| {
                    for (ci, (((rgb_c, glow_c), z_c), p_c)) in rgb_chunks
                        .into_iter()
                        .zip(glow_chunks)
                        .zip(z_chunks)
                        .zip(part_chunks)
                        .enumerate()
                    {
                        let band_y0 = ci * rows_per_chunk;
                        let raster_ref = &raster_band;
                        scope.spawn(move || raster_ref(band_y0, rgb_c, glow_c, z_c, p_c));
                    }
                });
            } else {
                std::thread::scope(|scope| {
                    for (ci, ((rgb_c, z_c), p_c)) in rgb_chunks
                        .into_iter()
                        .zip(z_chunks)
                        .zip(part_chunks)
                        .enumerate()
                    {
                        let band_y0 = ci * rows_per_chunk;
                        let raster_ref = &raster_band;
                        scope.spawn(move || raster_ref(band_y0, rgb_c, &mut [], z_c, p_c));
                    }
                });
            }
        }
    }

    // Record opaque/masked part visibility BEFORE the transparent pass overwrites pixels
    // so objects visible inside glass cases/bottles are never falsely flagged as `hidden_parts`.
    let mut visible_out = visible_out;
    if let Some(ref mut vis) = visible_out {
        for &pid in &fb_part {
            if pid >= 0 && (pid as usize) < vis.len() {
                vis[pid as usize] = true;
            }
        }
    }

    // 4. Second pass for transparent surfaces (`glass`, `frosted_glass`, `liquid`), sorted
    //    deterministically back-to-front per triangle with Fresnel reflection, thickness-tinted
    //    transmission, and normal-offset refraction.
    if !trans_tris.is_empty() {
        // Deterministic back-to-front sort: farthest centroid depth first; tie-break by
        // backfaces-before-frontfaces, then mesh_idx, tri_idx, shift_idx.
        trans_tris.sort_by(|a, b| {
            let za = (a.cz[0] + a.cz[1] + a.cz[2]) * (1.0 / 3.0);
            let zb = (b.cz[0] + b.cz[1] + b.cz[2]) * (1.0 / 3.0);
            zb.total_cmp(&za)
                .then_with(|| b.is_backface.cmp(&a.is_backface))
                .then_with(|| a.mesh_idx.cmp(&b.mesh_idx))
                .then_with(|| a.tri_idx.cmp(&b.tri_idx))
                .then_with(|| a.shift_idx.cmp(&b.shift_idx))
        });

        let n_px = rw * rh;
        let sm_ref = shadow_map.as_ref();
        let atlas_sf = maps.size as f64;
        let alpha_mips_ref = maps.alpha_mips;

        // Linear HDR working copy for exact pre-ACES compositing in Shaded mode:
        // only convert pixels inside the screen-space bounding box of transparent triangles
        // (plus refraction margin) to keep high-res renders fast.
        let mut fb_lin: Vec<[f32; 3]> = if channel == PbrChannel::Shaded {
            let mut lin = vec![[0.0_f32; 3]; n_px];
            let mut tx0 = rw;
            let mut ty0 = rh;
            let mut tx1 = 0_usize;
            let mut ty1 = 0_usize;
            for t in &trans_tris {
                tx0 = tx0.min(t.min_x);
                ty0 = ty0.min(t.min_y);
                tx1 = tx1.max(t.max_x);
                ty1 = ty1.max(t.max_y);
            }
            let pad = ((rw as f64) * 0.04).ceil() as usize + 8;
            let x0 = tx0.saturating_sub(pad);
            let y0 = ty0.saturating_sub(pad);
            let x1 = (tx1 + pad).min(rw - 1);
            let y1 = (ty1 + pad).min(rh - 1);
            for y in y0..=y1 {
                let row = y * rw;
                for x in x0..=x1 {
                    let i = row + x;
                    let p3 = i * 3;
                    lin[i] = [
                        inv_aces_scalar(srgb_f32_to_linear(fb_rgb[p3])),
                        inv_aces_scalar(srgb_f32_to_linear(fb_rgb[p3 + 1])),
                        inv_aces_scalar(srgb_f32_to_linear(fb_rgb[p3 + 2])),
                    ];
                }
            }
            lin
        } else {
            Vec::new()
        };

        // Optional per-transparent-part coverage tracker for `transparent_inside`.
        let collect_stats = trans_stats_out.is_some();
        let mut mesh_to_slot: Vec<Option<usize>> = Vec::new();
        let mut slot_to_mesh: Vec<usize> = Vec::new();
        let mut slot_flags: Vec<Vec<u8>> = Vec::new();
        let mut last_trans_a: Vec<i32> = Vec::new();
        let mut last_trans_b: Vec<i32> = Vec::new();
        if collect_stats {
            mesh_to_slot = vec![None; scene.meshes.len()];
            for (mi, pm) in scene.meshes.iter().enumerate() {
                if part_is_transparent(pm) {
                    mesh_to_slot[mi] = Some(slot_to_mesh.len());
                    slot_to_mesh.push(mi);
                    slot_flags.push(vec![0_u8; n_px]);
                }
            }
            last_trans_a = vec![-1_i32; n_px];
            last_trans_b = vec![-1_i32; n_px];
        }

        let mut tri_updates: Vec<(usize, [f32; 3], [f32; 3], usize)> = Vec::with_capacity(2048);
        let tri_lod = |tri: &ProjTri| -> f32 {
            let tri_px_area = (0.5 / tri.inv_area.abs()).max(0.25);
            let du1 = (tri.uv[1][0] - tri.uv[0][0]) * atlas_sf;
            let dv1 = (tri.uv[1][1] - tri.uv[0][1]) * atlas_sf;
            let du2 = (tri.uv[2][0] - tri.uv[0][0]) * atlas_sf;
            let dv2 = (tri.uv[2][1] - tri.uv[0][1]) * atlas_sf;
            let tex_area = (0.5 * (du1 * dv2 - dv1 * du2).abs()).max(0.25);
            (0.5 * (tex_area / tri_px_area).log2()).max(0.0) as f32
        };

        // Slice 11b: rasterise every transparent triangle into per-pixel fragments, sort each
        // pixel's fragments far to near and composite them layer by layer (a liquid inside a
        // vessel, a flame inside a chimney and glass behind glass draw right at every pixel).
        let mut frags: Vec<crate::oit::Frag> = Vec::new();
        for (ti, tri) in trans_tris.iter().enumerate() {
            if tri.optical_props.is_none() {
                continue;
            }
            let lod = tri_lod(tri);
            for y in tri.min_y..=tri.max_y {
                let cy = y as f64 + 0.5;
                let row_off = y * rw;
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
                    let idx = row_off + x;
                    // Test against opaque z-buffer without writing to it.
                    if depth >= fb_z[idx] {
                        continue;
                    }
                    if tri.is_cutout {
                        let u = b0 * tri.uv[0][0] + b1 * tri.uv[1][0] + b2 * tri.uv[2][0];
                        let v_coord = b0 * tri.uv[0][1] + b1 * tri.uv[1][1] + b2 * tri.uv[2][1];
                        if let Some(amips) = alpha_mips_ref {
                            if amips.sample_trilinear(u, v_coord, lod) < 0.5 {
                                continue;
                            }
                        }
                    }
                    frags.push(crate::oit::Frag {
                        idx: idx as u32,
                        tri: ti as u32,
                        depth,
                        b0: b0 as f32,
                        b1: b1 as f32,
                    });
                }
            }
        }
        let layers = crate::oit::sort_far_to_near(&mut frags, n_px);

        for layer in &layers {
            tri_updates.clear();
            for &fi in layer {
                {
                    let frag = frags[fi as usize];
                    let tri_i = frag.tri as usize;
                    let tri = &trans_tris[tri_i];
                    let Some(props) = tri.optical_props else {
                        continue;
                    };
                    let idx = frag.idx as usize;
                    let x = idx % rw;
                    let y = idx / rw;
                    let b0 = frag.b0 as f64;
                    let b1 = frag.b1 as f64;
                    let b2 = 1.0 - b0 - b1;
                    let depth = frag.depth;
                    let lod = tri_lod(tri);
                    let u = b0 * tri.uv[0][0] + b1 * tri.uv[1][0] + b2 * tri.uv[2][0];
                    let v_coord = b0 * tri.uv[0][1] + b1 * tri.uv[1][1] + b2 * tri.uv[2][1];

                    if let Some(ref mut vis) = visible_out {
                        if tri.mesh_idx < vis.len() {
                            vis[tri.mesh_idx] = true;
                        }
                    }
                    if collect_stats {
                        if let Some(slot) = mesh_to_slot[tri.mesh_idx] {
                            let mi_i32 = tri.mesh_idx as i32;
                            let mut f = slot_flags[slot][idx] | 1;
                            let opaque_behind = fb_part[idx] >= 0 && fb_part[idx] != mi_i32;
                            let trans_behind = (last_trans_a[idx] >= 0 && last_trans_a[idx] != mi_i32)
                                || (last_trans_b[idx] >= 0 && last_trans_b[idx] != mi_i32);
                            if opaque_behind || trans_behind {
                                f |= 2;
                            }
                            slot_flags[slot][idx] = f;
                        }
                    }

                    match channel {
                        PbrChannel::Shaded => {
                            let bc = maps.base_color_mips.sample_trilinear(u, v_coord, lod);
                            let orm = maps
                                .orm_mips
                                .expect("Shaded channel requires ORM mips")
                                .sample_trilinear(u, v_coord, lod);
                            let nts = maps
                                .normal_mips
                                .expect("Shaded channel requires normal mips")
                                .sample_trilinear(u, v_coord, lod);

                            let wp = Vec3::new(
                                b0 * tri.world[0].x + b1 * tri.world[1].x + b2 * tri.world[2].x,
                                b0 * tri.world[0].y + b1 * tri.world[1].y + b2 * tri.world[2].y,
                                b0 * tri.world[0].z + b1 * tri.world[1].z + b2 * tri.world[2].z,
                            );
                            let mut n_interp = normalize3([
                                (b0 * tri.normals[0].x + b1 * tri.normals[1].x + b2 * tri.normals[2].x) as f32,
                                (b0 * tri.normals[0].y + b1 * tri.normals[1].y + b2 * tri.normals[2].y) as f32,
                                (b0 * tri.normals[0].z + b1 * tri.normals[1].z + b2 * tri.normals[2].z) as f32,
                            ]);
                            let raw_t = [
                                b0 as f32 * tri.tangents[0][0] + b1 as f32 * tri.tangents[1][0] + b2 as f32 * tri.tangents[2][0],
                                b0 as f32 * tri.tangents[0][1] + b1 as f32 * tri.tangents[1][1] + b2 as f32 * tri.tangents[2][1],
                                b0 as f32 * tri.tangents[0][2] + b1 as f32 * tri.tangents[1][2] + b2 as f32 * tri.tangents[2][2],
                            ];
                            let ndott = dot3(n_interp, raw_t);
                            let t_vec = normalize3([
                                raw_t[0] - n_interp[0] * ndott,
                                raw_t[1] - n_interp[1] * ndott,
                                raw_t[2] - n_interp[2] * ndott,
                            ]);
                            let sign = if tri.tangents[0][3] < 0.0 { -1.0_f32 } else { 1.0_f32 };
                            let b_vec = scale3(cross3(n_interp, t_vec), sign);
                            let mut n_world = normalize3([
                                t_vec[0] * nts[0] + b_vec[0] * nts[1] + n_interp[0] * nts[2],
                                t_vec[1] * nts[0] + b_vec[1] * nts[1] + n_interp[1] * nts[2],
                                t_vec[2] * nts[0] + b_vec[2] * nts[1] + n_interp[2] * nts[2],
                            ]);
                            if tri.is_backface {
                                n_interp = [-n_interp[0], -n_interp[1], -n_interp[2]];
                                n_world = [-n_world[0], -n_world[1], -n_world[2]];
                            }

                            let view_dir = if cam.is_ortho {
                                [-cam.forward.x as f32, -cam.forward.y as f32, -cam.forward.z as f32]
                            } else {
                                normalize3([
                                    (cam.eye.x - wp.x) as f32,
                                    (cam.eye.y - wp.y) as f32,
                                    (cam.eye.z - wp.z) as f32,
                                ])
                            };

                            // Simple normal-based refraction lookup into background buffer with
                            // foreground-depth guard so closer opaque frames never bleed in.
                            let (dx_px, dy_px) = compute_refraction_offset_px(
                                n_world,
                                cam.right,
                                cam.up,
                                props.ior,
                                props.thickness_m,
                                frame.radius,
                                rw,
                            );
                            let bg_lin = if props.is_frosted {
                                sample_bg_frosted(
                                    &fb_lin,
                                    &fb_z,
                                    rw,
                                    rh,
                                    x as f64 + dx_px,
                                    y as f64 + dy_px,
                                    idx,
                                    depth,
                                    (ss as f64) * 2.2,
                                )
                            } else {
                                sample_bg_refracted(
                                    &fb_lin,
                                    &fb_z,
                                    rw,
                                    rh,
                                    x as f64 + dx_px,
                                    y as f64 + dy_px,
                                    idx,
                                    depth,
                                )
                            };

                            let sh_rgb = if dot3(n_interp, normalize3(KEY_LIGHT_DIR)) > 0.0 {
                                sm_ref.map_or([1.0, 1.0, 1.0], |sm| sm.sample_pcf_rgb(wp, n_interp))
                            } else {
                                [1.0, 1.0, 1.0]
                            };
                            let out_lin = shade_transparent_linear(
                                bc,
                                orm[1],
                                props,
                                n_world,
                                view_dir,
                                bg_lin,
                                sh_rgb,
                                tri.is_backface,
                                ibl,
                            );
                            let mapped = aces_filmic_rgb(out_lin);
                            let out_srgb = [
                                linear_to_srgb(mapped[0]),
                                linear_to_srgb(mapped[1]),
                                linear_to_srgb(mapped[2]),
                            ];
                            tri_updates.push((idx, out_lin, out_srgb, tri_i));
                        }
                        PbrChannel::BaseColor | PbrChannel::MatteLit => {
                            let lin = maps.base_color_mips.sample_trilinear(u, v_coord, lod);
                            let wp = Vec3::new(
                                b0 * tri.world[0].x + b1 * tri.world[1].x + b2 * tri.world[2].x,
                                b0 * tri.world[0].y + b1 * tri.world[1].y + b2 * tri.world[2].y,
                                b0 * tri.world[0].z + b1 * tri.world[1].z + b2 * tri.world[2].z,
                            );
                            let mut n_interp = normalize3([
                                (b0 * tri.normals[0].x + b1 * tri.normals[1].x + b2 * tri.normals[2].x) as f32,
                                (b0 * tri.normals[0].y + b1 * tri.normals[1].y + b2 * tri.normals[2].y) as f32,
                                (b0 * tri.normals[0].z + b1 * tri.normals[1].z + b2 * tri.normals[2].z) as f32,
                            ]);
                            if tri.is_backface {
                                n_interp = [-n_interp[0], -n_interp[1], -n_interp[2]];
                            }
                            let view_dir = if cam.is_ortho {
                                [-cam.forward.x as f32, -cam.forward.y as f32, -cam.forward.z as f32]
                            } else {
                                normalize3([
                                    (cam.eye.x - wp.x) as f32,
                                    (cam.eye.y - wp.y) as f32,
                                    (cam.eye.z - wp.z) as f32,
                                ])
                            };
                            let ndotv = dot3(n_interp, view_dir).abs().clamp(0.0, 1.0);
                            let fresnel = (1.0 - ndotv).powf(2.4);

                            let fg = if channel == PbrChannel::MatteLit {
                                let sh = sm_ref.map_or(1.0, |sm| sm.sample_pcf(wp, n_interp));
                                let mapped = shade_pbr_pixel(lin, 1.0, 0.0, 1.0, n_interp, view_dir, sh, ibl);
                                let mut srgb_px = [
                                    linear_to_srgb(mapped[0]),
                                    linear_to_srgb(mapped[1]),
                                    linear_to_srgb(mapped[2]),
                                ];
                                // In ortho side diagnostic views of sunk assets, draw the y=0 ground
                                // line across the rock and gently veil the buried portion below y=0
                                // so it unmistakably reads as buried underground while remaining measurable.
                                if has_sunk && is_ortho_side && show_grid {
                                    let px_m = (2.0 * frame.ortho_half_extent) / (rh as f64).max(1.0);
                                    if wp.y.abs() <= px_m * 1.15 {
                                        srgb_px = [0.18, 0.20, 0.22];
                                    } else if wp.y < -px_m * 1.15 {
                                        let veil = [0.40_f32, 0.39, 0.37];
                                        srgb_px = [
                                            srgb_px[0] * 0.54 + veil[0] * 0.46,
                                            srgb_px[1] * 0.54 + veil[1] * 0.46,
                                            srgb_px[2] * 0.54 + veil[2] * 0.46,
                                        ];
                                    }
                                }
                                srgb_px
                            } else {
                                [
                                    linear_to_srgb(lin[0]),
                                    linear_to_srgb(lin[1]),
                                    linear_to_srgb(lin[2]),
                                ]
                            };
                            // Painted glass / frosted glass / liquid alpha:
                            // - Clear glass stays crystal-clear in the middle so interior colours show
                            //   through richly, while grazing rims (Fresnel) and bright painted specular
                            //   streaks (`fg_luma > 0.78`) pop cleanly as hand-painted glass.
                            // - Frosted glass stays softly hazy without hiding warm interior colour.
                            // - Liquids stay richly saturated and luminous with a subtle translucent edge.
                            // - Backfaces attenuate alpha so double-walled bottles/panes don't double-veil.
                            let fg_luma = 0.2126 * fg[0] + 0.7152 * fg[1] + 0.0722 * fg[2];
                            let a = if props.is_liquid {
                                let base_a =
                                    ((1.0 - props.clarity) * 0.42 + 0.56).clamp(0.42, 0.88);
                                let front_a = (base_a + 0.16 * fresnel).clamp(0.42, 0.92);
                                if tri.is_backface {
                                    front_a * 0.45
                                } else {
                                    front_a
                                }
                            } else if props.is_frosted {
                                let base_a =
                                    ((1.0 - props.clarity) * 0.36 + 0.18).clamp(0.16, 0.54);
                                let t_hi = ((fg_luma - 0.82) / 0.15).clamp(0.0, 1.0);
                                let hi = t_hi * t_hi * (3.0 - 2.0 * t_hi);
                                if tri.is_backface {
                                    (base_a + 0.14 * fresnel) * 0.35
                                } else {
                                    (base_a + 0.22 * fresnel + 0.20 * hi).clamp(0.16, 0.78)
                                }
                            } else {
                                let base_a =
                                    ((1.0 - props.clarity) * 0.34 + 0.06).clamp(0.05, 0.34);
                                let t_hi = ((fg_luma - 0.76) / 0.19).clamp(0.0, 1.0);
                                let hi = t_hi * t_hi * (3.0 - 2.0 * t_hi);
                                if tri.is_backface {
                                    (base_a + 0.14 * fresnel) * 0.28
                                } else {
                                    (base_a + 0.38 * fresnel + 0.52 * hi).clamp(0.05, 0.82)
                                }
                            };
                            let p3 = idx * 3;
                            let out_srgb = [
                                (fb_rgb[p3] * (1.0 - a) + fg[0] * a).clamp(0.0, 1.0),
                                (fb_rgb[p3 + 1] * (1.0 - a) + fg[1] * a).clamp(0.0, 1.0),
                                (fb_rgb[p3 + 2] * (1.0 - a) + fg[2] * a).clamp(0.0, 1.0),
                            ];
                            tri_updates.push((idx, [0.0; 3], out_srgb, tri_i));
                        }
                        PbrChannel::Roughness => {
                            let orm = maps
                                .orm_mips
                                .expect("Roughness channel requires ORM mips")
                                .sample_trilinear(u, v_coord, lod);
                            let g = orm[1].clamp(0.0, 1.0);
                            let a = props.fallback_alpha.clamp(0.25, 0.85);
                            let p3 = idx * 3;
                            let out_srgb = [
                                fb_rgb[p3] * (1.0 - a) + g * a,
                                fb_rgb[p3 + 1] * (1.0 - a) + g * a,
                                fb_rgb[p3 + 2] * (1.0 - a) + g * a,
                            ];
                            tri_updates.push((idx, [0.0; 3], out_srgb, tri_i));
                        }
                        PbrChannel::Metalness => {
                            let orm = maps
                                .orm_mips
                                .expect("Metalness channel requires ORM mips")
                                .sample_trilinear(u, v_coord, lod);
                            let m = orm[2].clamp(0.0, 1.0);
                            let a = props.fallback_alpha.clamp(0.25, 0.85);
                            let p3 = idx * 3;
                            let out_srgb = [
                                fb_rgb[p3] * (1.0 - a) + m * a,
                                fb_rgb[p3 + 1] * (1.0 - a) + m * a,
                                fb_rgb[p3 + 2] * (1.0 - a) + m * a,
                            ];
                            tri_updates.push((idx, [0.0; 3], out_srgb, tri_i));
                        }
                        PbrChannel::Normal => {
                            let nts = maps
                                .normal_mips
                                .expect("Normal channel requires normal mips")
                                .sample_trilinear(u, v_coord, lod);
                            let fg = [
                                (nts[0] * 0.5 + 0.5).clamp(0.0, 1.0),
                                (nts[1] * 0.5 + 0.5).clamp(0.0, 1.0),
                                (nts[2] * 0.5 + 0.5).clamp(0.0, 1.0),
                            ];
                            let a = props.fallback_alpha.clamp(0.25, 0.85);
                            let p3 = idx * 3;
                            let out_srgb = [
                                fb_rgb[p3] * (1.0 - a) + fg[0] * a,
                                fb_rgb[p3 + 1] * (1.0 - a) + fg[1] * a,
                                fb_rgb[p3 + 2] * (1.0 - a) + fg[2] * a,
                            ];
                            tri_updates.push((idx, [0.0; 3], out_srgb, tri_i));
                        }
                    }
                }
            }

            // Commit this layer's pixels after finishing the layer so fragments of one layer
            // never refract each other; each pixel's nearer layers see its farther ones.
            for &(idx, out_lin, out_srgb, tri_i) in &tri_updates {
                let tri = &trans_tris[tri_i];
                let mi_i32 = tri.mesh_idx as i32;
                if !fb_lin.is_empty() {
                    fb_lin[idx] = out_lin;
                }
                // Slice 39c, round 2: a glowing glass face shows its glow as an opaque glowing face
                // does (added in linear light, tone-mapped once). It used to add only to the bloom, whose
                // bright pass keeps mostly red, so warm yellow glass glowed orange-red.
                let out_srgb = match tri.glow_hdr {
                    Some(g) if use_glow_bloom && !tri.is_backface => {
                        let hdr = [
                            crate::math::srgb_to_linear(out_srgb[0]) + g[0],
                            crate::math::srgb_to_linear(out_srgb[1]) + g[1],
                            crate::math::srgb_to_linear(out_srgb[2]) + g[2],
                        ];
                        let m = aces_filmic_rgb(hdr);
                        [linear_to_srgb(m[0]), linear_to_srgb(m[1]), linear_to_srgb(m[2])]
                    }
                    _ => out_srgb,
                };
                let p3 = idx * 3;
                fb_rgb[p3] = out_srgb[0];
                fb_rgb[p3 + 1] = out_srgb[1];
                fb_rgb[p3 + 2] = out_srgb[2];
                if use_glow_bloom {
                    if let Some(g) = tri.glow_hdr {
                        fb_glow[idx][0] += g[0];
                        fb_glow[idx][1] += g[1];
                        fb_glow[idx][2] += g[2];
                        if fb_part[idx] < 0 {
                            fb_part[idx] = mi_i32;
                        }
                    }
                }
                if collect_stats {
                    if last_trans_a[idx] < 0 {
                        last_trans_a[idx] = mi_i32;
                    } else if last_trans_a[idx] != mi_i32 {
                        last_trans_b[idx] = last_trans_a[idx];
                        last_trans_a[idx] = mi_i32;
                    }
                }
            }
        }

        if let Some(stats_out) = trans_stats_out {
            for (slot, &mi) in slot_to_mesh.iter().enumerate() {
                if mi < stats_out.len() {
                    let mut vis_px = 0_u64;
                    let mut beh_px = 0_u64;
                    for &f in &slot_flags[slot] {
                        if (f & 1) != 0 {
                            vis_px += 1;
                            if (f & 2) != 0 {
                                beh_px += 1;
                            }
                        }
                    }
                    stats_out[mi] = TransparentPartViewStat {
                        visible_pixels: vis_px,
                        behind_pixels: beh_px,
                        total_view_pixels: n_px as u64,
                    };
                }
            }
        }
    }

    // Downsample ss x ss -> width x height sRGB RGB8
    let mut rgb = vec![0_u8; (width as usize) * (height as usize) * 3];
    let inv_ss2 = 1.0 / ((ss * ss) as f32);
    if use_glow_bloom {
        // Compute linear HDR bright-pass bloom on downsampled buffer and add into linear sRGB
        let w = width as usize;
        let h = height as usize;
        let mut hdr = vec![[0.0_f32; 3]; w * h];
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0.0_f32; 3];
                for sy in 0..ss {
                    for sx in 0..ss {
                        let idx = (y * ss + sy) * rw + (x * ss + sx);
                        let c = if fb_part[idx] >= 0 {
                            fb_glow[idx]
                        } else {
                            // Background pixels live in sRGB [0, 1]; convert to linear <= 1.0 (never blooms)
                            let p3 = idx * 3;
                            let r = fb_rgb[p3].clamp(0.0, 1.0);
                            let g = fb_rgb[p3 + 1].clamp(0.0, 1.0);
                            let b = fb_rgb[p3 + 2].clamp(0.0, 1.0);
                            [r * r, g * g, b * b]
                        };
                        acc[0] += c[0];
                        acc[1] += c[1];
                        acc[2] += c[2];
                    }
                }
                hdr[y * w + x] = [acc[0] * inv_ss2, acc[1] * inv_ss2, acc[2] * inv_ss2];
            }
        }
        let mut bloom_only = hdr.clone();
        let had_bloom = apply_bloom_hdr(&mut bloom_only, w, h, 0.85);
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0.0_f32; 3];
                for sy in 0..ss {
                    for sx in 0..ss {
                        let p3 = ((y * ss + sy) * rw + (x * ss + sx)) * 3;
                        acc[0] += fb_rgb[p3];
                        acc[1] += fb_rgb[p3 + 1];
                        acc[2] += fb_rgb[p3 + 2];
                    }
                }
                let mut srgb = [acc[0] * inv_ss2, acc[1] * inv_ss2, acc[2] * inv_ss2];
                if had_bloom {
                    let i = y * w + x;
                    let dr = (bloom_only[i][0] - hdr[i][0]).max(0.0);
                    let dg = (bloom_only[i][1] - hdr[i][1]).max(0.0);
                    let db = (bloom_only[i][2] - hdr[i][2]).max(0.0);
                    if dr > 0.0 || dg > 0.0 || db > 0.0 {
                        // Add linear bloom radiance onto linear base, tone-map excess cleanly
                        let lin_base = [
                            srgb[0].powf(2.2) + dr,
                            srgb[1].powf(2.2) + dg,
                            srgb[2].powf(2.2) + db,
                        ];
                        let mapped = [
                            linear_to_srgb((lin_base[0] / (1.0 + dr * 0.35)).clamp(0.0, 1.0)),
                            linear_to_srgb((lin_base[1] / (1.0 + dg * 0.35)).clamp(0.0, 1.0)),
                            linear_to_srgb((lin_base[2] / (1.0 + db * 0.35)).clamp(0.0, 1.0)),
                        ];
                        srgb = mapped;
                    }
                }
                let out = (y * w + x) * 3;
                rgb[out] = (srgb[0] * 255.0).round().clamp(0.0, 255.0) as u8;
                rgb[out + 1] = (srgb[1] * 255.0).round().clamp(0.0, 255.0) as u8;
                rgb[out + 2] = (srgb[2] * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    } else {
        for y in 0..(height as usize) {
            for x in 0..(width as usize) {
                let mut acc = [0.0_f32; 3];
                for sy in 0..ss {
                    for sx in 0..ss {
                        let p3 = ((y * ss + sy) * rw + (x * ss + sx)) * 3;
                        acc[0] += fb_rgb[p3];
                        acc[1] += fb_rgb[p3 + 1];
                        acc[2] += fb_rgb[p3 + 2];
                    }
                }
                let out = (y * (width as usize) + x) * 3;
                rgb[out] = (acc[0] * inv_ss2 * 255.0).round().clamp(0.0, 255.0) as u8;
                rgb[out + 1] = (acc[1] * inv_ss2 * 255.0).round().clamp(0.0, 255.0) as u8;
                rgb[out + 2] = (acc[2] * inv_ss2 * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    RenderedImage { width, height, rgb }
}

// ---------------------------------------------------------------------------
// `maps` tile & `pbr <view>` 4-quarter + normal split view
// ---------------------------------------------------------------------------

/// Render the `maps` tile showing base colour, ORM channels (O, R, M as three greys),
/// and normal map side by side, plus an atlas summary badge.
pub fn render_maps_tile(pbr: &PbrTextureSet, width: u32, height: u32) -> RenderedImage {
    let w = width as usize;
    let h = height as usize;
    let mut rgb = vec![34_u8; w * h * 3];

    let pad = (w / 48).max(6);
    let top_bar = (h / 18).max(20);
    let cols = 3_usize;
    let rows = 2_usize;
    let cell_w = (w.saturating_sub(pad * (cols + 1))) / cols;
    let cell_h = (h.saturating_sub(top_bar + pad * (rows + 1))) / rows;
    let label_h = (cell_h / 10).clamp(12, 18);
    let img_side = cell_w.min(cell_h.saturating_sub(label_h + 2)).max(16);

    draw_label_rgb(&mut rgb, w, h, pad, 5, "maps", [235, 238, 242]);

    enum SrcKind {
        BaseColor,
        Occlusion,
        Roughness,
        Metalness,
        Normal,
    }
    let panels: [(usize, usize, &str, SrcKind); 5] = [
        (0, 0, "base color", SrcKind::BaseColor),
        (1, 0, "occlusion (R)", SrcKind::Occlusion),
        (2, 0, "roughness (G)", SrcKind::Roughness),
        (0, 1, "metalness (B)", SrcKind::Metalness),
        (1, 1, "normal", SrcKind::Normal),
    ];

    let s = pbr.size as usize;
    for (col_i, row_i, title, src) in panels {
        let cx = pad + col_i * (cell_w + pad);
        let cy = top_bar + pad + row_i * (cell_h + pad);
        draw_label_rgb(&mut rgb, w, h, cx, cy, title, [215, 220, 226]);
        let ix0 = cx + (cell_w.saturating_sub(img_side)) / 2;
        let iy0 = cy + label_h;

        for dy in 0..img_side {
            let sy = ((dy * s) / img_side).min(s - 1);
            for dx in 0..img_side {
                let sx = ((dx * s) / img_side).min(s - 1);
                let src_i = (sy * s + sx) * 3;
                let px_col = match src {
                    SrcKind::BaseColor => [
                        pbr.base_color_rgb[src_i],
                        pbr.base_color_rgb[src_i + 1],
                        pbr.base_color_rgb[src_i + 2],
                    ],
                    SrcKind::Occlusion => {
                        let v = pbr.orm_rgb[src_i];
                        [v, v, v]
                    }
                    SrcKind::Roughness => {
                        let v = pbr.orm_rgb[src_i + 1];
                        [v, v, v]
                    }
                    SrcKind::Metalness => {
                        let v = pbr.orm_rgb[src_i + 2];
                        [v, v, v]
                    }
                    SrcKind::Normal => [
                        pbr.normal_rgb[src_i],
                        pbr.normal_rgb[src_i + 1],
                        pbr.normal_rgb[src_i + 2],
                    ],
                };
                let dst_i = ((iy0 + dy) * w + (ix0 + dx)) * 3;
                rgb[dst_i] = px_col[0];
                rgb[dst_i + 1] = px_col[1];
                rgb[dst_i + 2] = px_col[2];
            }
        }
        draw_rect_border(&mut rgb, w, h, ix0, iy0, img_side, img_side, [78, 84, 92]);
    }

    // Bottom-right cell: crisp atlas diagnostics card
    let info_x = pad + 2 * (cell_w + pad);
    let info_y = top_bar + pad + cell_h + pad;
    let rep = pbr.report();
    let lines = [
        format!("{}x{} px", rep.size, rep.size),
        format!("charts: {}", rep.charts),
        format!("eff: {:.0}%", rep.packing_efficiency * 100.0),
        format!("{:.0} px/m", rep.texel_density_ppm),
        format!("albedo {}K", (rep.base_color_bytes + 512) / 1024),
        format!("orm {}K", (rep.orm_bytes + 512) / 1024),
        format!("nrm {}K", (rep.normal_bytes + 512) / 1024),
    ];
    draw_label_rgb(&mut rgb, w, h, info_x, info_y, "atlas", [215, 220, 226]);
    let line_step = (cell_h / 9).clamp(11, 20);
    for (li, line) in lines.iter().enumerate() {
        draw_label_rgb(
            &mut rgb,
            w,
            h,
            info_x,
            info_y + label_h + 4 + li * line_step,
            line,
            [188, 196, 206],
        );
    }

    RenderedImage { width, height, rgb }
}

/// Render `--render "pbr <view>"`: four quarters (shaded, base colour, roughness, metalness)
/// with the normal map view below.
pub fn render_pbr_split_view(
    scene: &SceneMesh,
    pbr: &PbrTextureSet,
    frame: SceneFrame,
    cam_kind: PbrCameraKind,
    width: u32,
    height: u32,
    view_label: &str,
) -> RenderedImage {
    let w = width as usize;
    let h = height as usize;
    let half_w = w / 2;
    let q_h = (h * 34) / 100; // ~348 px on 1024, ~174 px on 512
    let bot_h = h - 2 * q_h;
    let ss = if width >= 768 { 2 } else { 1 };

    let (img_sh, img_bc, img_rg, img_mt, img_nm) = std::thread::scope(|scope| {
        let h1 = scope.spawn(|| {
            render_pbr_view(scene, pbr, frame, cam_kind, half_w as u32, q_h as u32, ss, PbrChannel::Shaded, None, &[0.0], false, None)
        });
        let h2 = scope.spawn(|| {
            render_pbr_view(scene, pbr, frame, cam_kind, (w - half_w) as u32, q_h as u32, ss, PbrChannel::BaseColor, None, &[0.0], false, None)
        });
        let h3 = scope.spawn(|| {
            render_pbr_view(scene, pbr, frame, cam_kind, half_w as u32, q_h as u32, ss, PbrChannel::Roughness, None, &[0.0], false, None)
        });
        let h4 = scope.spawn(|| {
            render_pbr_view(scene, pbr, frame, cam_kind, (w - half_w) as u32, q_h as u32, ss, PbrChannel::Metalness, None, &[0.0], false, None)
        });
        let h5 = scope.spawn(|| {
            render_pbr_view(scene, pbr, frame, cam_kind, half_w as u32, bot_h as u32, ss, PbrChannel::Normal, None, &[0.0], false, None)
        });
        (
            h1.join().unwrap(),
            h2.join().unwrap(),
            h3.join().unwrap(),
            h4.join().unwrap(),
            h5.join().unwrap(),
        )
    });

    let mut rgb = vec![34_u8; w * h * 3];
    blit_image(&mut rgb, w, h, 0, 0, &img_sh);
    blit_image(&mut rgb, w, h, half_w, 0, &img_bc);
    blit_image(&mut rgb, w, h, 0, q_h, &img_rg);
    blit_image(&mut rgb, w, h, half_w, q_h, &img_mt);
    blit_image(&mut rgb, w, h, 0, 2 * q_h, &img_nm);

    // Bottom-right panel: raw baked normal atlas centered
    let s = pbr.size as usize;
    let right_w = w - half_w;
    let side = bot_h.saturating_sub(24).min(right_w.saturating_sub(16)).max(16);
    let nx0 = half_w + (right_w.saturating_sub(side)) / 2;
    let ny0 = 2 * q_h + 18 + (bot_h.saturating_sub(20).saturating_sub(side)) / 2;
    for dy in 0..side {
        let sy = ((dy * s) / side).min(s - 1);
        for dx in 0..side {
            let sx = ((dx * s) / side).min(s - 1);
            let si = (sy * s + sx) * 3;
            let di = ((ny0 + dy) * w + (nx0 + dx)) * 3;
            rgb[di] = pbr.normal_rgb[si];
            rgb[di + 1] = pbr.normal_rgb[si + 1];
            rgb[di + 2] = pbr.normal_rgb[si + 2];
        }
    }

    // Crisp divider lines
    for x in 0..w {
        for &y in &[q_h, 2 * q_h] {
            if y < h {
                let p = (y * w + x) * 3;
                rgb[p] = 56;
                rgb[p + 1] = 60;
                rgb[p + 2] = 66;
            }
        }
    }
    for y in 0..h {
        let p = (y * w + half_w) * 3;
        rgb[p] = 56;
        rgb[p + 1] = 60;
        rgb[p + 2] = 66;
    }

    draw_badge_label(&mut rgb, w, h, 6, 6, &format!("shaded ({view_label})"));
    draw_badge_label(&mut rgb, w, h, half_w + 6, 6, "base color");
    draw_badge_label(&mut rgb, w, h, 6, q_h + 6, "roughness");
    draw_badge_label(&mut rgb, w, h, half_w + 6, q_h + 6, "metalness");
    draw_badge_label(&mut rgb, w, h, 6, 2 * q_h + 6, "normal (view)");
    draw_badge_label(&mut rgb, w, h, half_w + 6, 2 * q_h + 6, "normal (map)");

    RenderedImage { width, height, rgb }
}

// ---------------------------------------------------------------------------
// Helpers: clipping, ortho grid, vector math, bitmap text
// ---------------------------------------------------------------------------

type ClipTri = ([Vec3; 3], [Vec3; 3], [[f64; 2]; 3], [[f32; 4]; 3]);

fn clip_tri_below_y(
    v: [Vec3; 3],
    n: [Vec3; 3],
    uv: [[f64; 2]; 3],
    t: [[f32; 4]; 3],
    cut_y: f64,
) -> Vec<ClipTri> {
    let mut poly: Vec<(Vec3, Vec3, [f64; 2], [f32; 4])> = (0..3)
        .map(|i| (v[i], n[i], uv[i], t[i]))
        .collect();
    let mut out = Vec::with_capacity(4);
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        let da = cut_y - a.0.y;
        let db = cut_y - b.0.y;
        let a_in = da >= 0.0;
        let b_in = db >= 0.0;
        if a_in {
            out.push(a);
        }
        if a_in != b_in {
            let frac = (da / (da - db)).clamp(0.0, 1.0);
            let f32_frac = frac as f32;
            let pv = a.0.add(b.0.sub(a.0).scale(frac));
            let pn = a.1.add(b.1.sub(a.1).scale(frac)).normalize();
            let puv = [
                a.2[0] + (b.2[0] - a.2[0]) * frac,
                a.2[1] + (b.2[1] - a.2[1]) * frac,
            ];
            let pt = [
                a.3[0] + (b.3[0] - a.3[0]) * f32_frac,
                a.3[1] + (b.3[1] - a.3[1]) * f32_frac,
                a.3[2] + (b.3[2] - a.3[2]) * f32_frac,
                a.3[3],
            ];
            out.push((pv, pn, puv, pt));
        }
    }
    poly = out;
    if poly.len() < 3 {
        return Vec::new();
    }
    let mut tris = Vec::with_capacity(poly.len() - 2);
    for i in 1..(poly.len() - 1) {
        tris.push((
            [poly[0].0, poly[i].0, poly[i + 1].0],
            [poly[0].1, poly[i].1, poly[i + 1].1],
            [poly[0].2, poly[i].2, poly[i + 1].2],
            [poly[0].3, poly[i].3, poly[i + 1].3],
        ));
    }
    tris
}

fn ortho_grid_color(ro: Vec3, cam_kind: PbrCameraKind, bg: [f32; 3]) -> [f32; 3] {
    let h = ro.y;
    let horiz = match cam_kind {
        PbrCameraKind::OrthoFront => ro.x,
        PbrCameraKind::OrthoLeft => ro.z,
        _ => ro.x,
    };
    if h.abs() < 0.008 {
        return [0.20, 0.22, 0.25]; // crisp y=0 ground line
    }
    let d1_y = (h - h.round()).abs();
    let d1_x = (horiz - horiz.round()).abs();
    if d1_y < 0.006 || d1_x < 0.006 {
        return [bg[0] * 0.80, bg[1] * 0.80, bg[2] * 0.80];
    }
    let d01_y = ((h * 10.0) - (h * 10.0).round()).abs() * 0.1;
    let d01_x = ((horiz * 10.0) - (horiz * 10.0).round()).abs() * 0.1;
    if d01_y < 0.003 || d01_x < 0.003 {
        return [bg[0] * 0.92, bg[1] * 0.92, bg[2] * 0.92];
    }
    bg
}

pub(crate) fn blit_image(dst: &mut [u8], dw: usize, dh: usize, ox: usize, oy: usize, src: &RenderedImage) {
    let sw = src.width as usize;
    let sh = src.height as usize;
    for y in 0..sh {
        let dy = oy + y;
        if dy >= dh {
            break;
        }
        let copy_w = sw.min(dw.saturating_sub(ox));
        let dst_off = (dy * dw + ox) * 3;
        let src_off = y * sw * 3;
        dst[dst_off..dst_off + copy_w * 3].copy_from_slice(&src.rgb[src_off..src_off + copy_w * 3]);
    }
}

pub(crate) fn draw_rect_border(
    rgb: &mut [u8],
    w: usize,
    h: usize,
    x0: usize,
    y0: usize,
    rw: usize,
    rh: usize,
    col: [u8; 3],
) {
    let x1 = (x0 + rw).min(w).saturating_sub(1);
    let y1 = (y0 + rh).min(h).saturating_sub(1);
    for x in x0..=x1 {
        for &y in &[y0, y1] {
            if y < h {
                let p = (y * w + x) * 3;
                rgb[p..p + 3].copy_from_slice(&col);
            }
        }
    }
    for y in y0..=y1 {
        for &x in &[x0, x1] {
            if x < w {
                let p = (y * w + x) * 3;
                rgb[p..p + 3].copy_from_slice(&col);
            }
        }
    }
}

pub(crate) fn draw_badge_label(rgb: &mut [u8], w: usize, h: usize, x0: usize, y0: usize, text: &str) {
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

pub fn draw_label_rgb(
    rgb: &mut [u8],
    w: usize,
    h: usize,
    x0: usize,
    y0: usize,
    text: &str,
    col: [u8; 3],
) {
    for (ci, ch) in text.chars().enumerate() {
        let Some(glyph) = BASIC_FONTS.get(ch) else {
            continue;
        };
        let gx0 = x0 + ci * 8;
        for (ry, &row_bits) in glyph.iter().enumerate() {
            let py = y0 + ry;
            if py >= h {
                break;
            }
            for rx in 0..8 {
                if (row_bits >> rx) & 1 != 0 {
                    let px = gx0 + rx;
                    if px < w {
                        let p = (py * w + px) * 3;
                        rgb[p..p + 3].copy_from_slice(&col);
                    }
                }
            }
        }
    }
}

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn scale3(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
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
fn make_basis(n: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let up = if n[1].abs() < 0.9 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let t = normalize3(cross3(up, n));
    let b = normalize3(cross3(n, t));
    (t, b)
}

#[inline]
fn smoothstep_f32(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[allow(dead_code)]
fn _srgb_helper(v: u8) -> f32 {
    srgb_u8_to_linear(v)
}

fn compute_scene_tangents(scene: &SceneMesh, pbr: &PbrTextureSet) -> Vec<Vec<[[f32; 4]; 3]>> {
    scene
        .meshes
        .iter()
        .enumerate()
        .map(|(mi, pm)| compute_mikktspace_tangents(pm, &pbr.layout.atlas_uvs[mi]))
        .collect()
}

#[allow(dead_code)]
const _PI_REF: f64 = PI;

#[inline]
fn srgb_f32_to_linear(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Exact inverse of Narkowicz ACES filmic curve on `[0, 0.995]` for seamless linear compositing.
#[inline]
fn inv_aces_scalar(y: f32) -> f32 {
    let y = y.clamp(0.0, 0.995);
    let a = 2.51 - 2.43 * y;
    let b = 0.03 - 0.59 * y;
    let c = -0.14 * y;
    let disc = (b * b - 4.0 * a * c).max(0.0);
    ((-b + disc.sqrt()) / (2.0 * a)).max(0.0)
}

/// Bilinear lookup into `fb_lin` at refracted `(rx, ry)` with foreground-depth guard.
/// Falls back to un-offset `fallback_idx` if a tap belongs to an opaque part closer than `tri_depth`.
#[allow(clippy::too_many_arguments)]
#[inline]
fn sample_bg_refracted(
    fb_lin: &[[f32; 3]],
    fb_z: &[f64],
    rw: usize,
    rh: usize,
    rx: f64,
    ry: f64,
    fallback_idx: usize,
    tri_depth: f64,
) -> [f32; 3] {
    let fx = rx.clamp(0.0, (rw - 1) as f64);
    let fy = ry.clamp(0.0, (rh - 1) as f64);
    let x0 = (fx.floor() as usize).min(rw - 1);
    let y0 = (fy.floor() as usize).min(rh - 1);
    let x1 = (x0 + 1).min(rw - 1);
    let y1 = (y0 + 1).min(rh - 1);
    let tx = (fx - x0 as f64) as f32;
    let ty = (fy - y0 as f64) as f32;

    let tap = |px: usize, py: usize| -> [f32; 3] {
        let i = py * rw + px;
        if fb_z[i] >= tri_depth - 1e-4 {
            fb_lin[i]
        } else {
            fb_lin[fallback_idx]
        }
    };
    let c00 = tap(x0, y0);
    let c10 = tap(x1, y0);
    let c01 = tap(x0, y1);
    let c11 = tap(x1, y1);
    let mut out = [0.0_f32; 3];
    for c in 0..3 {
        let top = c00[c] + (c10[c] - c00[c]) * tx;
        let bot = c01[c] + (c11[c] - c01[c]) * tx;
        out[c] = top + (bot - top) * ty;
    }
    out
}

/// 5-tap diffused background lookup for `frosted_glass`.
#[allow(clippy::too_many_arguments)]
#[inline]
fn sample_bg_frosted(
    fb_lin: &[[f32; 3]],
    fb_z: &[f64],
    rw: usize,
    rh: usize,
    rx: f64,
    ry: f64,
    fallback_idx: usize,
    tri_depth: f64,
    radius_px: f64,
) -> [f32; 3] {
    let taps: [(f64, f64, f32); 5] = [
        (0.0, 0.0, 0.36),
        (radius_px, 0.0, 0.16),
        (-radius_px, 0.0, 0.16),
        (0.0, radius_px, 0.16),
        (0.0, -radius_px, 0.16),
    ];
    let mut acc = [0.0_f32; 3];
    for (ox, oy, w) in taps {
        let s = sample_bg_refracted(fb_lin, fb_z, rw, rh, rx + ox, ry + oy, fallback_idx, tri_depth);
        acc[0] += s[0] * w;
        acc[1] += s[1] * w;
        acc[2] += s[2] * w;
    }
    acc
}

/// Compute per-transparent-part view coverage across the 5 standard views at a fast resolution
/// (used when `--render none` or single-view mode still wants `transparent_inside` checks).
pub fn measure_transparent_inside_views(
    scene: &SceneMesh,
    moved_scene: Option<&SceneMesh>,
    pbr: &PbrTextureSet,
) -> Vec<Vec<TransparentPartViewStat>> {
    if !scene_has_transparent(scene) {
        return Vec::new();
    }
    let frame = SceneFrame::from_scenes(scene, moved_scene, 30.0, 1.12);
    let n_parts = scene.meshes.len();
    let cams = [
        PbrCameraKind::Perspective {
            azimuth_deg: 35.0,
            elevation_deg: 30.0,
        },
        PbrCameraKind::OrthoFront,
        PbrCameraKind::OrthoLeft,
        PbrCameraKind::Perspective {
            azimuth_deg: 215.0,
            elevation_deg: 30.0,
        },
        PbrCameraKind::OrthoTop,
    ];
    let mut all_stats = Vec::with_capacity(cams.len());
    for cam_kind in cams {
        let mut st = vec![TransparentPartViewStat::default(); n_parts];
        let _ = render_pbr_view_internal(
            scene,
            pbr,
            None,
            frame,
            cam_kind,
            128,
            128,
            1,
            PbrChannel::Shaded,
            None,
            &[0.0],
            false,
            None,
            Some(&mut st),
        );
        all_stats.push(st);
    }
    all_stats
}

/// Render `mode` (sheet, view, single tile, maps, or pbr split view) using the PBR GGX renderer.
#[allow(clippy::too_many_arguments)]
pub fn render_pbr_mode(
    scene: &SceneMesh,
    moved_scene: Option<&SceneMesh>,
    far_scene: Option<&SceneMesh>,
    far_metrics: Option<FarMetrics>,
    pbr: &PbrTextureSet,
    mode: RenderMode,
    beside: Option<&BesideConfig>,
) -> Result<SheetRenderOutput, String> {
    let (out, _stats) = render_pbr_mode_with_optical_stats(
        scene,
        moved_scene,
        far_scene,
        far_metrics,
        pbr,
        mode,
        beside,
    )?;
    Ok(out)
}

/// Render `mode` and also return per-view transparent part coverage stats for `transparent_inside`.
#[allow(clippy::too_many_arguments)]
pub fn render_pbr_mode_with_optical_stats(
    scene: &SceneMesh,
    moved_scene: Option<&SceneMesh>,
    far_scene: Option<&SceneMesh>,
    far_metrics: Option<FarMetrics>,
    pbr: &PbrTextureSet,
    mode: RenderMode,
    beside: Option<&BesideConfig>,
) -> Result<(SheetRenderOutput, Vec<Vec<TransparentPartViewStat>>), String> {
    if mode == RenderMode::None {
        let stats = measure_transparent_inside_views(scene, moved_scene, pbr);
        return Ok((
            SheetRenderOutput {
                view: None,
                sheet: None,
                visible_parts: None,
                tile_timings_ms: Vec::new(),
            },
            stats,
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

    let frame = SceneFrame::from_scenes(scene, moved_scene, 30.0, 1.12);
    let n_parts = scene.meshes.len();
    let mut visible = vec![false; n_parts];
    let mut timings: Vec<(String, f64)> = Vec::new();

    match mode {
        RenderMode::None => unreachable!(),
        RenderMode::View => {
            let t0 = Instant::now();
            let mut img = render_pbr_view(
                scene,
                pbr,
                frame,
                PbrCameraKind::Perspective {
                    azimuth_deg: 35.0,
                    elevation_deg: 30.0,
                },
                768,
                768,
                2,
                PbrChannel::Shaded,
                None,
                &[0.0],
                false,
                Some(&mut visible),
            );
            if let Some(b) = beside {
                img = b.prepend_beside(&img);
            }
            timings.push(("view".to_string(), t0.elapsed().as_secs_f64() * 1000.0));
            let stats = measure_transparent_inside_views(scene, moved_scene, pbr);
            Ok((
                SheetRenderOutput {
                    view: Some(img),
                    sheet: None,
                    visible_parts: None,
                    tile_timings_ms: timings,
                },
                stats,
            ))
        }
        RenderMode::Tile(kind) => {
            let t0 = Instant::now();
            let mut img = render_single_pbr_tile(
                scene,
                moved_scene,
                far_scene,
                far_metrics,
                pbr,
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
            let stats = measure_transparent_inside_views(scene, moved_scene, pbr);
            Ok((
                SheetRenderOutput {
                    view: Some(img),
                    sheet: None,
                    visible_parts: None,
                    tile_timings_ms: timings,
                },
                stats,
            ))
        }
        RenderMode::Focus(part_name) => {
            let t0 = Instant::now();
            let fv = crate::focus_view::resolve_focus_view(scene, &part_name)?;
            let raw = fv.with(|| {
                render_single_pbr_tile(
                    scene,
                    moved_scene,
                    far_scene,
                    far_metrics,
                    pbr,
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
            let stats = measure_transparent_inside_views(scene, moved_scene, pbr);
            Ok((
                SheetRenderOutput {
                    view: Some(img),
                    sheet: None,
                    visible_parts: None,
                    tile_timings_ms: timings,
                },
                stats,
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
            // Render preview + all sheet tiles concurrently across threads (each tile is independent
            // and results are assembled in deterministic display order -> byte-identical across threads).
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

            // Bounded worker pool (<= RENDER_MAX_THREADS OS threads total, zero nested spawning):
            // each job is independent and results are assembled in deterministic display order.
            enum SheetJob {
                View,
                Spec(usize, TileKind),
                TiledBot(f64),
                Maps,
                Pbr,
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
            jobs.push(SheetJob::Pbr);

            let view_slot: Mutex<Option<(RenderedImage, Vec<bool>, f64)>> = Mutex::new(None);
            let tiles_slots: Mutex<
                Vec<Option<(TileKind, Result<RenderedImage, String>, Vec<bool>, Vec<TransparentPartViewStat>, f64)>>,
            > = Mutex::new((0..specs.len()).map(|_| None).collect());
            let tiled_bot_slot: Mutex<Option<RenderedImage>> = Mutex::new(None);
            let maps_slot: Mutex<Option<(RenderedImage, f64)>> = Mutex::new(None);
            let pbr_slot: Mutex<Option<(RenderedImage, f64)>> = Mutex::new(None);
            let has_trans = scene_has_transparent(scene);

            let next_job = AtomicUsize::new(0);
            let n_workers = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(2)
                .clamp(1, RENDER_MAX_THREADS)
                .min(jobs.len());

            std::thread::scope(|s| {
                let jobs_ref = &jobs;
                let next_ref = &next_job;
                let view_ref = &view_slot;
                let tiles_ref = &tiles_slots;
                let tiled_bot_ref = &tiled_bot_slot;
                let maps_ref = &maps_slot;
                let pbr_ref = &pbr_slot;

                for _ in 0..n_workers {
                    s.spawn(move || {
                        IN_SHEET_POOL.with(|c| c.set(true));
                        loop {
                            let ji = next_ref.fetch_add(1, Ordering::Relaxed);
                            if ji >= jobs_ref.len() {
                                break;
                            }
                            match jobs_ref[ji] {
                                SheetJob::View => {
                                    let t0 = Instant::now();
                                    let mut v = vec![false; n_parts];
                                    let img = render_pbr_view(
                                        scene,
                                        pbr,
                                        frame,
                                        PbrCameraKind::Perspective {
                                            azimuth_deg: 35.0,
                                            elevation_deg: 30.0,
                                        },
                                        768,
                                        768,
                                        2,
                                        PbrChannel::Shaded,
                                        None,
                                        &[0.0],
                                        false,
                                        Some(&mut v),
                                    );
                                    *view_ref.lock().unwrap() = Some((img, v, t0.elapsed().as_secs_f64() * 1000.0));
                                }
                                SheetJob::Spec(si, kind) => {
                                    let t0 = Instant::now();
                                    let mut v = vec![false; n_parts];
                                    let track_vis = !matches!(kind, TileKind::Parts | TileKind::Tiled);
                                    let track_trans = has_trans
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
                                    let img = render_single_pbr_tile(
                                        scene,
                                        moved_scene,
                                        far_scene,
                                        far_metrics,
                                        pbr,
                                        frame,
                                        kind,
                                        512,
                                        512,
                                        if track_vis { Some(&mut v) } else { None },
                                        if track_trans { Some(&mut ts) } else { None },
                                    );
                                    tiles_ref.lock().unwrap()[si] = Some((
                                        kind,
                                        img,
                                        v,
                                        ts,
                                        t0.elapsed().as_secs_f64() * 1000.0,
                                    ));
                                }
                                SheetJob::TiledBot(tl) => {
                                    let tiled_frame = SceneFrame {
                                        target: frame.target,
                                        radius: frame.radius + tl,
                                        distance: frame.distance * 1.45,
                                        tan_half_fov: frame.tan_half_fov,
                                        ortho_half_extent: (frame.ortho_half_extent + tl).max(tl * 1.6),
                                    };
                                    let mut bot = render_pbr_view(
                                        scene,
                                        pbr,
                                        tiled_frame,
                                        PbrCameraKind::OrthoFront,
                                        512,
                                        512,
                                        2,
                                        PbrChannel::Shaded,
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
                                    let img = render_maps_tile(pbr, 512, 512);
                                    *maps_ref.lock().unwrap() = Some((img, t0.elapsed().as_secs_f64() * 1000.0));
                                }
                                SheetJob::Pbr => {
                                    let t0 = Instant::now();
                                    let img = render_pbr_split_view(
                                        scene,
                                        pbr,
                                        frame,
                                        PbrCameraKind::Perspective {
                                            azimuth_deg: 35.0,
                                            elevation_deg: 30.0,
                                        },
                                        512,
                                        512,
                                        "front left",
                                    );
                                    *pbr_ref.lock().unwrap() = Some((img, t0.elapsed().as_secs_f64() * 1000.0));
                                }
                            }
                        }
                        IN_SHEET_POOL.with(|c| c.set(false));
                    });
                }
            });

            let view_res = view_slot.into_inner().unwrap().unwrap();
            let tiles_res: Vec<_> = tiles_slots
                .into_inner()
                .unwrap()
                .into_iter()
                .map(|o| o.unwrap())
                .collect();
            let tiled_bot_res = tiled_bot_slot.into_inner().unwrap();
            let maps_res = maps_slot.into_inner().unwrap().unwrap();
            let pbr_res = pbr_slot.into_inner().unwrap().unwrap();

            let (view_img, view_vis, view_ms) = view_res;
            for i in 0..n_parts {
                visible[i] |= view_vis[i];
            }
            timings.push(("view".to_string(), view_ms));

            let mut tile_imgs: Vec<RenderedImage> = Vec::with_capacity(tiles_res.len());
            let mut trans_view_stats: Vec<Vec<TransparentPartViewStat>> = Vec::new();
            for (kind, img_res, vis, ts, ms) in tiles_res {
                let img = img_res?;
                for i in 0..n_parts {
                    visible[i] |= vis[i];
                }
                if !ts.is_empty() {
                    trans_view_stats.push(ts);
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
                let (mut f_top, mut f_bot) =
                    render_far_column_tiles(scene, fs, None, fm, 512);
                draw_badge_label(&mut f_top.rgb, 512, 512, 8, 8, "far");
                draw_badge_label(&mut f_bot.rgb, 512, 512, 8, 8, "far: outline");
                timings.push(("far".to_string(), t_far.elapsed().as_secs_f64() * 1000.0));
                cols_data.push((f_top, f_bot));
            }

            let (maps_tile, maps_ms) = maps_res;
            let (pbr_tile, pbr_ms) = pbr_res;
            timings.push(("maps".to_string(), maps_ms));
            timings.push(("pbr: front left".to_string(), pbr_ms));
            cols_data.push((maps_tile, pbr_tile));

            if crate::cloth::scene_has_cloth_pattern(scene) {
                let t0 = Instant::now();
                let (p_top, p_bot) = crate::cloth::render_pattern_column_tiles(scene, 512);
                timings.push(("pattern".to_string(), t0.elapsed().as_secs_f64() * 1000.0));
                cols_data.push((p_top, p_bot));
            }

            // Optional beside reference column
            if let Some(b) = beside {
                let mut ref_tile = b.fit_to_tile(512, 512);
                draw_badge_label(&mut ref_tile.rgb, 512, 512, 8, 8, "reference");
                let match_tile = render_single_pbr_tile(
                    scene,
                    moved_scene,
                    far_scene,
                    far_metrics,
                    pbr,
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
            // 1 px grid borders between tiles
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
                trans_view_stats,
            ))
        }
        RenderMode::Dial(_) | RenderMode::Looks => Err(
            "render: dial/looks strips are handled by the look pipeline".to_string(),
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn render_single_pbr_tile(
    scene: &SceneMesh,
    moved_scene: Option<&SceneMesh>,
    far_scene: Option<&SceneMesh>,
    far_metrics: Option<FarMetrics>,
    pbr: &PbrTextureSet,
    frame: SceneFrame,
    kind: TileKind,
    w: u32,
    h: u32,
    visible: Option<&mut [bool]>,
    trans_stats: Option<&mut [TransparentPartViewStat]>,
) -> Result<RenderedImage, String> {
    let ss = 2;
    let mut img = match kind {
        TileKind::Maps => return Ok(render_maps_tile(pbr, w, h)),
        TileKind::Atlas => {
            return Ok(render_atlas_outline_tile(
                scene,
                &pbr.layout,
                &pbr.base_color_rgb,
                &pbr.mask_chart_id,
                pbr.size,
                w,
                h,
            ))
        }
        TileKind::PbrFrontLeft => {
            return Ok(render_pbr_split_view(
                scene,
                pbr,
                frame,
                PbrCameraKind::Perspective {
                    azimuth_deg: 35.0,
                    elevation_deg: 30.0,
                },
                w,
                h,
                "front left",
            ))
        }
        TileKind::PbrFront => {
            return Ok(render_pbr_split_view(
                scene,
                pbr,
                frame,
                PbrCameraKind::OrthoFront,
                w,
                h,
                "front",
            ))
        }
        TileKind::PbrLeft => {
            return Ok(render_pbr_split_view(
                scene,
                pbr,
                frame,
                PbrCameraKind::OrthoLeft,
                w,
                h,
                "left",
            ))
        }
        TileKind::PbrBackRight => {
            return Ok(render_pbr_split_view(
                scene,
                pbr,
                frame,
                PbrCameraKind::Perspective {
                    azimuth_deg: 215.0,
                    elevation_deg: 30.0,
                },
                w,
                h,
                "back right",
            ))
        }
        TileKind::PbrTop => {
            return Ok(render_pbr_split_view(
                scene,
                pbr,
                frame,
                PbrCameraKind::OrthoTop,
                w,
                h,
                "top",
            ))
        }
        TileKind::Parts => {
            let (p_img, _label) = render_parts_tile(scene, frame, w, h, ss);
            return Ok(p_img);
        }
        TileKind::Pattern => {
            return Ok(crate::cloth::render_pattern_single_tile(scene, w, h));
        }
        TileKind::Materials => {
            return Ok(crate::neutral::render_materials_tile(scene, w, h));
        }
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
        TileKind::Morphs => {
            return Ok(crate::morph::render_morphs_tile(scene, w, false));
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
            return Ok(flat.view.expect("single tile returns view"));
        }
        TileKind::FrontLeft => render_pbr_view_internal(
            scene,
            pbr,
            None,
            frame,
            PbrCameraKind::Perspective {
                azimuth_deg: 35.0,
                elevation_deg: 30.0,
            },
            w,
            h,
            ss,
            PbrChannel::Shaded,
            None,
            &[0.0],
            false,
            visible,
            trans_stats,
        ),
        TileKind::Front => render_pbr_view_internal(
            scene,
            pbr,
            None,
            frame,
            PbrCameraKind::OrthoFront,
            w,
            h,
            ss,
            PbrChannel::Shaded,
            None,
            &[0.0],
            true,
            visible,
            trans_stats,
        ),
        TileKind::Left => render_pbr_view_internal(
            scene,
            pbr,
            None,
            frame,
            PbrCameraKind::OrthoLeft,
            w,
            h,
            ss,
            PbrChannel::Shaded,
            None,
            &[0.0],
            true,
            visible,
            trans_stats,
        ),
        TileKind::BackRight => render_pbr_view_internal(
            scene,
            pbr,
            None,
            frame,
            PbrCameraKind::Perspective {
                azimuth_deg: 215.0,
                elevation_deg: 30.0,
            },
            w,
            h,
            ss,
            PbrChannel::Shaded,
            None,
            &[0.0],
            false,
            visible,
            trans_stats,
        ),
        TileKind::Top => render_pbr_view_internal(
            scene,
            pbr,
            None,
            frame,
            PbrCameraKind::OrthoTop,
            w,
            h,
            ss,
            PbrChannel::Shaded,
            None,
            &[0.0],
            false,
            visible,
            trans_stats,
        ),
        TileKind::MovedFrontLeft => {
            let mscene = moved_scene.unwrap_or(scene);
            render_pbr_view_with_tangents(
                mscene,
                pbr,
                Some(&compute_scene_tangents(mscene, pbr)),
                frame,
                PbrCameraKind::Perspective {
                    azimuth_deg: 35.0,
                    elevation_deg: 30.0,
                },
                w,
                h,
                ss,
                PbrChannel::Shaded,
                None,
                &[0.0],
                false,
                visible,
            )
        }
        TileKind::MovedLeft => {
            let mscene = moved_scene.unwrap_or(scene);
            render_pbr_view_with_tangents(
                mscene,
                pbr,
                Some(&compute_scene_tangents(mscene, pbr)),
                frame,
                PbrCameraKind::OrthoLeft,
                w,
                h,
                ss,
                PbrChannel::Shaded,
                None,
                &[0.0],
                true,
                visible,
            )
        }
        TileKind::CutFrontLeft => render_pbr_view(
            scene,
            pbr,
            frame,
            PbrCameraKind::Perspective {
                azimuth_deg: 35.0,
                elevation_deg: 30.0,
            },
            w,
            h,
            ss,
            PbrChannel::Shaded,
            scene.cutaway,
            &[0.0],
            false,
            visible,
        ),
        TileKind::CutTop => render_pbr_view(
            scene,
            pbr,
            frame,
            PbrCameraKind::OrthoTop,
            w,
            h,
            ss,
            PbrChannel::Shaded,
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
            render_pbr_view(
                scene,
                pbr,
                tiled_frame,
                PbrCameraKind::Perspective {
                    azimuth_deg: 35.0,
                    elevation_deg: 28.0,
                },
                w,
                h,
                ss,
                PbrChannel::Shaded,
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

/// Compute one shared `SceneFrame`, `PbrCameraKind`, and ortho-grid flag for a lineup view
/// across all cells so scale and ground line match cleanly in both PBR and painted lineups.
pub(crate) fn compute_lineup_camera(
    effective_items: &[(String, &SceneMesh, i64)],
    view: LineupView,
) -> (SceneFrame, PbrCameraKind, bool) {
    let mut combined_bounds = effective_items[0].1.bounds;
    let mut min_y = 0.0_f64;
    let mut max_y = 0.25_f64;
    let mut max_w = 0.25_f64;
    let mut max_d = 0.25_f64;
    for (_, sc, _) in effective_items {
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

    let half_fov = (30.0_f64 * 0.5).to_radians();
    let tan_half_fov = half_fov.tan();

    match view {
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
            for (_, sc, _) in effective_items {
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
    }
}

/// Render a physically based labelled lineup image for seeds or forms from `view` (`Front`,
/// `FrontLeft`, or `Top`), optionally flanking each cell with copies of `tiled_flank` at
/// `-tile_len` and `+tile_len`.
pub fn render_pbr_labeled_lineup_with_view(
    items: &[(String, &SceneMesh, i64)],
    tiled_flank: Option<(&SceneMesh, f64, i64)>,
    view: LineupView,
    quality: BakeQuality,
    edge_rounding_m: f64,
) -> Result<RenderedImage, String> {
    if items.is_empty() {
        return Err("render_lineup: at least one scene is required".to_string());
    }

    // When `tiled_flank` is supplied, construct owned 3-copy tiled scenes `[flank @ -tile, item @ 0, flank @ +tile]`.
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

    // Bake (or hit in-process bake cache) each cell's PBR texture set.
    let mut bakes = Vec::with_capacity(effective_items.len());
    for (_, sc, seed) in &effective_items {
        let (pbr, _) = bake_pbr_texture_set(sc, quality, edge_rounding_m, *seed)?;
        bakes.push(pbr);
    }

    let cell_w: u32 = 512;
    let cell_h: u32 = 512;
    let (shared_frame, cam_kind, show_grid) = compute_lineup_camera(&effective_items, view);

    // Render all cells using our bounded worker pool (<= RENDER_MAX_THREADS OS threads total).
    let n_cells = effective_items.len();
    let slots: Mutex<Vec<Option<(String, RenderedImage)>>> =
        Mutex::new((0..n_cells).map(|_| None).collect());
    let next_idx = AtomicUsize::new(0);
    let n_workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, RENDER_MAX_THREADS)
        .min(n_cells);

    std::thread::scope(|s| {
        let items_ref = &effective_items;
        let bakes_ref = &bakes;
        let slots_ref = &slots;
        let next_ref = &next_idx;
        for _ in 0..n_workers {
            s.spawn(move || {
                IN_SHEET_POOL.with(|c| c.set(true));
                loop {
                    let i = next_ref.fetch_add(1, Ordering::Relaxed);
                    if i >= items_ref.len() {
                        break;
                    }
                    let (ref lbl, sc, _) = items_ref[i];
                    let img = render_pbr_view(
                        sc,
                        &bakes_ref[i],
                        shared_frame,
                        cam_kind,
                        cell_w,
                        cell_h,
                        2,
                        PbrChannel::Shaded,
                        None,
                        &[0.0],
                        show_grid,
                        None,
                    );
                    slots_ref.lock().unwrap()[i] = Some((lbl.clone(), img));
                }
                IN_SHEET_POOL.with(|c| c.set(false));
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
