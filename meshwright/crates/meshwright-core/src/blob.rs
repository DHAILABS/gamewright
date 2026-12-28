//! Blended implicit shapes (`mw.blob(...)` and SDF primitives).
//!
//! Provides exact/tight signed distance fields (sphere, ellipsoid, capsule / tapered path
//! capsule, rounded box, torus, cone), smooth and sharp CSG (union, subtraction, intersection),
//! 3D field displacement (reusing Slice 12's `smooth`, `ridged`, `cellular`, `layered` kinds),
//! deterministic Dual Contouring with QEF sharp-feature placement, automatic QEM reduction with
//! `bake_from(high)`, and per-shape SDF bone skinning (`BlobSkinField`).

use std::collections::HashMap;
use std::f64::consts::PI;

#[path = "blob_hollow.rs"]
mod blob_hollow;

use crate::curves::{CurvePath, DetailLevel};
use crate::material::MaterialSpec;
use crate::math::{value_noise_3d, Aabb, Anchor, Color, Direction, Mat3, RigidTransform, Vec3};
use crate::outline::OutlineOverride;
use crate::reduce::simplify_triangles_qem;
use crate::rig::SkinBinding;
use crate::rock::{cellular_noise_3d, layered_noise_3d, ridged_noise_3d, DisplaceKind};
use crate::scene::{
    derive_seed, validate_finite, validate_name, validate_non_negative_finite,
    validate_positive_finite, ChipRole, Part, PartGameMeta, PartKind, Primitive, Triangle,
};
use crate::smooth::compute_smooth_normals;
use crate::toon::DetailTag;
use crate::uv::box_project_tri;

/// Maximum grid cells per axis to prevent accidental runaway memory use.
const MAX_GRID_DIM: usize = 220;
/// Maximum total grid vertices (~1.6M) for safety.
const MAX_GRID_VERTS: usize = 1_800_000;

#[inline]
fn mul_transpose(m: Mat3, v: Vec3) -> Vec3 {
    Vec3::new(
        m.m[0][0] * v.x + m.m[1][0] * v.y + m.m[2][0] * v.z,
        m.m[0][1] * v.x + m.m[1][1] * v.y + m.m[2][1] * v.z,
        m.m[0][2] * v.x + m.m[1][2] * v.y + m.m[2][2] * v.z,
    )
}

#[inline]
fn inv_rigid_point(xform: RigidTransform, p: Vec3) -> Vec3 {
    mul_transpose(xform.rot, p.sub(xform.translation))
}

