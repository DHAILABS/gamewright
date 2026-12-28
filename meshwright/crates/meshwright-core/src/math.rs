use serde::{Deserialize, Serialize};
use std::fmt;

/// 3D point / vector in asset space (metres).
/// +X = asset's left, +Y = up, +Z = asset's front.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    #[inline]
    pub fn new(x: f64, y: f64, z: f64) -> Self {
        Self {
            x: clean_zero(x),
            y: clean_zero(y),
            z: clean_zero(z),
        }
    }

    #[inline]
    pub fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }

    #[inline]
    pub fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }

    #[inline]
    pub fn scale(self, s: f64) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }

    #[inline]
    pub fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    #[inline]
    pub fn cross(self, other: Self) -> Self {
        Self::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    #[inline]
    pub fn length_sq(self) -> f64 {
        self.dot(self)
    }

    #[inline]
    pub fn length(self) -> f64 {
        self.length_sq().sqrt()
    }

    #[inline]
    pub fn normalize(self) -> Self {
        let len = self.length();
        if len > 0.0 {
            self.scale(1.0 / len)
        } else {
            Self::ZERO
        }
    }

    #[inline]
    pub fn to_array(self) -> [f64; 3] {
        [self.x, self.y, self.z]
    }

    #[inline]
    pub fn to_f32_array(self) -> [f32; 3] {
        [
            clean_zero_f32(self.x as f32),
            clean_zero_f32(self.y as f32),
            clean_zero_f32(self.z as f32),
        ]
    }

    #[inline]
    pub fn rounded4(self) -> [f64; 3] {
        [round4(self.x), round4(self.y), round4(self.z)]
    }

    pub fn move_directions(
        self,
        up: f64,
        down: f64,
        left: f64,
        right: f64,
        front: f64,
        back: f64,
    ) -> Self {
        Self::new(
            self.x + (left - right),
            self.y + (up - down),
            self.z + (front - back),
        )
    }
}

#[inline]
pub fn clean_zero(v: f64) -> f64 {
    if v == 0.0 {
        0.0
    } else {
        v
    }
}

#[inline]
pub fn clean_zero_f32(v: f32) -> f32 {
    if v == 0.0 {
        0.0
    } else {
        v
    }
}

#[inline]
pub fn round4(v: f64) -> f64 {
    clean_zero((v * 10_000.0).round() / 10_000.0)
}

/// 3x3 rotation matrix stored row-major.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat3 {
    pub m: [[f64; 3]; 3],
}

impl Mat3 {
    pub const IDENTITY: Self = Self {
        m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    };

    /// Build a 3x3 matrix from orthonormal column vectors (x, y, z).
    pub fn from_columns(x: Vec3, y: Vec3, z: Vec3) -> Self {
        Self {
            m: [[x.x, y.x, z.x], [x.y, y.y, z.y], [x.z, y.z, z.z]],
        }
    }

    /// Right-hand rotation around unit axis by angle in degrees.
    pub fn from_axis_angle_deg(axis: Vec3, degrees: f64) -> Self {
        let axis = axis.normalize();
        let rad = degrees.to_radians();
        let c = rad.cos();
        let s = rad.sin();
        let t = 1.0 - c;
        let x = axis.x;
        let y = axis.y;
        let z = axis.z;

        Self {
            m: [
                [t * x * x + c, t * x * y - s * z, t * x * z + s * y],
                [t * x * y + s * z, t * y * y + c, t * y * z - s * x],
                [t * x * z - s * y, t * y * z + s * x, t * z * z + c],
            ],
        }
    }

    #[inline]
    pub fn mul_vec(self, v: Vec3) -> Vec3 {
        Vec3::new(
            self.m[0][0] * v.x + self.m[0][1] * v.y + self.m[0][2] * v.z,
            self.m[1][0] * v.x + self.m[1][1] * v.y + self.m[1][2] * v.z,
            self.m[2][0] * v.x + self.m[2][1] * v.y + self.m[2][2] * v.z,
        )
    }

    pub fn mul_mat(self, other: Self) -> Self {
        let mut out = [[0.0; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                out[i][j] = self.m[i][0] * other.m[0][j]
                    + self.m[i][1] * other.m[1][j]
                    + self.m[i][2] * other.m[2][j];
            }
        }
        Self { m: out }
    }

    /// Reflection matrix across a plane through the origin with unit normal `n`: I - 2 n n^T.
    pub fn reflection(normal: Vec3) -> Self {
        let n = normal.normalize();
        Self {
            m: [
                [
                    clean_zero(1.0 - 2.0 * n.x * n.x),
                    clean_zero(-2.0 * n.x * n.y),
                    clean_zero(-2.0 * n.x * n.z),
                ],
                [
                    clean_zero(-2.0 * n.y * n.x),
                    clean_zero(1.0 - 2.0 * n.y * n.y),
                    clean_zero(-2.0 * n.y * n.z),
                ],
                [
                    clean_zero(-2.0 * n.z * n.x),
                    clean_zero(-2.0 * n.z * n.y),
                    clean_zero(1.0 - 2.0 * n.z * n.z),
                ],
            ],
        }
    }

    #[inline]
    pub fn determinant(self) -> f64 {
        let m = self.m;
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    }

    #[inline]
    pub fn transpose(self) -> Self {
        let m = self.m;
        Self {
            m: [
                [m[0][0], m[1][0], m[2][0]],
                [m[0][1], m[1][1], m[2][1]],
                [m[0][2], m[1][2], m[2][2]],
            ],
        }
    }
}

/// Rigid body transform (including orthogonal reflections): p' = rot * p + translation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RigidTransform {
    pub rot: Mat3,
    pub translation: Vec3,
}

impl RigidTransform {
    pub const IDENTITY: Self = Self {
        rot: Mat3::IDENTITY,
        translation: Vec3::ZERO,
    };

