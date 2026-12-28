//! Surface decals (`part.decal(...)`), flat/toon colour atlas for decal & image-material
//! parts, and all Slice 8c image & decal diagnostic checks.

use std::collections::{BTreeMap, HashSet};
use std::f64::consts::PI;

use crate::atlas::{build_atlas_layout, AtlasLayout};
use crate::bake::{dilate_gutters_single_rgb, encode_rgb8_jpeg, MipChain};
use crate::checks::{CheckOutput, ReportIssue};
use crate::image::{
    get_or_prepare_image_maps, ImageSpec, ImageTileMode, ImageUsedReport, LIT_WARN_THRESHOLD,
    REPEATS_AUTO_THRESHOLD, REPEATS_WARN_THRESHOLD, SEAM_WARN_THRESHOLD,
};
use crate::material::{world_fbm_3d, MaterialSpec, PbrSample, TexelMasks};
use crate::math::{linear_to_srgb, round4, srgb_u8_to_linear, Aabb, Color, Direction, Mat3, Vec3};
use crate::painted::PaintedConfig;
use crate::scene::{PartMesh, SceneMesh};
use crate::style::BakeQuality;
use crate::toon::part_triangle_toon_base_linear;
use crate::uv::{longest_aabb_axis, wood_project_tri};

/// How a decal interacts with wear and grime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DecalLayer {
    /// Painted onto the surface: wear chips it and grime covers it like paint.
    Paint,
    /// Printed label or sharp transfer: stays crisp and unchipped.
    Print,
}

impl DecalLayer {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "paint" => Ok(Self::Paint),
            "print" => Ok(Self::Print),
            _ => Err(format!(
                "layer: unknown decal layer {raw:?}; valid layers are 'paint' or 'print'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Paint => "paint",
            Self::Print => "print",
        }
    }
}

/// Projection mode for `part.decal(..., on=...)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecalPlacement {
    Direction(Direction),
    Around,
}

impl DecalPlacement {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let lower = raw.trim().to_ascii_lowercase();
        match lower.as_str() {
            "around" => Ok(Self::Around),
            "top" => Ok(Self::Direction(Direction::Up)),
            "bottom" => Ok(Self::Direction(Direction::Down)),
            _ => Direction::parse(&lower)
                .map(Self::Direction)
                .map_err(|_| {
                    format!(
                        "on: unknown decal placement {raw:?}; expected 'front', 'back', 'left', 'right', 'top'/'up', 'bottom'/'down', or 'around'"
                    )
                }),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Around => "around",
            Self::Direction(Direction::Up) => "top",
            Self::Direction(Direction::Down) => "bottom",
            Self::Direction(Direction::Front) => "front",
            Self::Direction(Direction::Back) => "back",
            Self::Direction(Direction::Left) => "left",
            Self::Direction(Direction::Right) => "right",
        }
    }
}

/// Immutable decal projected onto a `Part`.
#[derive(Debug, Clone, PartialEq)]
pub struct DecalSpec {
    pub image: ImageSpec,
    pub placement: DecalPlacement,
    /// Offset `(u, v)` in metres within the decal view/wrap plane relative to part center.
    pub at: [f64; 2],
    /// Decal `(width, height)` in metres.
    pub size: [f64; 2],
    /// Counter-clockwise rotation in degrees in the decal plane.
    pub rotate_deg: f64,
    pub layer: DecalLayer,
    /// Optional background colour to key out (e.g. `key="white"` -> `#ffffff`).
    pub key: Option<Color>,
    /// Rigid 3D frame anchored to the part at `.decal(...)` call time and carried by all transforms.
    pub origin: Vec3,
    pub u_axis: Vec3,
    pub v_axis: Vec3,
    pub normal: Vec3,
    /// Cylindrical radius in metres used when `placement == Around`.
    pub wrap_radius: f64,
}