/// Polynomial C¹ smooth minimum (`k <= 0` reduces to exact `min(a, b)`).
#[inline]
pub fn smin(a: f64, b: f64, k: f64) -> f64 {
    if k <= 1e-9 {
        return a.min(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

/// Polynomial C¹ smooth maximum (`k <= 0` reduces to exact `max(a, b)`).
#[inline]
pub fn smax(a: f64, b: f64, k: f64) -> f64 {
    if k <= 1e-9 {
        return a.max(b);
    }
    -smin(-a, -b, k)
}

/// A deterministic 3D displacement noise layer evaluated on an SDF field.
#[derive(Debug, Clone, PartialEq)]
pub struct BlobNoiseLayer {
    pub amount: f64,
    pub scale: f64,
    pub kind: DisplaceKind,
    pub seed: Option<i64>,
    pub along: Option<Direction>,
}

impl BlobNoiseLayer {
    pub fn new(
        amount: f64,
        scale: f64,
        kind: DisplaceKind,
        seed: Option<i64>,
        along: Option<Direction>,
    ) -> Result<Self, String> {
        validate_finite("amount", amount)?;
        validate_positive_finite("scale", scale)?;
        Ok(Self {
            amount,
            scale,
            kind,
            seed,
            along,
        })
    }

    #[inline]
    pub fn eval(&self, p: Vec3, fallback_seed: i64) -> f64 {
        if self.amount.abs() <= 1e-12 {
            return 0.0;
        }
        let s = self.seed.unwrap_or(fallback_seed);
        let n = match self.kind {
            DisplaceKind::Smooth => value_noise_3d(p, self.scale, s),
            DisplaceKind::Ridged => ridged_noise_3d(p, self.scale, s),
            DisplaceKind::Cellular => cellular_noise_3d(p, self.scale, s),
            DisplaceKind::Layered => {
                let dir = self.along.unwrap_or(Direction::Up).unit_vec();
                layered_noise_3d(p, self.scale, s, dir)
            }
        };
        self.amount * n
    }
}

/// Geometric SDF primitive underlying a `BlobShape`.
#[derive(Debug, Clone, PartialEq)]
pub enum BlobShapeKind {
    Sphere {
        radius: f64,
    },
    Ellipsoid {
        rx: f64,
        ry: f64,
        rz: f64,
    },
    /// Piecewise round-cone capsule (2 points for a segment, or >=2 points along a `CurvePath`).
    Capsule {
        points: Vec<Vec3>,
        radii: Vec<f64>,
        local_bounds: Aabb,
    },
    RoundedBox {
        half_extents: Vec3,
        radius: f64,
    },
    Torus {
        major_radius: f64,
        minor_radius: f64,
        axis: Vec3,
    },
    Cone {
        bottom_radius: f64,
        top_radius: f64,
        height: f64,
        round: f64,
    },
}

/// An immutable SDF primitive usable inside `mw.blob(...)`.
#[derive(Debug, Clone, PartialEq)]
pub struct BlobShape {
    pub kind: BlobShapeKind,
    pub transform: RigidTransform,
    pub scale: f64,
    pub blend: Option<f64>,
    pub bone: Option<String>,
    pub noise: Vec<BlobNoiseLayer>,
}

impl BlobShape {
    pub fn sphere(radius: f64, blend: Option<f64>, bone: Option<String>) -> Result<Self, String> {
        validate_positive_finite("radius", radius)?;
        validate_optional_blend(blend)?;
        if let Some(ref b) = bone {
            validate_name("bone", b)?;
        }
        Ok(Self {
            kind: BlobShapeKind::Sphere { radius },
            transform: RigidTransform::IDENTITY,
            scale: 1.0,
            blend,
            bone,
            noise: Vec::new(),
        })
    }

    pub fn ellipsoid(
        rx: f64,
        ry: f64,
        rz: f64,
        blend: Option<f64>,
        bone: Option<String>,
    ) -> Result<Self, String> {
        validate_positive_finite("rx", rx)?;
        validate_positive_finite("ry", ry)?;
        validate_positive_finite("rz", rz)?;
        validate_optional_blend(blend)?;
        if let Some(ref b) = bone {
            validate_name("bone", b)?;
        }
        Ok(Self {
            kind: BlobShapeKind::Ellipsoid { rx, ry, rz },
            transform: RigidTransform::IDENTITY,
            scale: 1.0,
            blend,
            bone,
            noise: Vec::new(),
        })
    }

    pub fn capsule_segment(
        start: Vec3,
        end: Vec3,
        radius: f64,
        end_radius: Option<f64>,
        blend: Option<f64>,
        bone: Option<String>,
    ) -> Result<Self, String> {
        validate_vec3("start", start)?;
        validate_vec3("end", end)?;
        validate_positive_finite("radius", radius)?;
        let r2 = match end_radius {
            Some(v) => {
                validate_positive_finite("end_radius", v)?;
                v
            }
            None => radius,
        };
        validate_optional_blend(blend)?;
        if let Some(ref b) = bone {
            validate_name("bone", b)?;
        }
        let points = vec![start, end];
        let radii = vec![radius, r2];
        let local_bounds = capsule_local_aabb(&points, &radii);
        Ok(Self {
            kind: BlobShapeKind::Capsule {
                points,
                radii,
                local_bounds,
            },
            transform: RigidTransform::IDENTITY,
            scale: 1.0,
            blend,
            bone,
            noise: Vec::new(),
        })
    }

    pub fn capsule_path(
        path: &CurvePath,
        radius: f64,
        end_radius: Option<f64>,
        blend: Option<f64>,
        bone: Option<String>,
    ) -> Result<Self, String> {
        validate_positive_finite("radius", radius)?;
        let r2 = match end_radius {
            Some(v) => {
                validate_positive_finite("end_radius", v)?;
                v
            }
            None => radius,
        };
        validate_optional_blend(blend)?;
        if let Some(ref b) = bone {
            validate_name("bone", b)?;
        }
        let sampled = path.sample(DetailLevel::Medium);
        if sampled.len() < 2 {
            return Err("capsule: path must have at least 2 points".to_string());
        }
        let mut cum = vec![0.0_f64; sampled.len()];
        for i in 1..sampled.len() {
            cum[i] = cum[i - 1] + sampled[i].sub(sampled[i - 1]).length();
        }
        let total = cum.last().copied().unwrap_or(0.0).max(1e-9);
        let radii: Vec<f64> = cum
            .iter()
            .map(|&s| {
                let t = (s / total).clamp(0.0, 1.0);
                radius + (r2 - radius) * t
            })
            .collect();
        let local_bounds = capsule_local_aabb(&sampled, &radii);
        Ok(Self {
            kind: BlobShapeKind::Capsule {
                points: sampled,
                radii,
                local_bounds,
            },
            transform: RigidTransform::IDENTITY,
            scale: 1.0,
            blend,
            bone,
            noise: Vec::new(),
        })
    }

    pub fn rounded_box(
        width: f64,
        height: f64,
        depth: f64,
        radius: f64,
        blend: Option<f64>,
        bone: Option<String>,
    ) -> Result<Self, String> {
        validate_positive_finite("width", width)?;
        validate_positive_finite("height", height)?;
        validate_positive_finite("depth", depth)?;
        validate_non_negative_finite("radius", radius)?;
        let min_half = 0.5 * width.min(height).min(depth);
        if radius > min_half + 1e-9 {
            return Err(format!(
                "radius: invalid value {radius}; must be <= half the smallest box dimension ({min_half:.6})"
            ));
        }
        validate_optional_blend(blend)?;
        if let Some(ref b) = bone {
            validate_name("bone", b)?;
        }
        Ok(Self {
            kind: BlobShapeKind::RoundedBox {
                half_extents: Vec3::new(width * 0.5, height * 0.5, depth * 0.5),
                radius: radius.min(min_half),
            },
            transform: RigidTransform::IDENTITY,
            scale: 1.0,
            blend,
            bone,
            noise: Vec::new(),
        })
    }

    pub fn torus(
        major_radius: f64,
        minor_radius: f64,
        about: Direction,
        blend: Option<f64>,
        bone: Option<String>,
    ) -> Result<Self, String> {
        validate_positive_finite("major_radius", major_radius)?;
        validate_positive_finite("minor_radius", minor_radius)?;
        validate_optional_blend(blend)?;
        if let Some(ref b) = bone {
            validate_name("bone", b)?;
        }
        Ok(Self {
            kind: BlobShapeKind::Torus {
                major_radius,
                minor_radius,
                axis: about.unit_vec(),
            },
            transform: RigidTransform::IDENTITY,
            scale: 1.0,
            blend,
            bone,
            noise: Vec::new(),
        })
    }

    pub fn cone(
        radius: f64,
        height: f64,
        top_radius: f64,
        round: f64,
        blend: Option<f64>,
        bone: Option<String>,
    ) -> Result<Self, String> {
        validate_positive_finite("radius", radius)?;
        validate_positive_finite("height", height)?;
        validate_non_negative_finite("top_radius", top_radius)?;
        validate_non_negative_finite("round", round)?;
        let max_round = (height * 0.49).min(radius * 0.95);
        if round > max_round + 1e-9 {
            return Err(format!(
                "round: invalid value {round}; must be <= {max_round:.6}"
            ));
        }
        validate_optional_blend(blend)?;
        if let Some(ref b) = bone {
            validate_name("bone", b)?;
        }
        Ok(Self {
            kind: BlobShapeKind::Cone {
                bottom_radius: radius,
                top_radius,
                height,
                round: round.min(max_round),
            },
            transform: RigidTransform::IDENTITY,
            scale: 1.0,
            blend,
            bone,
            noise: Vec::new(),
        })
    }

    pub fn local_bounds(&self) -> Aabb {
        let base = match &self.kind {
            BlobShapeKind::Sphere { radius } => Aabb {
                min: Vec3::new(-*radius, -*radius, -*radius),
                max: Vec3::new(*radius, *radius, *radius),
            },
            BlobShapeKind::Ellipsoid { rx, ry, rz } => Aabb {
                min: Vec3::new(-*rx, -*ry, -*rz),
                max: Vec3::new(*rx, *ry, *rz),
            },
            BlobShapeKind::Capsule { local_bounds, .. } => *local_bounds,
            BlobShapeKind::RoundedBox { half_extents, .. } => Aabb {
                min: half_extents.scale(-1.0),
                max: *half_extents,
            },
            BlobShapeKind::Torus {
                major_radius,
                minor_radius,
                axis,
            } => {
                let r_plane = major_radius + minor_radius;
                let ax = axis.x.abs();
                let ay = axis.y.abs();
                let az = axis.z.abs();
                let hx = (1.0 - ax * ax).max(0.0).sqrt() * r_plane + ax * minor_radius;
                let hy = (1.0 - ay * ay).max(0.0).sqrt() * r_plane + ay * minor_radius;
                let hz = (1.0 - az * az).max(0.0).sqrt() * r_plane + az * minor_radius;
                Aabb {
                    min: Vec3::new(-hx, -hy, -hz),
                    max: Vec3::new(hx, hy, hz),
                }
            }
            BlobShapeKind::Cone {
                bottom_radius,
                top_radius,
                height,
                ..
            } => {
                let r = bottom_radius.max(*top_radius);
                let hh = height * 0.5;
                Aabb {
                    min: Vec3::new(-r, -hh, -r),
                    max: Vec3::new(r, hh, r),
                }
            }
        };
        let pad: f64 = self.noise.iter().map(|n| n.amount.abs()).sum();
        Aabb {
            min: base.min.scale(self.scale).sub(Vec3::new(pad, pad, pad)),
            max: base.max.scale(self.scale).add(Vec3::new(pad, pad, pad)),
        }
    }

    pub fn bounds(&self) -> Aabb {
        let lb = self.local_bounds();
        let corners = [
            Vec3::new(lb.min.x, lb.min.y, lb.min.z),
            Vec3::new(lb.max.x, lb.min.y, lb.min.z),
            Vec3::new(lb.min.x, lb.max.y, lb.min.z),
            Vec3::new(lb.max.x, lb.max.y, lb.min.z),
            Vec3::new(lb.min.x, lb.min.y, lb.max.z),
            Vec3::new(lb.max.x, lb.min.y, lb.max.z),
            Vec3::new(lb.min.x, lb.max.y, lb.max.z),
            Vec3::new(lb.max.x, lb.max.y, lb.max.z),
        ];
        let world_pts: Vec<Vec3> = corners
            .iter()
            .map(|&c| self.transform.transform_point(c))
            .collect();
        Aabb::from_points(&world_pts)
    }

    pub fn at(&self, anchor: Anchor) -> Vec3 {
        self.bounds().at(anchor)
    }

    pub fn translate(&self, delta: Vec3) -> Self {
        let mut next = self.clone();
        next.transform = next.transform.translate(delta);
        next
    }

    pub fn move_by(
        &self,
        up: f64,
        down: f64,
        left: f64,
        right: f64,
        front: f64,
        back: f64,
    ) -> Self {
        self.translate(Vec3::new(left - right, up - down, front - back))
    }

    pub fn place(&self, anchor: Anchor, at: Vec3) -> Self {
        let cur = self.bounds().at(anchor);
        self.translate(at.sub(cur))
    }

    pub fn rotate_around(&self, axis: Vec3, degrees: f64, pivot: Vec3) -> Self {
        let mut next = self.clone();
        next.transform = next.transform.rotate_around(axis, degrees, pivot);
        next
    }

    pub fn turn(&self, degrees: f64, about: Direction, around: Option<Vec3>) -> Self {
        let pivot = around.unwrap_or_else(|| self.bounds().center());
        self.rotate_around(about.unit_vec(), degrees, pivot)
    }

    pub fn apply_world_transform(&self, world: RigidTransform) -> Self {
        let mut next = self.clone();
        next.transform = RigidTransform {
            rot: world.rot.mul_mat(self.transform.rot),
            translation: world.transform_point(self.transform.translation),
        };
        next
    }

    pub fn apply_rigid(&self, mat: Mat3, pivot: Vec3, translate: Vec3) -> Self {
        let mut next = self.clone();
        next.transform = RigidTransform {
            rot: mat.mul_mat(self.transform.rot),
            translation: mat
                .mul_vec(self.transform.translation.sub(pivot))
                .add(pivot)
                .add(translate),
        };
        next
    }

    pub fn reflect(&self, across: Direction, at: Vec3) -> Self {
        let mut next = self.clone();
        next.transform = next.transform.reflect(across.unit_vec(), at);
        next
    }

    pub fn with_scale(&self, factor: f64) -> Result<Self, String> {
        validate_positive_finite("scale", factor)?;
        let mut next = self.clone();
        next.scale *= factor;
        Ok(next)
    }

    pub fn with_blend(&self, radius: f64) -> Result<Self, String> {
        validate_non_negative_finite("blend", radius)?;
        let mut next = self.clone();
        next.blend = Some(radius);
        Ok(next)
    }

    pub fn on_bone(&self, bone_name: String) -> Result<Self, String> {
        validate_name("bone", &bone_name)?;
        let mut next = self.clone();
        next.bone = Some(bone_name);
        Ok(next)
    }

    pub fn with_noise(&self, layer: BlobNoiseLayer) -> Self {
        let mut next = self.clone();
        next.noise.push(layer);
        next
    }

    /// Evaluate the signed distance at world-space point `p` (`< 0` inside, `> 0` outside).
    #[inline]
    pub fn eval(&self, p: Vec3, fallback_seed: i64) -> f64 {
        let inv_s = 1.0 / self.scale;
        let lp = inv_rigid_point(self.transform, p).scale(inv_s);
        let base_d = eval_kind_sdf(&self.kind, lp) * self.scale;
        if self.noise.is_empty() {
            return base_d;
        }
        let mut disp = 0.0_f64;
        for (idx, layer) in self.noise.iter().enumerate() {
            let lseed = fallback_seed.wrapping_add((idx as i64).wrapping_mul(104_729));
            disp += layer.eval(p, lseed);
        }
        base_d - disp
    }
}

fn validate_optional_blend(blend: Option<f64>) -> Result<(), String> {
    if let Some(b) = blend {
        validate_non_negative_finite("blend", b)?;
    }
    Ok(())
}

fn validate_vec3(name: &str, v: Vec3) -> Result<(), String> {
    if !v.x.is_finite() || !v.y.is_finite() || !v.z.is_finite() {
        return Err(format!("{name}: point coordinates must be finite"));
    }
    Ok(())
}

fn capsule_local_aabb(points: &[Vec3], radii: &[f64]) -> Aabb {
    let mut mn = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut mx = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for (&p, &r) in points.iter().zip(radii.iter()) {
        mn.x = mn.x.min(p.x - r);
        mn.y = mn.y.min(p.y - r);
        mn.z = mn.z.min(p.z - r);
        mx.x = mx.x.max(p.x + r);
        mx.y = mx.y.max(p.y + r);
        mx.z = mx.z.max(p.z + r);
    }
    Aabb { min: mn, max: mx }
}

/// Exact Euclidean SDF of a tapered capsule (convex hull of spheres `(a, r1)` and `(b, r2)`).
#[inline]
fn sd_round_cone(p: Vec3, a: Vec3, b: Vec3, r1: f64, r2: f64) -> f64 {
    let ba = b.sub(a);
    let l2 = ba.dot(ba);
    if l2 <= 1e-18 {
        return p.sub(a).length() - r1.max(r2);
    }
    if (r1 - r2).abs() <= 1e-12 {
        let pa = p.sub(a);
        let h = (pa.dot(ba) / l2).clamp(0.0, 1.0);
        return pa.sub(ba.scale(h)).length() - r1;
    }
    let rr = r1 - r2;
    let a2 = l2 - rr * rr;
    if a2 <= 1e-12 {
        // One sphere completely encloses the other.
        let (c, r) = if r1 >= r2 { (a, r1) } else { (b, r2) };
        return p.sub(c).length() - r;
    }
    let il2 = 1.0 / l2;
    let pa = p.sub(a);
    let y = pa.dot(ba);
    let z = y - l2;
    let x2 = pa.scale(l2).sub(ba.scale(y)).length_sq();
    let y2 = y * y * l2;
    let z2 = z * z * l2;

    let k = rr.signum() * rr * rr * x2;
    if z.signum() * a2 * z2 > k {
        (x2 + z2).sqrt() * il2 - r2
    } else if y.signum() * a2 * y2 < k {
        (x2 + y2).sqrt() * il2 - r1
    } else {
        ((x2 * a2 * il2).sqrt() + y * rr) * il2 - r1
    }
}

/// Exact Euclidean SDF of a capped frustum / cone centred at origin (`y in [-h/2, +h/2]`).
#[inline]
fn sd_capped_cone(p: Vec3, r1: f64, r2: f64, height: f64, round: f64) -> f64 {
    let h = (height * 0.5 - round).max(1e-6);
    let ra = (r1 - round).max(0.0);
    let rb = (r2 - round).max(0.0);

    let qx = p.x.hypot(p.z);
    let qy = p.y;

    let k1x = rb;
    let k1y = h;
    let k2x = rb - ra;
    let k2y = 2.0 * h;

    let cap_r = if qy < 0.0 { ra } else { rb };
    let cax = (qx - qx.min(cap_r)).max(0.0);
    let cay = qy.abs() - h;

    let k2_len2 = k2x * k2x + k2y * k2y;
    let t = (((k1x - qx) * k2x + (k1y - qy) * k2y) / k2_len2.max(1e-18)).clamp(0.0, 1.0);
    let cbx = qx - k1x + k2x * t;
    let cby = qy - k1y + k2y * t;

    let s = if cbx < 0.0 && cay < 0.0 { -1.0 } else { 1.0 };
    let d2 = (cax * cax + cay * cay).min(cbx * cbx + cby * cby);
    s * d2.sqrt() - round
}

#[inline]
fn eval_kind_sdf(kind: &BlobShapeKind, p: Vec3) -> f64 {
    match kind {
        BlobShapeKind::Sphere { radius } => p.length() - *radius,
        BlobShapeKind::Ellipsoid { rx, ry, rz } => {
            let k0 = Vec3::new(p.x / rx, p.y / ry, p.z / rz).length();
            if k0 < 1e-12 {
                return -rx.min(*ry).min(*rz);
            }
            let k1 = Vec3::new(p.x / (rx * rx), p.y / (ry * ry), p.z / (rz * rz)).length();
            k0 * (k0 - 1.0) / k1.max(1e-12)
        }
        BlobShapeKind::Capsule { points, radii, .. } => {
            let mut best = f64::INFINITY;
            for i in 0..(points.len() - 1) {
                let d = sd_round_cone(p, points[i], points[i + 1], radii[i], radii[i + 1]);
                if d < best {
                    best = d;
                }
            }
            best
        }
        BlobShapeKind::RoundedBox {
            half_extents,
            radius,
        } => {
            let b = Vec3::new(
                (half_extents.x - radius).max(0.0),
                (half_extents.y - radius).max(0.0),
                (half_extents.z - radius).max(0.0),
            );
            let q = Vec3::new(p.x.abs() - b.x, p.y.abs() - b.y, p.z.abs() - b.z);
            let outside = Vec3::new(q.x.max(0.0), q.y.max(0.0), q.z.max(0.0)).length();
            let inside = q.x.max(q.y).max(q.z).min(0.0);
            outside + inside - *radius
        }
        BlobShapeKind::Torus {
            major_radius,
            minor_radius,
            axis,
        } => {
            let h = p.dot(*axis);
            let radial = p.sub(axis.scale(h)).length();
            (radial - *major_radius).hypot(h) - *minor_radius
        }
        BlobShapeKind::Cone {
            bottom_radius,
            top_radius,
            height,
            round,
        } => sd_capped_cone(p, *bottom_radius, *top_radius, *height, *round),
    }
}

/// Spatial bone-influence field preserved on a skinned `mw.blob(...)` part across transforms,
/// QEM reduction, subdivision, and remeshing.
#[derive(Debug, Clone, PartialEq)]
pub struct BlobSkinField {
    pub bones: Vec<String>,
    /// Each entry is `(bone_list_index, shape_in_world_space, blend_radius)`.
    pub contributors: Vec<(usize, BlobShape, f64)>,
    pub default_blend: f64,
    pub seed: i64,
}

impl BlobSkinField {
    pub fn translate(&self, delta: Vec3) -> Self {
        Self {
            bones: self.bones.clone(),
            contributors: self
                .contributors
                .iter()
                .map(|(bi, s, k)| (*bi, s.translate(delta), *k))
                .collect(),
            default_blend: self.default_blend,
            seed: self.seed,
        }
    }

    pub fn rotate_around(&self, axis: Vec3, degrees: f64, pivot: Vec3) -> Self {
        Self {
            bones: self.bones.clone(),
            contributors: self
                .contributors
                .iter()
                .map(|(bi, s, k)| (*bi, s.rotate_around(axis, degrees, pivot), *k))
                .collect(),
            default_blend: self.default_blend,
            seed: self.seed,
        }
    }

    pub fn apply_world_transform(&self, world: RigidTransform) -> Self {
        Self {
            bones: self.bones.clone(),
            contributors: self
                .contributors
                .iter()
                .map(|(bi, s, k)| (*bi, s.apply_world_transform(world), *k))
                .collect(),
            default_blend: self.default_blend,
            seed: self.seed,
        }
    }

    pub fn apply_rigid(&self, mat: Mat3, pivot: Vec3, translate: Vec3) -> Self {
        Self {
            bones: self.bones.clone(),
            contributors: self
                .contributors
                .iter()
                .map(|(bi, s, k)| (*bi, s.apply_rigid(mat, pivot, translate), *k))
                .collect(),
            default_blend: self.default_blend,
            seed: self.seed,
        }
    }

    pub fn reflect(&self, across: Direction, at: Vec3) -> Self {
        Self {
            bones: self.bones.clone(),
            contributors: self
                .contributors
                .iter()
                .map(|(bi, s, k)| (*bi, s.reflect(across, at), *k))
                .collect(),
            default_blend: self.default_blend,
            seed: self.seed,
        }
    }

    /// Evaluate up to 4 normalized `(local_bone_idx, weight)` pairs at world-space vertex `p`.
    pub fn weights_at(&self, p: Vec3) -> Vec<(usize, f64)> {
        if self.contributors.is_empty() {
            return Vec::new();
        }
        let mut per_bone_d = vec![f64::INFINITY; self.bones.len()];
        let mut per_bone_k = vec![self.default_blend; self.bones.len()];
        for (bi, shape, k) in &self.contributors {
            let d = shape.eval(p, self.seed);
            if d < per_bone_d[*bi] {
                per_bone_d[*bi] = d;
                per_bone_k[*bi] = *k;
            }
        }
        let d_min = per_bone_d.iter().copied().fold(f64::INFINITY, f64::min);
        let mut raw: Vec<(usize, f64)> = Vec::with_capacity(self.bones.len());
        for bi in 0..self.bones.len() {
            let delta = (per_bone_d[bi] - d_min).max(0.0);
            let k = per_bone_k[bi];
            let w = if k <= 1e-6 {
                if delta <= 1e-5 {
                    1.0
                } else {
                    0.0
                }
            } else {
                // Smooth quadratic ramp inside blend band + gentle tail for smooth transitions
                let u = (1.0 - delta / (k * 1.35)).clamp(0.0, 1.0);
                let q = u * u * (3.0 - 2.0 * u);
                if q > 1e-6 {
                    q
                } else {
                    (-delta / (k * 0.45)).exp() * 0.05
                }
            };
            if w > 1e-5 {
                raw.push((bi, w));
            }
        }
        if raw.is_empty() {
            let best_bi = per_bone_d
                .iter()
                .enumerate()
                .min_by(|a, b| a.1.total_cmp(b.1))
                .map(|(i, _)| i)
                .unwrap_or(0);
            return vec![(best_bi, 1.0)];
        }
        raw.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        raw.truncate(4);
        let sum: f64 = raw.iter().map(|(_, w)| *w).sum();
        if sum > 1e-12 {
            for (_, w) in &mut raw {
                *w /= sum;
            }
        }
        raw
    }
}

/// Parameters for building a `mw.blob(...)` part.
#[derive(Debug, Clone)]
pub struct BlobParams {
    pub shapes: Vec<BlobShape>,
    pub minus: Vec<BlobShape>,
    pub intersect: Vec<BlobShape>,
    pub blend: f64,
    pub minus_blend: Option<f64>,
    pub intersect_blend: Option<f64>,
    pub detail: Option<f64>,
    pub budget: Option<usize>,
    pub noise: Vec<BlobNoiseLayer>,
    pub color: Color,
    pub material: Option<MaterialSpec>,
    pub smooth: bool,
    pub crease: f64,
    pub seed: Option<i64>,
    pub name: Option<String>,
}

struct CompiledField<'a> {
    shapes: &'a [BlobShape],
    minus: &'a [BlobShape],
    intersect: &'a [BlobShape],
    blend: f64,
    minus_blend: f64,
    intersect_blend: f64,
    noise: &'a [BlobNoiseLayer],
    eff_seed: i64,
}

impl<'a> CompiledField<'a> {
    #[inline]
    fn eval(&self, p: Vec3) -> f64 {
        let mut d = self.shapes[0].eval(p, self.eff_seed);
        for (i, s) in self.shapes.iter().enumerate().skip(1) {
            let sd = s.eval(p, self.eff_seed.wrapping_add((i as i64) * 31337));
            let k = s.blend.unwrap_or(self.blend);
            d = smin(d, sd, k);
        }
        for (i, s) in self.intersect.iter().enumerate() {
            let sd = s.eval(p, self.eff_seed.wrapping_add((i as i64 + 100) * 19139));
            let k = s.blend.unwrap_or(self.intersect_blend);
            d = smax(d, sd, k);
        }
        for (i, s) in self.minus.iter().enumerate() {
            let sd = s.eval(p, self.eff_seed.wrapping_add((i as i64 + 200) * 42317));
            let k = s.blend.unwrap_or(self.minus_blend);
            d = smax(d, -sd, k);
        }
        if !self.noise.is_empty() {
            let mut disp = 0.0_f64;
            for (idx, layer) in self.noise.iter().enumerate() {
                let lseed = self.eff_seed.wrapping_add((idx as i64 + 1) * 7919);
                disp += layer.eval(p, lseed);
            }
            d -= disp;
        }
        d
    }

    #[inline]
    fn gradient(&self, p: Vec3, h: f64) -> Vec3 {
        // Tetrahedral 4-tap finite difference (faster and rotationally symmetric).
        let e1 = Vec3::new(1.0, -1.0, -1.0);
        let e2 = Vec3::new(-1.0, -1.0, 1.0);
        let e3 = Vec3::new(-1.0, 1.0, -1.0);
        let e4 = Vec3::new(1.0, 1.0, 1.0);
        let g = e1
            .scale(self.eval(p.add(e1.scale(h))))
            .add(e2.scale(self.eval(p.add(e2.scale(h)))))
            .add(e3.scale(self.eval(p.add(e3.scale(h)))))
            .add(e4.scale(self.eval(p.add(e4.scale(h)))));
        let len = g.length();
        if len > 1e-12 {
            g.scale(1.0 / len)
        } else {
            Vec3::new(0.0, 1.0, 0.0)
        }
    }
}

/// Solve symmetric 3x3 QEF `(A) * (x - mass) = b - A * mass` using cyclic Jacobi
/// eigendecomposition with pseudoinverse eigenvalue clamping for sharp features.
/// Returns `(position, is_sharp)` where `is_sharp` is true if >= 2 planes meet sharply in the cell.
fn solve_qef_3x3(
    ata: [[f64; 3]; 3],
    atb: [f64; 3],
    mass: Vec3,
    cell_min: Vec3,
    cell_max: Vec3,
) -> (Vec3, bool) {
    let diag = cell_max.sub(cell_min).length();
    let eps = (cell_max.x - cell_min.x) * 1e-4;
    let clamp_to_cell = |v: Vec3| -> Vec3 {
        Vec3::new(
            v.x.clamp(cell_min.x + eps, cell_max.x - eps),
            v.y.clamp(cell_min.y + eps, cell_max.y - eps),
            v.z.clamp(cell_min.z + eps, cell_max.z - eps),
        )
    };

    // rhs = atb - ata * mass
    let m = [mass.x, mass.y, mass.z];
    let mut rhs = [0.0_f64; 3];
    for r in 0..3 {
        rhs[r] = atb[r] - (ata[r][0] * m[0] + ata[r][1] * m[1] + ata[r][2] * m[2]);
    }

    // Jacobi eigendecomposition of symmetric 3x3 matrix `a = V * diag(d) * V^T`.
    let mut a = ata;
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    const PAIRS: [(usize, usize); 3] = [(0, 1), (0, 2), (1, 2)];
    for _ in 0..8 {
        for &(p, q) in &PAIRS {
            let apq = a[p][q];
            if apq.abs() <= 1e-15 {
                continue;
            }
            let diff = a[q][q] - a[p][p];
            let t = if apq.abs() < 1e-30 * diff.abs() {
                apq / diff
            } else {
                let phi = diff / (2.0 * apq);
                let denom = phi.abs() + (phi * phi + 1.0).sqrt();
                if phi < 0.0 {
                    -1.0 / denom
                } else {
                    1.0 / denom
                }
            };
            let c = 1.0 / (t * t + 1.0).sqrt();
            let s = t * c;
            let tau = s / (1.0 + c);
            let h = t * apq;
            a[p][p] -= h;
            a[q][q] += h;
            a[p][q] = 0.0;
            a[q][p] = 0.0;
            let r = 3 - p - q;
            let arp = a[r][p];
            let arq = a[r][q];
            a[r][p] = arp - s * (arq + tau * arp);
            a[p][r] = a[r][p];
            a[r][q] = arq + s * (arp - tau * arq);
            a[q][r] = a[r][q];
            for row in 0..3 {
                let vrp = v[row][p];
                let vrq = v[row][q];
                v[row][p] = vrp - s * (vrq + tau * vrp);
                v[row][q] = vrq + s * (vrp - tau * vrq);
            }
        }
    }

    let eig = [a[0][0], a[1][1], a[2][2]];
    let max_eig = eig[0].max(eig[1]).max(eig[2]);
    if !max_eig.is_finite() || max_eig <= 1e-12 {
        return (clamp_to_cell(mass), false);
    }

    // Two planes meeting at > ~35 deg produce a second eigenvalue >= ~0.09 * max_eig.
    let sharp_rank = eig.iter().filter(|&&e| e > max_eig * 0.09).count();
    let is_sharp = sharp_rank >= 2;

    let cutoff = max_eig * 0.04;
    let mut delta = [0.0_f64; 3];
    for k in 0..3 {
        if eig[k] > cutoff {
            let dot = v[0][k] * rhs[0] + v[1][k] * rhs[1] + v[2][k] * rhs[2];
            let coeff = dot / eig[k];
            delta[0] += v[0][k] * coeff;
            delta[1] += v[1][k] * coeff;
            delta[2] += v[2][k] * coeff;
        }
    }
    let cand = Vec3::new(mass.x + delta[0], mass.y + delta[1], mass.z + delta[2]);
    let inside_margin = 0.08 * (cell_max.x - cell_min.x);
    let in_box = cand.x >= cell_min.x - inside_margin
        && cand.x <= cell_max.x + inside_margin
        && cand.y >= cell_min.y - inside_margin
        && cand.y <= cell_max.y + inside_margin
        && cand.z >= cell_min.z - inside_margin
        && cand.z <= cell_max.z + inside_margin;
    if in_box && cand.sub(mass).length() <= diag * 0.85 {
        return (clamp_to_cell(cand), is_sharp);
    }

    // Fallback: gently regularized Tikhonov solve so ill-conditioned grazing planes stay smooth.
    let reg = max_eig * 0.08;
    let mut d_reg = [0.0_f64; 3];
    for k in 0..3 {
        let lam = eig[k].max(0.0) + reg;
        let dot = v[0][k] * rhs[0] + v[1][k] * rhs[1] + v[2][k] * rhs[2];
        let coeff = dot / lam;
        d_reg[0] += v[0][k] * coeff;
        d_reg[1] += v[1][k] * coeff;
        d_reg[2] += v[2][k] * coeff;
    }
    (
        clamp_to_cell(Vec3::new(
            mass.x + d_reg[0],
            mass.y + d_reg[1],
            mass.z + d_reg[2],
        )),
        is_sharp,
    )
}

#[inline]
fn bisect_zero(field: &CompiledField<'_>, mut a: Vec3, mut fa: f64, mut b: Vec3, mut fb: f64) -> Vec3 {
    // 1 secant step + 6 bisection steps -> < 1e-3 * detail root error.
    if (fb - fa).abs() > 1e-12 {
        let t = (-fa / (fb - fa)).clamp(0.05, 0.95);
        let m = a.add(b.sub(a).scale(t));
        let fm = field.eval(m);
        if (fm < 0.0) == (fa < 0.0) {
            a = m;
            fa = fm;
        } else {
            b = m;
            fb = fm;
        }
    }
    for _ in 0..6 {
        let m = a.add(b).scale(0.5);
        let fm = field.eval(m);
        if (fm < 0.0) == (fa < 0.0) {
            a = m;
            fa = fm;
        } else {
            b = m;
            fb = fm;
        }
    }
    let denom = (fb - fa).abs();
    let t = if denom > 1e-12 {
        (fa.abs() / denom).clamp(0.0, 1.0)
    } else {
        0.5
    };
    a.add(b.sub(a).scale(t))
}

/// Extract a strictly watertight closed triangle mesh from `field` using Dual Contouring with
/// QEF sharp-edge placement and 4x4x4 coarse-block culling.
fn dual_contour_field(field: &CompiledField<'_>, bounds: Aabb, detail: f64) -> Result<Vec<Triangle>, String> {
    let (sx, sy, sz) = bounds.size();
    let pad = (detail * 2.5).max(1e-4);
    let origin = bounds.min.sub(Vec3::new(pad, pad, pad));
    let nx = ((sx + 2.0 * pad) / detail).ceil().max(4.0) as usize + 1;
    let ny = ((sy + 2.0 * pad) / detail).ceil().max(4.0) as usize + 1;
    let nz = ((sz + 2.0 * pad) / detail).ceil().max(4.0) as usize + 1;

    if nx > MAX_GRID_DIM || ny > MAX_GRID_DIM || nz > MAX_GRID_DIM || nx * ny * nz > MAX_GRID_VERTS {
        return Err(format!(
            "blob: detail {detail:.5} m produces too fine a grid ({nx}x{ny}x{nz}); increase detail or shrink bounds"
        ));
    }

    let n_verts = nx * ny * nz;
    let mut vals = vec![f64::INFINITY; n_verts];
    let mut inside = vec![false; n_verts];

    let idx3 = |x: usize, y: usize, z: usize| -> usize { (z * ny + y) * nx + x };

    // 4x4x4 coarse block culling: skip blocks safely far from the 0-isosurface.
    const BLK: usize = 4;
    let bx_n = nx.div_ceil(BLK);
    let by_n = ny.div_ceil(BLK);
    let bz_n = nz.div_ceil(BLK);
    // Conservative Lipschitz factor (noise fields can have |grad| slightly > 1, up to ~2.5).
    let lip = if field.noise.is_empty() && field.shapes.iter().all(|s| s.noise.is_empty()) {
        1.15
    } else {
        2.8
    };
    let blk_half_diag = (BLK as f64) * 0.5 * detail * 3.0_f64.sqrt() * lip + detail * 1.5;
    let mut active_blocks = vec![false; bx_n * by_n * bz_n];
    for bz in 0..bz_n {
        for by in 0..by_n {
            for bx in 0..bx_n {
                let cx = ((bx * BLK) as f64 + (BLK as f64) * 0.5) * detail + origin.x;
                let cy = ((by * BLK) as f64 + (BLK as f64) * 0.5) * detail + origin.y;
                let cz = ((bz * BLK) as f64 + (BLK as f64) * 0.5) * detail + origin.z;
                let d = field.eval(Vec3::new(cx, cy, cz));
                if d.abs() <= blk_half_diag {
                    active_blocks[(bz * by_n + by) * bx_n + bx] = true;
                } else {
                    // Fill interior/exterior signs directly without per-corner SDF eval!
                    let is_in = d < 0.0;
                    let x1 = ((bx + 1) * BLK).min(nx);
                    let y1 = ((by + 1) * BLK).min(ny);
                    let z1 = ((bz + 1) * BLK).min(nz);
                    for z in (bz * BLK)..z1 {
                        for y in (by * BLK)..y1 {
                            let base = (z * ny + y) * nx;
                            for x in (bx * BLK)..x1 {
                                vals[base + x] = d;
                                inside[base + x] = is_in;
                            }
                        }
                    }
                }
            }
        }
    }

    // Also activate any block bordering an active block (1-block halo) so cross-block edges
    // always have exact SDF values on both endpoints.
    let mut eval_blocks = active_blocks.clone();
    for bz in 0..bz_n {
        for by in 0..by_n {
            for bx in 0..bx_n {
                if !active_blocks[(bz * by_n + by) * bx_n + bx] {
                    continue;
                }
                for dz in -1_isize..=1 {
                    let nz_b = bz as isize + dz;
                    if nz_b < 0 || nz_b >= bz_n as isize {
                        continue;
                    }
                    for dy in -1_isize..=1 {
                        let ny_b = by as isize + dy;
                        if ny_b < 0 || ny_b >= by_n as isize {
                            continue;
                        }
                        for dx in -1_isize..=1 {
                            let nx_b = bx as isize + dx;
                            if nx_b < 0 || nx_b >= bx_n as isize {
                                continue;
                            }
                            eval_blocks
                                [(nz_b as usize * by_n + ny_b as usize) * bx_n + nx_b as usize] =
                                true;
                        }
                    }
                }
            }
        }
    }

    for bz in 0..bz_n {
        for by in 0..by_n {
            for bx in 0..bx_n {
                if !eval_blocks[(bz * by_n + by) * bx_n + bx] {
                    continue;
                }
                let x1 = ((bx + 1) * BLK).min(nx);
                let y1 = ((by + 1) * BLK).min(ny);
                let z1 = ((bz + 1) * BLK).min(nz);
                for z in (bz * BLK)..z1 {
                    let pz = origin.z + (z as f64) * detail;
                    for y in (by * BLK)..y1 {
                        let py = origin.y + (y as f64) * detail;
                        let base = (z * ny + y) * nx;
                        for x in (bx * BLK)..x1 {
                            let px = origin.x + (x as f64) * detail;
                            let d = field.eval(Vec3::new(px, py, pz));
                            vals[base + x] = d;
                            inside[base + x] = d < 0.0;
                        }
                    }
                }
            }
        }
    }

    // Force outer boundary ring strictly outside so the extracted surface is always closed.
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                if x == 0 || y == 0 || z == 0 || x + 1 == nx || y + 1 == ny || z + 1 == nz {
                    let i = idx3(x, y, z);
                    if inside[i] {
                        inside[i] = false;
                        vals[i] = detail * 0.5;
                    }
                }
            }
        }
    }

    // Compute QEF vertex for each active cell (a cell whose 8 corners are not all identical sign).
    let cx_n = nx - 1;
    let cy_n = ny - 1;
    let cz_n = nz - 1;
    let cell_idx = |x: usize, y: usize, z: usize| -> usize { (z * cy_n + y) * cx_n + x };

    let mut cell_vert_id: HashMap<usize, usize> = HashMap::new();
    let mut dc_verts: Vec<Vec3> = Vec::new();
    let mut dc_sharp: Vec<bool> = Vec::new();
    let grad_h = (detail * 0.025).max(1e-5);

    // 12 edges of a unit cube indexed by corner offsets (dx, dy, dz) in {0, 1}.
    const CUBE_CORNERS: [(usize, usize, usize); 8] = [
        (0, 0, 0),
        (1, 0, 0),
        (0, 1, 0),
        (1, 1, 0),
        (0, 0, 1),
        (1, 0, 1),
        (0, 1, 1),
        (1, 1, 1),
    ];
    const CUBE_EDGES: [(usize, usize); 12] = [
        (0, 1),
        (2, 3),
        (4, 5),
        (6, 7), // X
        (0, 2),
        (1, 3),
        (4, 6),
        (5, 7), // Y
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7), // Z
    ];

    for z in 0..cz_n {
        for y in 0..cy_n {
            for x in 0..cx_n {
                let mut mask = 0_u8;
                for (ci, &(dx, dy, dz)) in CUBE_CORNERS.iter().enumerate() {
                    if inside[idx3(x + dx, y + dy, z + dz)] {
                        mask |= 1 << ci;
                    }
                }
                if mask == 0 || mask == 0xFF {
                    continue;
                }

                let mut ata = [[0.0_f64; 3]; 3];
                let mut atb = [0.0_f64; 3];
                let mut mass = Vec3::ZERO;
                let mut count = 0_usize;

                for &(c0, c1) in &CUBE_EDGES {
                    let s0 = (mask >> c0) & 1 != 0;
                    let s1 = (mask >> c1) & 1 != 0;
                    if s0 == s1 {
                        continue;
                    }
                    let (dx0, dy0, dz0) = CUBE_CORNERS[c0];
                    let (dx1, dy1, dz1) = CUBE_CORNERS[c1];
                    let i0 = idx3(x + dx0, y + dy0, z + dz0);
                    let i1 = idx3(x + dx1, y + dy1, z + dz1);
                    let p0 = Vec3::new(
                        origin.x + ((x + dx0) as f64) * detail,
                        origin.y + ((y + dy0) as f64) * detail,
                        origin.z + ((z + dz0) as f64) * detail,
                    );
                    let p1 = Vec3::new(
                        origin.x + ((x + dx1) as f64) * detail,
                        origin.y + ((y + dy1) as f64) * detail,
                        origin.z + ((z + dz1) as f64) * detail,
                    );
                    let hit = bisect_zero(field, p0, vals[i0], p1, vals[i1]);
                    let n = field.gradient(hit, grad_h);
                    let d_plane = n.dot(hit);
                    let nv = [n.x, n.y, n.z];
                    for r in 0..3 {
                        for c in 0..3 {
                            ata[r][c] += nv[r] * nv[c];
                        }
                        atb[r] += nv[r] * d_plane;
                    }
                    mass = mass.add(hit);
                    count += 1;
                }

                let cell_min = Vec3::new(
                    origin.x + (x as f64) * detail,
                    origin.y + (y as f64) * detail,
                    origin.z + (z as f64) * detail,
                );
                let cell_max = cell_min.add(Vec3::new(detail, detail, detail));
                let mass_pt = if count > 0 {
                    mass.scale(1.0 / (count as f64))
                } else {
                    cell_min.add(cell_max).scale(0.5)
                };
                let (vpos, is_sharp) = solve_qef_3x3(ata, atb, mass_pt, cell_min, cell_max);
                let vid = dc_verts.len();
                dc_verts.push(vpos);
                dc_sharp.push(is_sharp);
                cell_vert_id.insert(cell_idx(x, y, z), vid);
            }
        }
    }

    if dc_verts.is_empty() {
        return Err(
            "blob: implicit surface is empty (no inside region found; check minus/intersect or detail)"
                .to_string(),
        );
    }

    // Collect outward-oriented quads per sign-changing interior grid edge.
    let mut quads: Vec<[usize; 4]> = Vec::with_capacity(dc_verts.len());

    // 1. X-directed edges: (x, y, z) -> (x+1, y, z)
    for z in 1..(nz - 1) {
        for y in 1..(ny - 1) {
            for x in 0..(nx - 1) {
                let s0 = inside[idx3(x, y, z)];
                let s1 = inside[idx3(x + 1, y, z)];
                if s0 == s1 {
                    continue;
                }
                let c00 = cell_vert_id[&cell_idx(x, y - 1, z - 1)];
                let c10 = cell_vert_id[&cell_idx(x, y, z - 1)];
                let c11 = cell_vert_id[&cell_idx(x, y, z)];
                let c01 = cell_vert_id[&cell_idx(x, y - 1, z)];
                if s0 {
                    quads.push([c00, c10, c11, c01]);
                } else {
                    quads.push([c00, c01, c11, c10]);
                }
            }
        }
    }

    // 2. Y-directed edges: (x, y, z) -> (x, y+1, z)
    for z in 1..(nz - 1) {
        for y in 0..(ny - 1) {
            for x in 1..(nx - 1) {
                let s0 = inside[idx3(x, y, z)];
                let s1 = inside[idx3(x, y + 1, z)];
                if s0 == s1 {
                    continue;
                }
                let c00 = cell_vert_id[&cell_idx(x - 1, y, z - 1)];
                let c01 = cell_vert_id[&cell_idx(x - 1, y, z)];
                let c11 = cell_vert_id[&cell_idx(x, y, z)];
                let c10 = cell_vert_id[&cell_idx(x, y, z - 1)];
                if s0 {
                    quads.push([c00, c01, c11, c10]);
                } else {
                    quads.push([c00, c10, c11, c01]);
                }
            }
        }
    }

    // 3. Z-directed edges: (x, y, z) -> (x, y, z+1)
    for z in 0..(nz - 1) {
        for y in 1..(ny - 1) {
            for x in 1..(nx - 1) {
                let s0 = inside[idx3(x, y, z)];
                let s1 = inside[idx3(x, y, z + 1)];
                if s0 == s1 {
                    continue;
                }
                let c00 = cell_vert_id[&cell_idx(x - 1, y - 1, z)];
                let c10 = cell_vert_id[&cell_idx(x, y - 1, z)];
                let c11 = cell_vert_id[&cell_idx(x, y, z)];
                let c01 = cell_vert_id[&cell_idx(x - 1, y, z)];
                if s0 {
                    quads.push([c00, c10, c11, c01]);
                } else {
                    quads.push([c00, c01, c11, c10]);
                }
            }
        }
    }

    // Smooth-surface projection polish: relax rank-1 (smooth) vertices tangentially and project
    // them back onto the exact SDF = 0 isosurface while pinning rank-2/3 sharp crease/corner vertices.
    // Eliminates voxel-grid normal stepping so smooth organic blobs unwrap cleanly with zero quilting.
    let mut v_nbs: Vec<Vec<usize>> = vec![Vec::new(); dc_verts.len()];
    for q in &quads {
        for k in 0..4 {
            let a = q[k];
            let b = q[(k + 1) % 4];
            if !v_nbs[a].contains(&b) {
                v_nbs[a].push(b);
            }
            if !v_nbs[b].contains(&a) {
                v_nbs[b].push(a);
            }
        }
    }
    for _ in 0..3 {
        let old = dc_verts.clone();
        for vi in 0..dc_verts.len() {
            if dc_sharp[vi] || v_nbs[vi].is_empty() {
                continue;
            }
            let mut avg = Vec3::ZERO;
            for &nb in &v_nbs[vi] {
                avg = avg.add(old[nb]);
            }
            avg = avg.scale(1.0 / (v_nbs[vi].len() as f64));
            let cand = old[vi].add(avg.sub(old[vi]).scale(0.5));
            // 2 Newton steps back onto exact sdf = 0
            let mut p = cand;
            for _ in 0..2 {
                let d = field.eval(p);
                let g = field.gradient(p, grad_h);
                p = p.sub(g.scale(d.clamp(-detail * 0.5, detail * 0.5)));
            }
            if p.sub(old[vi]).length() <= detail * 0.85 {
                dc_verts[vi] = p;
            }
        }
    }

    let mut tris: Vec<Triangle> = Vec::with_capacity(quads.len() * 2);
    for q in quads {
        let p0 = dc_verts[q[0]];
        let p1 = dc_verts[q[1]];
        let p2 = dc_verts[q[2]];
        let p3 = dc_verts[q[3]];
        let d02 = p2.sub(p0).length_sq();
        let d13 = p3.sub(p1).length_sq();
        let n_a0 = p1.sub(p0).cross(p2.sub(p0));
        let n_a1 = p2.sub(p0).cross(p3.sub(p0));
        let n_b0 = p1.sub(p0).cross(p3.sub(p0));
        let n_b1 = p2.sub(p1).cross(p3.sub(p1));
        let min_a = n_a0.length().min(n_a1.length());
        let min_b = n_b0.length().min(n_b1.length());

        let use_02 = if (min_a - min_b).abs() > 1e-10 * (min_a + min_b) {
            if min_a > 0.25 * min_b && min_b > 0.25 * min_a {
                d02 <= d13
            } else {
                min_a >= min_b
            }
        } else {
            d02 <= d13
        };

        let pairs = if use_02 {
            [(p0, p1, p2), (p0, p2, p3)]
        } else {
            [(p0, p1, p3), (p1, p2, p3)]
        };
        for (a, b, c) in pairs {
            let n = b.sub(a).cross(c.sub(a));
            let len = n.length();
            if len <= 1e-15 {
                continue;
            }
            let nu = n.scale(1.0 / len);
            let uv = box_project_tri([a, b, c], nu);
            tris.push(Triangle {
                v: [a, b, c],
                normal: nu,
                v_normals: [nu, nu, nu],
                color_idx: 0,
                vertex_colors: None,
                uv,
                texture_idx: None,
                chip_role: ChipRole::None,
            });
        }
    }

    if tris.len() < 4 {
        return Err(
            "blob: extracted mesh has fewer than 4 triangles; decrease detail or enlarge shapes"
                .to_string(),
        );
    }

    Ok(tris)
}