    /// Inverse of an orthogonal rigid transform (`rot` is orthogonal: `rot^-1 == rot^T`).
    #[inline]
    pub fn inverse(self) -> Self {
        let inv_rot = self.rot.transpose();
        let inv_t = inv_rot.mul_vec(self.translation.scale(-1.0));
        Self {
            rot: inv_rot,
            translation: inv_t,
        }
    }

    /// Compose two rigid transforms so `self` is applied after `other`: `p -> self(other(p))`.
    #[inline]
    pub fn compose(self, other: Self) -> Self {
        Self {
            rot: self.rot.mul_mat(other.rot),
            translation: self.rot.mul_vec(other.translation).add(self.translation),
        }
    }

    #[inline]
    pub fn is_reflected(self) -> bool {
        self.rot.determinant() < 0.0
    }

    #[inline]
    pub fn transform_point(self, p: Vec3) -> Vec3 {
        self.rot.mul_vec(p).add(self.translation)
    }

    #[inline]
    pub fn transform_normal(self, n: Vec3) -> Vec3 {
        self.rot.mul_vec(n).normalize()
    }

    #[inline]
    pub fn translate(self, delta: Vec3) -> Self {
        Self {
            rot: self.rot,
            translation: self.translation.add(delta),
        }
    }

    /// Rotate this transform around a world-space pivot by `degrees` about `axis`.
    pub fn rotate_around(self, axis: Vec3, degrees: f64, pivot: Vec3) -> Self {
        let r = Mat3::from_axis_angle_deg(axis, degrees);
        let new_rot = r.mul_mat(self.rot);
        let shifted = self.translation.sub(pivot);
        let new_translation = r.mul_vec(shifted).add(pivot);
        Self {
            rot: new_rot,
            translation: new_translation,
        }
    }

    /// Reflect this transform across the plane through `at` with unit normal `normal`.
    pub fn reflect(self, normal: Vec3, at: Vec3) -> Self {
        let r = Mat3::reflection(normal);
        let new_rot = r.mul_mat(self.rot);
        let shifted = self.translation.sub(at);
        let new_translation = r.mul_vec(shifted).add(at);
        Self {
            rot: new_rot,
            translation: new_translation,
        }
    }
}

/// Deterministic 64-bit SplitMix64 PRNG (zero dependencies, identical across platforms).
#[derive(Debug, Clone)]
pub struct DetRng {
    state: u64,
}

impl DetRng {
    pub fn new(seed: i64) -> Self {
        Self {
            state: seed as u64,
        }
    }

    /// Derive a deterministic seed from a build seed and a part/group name (FNV-1a + SplitMix64).
    pub fn derive_seed(build_seed: i64, name: &str) -> i64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in (build_seed as u64).to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h ^= 0xff;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
        for b in name.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        // Finalize with SplitMix64 avalanche
        let mut z = h.wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) as i64
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform float in [0.0, 1.0).
    pub fn next_f64(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) * (1.0 / ((1_u64 << 53) as f64))
    }

    /// Uniform float in [lo, hi].
    pub fn uniform(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next_f64()
    }

    pub fn next_usize(&mut self, bound: usize) -> usize {
        debug_assert!(bound > 0);
        (self.next_u64() as usize) % bound
    }

    /// Pick `n` indices from `0..num_colors` with no two adjacent equal when `num_colors >= 2`.
    pub fn shade_indices(&mut self, num_colors: usize, n: usize) -> Vec<usize> {
        let mut out = Vec::with_capacity(n);
        if n == 0 || num_colors == 0 {
            return out;
        }
        if num_colors == 1 {
            out.resize(n, 0);
            return out;
        }
        let mut prev: Option<usize> = None;
        for _ in 0..n {
            let idx = match prev {
                None => self.next_usize(num_colors),
                Some(p) => {
                    let r = self.next_usize(num_colors - 1);
                    if r >= p {
                        r + 1
                    } else {
                        r
                    }
                }
            };
            out.push(idx);
            prev = Some(idx);
        }
        out
    }
}

/// Hash a 3D integer lattice coordinate with a seed into a deterministic float in [-1.0, 1.0].
#[inline]
fn hash_lattice_3d(ix: i32, iy: i32, iz: i32, seed: u64) -> f64 {
    let mut z = seed
        ^ ((ix as i64 as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15))
        ^ ((iy as i64 as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9))
        ^ ((iz as i64 as u64).wrapping_mul(0x94d0_49bb_1331_11eb));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    let u = ((z >> 11) as f64) * (1.0 / ((1_u64 << 53) as f64)); // [0, 1)
    u * 2.0 - 1.0
}