impl DecalSpec {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        image: ImageSpec,
        placement: DecalPlacement,
        at: [f64; 2],
        size: [f64; 2],
        rotate_deg: f64,
        layer: DecalLayer,
        key: Option<Color>,
        part_bounds: Aabb,
        part_axis_x: Vec3,
        part_axis_y: Vec3,
        part_axis_z: Vec3,
    ) -> Result<Self, String> {
        if !at[0].is_finite() || !at[1].is_finite() {
            return Err(format!("at: invalid coordinates {at:?}; must be finite numbers"));
        }
        if !size[0].is_finite() || size[0] <= 0.0 || !size[1].is_finite() || size[1] <= 0.0 {
            return Err(format!(
                "size: invalid size {size:?}; width and height must be finite numbers > 0"
            ));
        }
        if !rotate_deg.is_finite() {
            return Err(format!("rotate: invalid value {rotate_deg}; must be finite"));
        }

        let origin = part_bounds.center();
        let (bx, _by, bz) = part_bounds.size();
        let wrap_radius = (0.25 * (bx + bz)).max(0.01);

        let (u_axis, v_axis, normal) = match placement {
            DecalPlacement::Direction(Direction::Front) => (
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            ),
            DecalPlacement::Direction(Direction::Back) => (
                Vec3::new(-1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(0.0, 0.0, -1.0),
            ),
            DecalPlacement::Direction(Direction::Left) => (
                Vec3::new(0.0, 0.0, -1.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
            ),
            DecalPlacement::Direction(Direction::Right) => (
                Vec3::new(0.0, 0.0, 1.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(-1.0, 0.0, 0.0),
            ),
            DecalPlacement::Direction(Direction::Up) => (
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, -1.0),
                Vec3::new(0.0, 1.0, 0.0),
            ),
            DecalPlacement::Direction(Direction::Down) => (
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
                Vec3::new(0.0, -1.0, 0.0),
            ),
            DecalPlacement::Around => (
                part_axis_x.normalize(),
                part_axis_y.normalize(),
                part_axis_z.normalize(),
            ),
        };

        Ok(Self {
            image,
            placement,
            at,
            size,
            rotate_deg,
            layer,
            key,
            origin,
            u_axis,
            v_axis,
            normal,
            wrap_radius,
        })
    }

    pub fn translate(&self, delta: Vec3) -> Self {
        let mut next = self.clone();
        next.origin = self.origin.add(delta);
        next
    }

    pub fn rotate_around(&self, axis: Vec3, degrees: f64, pivot: Vec3) -> Self {
        let r = Mat3::from_axis_angle_deg(axis, degrees);
        let mut next = self.clone();
        next.origin = r.mul_vec(self.origin.sub(pivot)).add(pivot);
        next.u_axis = r.mul_vec(self.u_axis).normalize();
        next.v_axis = r.mul_vec(self.v_axis).normalize();
        next.normal = r.mul_vec(self.normal).normalize();
        next
    }

    pub fn reflect(&self, plane_normal: Vec3, at: Vec3) -> Self {
        let r = Mat3::reflection(plane_normal);
        let mut next = self.clone();
        next.origin = r.mul_vec(self.origin.sub(at)).add(at);
        next.u_axis = r.mul_vec(self.u_axis).normalize();
        next.v_axis = r.mul_vec(self.v_axis).normalize();
        next.normal = r.mul_vec(self.normal).normalize();
        next
    }

    pub fn apply_rigid(&self, mat: Mat3, pivot: Vec3, translate: Vec3) -> Self {
        let mut next = self.clone();
        next.origin = mat
            .mul_vec(self.origin.sub(pivot))
            .add(pivot)
            .add(translate);
        next.u_axis = mat.mul_vec(self.u_axis).normalize();
        next.v_axis = mat.mul_vec(self.v_axis).normalize();
        next.normal = mat.mul_vec(self.normal).normalize();
        next
    }

    pub fn hash_into(&self, h: &mut u64) {
        fn mix(h: &mut u64, v: u64) {
            *h = (*h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            *h ^= *h >> 30;
        }
        mix(h, 0x4445_4341_4c31_u64);
        self.image.hash_into(h);
        mix(h, match self.placement {
            DecalPlacement::Around => 99,
            DecalPlacement::Direction(d) => d as u64 + 1,
        });
        mix(h, (self.at[0] * 10000.0).round() as i64 as u64);
        mix(h, (self.at[1] * 10000.0).round() as i64 as u64);
        mix(h, (self.size[0] * 10000.0).round() as i64 as u64);
        mix(h, (self.size[1] * 10000.0).round() as i64 as u64);
        mix(h, (self.rotate_deg * 1000.0).round() as i64 as u64);
        mix(h, self.layer as u64 + 1);
        if let Some(ref k) = self.key {
            for b in k.hex.as_bytes() {
                mix(h, *b as u64);
            }
        }
        for v in [self.origin.x, self.origin.y, self.origin.z, self.wrap_radius] {
            mix(h, (v * 10000.0).round() as i64 as u64);
        }
    }
}

/// Parse colour key shortcuts (`"white"`, `"black"`, or hex / named colour).
pub fn parse_key_color(raw: &str) -> Result<Color, String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    match trimmed.as_str() {
        "white" => Color::parse_named("white".to_string(), "#ffffff"),
        "black" => Color::parse_named("black".to_string(), "#000000"),
        "red" => Color::parse_named("red".to_string(), "#ff0000"),
        "green" => Color::parse_named("green".to_string(), "#00ff00"),
        "blue" => Color::parse_named("blue".to_string(), "#0000ff"),
        "magenta" => Color::parse_named("magenta".to_string(), "#ff00ff"),
        "cyan" => Color::parse_named("cyan".to_string(), "#00ffff"),
        "yellow" => Color::parse_named("yellow".to_string(), "#ffff00"),
        _ => Color::parse(&trimmed),
    }
}

#[inline]
fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn wrap_angle_pi(mut a: f64) -> f64 {
    while a > PI {
        a -= 2.0 * PI;
    }
    while a < -PI {
        a += 2.0 * PI;
    }
    a
}

/// Project a world-space point & normal onto a decal's `[0, 1]^2` UV space.
/// Returns `Some((u, v, facing_dot))` if the point lands inside the decal footprint and faces it.
#[inline]
pub fn project_point_to_decal_uv(decal: &DecalSpec, pos: Vec3, surf_normal: Vec3) -> Option<(f64, f64, f64)> {
    let rel = pos.sub(decal.origin);
    let (pu, pv, facing) = match decal.placement {
        DecalPlacement::Direction(_) => {
            let nd = surf_normal.dot(decal.normal);
            if nd <= 0.15 {
                return None;
            }
            let u = rel.dot(decal.u_axis) - decal.at[0];
            let v = rel.dot(decal.v_axis) - decal.at[1];
            (u, v, nd)
        }
        DecalPlacement::Around => {
            let rx = rel.dot(decal.u_axis);
            let rz = rel.dot(decal.normal);
            let r_len = rx.hypot(rz);
            if r_len < 1e-6 {
                return None;
            }
            let radial = decal
                .u_axis
                .scale(rx / r_len)
                .add(decal.normal.scale(rz / r_len));
            let nd = surf_normal.dot(radial);
            if nd <= 0.30 {
                return None;
            }
            let theta = rx.atan2(rz); // 0 at front (+normal), increases toward +u_axis
            let theta_0 = decal.at[0] / decal.wrap_radius.max(1e-4);
            let dtheta = wrap_angle_pi(theta - theta_0);
            let u = dtheta * decal.wrap_radius;
            let v = rel.dot(decal.v_axis) - decal.at[1];
            (u, v, nd)
        }
    };

    let (ru, rv) = if decal.rotate_deg.abs() > 1e-6 {
        let rad = -decal.rotate_deg.to_radians();
        let c = rad.cos();
        let s = rad.sin();
        (pu * c - pv * s, pu * s + pv * c)
    } else {
        (pu, pv)
    };

    let u = ru / decal.size[0] + 0.5;
    let v = 0.5 - rv / decal.size[1];
    if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
        return None;
    }
    Some((u, v, facing))
}