/// Build a closed `Part` from blended SDF shapes (`mw.blob(...)`).
pub fn build_blob_part(params: BlobParams, build_seed: i64) -> Result<Part, String> {
    if params.shapes.is_empty() {
        return Err("blob: must provide at least one implicit shape (e.g. mw.sphere, mw.ellipsoid, mw.capsule)".to_string());
    }
    validate_non_negative_finite("blend", params.blend)?;
    let minus_blend = params.minus_blend.unwrap_or(params.blend);
    let intersect_blend = params.intersect_blend.unwrap_or(params.blend);
    validate_non_negative_finite("minus_blend", minus_blend)?;
    validate_non_negative_finite("intersect_blend", intersect_blend)?;
    validate_finite("crease", params.crease)?;
    if !(0.0..=180.0).contains(&params.crease) {
        return Err(format!(
            "crease: invalid value {}; must be in [0, 180]",
            params.crease
        ));
    }
    if let Some(b) = params.budget {
        if b < 4 {
            return Err(format!("budget: invalid value {b}; must be >= 4"));
        }
    }
    if let Some(ref n) = params.name {
        validate_name("name", n)?;
    }

    let label = params.name.as_deref().unwrap_or("blob");
    let eff_seed = params
        .seed
        .unwrap_or_else(|| derive_seed(build_seed, label, 0xB10B_2020_u64));

    // Compute conservative bounding box enclosing all positive shapes + smooth union bulge + noise.
    let mut bmin = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut bmax = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    let mut max_blend = params.blend;
    for s in &params.shapes {
        let sb = s.bounds();
        bmin.x = bmin.x.min(sb.min.x);
        bmin.y = bmin.y.min(sb.min.y);
        bmin.z = bmin.z.min(sb.min.z);
        bmax.x = bmax.x.max(sb.max.x);
        bmax.y = bmax.y.max(sb.max.y);
        bmax.z = bmax.z.max(sb.max.z);
        if let Some(k) = s.blend {
            max_blend = max_blend.max(k);
        }
    }
    let noise_pad: f64 = params.noise.iter().map(|n| n.amount.abs()).sum();
    let pad = max_blend * 0.5 + noise_pad;
    let raw_bounds = Aabb {
        min: bmin.sub(Vec3::new(pad, pad, pad)),
        max: bmax.add(Vec3::new(pad, pad, pad)),
    };
    let (sx, sy, sz) = raw_bounds.size();
    let diag = (sx * sx + sy * sy + sz * sz).sqrt().max(1e-4);

    let detail = match params.detail {
        Some(d) => {
            validate_positive_finite("detail", d)?;
            d
        }
        None => (diag / 44.0).max(1e-4),
    };

    let field = CompiledField {
        shapes: &params.shapes,
        minus: &params.minus,
        intersect: &params.intersect,
        blend: params.blend,
        minus_blend,
        intersect_blend,
        noise: &params.noise,
        eff_seed,
    };

    let mut high_tris = blob_hollow::fill_hollows(dual_contour_field(&field, raw_bounds, detail)?);
    if params.smooth {
        compute_smooth_normals(&mut high_tris, params.crease);
    }

    // Build optional automatic BlobSkinField if any positive shape carries a bone tag.
    let mut bone_list: Vec<String> = Vec::new();
    let mut bone_map: HashMap<String, usize> = HashMap::new();
    let mut contributors: Vec<(usize, BlobShape, f64)> = Vec::new();
    for s in &params.shapes {
        if let Some(ref bname) = s.bone {
            let bi = *bone_map.entry(bname.clone()).or_insert_with(|| {
                let id = bone_list.len();
                bone_list.push(bname.clone());
                id
            });
            contributors.push((bi, s.clone(), s.blend.unwrap_or(params.blend)));
        }
    }
    let skin_binding = if !contributors.is_empty() {
        Some(SkinBinding::BlobField(BlobSkinField {
            bones: bone_list,
            contributors,
            default_blend: params.blend,
            seed: eff_seed,
        }))
    } else {
        None
    };

    let has_noise = !params.noise.is_empty() || params.shapes.iter().any(|s| !s.noise.is_empty());
    let eff_color = params
        .material
        .as_ref()
        .map(|m| m.preview_color())
        .unwrap_or_else(|| params.color.clone());

    let (final_tris, bake_source) = if let Some(target_budget) = params.budget {
        if high_tris.len() > target_budget {
            let high_part = Part {
                name: Some(format!("{label}_high")),
                kind: PartKind::Blob,
                primitive: Primitive::Baked {
                    triangles: high_tris.clone(),
                    colors: vec![eff_color.clone()],
                    palette_colors: vec![eff_color.clone()],
                    textures: Vec::new(),
                    has_baked_smooth: params.smooth,
                    pinch_points: Vec::new(),
                    curved_info: Vec::new(),
                },
                color: eff_color.clone(),
                transform: RigidTransform::IDENTITY,
                joint: None,
                texture: None,
                material: params.material.clone(),
                baked_materials: Vec::new(),
                baked_tri_materials: Vec::new(),
                from_copy_op: false,
                is_mirrored_copy: false,
                deforms: Vec::new(),
                smooth_crease: if params.smooth {
                    Some(params.crease)
                } else {
                    None
                },
                skin_binding: None,
                detail_tag: DetailTag::Main,
                outline: OutlineOverride::Inherit,
                glow: None,
                needs_general_unwrap: true,
                is_displaced: has_noise,
                split_volume_ratio: None,
                bake_source: None,
                soft_covers: Vec::new(),
                cover_shell: None,
                baked_meta: None,
                decals: Vec::new(),
                stains: Vec::new(),
                auto_far_budget: None,
                game: PartGameMeta::fresh(),
            };
            let (mut low_tris, _) = simplify_triangles_qem(&high_tris, &[], target_budget);
            if params.smooth {
                compute_smooth_normals(&mut low_tris, params.crease);
            }
            (low_tris, Some(Box::new(high_part)))
        } else {
            (high_tris, None)
        }
    } else {
        (high_tris, None)
    };

    Ok(Part {
        name: params.name,
        kind: PartKind::Blob,
        primitive: Primitive::Baked {
            triangles: final_tris,
            colors: vec![eff_color.clone()],
            palette_colors: vec![eff_color.clone()],
            textures: Vec::new(),
            has_baked_smooth: params.smooth,
            pinch_points: Vec::new(),
            curved_info: Vec::new(),
        },
        color: eff_color,
        transform: RigidTransform::IDENTITY,
        joint: None,
        texture: None,
        material: params.material,
        baked_materials: Vec::new(),
        baked_tri_materials: Vec::new(),
        from_copy_op: false,
        is_mirrored_copy: false,
        deforms: Vec::new(),
        smooth_crease: if params.smooth {
            Some(params.crease)
        } else {
            None
        },
        skin_binding,
        detail_tag: DetailTag::Main,
        outline: OutlineOverride::Inherit,
        glow: None,
        needs_general_unwrap: true,
        is_displaced: has_noise,
        split_volume_ratio: None,
        bake_source,
        soft_covers: Vec::new(),
        cover_shell: None,
        baked_meta: None,
        decals: Vec::new(),
        stains: Vec::new(),
        auto_far_budget: None,
        game: PartGameMeta::fresh(),
    })
}

/// Exact analytic volume helpers for unit tests.
pub fn analytic_sphere_volume(r: f64) -> f64 {
    (4.0 / 3.0) * PI * r * r * r
}

pub fn analytic_ellipsoid_volume(rx: f64, ry: f64, rz: f64) -> f64 {
    (4.0 / 3.0) * PI * rx * ry * rz
}

pub fn analytic_torus_volume(major_r: f64, minor_r: f64) -> f64 {
    2.0 * PI * PI * major_r * minor_r * minor_r
}

pub fn analytic_cone_volume(r1: f64, r2: f64, h: f64) -> f64 {
    (PI * h / 3.0) * (r1 * r1 + r1 * r2 + r2 * r2)
}