#[inline]
fn quintic_fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline]
fn lerp_f64(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn single_octave_value_noise_3d(x: f64, y: f64, z: f64, seed: u64) -> f64 {
    let fx = x.floor();
    let fy = y.floor();
    let fz = z.floor();
    let ix = fx as i32;
    let iy = fy as i32;
    let iz = fz as i32;

    let ux = quintic_fade(x - fx);
    let uy = quintic_fade(y - fy);
    let uz = quintic_fade(z - fz);

    let c000 = hash_lattice_3d(ix, iy, iz, seed);
    let c100 = hash_lattice_3d(ix + 1, iy, iz, seed);
    let c010 = hash_lattice_3d(ix, iy + 1, iz, seed);
    let c110 = hash_lattice_3d(ix + 1, iy + 1, iz, seed);
    let c001 = hash_lattice_3d(ix, iy, iz + 1, seed);
    let c101 = hash_lattice_3d(ix + 1, iy, iz + 1, seed);
    let c011 = hash_lattice_3d(ix, iy + 1, iz + 1, seed);
    let c111 = hash_lattice_3d(ix + 1, iy + 1, iz + 1, seed);

    let x00 = lerp_f64(c000, c100, ux);
    let x10 = lerp_f64(c010, c110, ux);
    let x01 = lerp_f64(c001, c101, ux);
    let x11 = lerp_f64(c011, c111, ux);

    let y0 = lerp_f64(x00, x10, uy);
    let y1 = lerp_f64(x01, x11, uy);
    lerp_f64(y0, y1, uz)
}

/// Smooth deterministic 3D value noise in [-1.0, 1.0] with feature size `scale` metres.
pub fn value_noise_3d(p: Vec3, scale: f64, seed: i64) -> f64 {
    let inv = 1.0 / scale;
    let s1 = seed as u64;
    let s2 = s1.wrapping_add(0x517c_c1b7_2722_0a95);
    let n1 = single_octave_value_noise_3d(p.x * inv, p.y * inv, p.z * inv, s1);
    let n2 = single_octave_value_noise_3d(
        p.x * inv * 2.0 + 17.3,
        p.y * inv * 2.0 + 31.7,
        p.z * inv * 2.0 + 11.1,
        s2,
    );
    (0.78 * n1 + 0.22 * n2).clamp(-1.0, 1.0)
}

/// Axis-aligned bounding box in asset space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub fn from_points(points: &[Vec3]) -> Self {
        debug_assert!(!points.is_empty());
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut min_z = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        let mut max_z = f64::NEG_INFINITY;

        for p in points {
            if p.x < min_x {
                min_x = p.x;
            }
            if p.y < min_y {
                min_y = p.y;
            }
            if p.z < min_z {
                min_z = p.z;
            }
            if p.x > max_x {
                max_x = p.x;
            }
            if p.y > max_y {
                max_y = p.y;
            }
            if p.z > max_z {
                max_z = p.z;
            }
        }

        Self {
            min: Vec3::new(min_x, min_y, min_z),
            max: Vec3::new(max_x, max_y, max_z),
        }
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            min: Vec3::new(
                self.min.x.min(other.min.x),
                self.min.y.min(other.min.y),
                self.min.z.min(other.min.z),
            ),
            max: Vec3::new(
                self.max.x.max(other.max.x),
                self.max.y.max(other.max.y),
                self.max.z.max(other.max.z),
            ),
        }
    }

    #[inline]
    pub fn center(self) -> Vec3 {
        Vec3::new(
            0.5 * (self.min.x + self.max.x),
            0.5 * (self.min.y + self.max.y),
            0.5 * (self.min.z + self.max.z),
        )
    }

    /// (width along X, height along Y, depth along Z)
    #[inline]
    pub fn size(self) -> (f64, f64, f64) {
        (
            clean_zero(self.max.x - self.min.x),
            clean_zero(self.max.y - self.min.y),
            clean_zero(self.max.z - self.min.z),
        )
    }

    pub fn at(self, anchor: Anchor) -> Vec3 {
        let c = self.center();
        let x = match anchor.x {
            AxisPos::Min => self.min.x,
            AxisPos::Mid => c.x,
            AxisPos::Max => self.max.x,
        };
        let y = match anchor.y {
            AxisPos::Min => self.min.y,
            AxisPos::Mid => c.y,
            AxisPos::Max => self.max.y,
        };
        let z = match anchor.z {
            AxisPos::Min => self.min.z,
            AxisPos::Mid => c.z,
            AxisPos::Max => self.max.z,
        };
        Vec3::new(x, y, z)
    }

    /// Axis gaps (gx, gy, gz) between two AABBs (0 if overlapping on that axis).
    pub fn axis_gaps(self, other: Self) -> (f64, f64, f64) {
        let gx = (self.min.x - other.max.x).max(other.min.x - self.max.x).max(0.0);
        let gy = (self.min.y - other.max.y).max(other.min.y - self.max.y).max(0.0);
        let gz = (self.min.z - other.max.z).max(other.min.z - self.max.z).max(0.0);
        (gx, gy, gz)
    }

    /// True if boxes overlap or are within `tolerance` on every axis.
    pub fn touches(self, other: Self, tolerance: f64) -> bool {
        let (gx, gy, gz) = self.axis_gaps(other);
        let limit = tolerance + 1e-9;
        gx <= limit && gy <= limit && gz <= limit
    }

    /// Euclidean distance between two AABBs (0 if overlapping).
    pub fn distance_to(self, other: Self) -> f64 {
        let (gx, gy, gz) = self.axis_gaps(other);
        (gx * gx + gy * gy + gz * gz).sqrt()
    }

    /// Euclidean distance from a point to this AABB (0 if inside or on boundary).
    pub fn distance_to_point(self, p: Vec3) -> f64 {
        let dx = (self.min.x - p.x).max(p.x - self.max.x).max(0.0);
        let dy = (self.min.y - p.y).max(p.y - self.max.y).max(0.0);
        let dz = (self.min.z - p.z).max(p.z - self.max.z).max(0.0);
        (dx * dx + dy * dy + dz * dz).sqrt()
    }

    /// Squared Euclidean distance between two AABBs.
    pub fn distance_sq_to(self, other: Self) -> f64 {
        let (gx, gy, gz) = self.axis_gaps(other);
        gx * gx + gy * gy + gz * gz
    }
}

/// Six named directions from the asset's own point of view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
    Front,
    Back,
}