/// Sample a decal at world-space `(pos, surf_normal)`.
/// Returns `Some((linear_rgb, srgb_rgb, alpha))` with key colour removal & de-spill applied.
pub fn sample_decal_at(decal: &DecalSpec, pos: Vec3, surf_normal: Vec3) -> Option<([f32; 3], [f32; 3], f32)> {
    let data = decal.image.data.as_ref()?;
    let (u, v, _facing) = project_point_to_decal_uv(decal, pos, surf_normal)?;

    let w = data.width as usize;
    let h = data.height as usize;
    let fx = u.clamp(0.0, 1.0) * (w as f64) - 0.5;
    let fy = v.clamp(0.0, 1.0) * (h as f64) - 0.5;
    let x0 = (fx.floor() as isize).clamp(0, w as isize - 1) as usize;
    let y0 = (fy.floor() as isize).clamp(0, h as isize - 1) as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = (fx - fx.floor()).clamp(0.0, 1.0) as f32;
    let ty = (fy - fy.floor()).clamp(0.0, 1.0) as f32;

    let w00 = (1.0 - tx) * (1.0 - ty);
    let w10 = tx * (1.0 - ty);
    let w01 = (1.0 - tx) * ty;
    let w11 = tx * ty;

    let i00 = (y0 * w + x0) * 4;
    let i10 = (y0 * w + x1) * 4;
    let i01 = (y1 * w + x0) * 4;
    let i11 = (y1 * w + x1) * 4;

    let mut srgb = [0.0_f32; 3];
    for c in 0..3 {
        srgb[c] = (data.rgba[i00 + c] as f32 * w00
            + data.rgba[i10 + c] as f32 * w10
            + data.rgba[i01 + c] as f32 * w01
            + data.rgba[i11 + c] as f32 * w11)
            / 255.0;
    }
    let mut alpha = (data.rgba[i00 + 3] as f32 * w00
        + data.rgba[i10 + 3] as f32 * w10
        + data.rgba[i01 + 3] as f32 * w01
        + data.rgba[i11 + 3] as f32 * w11)
        / 255.0;

    if let Some(ref key_col) = decal.key {
        let kl = key_col.to_linear_rgb();
        let ks = [
            linear_to_srgb(kl[0]),
            linear_to_srgb(kl[1]),
            linear_to_srgb(kl[2]),
        ];
        let dr = (srgb[0] - ks[0]) as f64;
        let dg = (srgb[1] - ks[1]) as f64;
        let db = (srgb[2] - ks[2]) as f64;
        let dist = ((dr * dr + dg * dg + db * db) / 3.0).sqrt();
        let key_a = smoothstep(0.10, 0.26, dist) as f32;
        alpha *= key_a;
        if alpha <= 1e-3 {
            return None;
        }
        // De-spill semi-transparent boundary pixels away from key colour to avoid fringes
        if key_a > 0.05 && key_a < 0.95 {
            let inv = 1.0 / key_a.max(0.20);
            for c in 0..3 {
                srgb[c] = (ks[c] + (srgb[c] - ks[c]) * inv).clamp(0.0, 1.0);
            }
        }
    }

    if alpha <= 1e-3 {
        return None;
    }

    let lin = [
        srgb_u8_to_linear((srgb[0] * 255.0).round().clamp(0.0, 255.0) as u8),
        srgb_u8_to_linear((srgb[1] * 255.0).round().clamp(0.0, 255.0) as u8),
        srgb_u8_to_linear((srgb[2] * 255.0).round().clamp(0.0, 255.0) as u8),
    ];

    Some((lin, srgb, alpha.clamp(0.0, 1.0)))
}