impl Direction {
    pub const ALL_NAMES: [&'static str; 6] = ["up", "down", "left", "right", "front", "back"];

    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "up" => Ok(Self::Up),
            "down" => Ok(Self::Down),
            "left" => Ok(Self::Left),
            "right" => Ok(Self::Right),
            "front" => Ok(Self::Front),
            "back" => Ok(Self::Back),
            _ => {
                let suggestion = suggest_direction(s);
                Err(format!(
                    "about: invalid direction {s:?}; valid directions are 'up', 'down', 'left', 'right', 'front', 'back' (did you mean '{suggestion}'?)"
                ))
            }
        }
    }

    pub fn unit_vec(self) -> Vec3 {
        match self {
            Self::Up => Vec3::new(0.0, 1.0, 0.0),
            Self::Down => Vec3::new(0.0, -1.0, 0.0),
            Self::Left => Vec3::new(1.0, 0.0, 0.0),
            Self::Right => Vec3::new(-1.0, 0.0, 0.0),
            Self::Front => Vec3::new(0.0, 0.0, 1.0),
            Self::Back => Vec3::new(0.0, 0.0, -1.0),
        }
    }

    pub fn parse_for_arg(arg_name: &str, s: &str) -> Result<Self, String> {
        match s {
            "up" => Ok(Self::Up),
            "down" => Ok(Self::Down),
            "left" => Ok(Self::Left),
            "right" => Ok(Self::Right),
            "front" => Ok(Self::Front),
            "back" => Ok(Self::Back),
            _ => {
                let suggestion = suggest_direction(s);
                Err(format!(
                    "{arg_name}: invalid direction {s:?}; valid directions are 'up', 'down', 'left', 'right', 'front', 'back' (did you mean '{suggestion}'?)"
                ))
            }
        }
    }

    /// Return the direction word if `v` matches one of the 6 cardinal unit vectors within tolerance.
    pub fn name_from_unit_vec(v: Vec3) -> Option<&'static str> {
        let v = v.normalize();
        const ALL: [(Direction, &str); 6] = [
            (Direction::Up, "up"),
            (Direction::Down, "down"),
            (Direction::Left, "left"),
            (Direction::Right, "right"),
            (Direction::Front, "front"),
            (Direction::Back, "back"),
        ];
        for (dir, name) in ALL {
            if v.dot(dir.unit_vec()) > 1.0 - 1e-6 {
                return Some(name);
            }
        }
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxisPos {
    Min,
    Mid,
    Max,
}

/// A named point on an axis-aligned bounding box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Anchor {
    pub x: AxisPos,
    pub y: AxisPos,
    pub z: AxisPos,
}

impl Anchor {
    pub const CENTER: Self = Self {
        x: AxisPos::Mid,
        y: AxisPos::Mid,
        z: AxisPos::Mid,
    };

    pub fn parse(s: &str) -> Result<Self, String> {
        if s == "center" || s == "centre" {
            return Ok(Self::CENTER);
        }

        if s.is_empty() {
            return Err(
                "anchor: invalid anchor ''; valid forms are 'center' (or 'centre'), or 1 to 3 words from top/bottom, left/right, front/back joined by '_' in any order (did you mean 'center'?)"
                    .to_string(),
            );
        }

        let mut x: Option<AxisPos> = None;
        let mut y: Option<AxisPos> = None;
        let mut z: Option<AxisPos> = None;

        let tokens: Vec<&str> = s.split('_').collect();
        let mut bad_reason: Option<String> = None;

        for &tok in &tokens {
            match tok {
                "top" => {
                    if y.is_some() {
                        bad_reason = Some(
                            "duplicate up/down word (choose at most one of 'top' or 'bottom')"
                                .to_string(),
                        );
                        break;
                    }
                    y = Some(AxisPos::Max);
                }
                "bottom" => {
                    if y.is_some() {
                        bad_reason = Some(
                            "duplicate up/down word (choose at most one of 'top' or 'bottom')"
                                .to_string(),
                        );
                        break;
                    }
                    y = Some(AxisPos::Min);
                }
                "left" => {
                    if x.is_some() {
                        bad_reason = Some(
                            "duplicate left/right word (choose at most one of 'left' or 'right')"
                                .to_string(),
                        );
                        break;
                    }
                    x = Some(AxisPos::Max);
                }
                "right" => {
                    if x.is_some() {
                        bad_reason = Some(
                            "duplicate left/right word (choose at most one of 'left' or 'right')"
                                .to_string(),
                        );
                        break;
                    }
                    x = Some(AxisPos::Min);
                }
                "front" => {
                    if z.is_some() {
                        bad_reason = Some(
                            "duplicate front/back word (choose at most one of 'front' or 'back')"
                                .to_string(),
                        );
                        break;
                    }
                    z = Some(AxisPos::Max);
                }
                "back" => {
                    if z.is_some() {
                        bad_reason = Some(
                            "duplicate front/back word (choose at most one of 'front' or 'back')"
                                .to_string(),
                        );
                        break;
                    }
                    z = Some(AxisPos::Min);
                }
                _ => {
                    bad_reason = Some(format!("unknown token {tok:?}"));
                    break;
                }
            }
        }

        if let Some(reason) = bad_reason {
            let suggestion = suggest_anchor(s);
            return Err(format!(
                "anchor: invalid anchor {s:?} ({reason}); valid forms are 'center' (or 'centre'), or 1 to 3 words from top/bottom, left/right, front/back joined by '_' in any order (did you mean '{suggestion}'?)"
            ));
        }

        Ok(Self {
            x: x.unwrap_or(AxisPos::Mid),
            y: y.unwrap_or(AxisPos::Mid),
            z: z.unwrap_or(AxisPos::Mid),
        })
    }
}

/// sRGB color parsed from `#rrggbb` or `#rgb`, optionally carrying a palette entry name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub hex: String,
    pub name: Option<String>,
}

impl Color {
    pub fn parse(s: &str) -> Result<Self, String> {
        Self::parse_with_name(s, None)
    }

    pub fn parse_named(name: String, s: &str) -> Result<Self, String> {
        if name.trim().is_empty() {
            return Err(format!(
                "palette: invalid colour name {name:?}; must be a non-empty string"
            ));
        }
        Self::parse_with_name(s, Some(name))
    }

    fn parse_with_name(s: &str, name: Option<String>) -> Result<Self, String> {
        let Some(rest) = s.strip_prefix('#') else {
            return Err(format!(
                "color: invalid color {s:?}; expected sRGB hex string '#rrggbb' or '#rgb' (e.g. '#7a5230' or '#a50')"
            ));
        };

        let (r, g, b) = match rest.len() {
            3 => {
                let bytes = rest.as_bytes();
                let r = hex_nibble(bytes[0]).ok_or_else(|| bad_color_msg(s))?;
                let g = hex_nibble(bytes[1]).ok_or_else(|| bad_color_msg(s))?;
                let b = hex_nibble(bytes[2]).ok_or_else(|| bad_color_msg(s))?;
                (r * 17, g * 17, b * 17)
            }
            6 => {
                let bytes = rest.as_bytes();
                let r = hex_byte(bytes[0], bytes[1]).ok_or_else(|| bad_color_msg(s))?;
                let g = hex_byte(bytes[2], bytes[3]).ok_or_else(|| bad_color_msg(s))?;
                let b = hex_byte(bytes[4], bytes[5]).ok_or_else(|| bad_color_msg(s))?;
                (r, g, b)
            }
            _ => return Err(bad_color_msg(s)),
        };

        let hex = format!("#{r:02x}{g:02x}{b:02x}");
        Ok(Self {
            r,
            g,
            b,
            hex,
            name,
        })
    }

    pub fn to_linear_rgb(&self) -> [f32; 3] {
        [
            srgb_u8_to_linear(self.r),
            srgb_u8_to_linear(self.g),
            srgb_u8_to_linear(self.b),
        ]
    }

    pub fn material_name(&self) -> String {
        if let Some(ref n) = self.name {
            n.clone()
        } else {
            format!("color_{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        }
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.hex)
    }
}

/// Named collection of sRGB colors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Palette {
    pub name: Option<String>,
    pub entries: Vec<(String, Color)>,
}

impl Palette {
    pub fn new(name: Option<String>, raw_entries: Vec<(String, String)>) -> Result<Self, String> {
        if raw_entries.is_empty() {
            return Err("palette: must define at least one named colour".to_string());
        }
        let mut entries = Vec::with_capacity(raw_entries.len());
        for (k, v) in raw_entries {
            if entries.iter().any(|(existing, _): &(String, Color)| existing == &k) {
                return Err(format!("palette: duplicate colour name {k:?}"));
            }
            let color = Color::parse_named(k.clone(), &v)?;
            entries.push((k, color));
        }
        Ok(Self { name, entries })
    }

    pub fn from_json_str(json_str: &str, source: &str) -> Result<Self, String> {
        let value: serde_json::Value = serde_json::from_str(json_str)
            .map_err(|e| format!("palette: failed to parse JSON in {source:?}: {e}"))?;
        let Some(obj) = value.as_object() else {
            return Err(format!(
                "palette: JSON in {source:?} must be an object mapping names to hex strings or {{\"name\": ..., \"colors\": {{...}}}}"
            ));
        };

        let (pal_name, colors_obj) = if let Some(colors_val) = obj.get("colors") {
            let Some(colors_map) = colors_val.as_object() else {
                return Err(format!(
                    "palette: 'colors' in {source:?} must be an object mapping names to hex strings"
                ));
            };
            let pal_name = match obj.get("name") {
                None | Some(serde_json::Value::Null) => None,
                Some(serde_json::Value::String(s)) => Some(s.clone()),
                Some(other) => {
                    return Err(format!(
                        "palette: 'name' in {source:?} must be a string, got {other}"
                    ));
                }
            };
            (pal_name, colors_map)
        } else {
            (None, obj)
        };

        let mut raw = Vec::with_capacity(colors_obj.len());
        for (k, v) in colors_obj {
            let Some(hex_s) = v.as_str() else {
                return Err(format!(
                    "palette: colour {k:?} in {source:?} must be a hex string, got {v}"
                ));
            };
            raw.push((k.clone(), hex_s.to_string()));
        }
        Self::new(pal_name, raw)
    }

    pub fn get(&self, key: &str) -> Result<&Color, String> {
        if let Some((_, c)) = self.entries.iter().find(|(k, _)| k == key) {
            return Ok(c);
        }
        let names: Vec<&str> = self.entries.iter().map(|(k, _)| k.as_str()).collect();
        let listed = names
            .iter()
            .map(|n| format!("'{n}'"))
            .collect::<Vec<_>>()
            .join(", ");
        let suggestion = suggest_from_candidates(key, &names);
        Err(format!(
            "palette: unknown colour {key:?}; available colours are {listed} (did you mean '{suggestion}'?)"
        ))
    }

    pub fn contains_name(&self, key: &str) -> bool {
        self.entries.iter().any(|(k, _)| k == key)
    }

    /// True if `color` belongs to this palette.
    pub fn contains_color(&self, color: &Color) -> bool {
        if let Some(ref cname) = color.name {
            self.entries
                .iter()
                .any(|(k, c)| k == cname && c.hex == color.hex)
        } else {
            self.entries.iter().any(|(_, c)| c.hex == color.hex)
        }
    }
}