// ---------------------------------------------------------------------------
// Compositing decals into Realistic PBR and Hand-Painted texels
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub fn apply_decals_to_pbr_sample(
    decals: &[DecalSpec],
    pos: Vec3,
    surf_normal: Vec3,
    sample: &mut PbrSample,
    mat: &MaterialSpec,
    masks: TexelMasks,
    tile_x: Option<f64>,
    seed: i64,
) {
    let world_pos = [pos.x, pos.y, pos.z];
    let seed_u64 = (seed as u64) ^ 0xDEC0_A101;
    for (di, decal) in decals.iter().enumerate() {
        let Some((mut d_lin, _d_srgb, mut alpha)) = sample_decal_at(decal, pos, surf_normal) else {
            continue;
        };

        match decal.layer {
            DecalLayer::Paint => {
                // Wear chips painted decals along convex edges and scuffed patches, exposing base!
                let wear = mat.wear.clamp(0.0, 1.0) as f32;
                if wear > 1e-4 {
                    let s_d = seed_u64 ^ ((di as u64 + 1).wrapping_mul(0x9e37_79b9));
                    let w_noise = world_fbm_3d(world_pos, 11.0, 3, tile_x, s_d ^ 0x11) as f32;
                    let f_noise = world_fbm_3d(world_pos, 38.0, 2, tile_x, s_d ^ 0x22) as f32;
                    let patch = (0.25 + 0.90 * w_noise) * (0.45 + 0.85 * f_noise);
                    let edge_boost = masks.edge_wear * patch * (0.55 + 1.15 * wear);
                    let flat_chip = (wear - 0.15).max(0.0) * 1.15 * w_noise * (0.45 + 0.85 * f_noise);
                    let score = edge_boost + flat_chip - masks.cavity * 0.25;
                    let threshold = 0.82 - wear * 0.68;
                    let worn_through =
                        smoothstep((threshold - 0.08) as f64, (threshold + 0.08) as f64, score as f64)
                            as f32;
                    alpha *= (1.0 - worn_through).clamp(0.0, 1.0);
                }

                // Grime dusts/darkens painted decals in crevices and near ground
                let mut d_rough = 0.52_f32;
                if mat.grime > 1e-4 {
                    let g_n = world_fbm_3d(world_pos, 6.0, 2, tile_x, seed_u64 ^ 0x33) as f32;
                    let low_h = (masks.asset_height_m * 0.25).clamp(0.10, 0.40);
                    let low_f = (1.0 - smoothstep(0.0, low_h as f64, masks.height_m as f64) as f32)
                        * (0.4 + 0.7 * g_n);
                    let cav_f = smoothstep(0.28, 0.85, masks.cavity as f64) as f32 * (0.5 + 0.6 * g_n);
                    let g_alpha = (low_f.max(cav_f) * (mat.grime as f32) * 0.95).clamp(0.0, 0.80);
                    let dirt = [0.032_f32, 0.025, 0.019];
                    for c in 0..3 {
                        d_lin[c] = d_lin[c] + (dirt[c] - d_lin[c]) * g_alpha;
                    }
                    d_rough = d_rough + (0.90 - d_rough) * g_alpha;
                }

                for c in 0..3 {
                    sample.base_color[c] =
                        (sample.base_color[c] * (1.0 - alpha) + d_lin[c] * alpha).clamp(0.0, 1.0);
                }
                sample.roughness = (sample.roughness * (1.0 - alpha) + d_rough * alpha).clamp(0.04, 1.0);
                sample.metalness *= 1.0 - alpha;
                // Retain 60% of underlying base grain micro-normal through painted decal
                let keep_n = 1.0 - 0.40 * alpha;
                let nx = sample.micro_normal[0] * keep_n;
                let ny = sample.micro_normal[1] * keep_n;
                let nz = sample.micro_normal[2].max(0.05);
                let inv = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
                sample.micro_normal = [nx * inv, ny * inv, nz * inv];
            }
            DecalLayer::Print => {
                // Crisp printed label: ignores wear chipping and stays sharp!
                for c in 0..3 {
                    sample.base_color[c] =
                        (sample.base_color[c] * (1.0 - alpha) + d_lin[c] * alpha).clamp(0.0, 1.0);
                }
                let print_rough = 0.32_f32;
                sample.roughness = (sample.roughness * (1.0 - alpha) + print_rough * alpha).clamp(0.04, 1.0);
                sample.metalness *= 1.0 - alpha;
                let keep_n = 1.0 - 0.85 * alpha;
                let nx = sample.micro_normal[0] * keep_n;
                let ny = sample.micro_normal[1] * keep_n;
                let nz = sample.micro_normal[2].max(0.05);
                let inv = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
                sample.micro_normal = [nx * inv, ny * inv, nz * inv];
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn apply_decals_to_painted_texel(
    decals: &[DecalSpec],
    pos: Vec3,
    surf_normal: Vec3,
    srgb: &mut [f32; 3],
    mat: &MaterialSpec,
    cfg: &PaintedConfig,
    avg_ndotl: f32,
    ao: f32,
    edge_wear: f32,
    cavity: f32,
    height_m: f32,
    asset_height_m: f32,
    tile_x: Option<f64>,
    seed: i64,
) {
    let world_pos = [pos.x, pos.y, pos.z];
    let seed_u64 = (seed as u64) ^ 0xDEC0_A202;
    let lit_t = (avg_ndotl * 0.5 + 0.5).clamp(0.0, 1.0);
    let warm = cfg.warmth as f32;

    for (di, decal) in decals.iter().enumerate() {
        let Some((_d_lin, mut d_srgb, mut alpha)) = sample_decal_at(decal, pos, surf_normal) else {
            continue;
        };

        // Modulate decal with painted directional light & AO so it integrates seamlessly
        let light_mul = (0.76 + 0.34 * lit_t) * (0.72 + 0.28 * ao.clamp(0.0, 1.0));
        let warm_r = 1.0 + warm * 0.06 * (lit_t - 0.45);
        let cool_b = 1.0 - warm * 0.07 * (lit_t - 0.45);
        d_srgb = [
            (d_srgb[0] * light_mul * warm_r).clamp(0.0, 1.0),
            (d_srgb[1] * light_mul).clamp(0.0, 1.0),
            (d_srgb[2] * light_mul * cool_b).clamp(0.0, 1.0),
        ];

        if decal.layer == DecalLayer::Paint {
            let wear = mat.wear.clamp(0.0, 1.0) as f32;
            if wear > 1e-4 {
                let s_d = seed_u64 ^ ((di as u64 + 1).wrapping_mul(0x9e37_79b9));
                let w_noise = world_fbm_3d(world_pos, 11.0, 3, tile_x, s_d ^ 0x11) as f32;
                let f_noise = world_fbm_3d(world_pos, 38.0, 2, tile_x, s_d ^ 0x22) as f32;
                let score = edge_wear * (0.3 + 0.9 * w_noise) * (0.55 + 1.15 * wear)
                    + (wear - 0.15).max(0.0) * 1.10 * w_noise * (0.45 + 0.85 * f_noise)
                    - cavity * 0.25;
                let threshold = 0.82 - wear * 0.68;
                let worn_through =
                    smoothstep((threshold - 0.08) as f64, (threshold + 0.08) as f64, score as f64)
                        as f32;
                alpha *= (1.0 - worn_through).clamp(0.0, 1.0);
            }
            if mat.grime > 1e-4 {
                let g_n = world_fbm_3d(world_pos, 6.0, 2, tile_x, seed_u64 ^ 0x33) as f32;
                let low_h = (asset_height_m * 0.25).clamp(0.10, 0.40);
                let low_f = (1.0 - smoothstep(0.0, low_h as f64, height_m as f64) as f32)
                    * (0.4 + 0.7 * g_n);
                let cav_f = smoothstep(0.28, 0.85, cavity as f64) as f32 * (0.5 + 0.6 * g_n);
                let g_alpha = (low_f.max(cav_f) * (mat.grime as f32) * 0.85).clamp(0.0, 0.72);
                let dirt = [0.22_f32, 0.19, 0.16];
                for c in 0..3 {
                    d_srgb[c] = d_srgb[c] + (dirt[c] - d_srgb[c]) * g_alpha;
                }
            }
        }

        for c in 0..3 {
            srgb[c] = (srgb[c] * (1.0 - alpha) + d_srgb[c] * alpha).clamp(0.0, 1.0);
        }
    }
}

// ---------------------------------------------------------------------------
// SimpleColorAtlas: lightweight baked base-colour atlas for `flat` (decals)
// and `toon` (decals or image materials)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct SimpleColorAtlas {
    pub size: u32,
    pub layout: AtlasLayout,
    pub base_color_rgb: Vec<u8>,
    pub base_color_jpeg: Vec<u8>,
    pub base_color_mips: MipChain,
    /// Per-mesh flag: `true` if this mesh uses the atlas texture (has decals or non-busy image material).
    pub mesh_uses_atlas: Vec<bool>,
}

pub fn scene_has_decals(scene: &SceneMesh) -> bool {
    scene.meshes.iter().any(|pm| !pm.decals.is_empty())
}

pub fn scene_has_image_materials(scene: &SceneMesh) -> bool {
    scene
        .meshes
        .iter()
        .any(|pm| pm.materials.iter().any(|m| m.image_base.is_some()))
}

/// Bake a clean single-atlas sRGB texture for `flat` (when decals exist) or `toon`
/// (when decals or image materials exist).
pub fn bake_simple_color_atlas(
    scene: &SceneMesh,
    for_toon: bool,
    quality: BakeQuality,
    build_seed: i64,
) -> Result<SimpleColorAtlas, String> {
    let (atlas_size, gutter_px) = crate::texels::atlas_dims(scene, quality);
    let layout = build_atlas_layout(scene, atlas_size, gutter_px)?;
    let s = atlas_size as usize;
    let n_px = s * s;

    let mesh_uses_atlas: Vec<bool> = scene
        .meshes
        .iter()
        .map(|pm| {
            if !pm.decals.is_empty() {
                return true;
            }
            if for_toon {
                return pm.materials.iter().any(|m| {
                    m.image_base.as_ref().is_some_and(|img| {
                        get_or_prepare_image_maps(img).is_some_and(|maps| !maps.toon_used_average())
                    })
                });
            }
            false
        })
        .collect();

    let longest_axes: Vec<usize> = scene
        .meshes
        .iter()
        .map(|pm| longest_aabb_axis(pm.bounds))
        .collect();
    let is_round_mesh: Vec<bool> = scene
        .meshes
        .iter()
        .map(|pm| {
            !pm.curved_info.is_empty()
                || pm.triangles.iter().any(|t| {
                    let n = t.normal;
                    n.x.abs() > 0.05 && n.z.abs() > 0.05
                })
        })
        .collect();

    let mut base_color_rgb = vec![128_u8; n_px * 3];
    let mut mask_chart_id = vec![-1_i32; n_px];
    let sf = atlas_size as f64;

    for chart in &layout.charts {
        let mi = chart.rep_mesh_idx;
        if !mesh_uses_atlas[mi] {
            continue;
        }
        let pm = &scene.meshes[mi];
        let cid = chart.chart_id as i32;
        let chart_u_span = (chart.u_max - chart.u_min).max(1e-6);
        let chart_v_span = (chart.v_max - chart.v_min).max(1e-6);

        for &ti in &layout.chart_tris[chart.chart_id] {
            let tri = &pm.triangles[ti];
            let uv = layout.atlas_uvs[mi][ti];
            let p0 = [uv[0][0] * sf, uv[0][1] * sf];
            let p1 = [uv[1][0] * sf, uv[1][1] * sf];
            let p2 = [uv[2][0] * sf, uv[2][1] * sf];
            let area2 = (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p1[1] - p0[1]) * (p2[0] - p0[0]);
            if area2.abs() < 1e-9 {
                continue;
            }
            let inv_area2 = 1.0 / area2;

            let min_x = p0[0].min(p1[0]).min(p2[0]).floor().max(chart.px_x as f64) as usize;
            let max_x = p0[0]
                .max(p1[0])
                .max(p2[0])
                .ceil()
                .min((chart.px_x + chart.px_w) as f64 - 1.0)
                .max(min_x as f64) as usize;
            let min_y = p0[1].min(p1[1]).min(p2[1]).floor().max(chart.px_y as f64) as usize;
            let max_y = p0[1]
                .max(p1[1])
                .max(p2[1])
                .ceil()
                .min((chart.px_y + chart.px_h) as f64 - 1.0)
                .max(min_y as f64) as usize;

            let tri_mat = pm.triangle_material(ti);
            let (tri_mat_uv, _) = if let Some(m) = tri_mat {
                if m.is_wood_aligned() && !is_round_mesh[mi] {
                    wood_project_tri(tri.v, tri.normal, longest_axes[mi])
                } else {
                    (tri.uv, false)
                }
            } else {
                (tri.uv, false)
            };

            let flat_lin = if for_toon {
                part_triangle_toon_base_linear(pm, ti)
            } else if let Some(m) = tri_mat {
                m.preview_color().to_linear_rgb()
            } else {
                pm.colors[tri.color_idx].to_linear_rgb()
            };

            for py in min_y..=max_y.min(s - 1) {
                let cy = py as f64 + 0.5;
                for px in min_x..=max_x.min(s - 1) {
                    let cx = px as f64 + 0.5;
                    let w0 = ((p1[0] - cx) * (p2[1] - cy) - (p1[1] - cy) * (p2[0] - cx)) * inv_area2;
                    let w1 = ((p2[0] - cx) * (p0[1] - cy) - (p2[1] - cy) * (p0[0] - cx)) * inv_area2;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < -0.02 || w1 < -0.02 || w2 < -0.02 {
                        continue;
                    }
                    let cw0 = w0.max(0.0);
                    let cw1 = w1.max(0.0);
                    let cw2 = w2.max(0.0);
                    let bsum = (cw0 + cw1 + cw2).max(1e-9);
                    let b0 = cw0 / bsum;
                    let b1 = cw1 / bsum;
                    let b2 = cw2 / bsum;

                    let pos = Vec3::new(
                        tri.v[0].x * b0 + tri.v[1].x * b1 + tri.v[2].x * b2,
                        tri.v[0].y * b0 + tri.v[1].y * b1 + tri.v[2].y * b2,
                        tri.v[0].z * b0 + tri.v[1].z * b1 + tri.v[2].z * b2,
                    );
                    let n_surf = if pm.is_smooth {
                        Vec3::new(
                            tri.v_normals[0].x * b0 + tri.v_normals[1].x * b1 + tri.v_normals[2].x * b2,
                            tri.v_normals[0].y * b0 + tri.v_normals[1].y * b1 + tri.v_normals[2].y * b2,
                            tri.v_normals[0].z * b0 + tri.v_normals[1].z * b1 + tri.v_normals[2].z * b2,
                        )
                        .normalize()
                    } else {
                        tri.normal
                    };

                    let mut lin = flat_lin;
                    if for_toon {
                        if let Some(m) = tri_mat {
                            if let Some(ref img) = m.image_base {
                                let u_m = tri_mat_uv[0][0] * b0 + tri_mat_uv[1][0] * b1 + tri_mat_uv[2][0] * b2;
                                let v_m = tri_mat_uv[0][1] * b0 + tri_mat_uv[1][1] * b1 + tri_mat_uv[2][1] * b2;
                                let eff_size = (img.size_m * m.scale).max(1e-4);
                                let break_rep = (chart_u_span.max(chart_v_span) / eff_size) >= REPEATS_AUTO_THRESHOLD;
                                lin = img.sample_toon_linear(
                                    u_m,
                                    v_m,
                                    m.scale,
                                    m.seed ^ build_seed,
                                    m.tint.as_ref(),
                                    break_rep,
                                    scene.tile,
                                );
                            }
                        }
                    }

                    // Composite decals cleanly onto this texel
                    for (di, decal) in pm.decals.iter().enumerate() {
                        if let Some((d_lin, _d_srgb, mut a)) = sample_decal_at(decal, pos, n_surf) {
                            if decal.layer == DecalLayer::Paint {
                                if let Some(m) = tri_mat {
                                    let wear = m.wear.clamp(0.0, 1.0) as f32;
                                    if wear > 0.20 {
                                        let wn = world_fbm_3d(
                                            [pos.x, pos.y, pos.z],
                                            12.0,
                                            2,
                                            scene.tile,
                                            (build_seed as u64) ^ ((di as u64 + 1) * 0x517c_c1b7),
                                        ) as f32;
                                        let thr = 0.92 - wear * 0.55;
                                        if wn > thr {
                                            a *= ((1.0 - (wn - thr) / 0.14)).clamp(0.0, 1.0);
                                        }
                                    }
                                }
                            }
                            for c in 0..3 {
                                lin[c] = (lin[c] * (1.0 - a) + d_lin[c] * a).clamp(0.0, 1.0);
                            }
                        }
                    }

                    let idx = py * s + px;
                    mask_chart_id[idx] = cid;
                    base_color_rgb[idx * 3] = (linear_to_srgb(lin[0]) * 255.0).round().clamp(0.0, 255.0) as u8;
                    base_color_rgb[idx * 3 + 1] = (linear_to_srgb(lin[1]) * 255.0).round().clamp(0.0, 255.0) as u8;
                    base_color_rgb[idx * 3 + 2] = (linear_to_srgb(lin[2]) * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

    dilate_gutters_single_rgb(
        &mut base_color_rgb,
        &mask_chart_id,
        s,
        (gutter_px as usize).max(4),
    );
    let base_color_jpeg = encode_rgb8_jpeg(atlas_size, atlas_size, &base_color_rgb, 92)?;
    let base_color_mips = MipChain::from_srgb_rgb8(atlas_size, atlas_size, &base_color_rgb);

    Ok(SimpleColorAtlas {
        size: atlas_size,
        layout,
        base_color_rgb,
        base_color_jpeg,
        base_color_mips,
        mesh_uses_atlas,
    })
}

// ---------------------------------------------------------------------------
// Slice 8c checks: image_seam, image_lit, image_blurry, image_repeats,
// image_missing, decal_off_surface, decal_stretched + report.images
// ---------------------------------------------------------------------------

fn required_ppm_for_quality(quality: BakeQuality) -> f64 {
    match quality {
        BakeQuality::Draft => 128.0,
        BakeQuality::Standard => 256.0,
        BakeQuality::Final => 512.0,
    }
}

/// Evaluate all Slice 8c image and decal checks and populate `check.images`.
pub fn apply_image_and_decal_checks(
    check: &mut CheckOutput,
    scene: &SceneMesh,
    quality: BakeQuality,
) {
    let req_ppm = required_ppm_for_quality(quality);
    let mut used_images: BTreeMap<String, ImageUsedReport> = BTreeMap::new();
    let mut seen_missing: HashSet<String> = HashSet::new();

    for pm in &scene.meshes {
        let (sx, sy, sz) = pm.bounds.size();
        let max_face_span_m = sx.max(sy).max(sz);

        // 1. Check image-based materials on this part
        for mat in &pm.materials {
            let Some(ref img) = mat.image_base else {
                continue;
            };
            let eff_size_m = (img.size_m * mat.scale).max(1e-4);
            let Some(ref data) = img.data else {
                if seen_missing.insert(img.name.clone()) {
                    let msg = img.missing_message.clone().unwrap_or_else(|| {
                        format!(
                            "image {:?} is missing (used on part {:?}); import it with: meshwright image import PATH --name {}",
                            img.name, pm.name, img.name
                        )
                    });
                    let mut issue = ReportIssue::new("image_missing", msg);
                    issue.part = Some(pm.name.clone());
                    check.errors.push(issue);
                    check.ok = false;
                }
                continue;
            };

            used_images
                .entry(format!("{}:{}", data.name, data.sha256))
                .or_insert_with(|| data.to_used_report(eff_size_m));

            // image_seam: visible seams when tiled and NOT repaired (`tile="plain"`)
            if img.tile == ImageTileMode::Plain && data.analysis.seam_strength >= SEAM_WARN_THRESHOLD {
                let mut issue = ReportIssue::new(
                    "image_seam",
                    format!(
                        "image {:?} on part {:?} has a visible tile seam (strength {:.2}) with tile='plain'; use tile='auto' or tile='blend' to repair borders, or re-generate a seamless texture.",
                        img.name, pm.name, data.analysis.seam_strength
                    ),
                );
                issue.part = Some(pm.name.clone());
                check.warnings.push(issue);
            }

            // image_lit: baked light or shadow left in the image
            let residual_lit = if img.delight {
                data.analysis.baked_light_after
            } else {
                data.analysis.baked_light
            };
            if residual_lit >= LIT_WARN_THRESHOLD {
                let advice = if img.delight {
                    format!(
                        "image {:?} on part {:?} still has baked lighting/shadows after de-lighting (score {:.2}, removed {:.2}); re-generate the picture with flat, even lighting and no shadows or highlights.",
                        img.name, pm.name, residual_lit, data.analysis.delight_removed
                    )
                } else {
                    format!(
                        "image {:?} on part {:?} has strong baked lighting (score {:.2}) with delight=False; enable delight=True or re-generate with flat, even lighting.",
                        img.name, pm.name, residual_lit
                    )
                };
                let mut issue = ReportIssue::new("image_lit", advice);
                issue.part = Some(pm.name.clone());
                check.warnings.push(issue);
            }

            // image_blurry: source texels per metre below quality requirement
            let src_ppm = (data.width.min(data.height) as f64) / eff_size_m;
            if src_ppm < req_ppm {
                let mut issue = ReportIssue::new(
                    "image_blurry",
                    format!(
                        "image {:?} on part {:?} provides {:.0} px/m (needs >= {:.0} px/m for quality='{}'); use a higher-resolution picture or reduce size=.",
                        img.name,
                        pm.name,
                        src_ppm,
                        req_ppm,
                        quality.as_str()
                    ),
                );
                issue.part = Some(pm.name.clone());
                issue.texel_density_ppm = Some(round4(src_ppm));
                check.warnings.push(issue);
            }

            // image_repeats: repeating many times across one face with tile='plain'
            let repeats = max_face_span_m / eff_size_m;
            if img.tile == ImageTileMode::Plain && repeats >= REPEATS_WARN_THRESHOLD {
                let mut issue = ReportIssue::new(
                    "image_repeats",
                    format!(
                        "image {:?} repeats {:.1}x across part {:?} with tile='plain', creating visible tiling; use tile='auto' or tile='blend' to break repetition, or increase size=.",
                        img.name, repeats, pm.name
                    ),
                );
                issue.part = Some(pm.name.clone());
                check.warnings.push(issue);
            }
        }

        // 2. Check decals on this part
        for decal in &pm.decals {
            let Some(ref data) = decal.image.data else {
                if seen_missing.insert(decal.image.name.clone()) {
                    let msg = decal.image.missing_message.clone().unwrap_or_else(|| {
                        format!(
                            "decal image {:?} is missing (used on part {:?}); import it with: meshwright image import PATH --name {}",
                            decal.image.name, pm.name, decal.image.name
                        )
                    });
                    let mut issue = ReportIssue::new("image_missing", msg);
                    issue.part = Some(pm.name.clone());
                    check.errors.push(issue);
                    check.ok = false;
                }
                continue;
            };

            used_images
                .entry(format!("{}:{}", data.name, data.sha256))
                .or_insert_with(|| data.to_used_report(decal.size[0]));

            // image_blurry on decal
            let decal_ppm_u = (data.width as f64) / decal.size[0].max(1e-4);
            let decal_ppm_v = (data.height as f64) / decal.size[1].max(1e-4);
            let decal_ppm = decal_ppm_u.min(decal_ppm_v);
            if decal_ppm < req_ppm {
                let mut issue = ReportIssue::new(
                    "image_blurry",
                    format!(
                        "decal image {:?} on part {:?} provides {:.0} px/m (needs >= {:.0} px/m for quality='{}'); use a higher-resolution picture or smaller decal size=.",
                        decal.image.name,
                        pm.name,
                        decal_ppm,
                        req_ppm,
                        quality.as_str()
                    ),
                );
                issue.part = Some(pm.name.clone());
                issue.texel_density_ppm = Some(round4(decal_ppm));
                check.warnings.push(issue);
            }

            // Sample triangle vertices + centroids + edge midpoints to measure decal hit coverage & grazing angle
            let (covered_area, weighted_facing, hit_samples) =
                evaluate_decal_surface_coverage(pm, decal);
            let expected_area = decal.size[0] * decal.size[1];

            if hit_samples == 0 || covered_area < expected_area * 0.05 {
                let mut issue = ReportIssue::new(
                    "decal_off_surface",
                    format!(
                        "decal {:?} (on={:?}, at=({:.3}, {:.3})) on part {:?} lands off the surface (covered {:.1}% of decal area); adjust at=, size=, or on= so it sits on the part.",
                        decal.image.name,
                        decal.placement.as_str(),
                        decal.at[0],
                        decal.at[1],
                        pm.name,
                        (covered_area / expected_area.max(1e-9) * 100.0).min(100.0)
                    ),
                );
                issue.part = Some(pm.name.clone());
                check.warnings.push(issue);
            } else if matches!(decal.placement, DecalPlacement::Direction(_)) {
                let mean_facing = weighted_facing / covered_area.max(1e-9);
                if mean_facing < 0.55 {
                    let angle_deg = mean_facing.clamp(-1.0, 1.0).acos().to_degrees();
                    let mut issue = ReportIssue::new(
                        "decal_stretched",
                        format!(
                            "decal {:?} (on={:?}) on part {:?} hits the surface at a grazing angle ({:.0} deg off-axis), stretching the picture; choose an on= direction facing the surface more directly, or use on='around' for cylindrical parts.",
                            decal.image.name,
                            decal.placement.as_str(),
                            pm.name,
                            angle_deg
                        ),
                    );
                    issue.part = Some(pm.name.clone());
                    check.warnings.push(issue);
                }
            }
        }
    }

    if !used_images.is_empty() {
        check.images = used_images.into_values().collect();
    }
}

/// Integrate decal footprint coverage and area-weighted facing dot over `pm`'s triangles
/// using a deterministic 4x4 barycentric subdivision per triangle.
fn evaluate_decal_surface_coverage(pm: &PartMesh, decal: &DecalSpec) -> (f64, f64, usize) {
    let mut covered_area = 0.0_f64;
    let mut weighted_facing = 0.0_f64;
    let mut hit_samples = 0_usize;

    // 10 deterministic barycentric sample points per triangle (uniform area weighting via 4-step grid)
    const SUB: usize = 5;
    for tri in &pm.triangles {
        let e1 = tri.v[1].sub(tri.v[0]);
        let e2 = tri.v[2].sub(tri.v[0]);
        let tri_area = 0.5 * e1.cross(e2).length();
        if tri_area <= 1e-12 {
            continue;
        }
        // Quick directional normal reject for planar decals
        if let DecalPlacement::Direction(_) = decal.placement {
            if !pm.is_smooth && tri.normal.dot(decal.normal) <= 0.15 {
                continue;
            }
        }
        let mut tri_hits = 0_usize;
        let mut tri_total = 0_usize;
        let mut tri_facing_sum = 0.0_f64;
        for i in 0..SUB {
            for j in 0..(SUB - i) {
                let u = (i as f64 + 1.0 / 3.0) / (SUB as f64);
                let v = (j as f64 + 1.0 / 3.0) / (SUB as f64);
                let w = (1.0 - u - v).max(0.0);
                let pos = tri.v[0].scale(w).add(tri.v[1].scale(u)).add(tri.v[2].scale(v));
                let n = if pm.is_smooth {
                    tri.v_normals[0]
                        .scale(w)
                        .add(tri.v_normals[1].scale(u))
                        .add(tri.v_normals[2].scale(v))
                        .normalize()
                } else {
                    tri.normal
                };
                tri_total += 1;
                if let Some((_du, _dv, facing)) = project_point_to_decal_uv(decal, pos, n) {
                    tri_hits += 1;
                    tri_facing_sum += facing;
                }
            }
        }
        if tri_hits > 0 {
            let frac = (tri_hits as f64) / (tri_total as f64);
            let hit_area = tri_area * frac;
            covered_area += hit_area;
            weighted_facing += hit_area * (tri_facing_sum / (tri_hits as f64));
            hit_samples += tri_hits;
        }
    }

    (covered_area, weighted_facing, hit_samples)
}