fn bad_color_msg(s: &str) -> String {
    format!(
        "color: invalid color {s:?}; expected sRGB hex string '#rrggbb' or '#rgb' with hex digits 0-9, a-f (e.g. '#7a5230' or '#a50')"
    )
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn hex_byte(hi: u8, lo: u8) -> Option<u8> {
    Some((hex_nibble(hi)? << 4) | hex_nibble(lo)?)
}

#[inline]
pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
pub fn srgb_u8_to_linear(v: u8) -> f32 {
    static LUT: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    let table = LUT.get_or_init(|| {
        let mut t = [0.0_f32; 256];
        for (i, slot) in t.iter_mut().enumerate() {
            *slot = srgb_to_linear(i as f32 / 255.0);
        }
        t
    });
    table[v as usize]
}

#[inline]
pub fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.0031308 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

#[inline]
pub fn linear_to_srgb_u8(c: f32) -> u8 {
    (linear_to_srgb(c) * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Fast 4096-entry LUT linear->sRGB8 conversion (exact to <= 0.5/255, zero `powf` calls).
#[inline]
pub fn linear_to_srgb_u8_fast(c: f32) -> u8 {
    static LUT: std::sync::OnceLock<[u8; 4097]> = std::sync::OnceLock::new();
    let table = LUT.get_or_init(|| {
        let mut t = [0_u8; 4097];
        for (i, slot) in t.iter_mut().enumerate() {
            let lin = i as f32 / 4096.0;
            *slot = (linear_to_srgb(lin) * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        t
    });
    let idx = (c.clamp(0.0, 1.0) * 4096.0 + 0.5) as usize;
    table[idx.min(4096)]
}

pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0; b.len() + 1];

    for (i, &ca) in a.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j + 1] + 1)
                .min(curr[j] + 1)
                .min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

pub fn suggest_from_candidates<'a>(input: &str, candidates: &[&'a str]) -> &'a str {
    let lower = input.trim().to_ascii_lowercase();
    let mut best = candidates[0];
    let mut best_dist = usize::MAX;
    for &cand in candidates {
        let d = levenshtein(&lower, &cand.to_ascii_lowercase());
        if d < best_dist {
            best_dist = d;
            best = cand;
        }
    }
    best
}

pub fn suggest_direction(input: &str) -> &'static str {
    let lower = input.trim().to_ascii_lowercase();
    match lower.as_str() {
        "top" | "y" | "+y" | "above" | "higher" => return "up",
        "bottom" | "bot" | "-y" | "below" | "lower" => return "down",
        "x" | "+x" => return "left",
        "-x" => return "right",
        "forward" | "fwd" | "z" | "+z" => return "front",
        "backward" | "rear" | "behind" | "-z" => return "back",
        _ => {}
    }
    suggest_from_candidates(&lower, &Direction::ALL_NAMES)
}

fn suggest_anchor(input: &str) -> String {
    let lower = input.trim().to_ascii_lowercase().replace(['-', ' '], "_");
    if lower.is_empty() || lower == "mid" || lower == "middle" || lower == "origin" {
        return "center".to_string();
    }

    let raw_tokens: Vec<&str> = lower.split('_').filter(|t| !t.is_empty()).collect();
    if !raw_tokens.is_empty() && raw_tokens.len() <= 3 {
        let anchor_words = ["top", "bottom", "left", "right", "front", "back"];
        let mut y_tok: Option<&str> = None;
        let mut x_tok: Option<&str> = None;
        let mut z_tok: Option<&str> = None;
        let mut saw_center = false;

        for tok in &raw_tokens {
            let mapped = match *tok {
                "center" | "centre" | "mid" | "middle" => {
                    saw_center = true;
                    continue;
                }
                "up" => "top",
                "down" | "bot" | "base" => "bottom",
                "forward" | "fwd" => "front",
                "backward" | "rear" => "back",
                other => {
                    let mut best = anchor_words[0];
                    let mut best_d = usize::MAX;
                    for &w in &anchor_words {
                        let d = levenshtein(other, w);
                        if d < best_d {
                            best_d = d;
                            best = w;
                        }
                    }
                    if best_d <= 3 {
                        best
                    } else {
                        continue;
                    }
                }
            };
            match mapped {
                "top" | "bottom" => {
                    if y_tok.is_none() {
                        y_tok = Some(mapped);
                    }
                }
                "left" | "right" => {
                    if x_tok.is_none() {
                        x_tok = Some(mapped);
                    }
                }
                "front" | "back" => {
                    if z_tok.is_none() {
                        z_tok = Some(mapped);
                    }
                }
                _ => {}
            }
        }

        let mut parts = Vec::new();
        if let Some(t) = y_tok {
            parts.push(t);
        }
        if let Some(t) = z_tok {
            parts.push(t);
        }
        if let Some(t) = x_tok {
            parts.push(t);
        }
        if !parts.is_empty() {
            return parts.join("_");
        }
        if saw_center {
            return "center".to_string();
        }
    }

    let mut candidates = vec!["center".to_string()];
    let ys = [None, Some("top"), Some("bottom")];
    let zs = [None, Some("front"), Some("back")];
    let xs = [None, Some("left"), Some("right")];
    for y in ys {
        for z in zs {
            for x in xs {
                let mut parts = Vec::new();
                if let Some(t) = y {
                    parts.push(t);
                }
                if let Some(t) = z {
                    parts.push(t);
                }
                if let Some(t) = x {
                    parts.push(t);
                }
                if !parts.is_empty() {
                    candidates.push(parts.join("_"));
                }
            }
        }
    }

    let mut best = candidates[0].clone();
    let mut best_dist = usize::MAX;
    for cand in candidates {
        let d = levenshtein(&lower, &cand);
        if d < best_dist {
            best_dist = d;
            best = cand;
        }
    }
    best
}

/// Right-hand unit quaternion [x, y, z, w] for rotation about unit `axis` by `degrees`.
pub fn quat_from_axis_angle_deg(axis: Vec3, degrees: f64) -> [f32; 4] {
    let a = axis.normalize();
    let half = (degrees.to_radians()) * 0.5;
    let s = half.sin();
    let c = half.cos();
    [
        clean_zero_f32((a.x * s) as f32),
        clean_zero_f32((a.y * s) as f32),
        clean_zero_f32((a.z * s) as f32),
        clean_zero_f32(c as f32),
    ]
}

/// Shortest-arc unit quaternion [x, y, z, w] rotating local +Y (0, 1, 0) onto unit `facing`.
pub fn quat_from_up_to_dir(facing: Vec3) -> [f32; 4] {
    let v = facing.normalize();
    let dot = v.y; // (0, 1, 0) . v
    if dot > 1.0 - 1e-9 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    if dot < -1.0 + 1e-9 {
        // 180 degrees about +X rotates +Y -> -Y.
        return [1.0, 0.0, 0.0, 0.0];
    }
    // cross((0, 1, 0), v) = (v.z, 0, -v.x)
    let qx = v.z;
    let qy = 0.0;
    let qz = -v.x;
    let qw = 1.0 + dot;
    let inv = 1.0 / (qx * qx + qy * qy + qz * qz + qw * qw).sqrt();
    [
        clean_zero_f32((qx * inv) as f32),
        clean_zero_f32((qy * inv) as f32),
        clean_zero_f32((qz * inv) as f32),
        clean_zero_f32((qw * inv) as f32),
    ]
}

/// Squared minimum distance from point `p` to 3D triangle `(a, b, c)` (Ericson, RTCD 5.1.5).
pub fn point_triangle_dist_sq(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> f64 {
    let ab = b.sub(a);
    let ac = c.sub(a);
    let ap = p.sub(a);
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return ap.length_sq();
    }

    let bp = p.sub(b);
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return bp.length_sq();
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        let closest = a.add(ab.scale(v));
        return p.sub(closest).length_sq();
    }

    let cp = p.sub(c);
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return cp.length_sq();
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        let closest = a.add(ac.scale(w));
        return p.sub(closest).length_sq();
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let closest = b.add(c.sub(b).scale(w));
        return p.sub(closest).length_sq();
    }

    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let closest = a.add(ab.scale(v)).add(ac.scale(w));
    p.sub(closest).length_sq()
}

/// Squared minimum distance between 3D line segments `p1-q1` and `p2-q2` (Ericson, RTCD 5.1.9).
pub fn segment_segment_dist_sq(p1: Vec3, q1: Vec3, p2: Vec3, q2: Vec3) -> f64 {
    const EPS: f64 = 1e-12;
    let d1 = q1.sub(p1);
    let d2 = q2.sub(p2);
    let r = p1.sub(p2);
    let a = d1.dot(d1);
    let e = d2.dot(d2);
    let f = d2.dot(r);

    let (s, t) = if a <= EPS && e <= EPS {
        (0.0, 0.0)
    } else if a <= EPS {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = d1.dot(r);
        if e <= EPS {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let mut s = if denom != 0.0 {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };

    let c1 = p1.add(d1.scale(s));
    let c2 = p2.add(d2.scale(t));
    c1.sub(c2).length_sq()
}

/// True if 3D segment `(p0, p1)` intersects triangle `(a, b, c)` (Möller–Trumbore).
pub fn segment_intersects_triangle(p0: Vec3, p1: Vec3, a: Vec3, b: Vec3, c: Vec3) -> bool {
    const EPS: f64 = 1e-10;
    let dir = p1.sub(p0);
    let e1 = b.sub(a);
    let e2 = c.sub(a);
    let h = dir.cross(e2);
    let det = e1.dot(h);
    if det.abs() < EPS {
        return false;
    }
    let inv_det = 1.0 / det;
    let s = p0.sub(a);
    let u = inv_det * s.dot(h);
    if !(-EPS..=1.0 + EPS).contains(&u) {
        return false;
    }
    let q = s.cross(e1);
    let v = inv_det * dir.dot(q);
    if v < -EPS || u + v > 1.0 + EPS {
        return false;
    }
    let t = inv_det * e2.dot(q);
    (-EPS..=1.0 + EPS).contains(&t)
}

/// Exact squared minimum Euclidean distance between two 3D triangles.
pub fn triangle_triangle_dist_sq(t1: [Vec3; 3], t2: [Vec3; 3]) -> f64 {
    // 1. Piercing intersection test: any edge of t1 intersects t2 or vice versa.
    for i in 0..3 {
        let j = (i + 1) % 3;
        if segment_intersects_triangle(t1[i], t1[j], t2[0], t2[1], t2[2]) {
            return 0.0;
        }
        if segment_intersects_triangle(t2[i], t2[j], t1[0], t1[1], t1[2]) {
            return 0.0;
        }
    }

    // 2. Vertex-to-triangle distances (6 pairs)
    let mut best = f64::INFINITY;
    for p in &t1 {
        let d = point_triangle_dist_sq(*p, t2[0], t2[1], t2[2]);
        if d < best {
            best = d;
        }
    }
    for p in &t2 {
        let d = point_triangle_dist_sq(*p, t1[0], t1[1], t1[2]);
        if d < best {
            best = d;
        }
    }

    // 3. Edge-to-edge distances (9 pairs)
    for i in 0..3 {
        let i2 = (i + 1) % 3;
        for j in 0..3 {
            let j2 = (j + 1) % 3;
            let d = segment_segment_dist_sq(t1[i], t1[i2], t2[j], t2[j2]);
            if d < best {
                best = d;
            }
        }
    }

    best.max(0.0)
}

#[inline]
fn orient2d(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> f64 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

#[inline]
fn on_segment_2d(a: (f64, f64), b: (f64, f64), p: (f64, f64)) -> bool {
    const EPS: f64 = 1e-10;
    p.0 >= a.0.min(b.0) - EPS
        && p.0 <= a.0.max(b.0) + EPS
        && p.1 >= a.1.min(b.1) - EPS
        && p.1 <= a.1.max(b.1) + EPS
}

fn segments_intersect_2d(
    a: (f64, f64),
    b: (f64, f64),
    c: (f64, f64),
    d: (f64, f64),
) -> bool {
    const EPS: f64 = 1e-11;
    let o1 = orient2d(a, b, c);
    let o2 = orient2d(a, b, d);
    let o3 = orient2d(c, d, a);
    let o4 = orient2d(c, d, b);

    if ((o1 > EPS && o2 < -EPS) || (o1 < -EPS && o2 > EPS))
        && ((o3 > EPS && o4 < -EPS) || (o3 < -EPS && o4 > EPS))
    {
        return true;
    }
    if o1.abs() <= EPS && on_segment_2d(a, b, c) {
        return true;
    }
    if o2.abs() <= EPS && on_segment_2d(a, b, d) {
        return true;
    }
    if o3.abs() <= EPS && on_segment_2d(c, d, a) {
        return true;
    }
    if o4.abs() <= EPS && on_segment_2d(c, d, b) {
        return true;
    }
    false
}

/// Validate a 2D simple polygon (either winding, convex or concave), reject self-intersections
/// naming the crossing edges, normalize to CCW winding, centre at (0, 0), and triangulate via
/// ear clipping into `n - 2` CCW triangles.
pub fn validate_and_triangulate_polygon(
    outline: &[(f64, f64)],
) -> Result<(Vec<(f64, f64)>, Vec<[usize; 3]>), String> {
    let n = outline.len();
    if n < 3 {
        return Err(format!(
            "outline: got {n} point(s); must contain at least 3 (left, up) points"
        ));
    }

    for (i, &(x, y)) in outline.iter().enumerate() {
        if !x.is_finite() || !y.is_finite() {
            return Err(format!(
                "outline[{i}]: invalid point ({x}, {y}); coordinates must be finite numbers"
            ));
        }
    }

    // Reject zero-length edges
    for i in 0..n {
        let j = (i + 1) % n;
        let dx = outline[j].0 - outline[i].0;
        let dy = outline[j].1 - outline[i].1;
        if dx * dx + dy * dy <= 1e-18 {
            return Err(format!(
                "outline: duplicate consecutive points at edge {i} (vertex {i} and vertex {j} are both {:?})",
                outline[i]
            ));
        }
    }

    // Check every pair of edges for self-intersection / fold-back overlap
    for i in 0..n {
        let i1 = (i + 1) % n;
        for j in (i + 1)..n {
            let j1 = (j + 1) % n;
            let adjacent = j == i1 || (i == 0 && j == n - 1);
            if adjacent {
                // Reject 180-degree collinear fold-back
                let (shared, p_a, p_b) = if j == i1 {
                    (outline[i1], outline[i], outline[j1])
                } else {
                    (outline[0], outline[1], outline[n - 1])
                };
                if orient2d(shared, p_a, p_b).abs() <= 1e-11 {
                    let va = (p_a.0 - shared.0, p_a.1 - shared.1);
                    let vb = (p_b.0 - shared.0, p_b.1 - shared.1);
                    if va.0 * vb.0 + va.1 * vb.1 > 0.0 {
                        return Err(format!(
                            "outline: self-intersecting polygon; adjacent edge {i} overlaps edge {j}"
                        ));
                    }
                }
                continue;
            }
            if segments_intersect_2d(outline[i], outline[i1], outline[j], outline[j1]) {
                return Err(format!(
                    "outline: self-intersecting polygon; edge {i} ({:?} -> {:?}) crosses edge {j} ({:?} -> {:?})",
                    outline[i], outline[i1], outline[j], outline[j1]
                ));
            }
        }
    }

    // Compute signed area and normalize to CCW winding
    let mut area2 = 0.0;
    for i in 0..n {
        let j = (i + 1) % n;
        area2 += outline[i].0 * outline[j].1 - outline[j].0 * outline[i].1;
    }
    if area2.abs() <= 1e-12 {
        return Err("outline: polygon has zero area (all points are collinear)".to_string());
    }

    let mut pts: Vec<(f64, f64)> = if area2 < 0.0 {
        outline.iter().rev().copied().collect()
    } else {
        outline.to_vec()
    };

    // Centre 2D bounding box at (0, 0)
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for &(x, y) in &pts {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    let cx = 0.5 * (min_x + max_x);
    let cy = 0.5 * (min_y + max_y);
    for p in &mut pts {
        p.0 = clean_zero(p.0 - cx);
        p.1 = clean_zero(p.1 - cy);
    }

    // Ear clipping triangulation -> exact n - 2 CCW triangles
    let mut active: Vec<usize> = (0..n).collect();
    let mut tris: Vec<[usize; 3]> = Vec::with_capacity(n - 2);

    while active.len() > 3 {
        let m = active.len();
        let mut clipped = false;

        // Pass 1: strictly convex ear; Pass 2: allow collinear ear if needed.
        for allow_collinear in [false, true] {
            for idx in 0..m {
                let prev = active[(idx + m - 1) % m];
                let curr = active[idx];
                let next = active[(idx + 1) % m];
                let a = pts[prev];
                let b = pts[curr];
                let c = pts[next];

                let o = orient2d(a, b, c);
                if (!allow_collinear && o <= 1e-12) || (allow_collinear && o < -1e-12) {
                    continue;
                }

                // Check no other active vertex is inside or on boundary of triangle (a, b, c)
                let mut contains_other = false;
                for &other in &active {
                    if other == prev || other == curr || other == next {
                        continue;
                    }
                    let p = pts[other];
                    if point_in_triangle_2d(p, a, b, c) {
                        contains_other = true;
                        break;
                    }
                }
                if !contains_other {
                    tris.push([prev, curr, next]);
                    active.remove(idx);
                    clipped = true;
                    break;
                }
            }
            if clipped {
                break;
            }
        }

        if !clipped {
            return Err("outline: failed to triangulate polygon".to_string());
        }
    }

    tris.push([active[0], active[1], active[2]]);
    Ok((pts, tris))
}

#[inline]
fn point_in_triangle_2d(p: (f64, f64), a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> bool {
    const EPS: f64 = 1e-11;
    let o1 = orient2d(a, b, p);
    let o2 = orient2d(b, c, p);
    let o3 = orient2d(c, a, p);
    o1 >= -EPS && o2 >= -EPS && o3 >= -EPS
}
