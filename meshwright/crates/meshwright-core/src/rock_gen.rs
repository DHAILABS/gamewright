//! Procedural natural rock generator (`mw.rock(...)`).
//!
//! Runs the full Natural Stone Workflow in one deterministic call:
//! 1. Watertight geodesic icosphere (zero polar pinching, zero rotational symmetry bias).
//! 2. Seeded multi-lobe asymmetric massing tailored by `RockKind` (`boulder`, `slab`, `outcrop`,
//!    `cobble`, `pebble`).
//! 3. `roundness`-bevelled cleavage planes (`facets`) producing natural broken rock faces without
//!    turning the stone into a sharp-edged crystal.
//! 4. Flared ground-contact skirt whenever `sink > 0` so the stone enters the ground with zero
//!    undercut and sits cleanly at `y = -sink .. height`.
//! 5. Two-scale 3D displacement (`smooth` lumps + `ridged`/`cellular`/`layered` crags) on a high-res
//!    sculpt (~5k tris), reduced via watertight QEM to `budget`, with `bake_from(high)` attached
//!    and automatic far-form metadata ready.

use std::collections::HashMap;
use std::f64::consts::TAU;

use crate::material::{BaseMaterial, MaterialSpec};
use crate::math::{value_noise_3d, Color, Mat3, RigidTransform, Vec3};
use crate::reduce::simplify_triangles_qem;
use crate::rock::{cellular_noise_3d, layered_noise_3d, quantize_pos, ridged_noise_3d};
use crate::scene::{
    derive_seed, validate_finite, validate_non_negative_finite, validate_positive_finite, ChipRole,
    Part, PartKind, Primitive, Triangle,
};
use crate::smooth::compute_smooth_normals;
use crate::outline::OutlineOverride;
use crate::toon::DetailTag;
use crate::uv::box_project_tri;

/// Natural rock archetype for `mw.rock(..., kind=...)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RockKind {
    #[default]
    Boulder,
    Slab,
    Outcrop,
    Cobble,
    Pebble,
}

impl RockKind {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "boulder" => Ok(Self::Boulder),
            "slab" => Ok(Self::Slab),
            "outcrop" => Ok(Self::Outcrop),
            "cobble" => Ok(Self::Cobble),
            "pebble" => Ok(Self::Pebble),
            _ => Err(format!(
                "kind: unknown rock kind {raw:?}; valid kinds are 'boulder', 'slab', 'outcrop', 'cobble', 'pebble'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Boulder => "boulder",
            Self::Slab => "slab",
            Self::Outcrop => "outcrop",
            Self::Cobble => "cobble",
            Self::Pebble => "pebble",
        }
    }

    /// Default `(roundness, facets, crags)` knobs for each archetype.
    pub fn default_knobs(self) -> (f64, usize, f64) {
        match self {
            Self::Boulder => (0.55, 5, 0.48),
            Self::Slab => (0.28, 7, 0.42),
            Self::Outcrop => (0.24, 8, 0.72),
            Self::Cobble => (0.78, 2, 0.18),
            Self::Pebble => (0.90, 0, 0.08),
        }
    }
}

/// Parameters for `mw.rock(...)`.
#[derive(Debug, Clone)]
pub struct RockParams {
    pub width: f64,
    pub height: f64,
    pub depth: Option<f64>,
    pub seed: Option<i64>,
    pub kind: RockKind,
    pub sink: f64,
    pub budget: usize,
    pub roundness: Option<f64>,
    pub facets: Option<usize>,
    pub crags: Option<f64>,
    pub color: Option<Color>,
    pub material: Option<MaterialSpec>,
    pub name: Option<String>,
    pub far_budget: Option<usize>,
}

#[inline]
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

struct RockRng(u64);

impl RockRng {
    fn new(seed: i64) -> Self {
        Self(splitmix64((seed as u64) ^ 0xA24B_AED4_963E_E407))
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = splitmix64(self.0);
        self.0
    }

    fn f01(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) * (1.0 / ((1_u64 << 53) as f64))
    }

    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.f01()
    }

    fn unit_vec(&mut self) -> Vec3 {
        let z = self.range(-1.0, 1.0);
        let a = self.range(0.0, TAU);
        let r = (1.0 - z * z).max(0.0).sqrt();
        Vec3::new(r * a.cos(), z, r * a.sin())
    }
}

#[inline]
fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    if (e1 - e0).abs() <= 1e-12 {
        return if x >= e1 { 1.0 } else { 0.0 };
    }
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Polynomial smooth minimum: behaves like `min(a, b)` with a `C1` fillet of half-width `k`.
#[inline]
fn smin(a: f64, b: f64, k: f64) -> f64 {
    if k <= 1e-9 {
        return a.min(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

/// Build a strictly watertight geodesic unit icosphere with `levels` midpoint subdivisions.
/// Level 3 = 1,280 tris (642 verts), Level 4 = 5,120 tris (2,562 verts).
fn build_icosphere(levels: u32) -> (Vec<Vec3>, Vec<[usize; 3]>) {
    let phi = (1.0 + 5.0_f64.sqrt()) * 0.5;
    let raw = [
        (-1.0, phi, 0.0),
        (1.0, phi, 0.0),
        (-1.0, -phi, 0.0),
        (1.0, -phi, 0.0),
        (0.0, -1.0, phi),
        (0.0, 1.0, phi),
        (0.0, -1.0, -phi),
        (0.0, 1.0, -phi),
        (phi, 0.0, -1.0),
        (phi, 0.0, 1.0),
        (-phi, 0.0, -1.0),
        (-phi, 0.0, 1.0),
    ];
    let mut verts: Vec<Vec3> = raw
        .iter()
        .map(|&(x, y, z)| Vec3::new(x, y, z).normalize())
        .collect();
    let mut faces: Vec<[usize; 3]> = vec![
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    // Guarantee outward CCW winding on every base face.
    for f in &mut faces {
        let e1 = verts[f[1]].sub(verts[f[0]]);
        let e2 = verts[f[2]].sub(verts[f[0]]);
        let c = verts[f[0]].add(verts[f[1]]).add(verts[f[2]]);
        if e1.cross(e2).dot(c) < 0.0 {
            f.swap(1, 2);
        }
    }

    for _ in 0..levels {
        let mut mid_cache: HashMap<(usize, usize), usize> = HashMap::with_capacity(faces.len() * 2);
        let mut next_faces = Vec::with_capacity(faces.len() * 4);
        let mut get_mid = |a: usize, b: usize, verts: &mut Vec<Vec3>| -> usize {
            let key = if a < b { (a, b) } else { (b, a) };
            if let Some(&idx) = mid_cache.get(&key) {
                return idx;
            }
            let m = verts[a].add(verts[b]).normalize();
            let idx = verts.len();
            verts.push(m);
            mid_cache.insert(key, idx);
            idx
        };
        for f in faces {
            let m01 = get_mid(f[0], f[1], &mut verts);
            let m12 = get_mid(f[1], f[2], &mut verts);
            let m20 = get_mid(f[2], f[0], &mut verts);
            next_faces.push([f[0], m01, m20]);
            next_faces.push([f[1], m12, m01]);
            next_faces.push([f[2], m20, m12]);
            next_faces.push([m01, m12, m20]);
        }
        faces = next_faces;
    }

    (verts, faces)
}

fn compute_vertex_normals(verts: &[Vec3], faces: &[[usize; 3]]) -> Vec<Vec3> {
    let mut acc = vec![Vec3::ZERO; verts.len()];
    for &[i0, i1, i2] in faces {
        let e1 = verts[i1].sub(verts[i0]);
        let e2 = verts[i2].sub(verts[i0]);
        let n = e1.cross(e2);
        acc[i0] = acc[i0].add(n);
        acc[i1] = acc[i1].add(n);
        acc[i2] = acc[i2].add(n);
    }
    for n in &mut acc {
        let l = n.length();
        *n = if l > 1e-12 {
            n.scale(1.0 / l)
        } else {
            Vec3::new(0.0, 1.0, 0.0)
        };
    }
    acc
}

fn faces_to_triangles(verts: &[Vec3], faces: &[[usize; 3]]) -> Vec<Triangle> {
    let mut tris = Vec::with_capacity(faces.len());
    for &[i0, i1, i2] in faces {
        let v = [verts[i0], verts[i1], verts[i2]];
        let e1 = v[1].sub(v[0]);
        let e2 = v[2].sub(v[0]);
        let raw_n = e1.cross(e2);
        let len = raw_n.length();
        let n = if len > 1e-12 {
            raw_n.scale(1.0 / len)
        } else {
            Vec3::new(0.0, 1.0, 0.0)
        };
        let uv = box_project_tri(v, n);
        tris.push(Triangle {
            v,
            normal: n,
            v_normals: [n, n, n],
            color_idx: 0,
            vertex_colors: None,
            uv,
            texture_idx: None,
            chip_role: ChipRole::None,
        });
    }
    tris
}

/// Measure rotational asymmetry of a rock's horizontal cross-sections in `[0, 1]`.
/// Samples multiple horizontal slices (`20%..75%` of above-ground height) around 36 azimuth bins
/// and returns the maximum relative radial deviation `(r_max - r_min) / r_mean` (plus centroid
/// drift). A pure lathe / sphere scores `~0.0`; a natural asymmetric rock scores `>= 0.20`.
pub fn measure_rotational_asymmetry(tris: &[Triangle]) -> f64 {
    if tris.is_empty() {
        return 0.0;
    }
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for t in tris {
        for &v in &t.v {
            min_y = min_y.min(v.y);
            max_y = max_y.max(v.y);
        }
    }
    let visible_lo = min_y.max(0.0);
    let span_y = (max_y - visible_lo).max(1e-4);

    const BINS: usize = 24;
    let mut best_asym = 0.0_f64;
    for &frac in &[0.25_f64, 0.45, 0.65] {
        let y_mid = visible_lo + span_y * frac;
        let mut pts_xz: Vec<(f64, f64)> = Vec::new();
        for t in tris {
            for &(a, b) in &[(t.v[0], t.v[1]), (t.v[1], t.v[2]), (t.v[2], t.v[0])] {
                let da = a.y - y_mid;
                let db = b.y - y_mid;
                if (da <= 0.0 && db >= 0.0) || (da >= 0.0 && db <= 0.0) {
                    let denom = b.y - a.y;
                    if denom.abs() > 1e-9 {
                        let s = ((y_mid - a.y) / denom).clamp(0.0, 1.0);
                        pts_xz.push((a.x + (b.x - a.x) * s, a.z + (b.z - a.z) * s));
                    }
                }
            }
        }
        if pts_xz.len() < 12 {
            continue;
        }
        // Center on this slice's own centroid so pure vertical tilt doesn't inflate asymmetry.
        let mut scx = 0.0;
        let mut scz = 0.0;
        for &(x, z) in &pts_xz {
            scx += x;
            scz += z;
        }
        scx /= pts_xz.len() as f64;
        scz /= pts_xz.len() as f64;
        let mut bin_sum = [0.0_f64; BINS];
        let mut bin_n = [0_usize; BINS];
        for &(x, z) in &pts_xz {
            let dx = x - scx;
            let dz = z - scz;
            let r = dx.hypot(dz);
            let ang = dz.atan2(dx).rem_euclid(TAU);
            let bi = ((ang / TAU) * (BINS as f64)).floor() as usize % BINS;
            bin_sum[bi] += r;
            bin_n[bi] += 1;
        }
        let valid: Vec<f64> = (0..BINS)
            .filter(|&i| bin_n[i] > 0)
            .map(|i| bin_sum[i] / (bin_n[i] as f64))
            .collect();
        if valid.len() >= 12 {
            let r_min = valid.iter().copied().fold(f64::INFINITY, f64::min);
            let r_max = valid.iter().copied().fold(0.0_f64, f64::max);
            let r_mean = valid.iter().sum::<f64>() / (valid.len() as f64);
            if r_mean > 1e-6 {
                let asym = (r_max - r_min) / r_mean;
                if asym > best_asym {
                    best_asym = asym;
                }
            }
        }
    }
    best_asym
}

/// Geometric diagnostics around the ground crossing `y = 0` for a sunk boulder.
#[derive(Debug, Clone, Copy)]
pub struct GroundContactMetrics {
    /// Mean flank slope angle in degrees from horizontal (0° = flat, 90° = vertical wall,
    /// > 90° = undercut). A natural grounded field boulder sits well under 75°.
    pub mean_slope_deg: f64,
    /// Maximum inward radius tuck (undercut) in metres moving downward from `y = +0.10 m` to `y = 0`.
    pub max_undercut_m: f64,
    /// Maximum abrupt slope change (degrees) across adjacent vertical bands in `y ∈ [0.02, 0.28]`
    /// (a horizontal crease ring shows up as a large uniform jump across azimuths).
    pub mean_ring_crease_deg: f64,
}

/// Measure flank slope at `y = 0`, undercut below `y = 0.10`, and any horizontal crease ring
/// around `y ∈ [0.02, 0.28]` by intersecting triangles with horizontal slices.
pub fn measure_ground_contact_profile(tris: &[Triangle]) -> GroundContactMetrics {
    const BINS: usize = 24;
    let slice_radii = |y_cut: f64| -> [Option<f64>; BINS] {
        let mut pts = Vec::new();
        for t in tris {
            for &(a, b) in &[(t.v[0], t.v[1]), (t.v[1], t.v[2]), (t.v[2], t.v[0])] {
                let da = a.y - y_cut;
                let db = b.y - y_cut;
                if (da <= 0.0 && db >= 0.0) || (da >= 0.0 && db <= 0.0) {
                    let denom = b.y - a.y;
                    if denom.abs() > 1e-9 {
                        let s = ((y_cut - a.y) / denom).clamp(0.0, 1.0);
                        pts.push((a.x + (b.x - a.x) * s, a.z + (b.z - a.z) * s));
                    }
                }
            }
        }
        let mut out = [None; BINS];
        if pts.is_empty() {
            return out;
        }
        let mut sums = [0.0_f64; BINS];
        let mut cnts = [0_usize; BINS];
        for &(x, z) in &pts {
            let r = x.hypot(z);
            let ang = z.atan2(x).rem_euclid(TAU);
            let bi = ((ang / TAU) * (BINS as f64)).floor() as usize % BINS;
            sums[bi] += r;
            cnts[bi] += 1;
        }
        for i in 0..BINS {
            if cnts[i] > 0 {
                out[i] = Some(sums[i] / (cnts[i] as f64));
            }
        }
        out
    };

    // Sample vertical levels from y = 0.00 up to y = 0.28 every 4 cm
    let ys = [0.00_f64, 0.04, 0.08, 0.12, 0.16, 0.20, 0.24, 0.28];
    let rings: Vec<[Option<f64>; BINS]> = ys.iter().map(|&y| slice_radii(y)).collect();

    // 1. Mean flank slope at y = 0 (between y = 0.00 and y = 0.08)
    let mut slope_sum = 0.0_f64;
    let mut slope_cnt = 0_usize;
    let mut max_undercut = 0.0_f64;
    for b in 0..BINS {
        if let (Some(r0), Some(r2)) = (rings[0][b], rings[2][b]) {
            let dr = r0 - r2; // positive means wider at ground (sloping outward)
            let dy = ys[2] - ys[0];
            let angle = dy.atan2(dr).to_degrees(); // 0..90 outward, >90 undercut
            slope_sum += angle;
            slope_cnt += 1;
            if dr < 0.0 {
                max_undercut = max_undercut.max(-dr);
            }
        }
        if let (Some(r0), Some(r1)) = (rings[0][b], rings[1][b]) {
            if r0 < r1 {
                max_undercut = max_undercut.max(r1 - r0);
            }
        }
    }
    let mean_slope_deg = if slope_cnt > 0 {
        slope_sum / (slope_cnt as f64)
    } else {
        90.0
    };

    // 2. Horizontal crease ring detector: for each interior height level k (y = 0.04 .. 0.24),
    //    compute the signed average slope jump across all azimuths at that exact height.
    //    A true horizontal crease ring bends ALL azimuths in the same direction at one height!
    let mut worst_ring_jump = 0.0_f64;
    for k in 1..(ys.len() - 1) {
        let mut signed_jump_sum = 0.0_f64;
        let mut n = 0_usize;
        for b in 0..BINS {
            if let (Some(ra), Some(rm), Some(rb)) = (rings[k - 1][b], rings[k][b], rings[k + 1][b])
            {
                let a_lo = (ys[k] - ys[k - 1]).atan2(ra - rm).to_degrees();
                let a_hi = (ys[k + 1] - ys[k]).atan2(rm - rb).to_degrees();
                signed_jump_sum += a_lo - a_hi;
                n += 1;
            }
        }
        if n >= 12 {
            let mean_ring_jump = (signed_jump_sum / (n as f64)).abs();
            if mean_ring_jump > worst_ring_jump {
                worst_ring_jump = mean_ring_jump;
            }
        }
    }

    GroundContactMetrics {
        mean_slope_deg,
        max_undercut_m: max_undercut,
        mean_ring_crease_deg: worst_ring_jump,
    }
}

/// Orthographic front/left above-ground silhouette measurements for a boulder.
#[derive(Debug, Clone, Copy)]
pub struct BoulderSilhouetteMetrics {
    /// Width of the above-ground front (XY) silhouette at 80% of visible height, divided by its
    /// widest horizontal width (`>= 0.40` for a broad-shouldered boulder; `~0.20` for a cone).
    pub width_at_80_frac_front: f64,
    /// Width of the above-ground left (ZY) silhouette at 80% of visible height, divided by its
    /// widest horizontal width.
    pub width_at_80_frac_left: f64,
}

/// Measure above-ground silhouette fullness at 80% height in front (XY) and left (ZY) views.
pub fn measure_boulder_silhouette_metrics(tris: &[Triangle]) -> BoulderSilhouetteMetrics {
    let mut max_y = 0.0_f64;
    for t in tris {
        for &v in &t.v {
            max_y = max_y.max(v.y);
        }
    }
    let span_at = |y_cut: f64, use_z: bool| -> f64 {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for t in tris {
            for &(a, b) in &[(t.v[0], t.v[1]), (t.v[1], t.v[2]), (t.v[2], t.v[0])] {
                let da = a.y - y_cut;
                let db = b.y - y_cut;
                if (da <= 0.0 && db >= 0.0) || (da >= 0.0 && db <= 0.0) {
                    let denom = b.y - a.y;
                    let coord = if denom.abs() > 1e-9 {
                        let s = ((y_cut - a.y) / denom).clamp(0.0, 1.0);
                        if use_z {
                            a.z + (b.z - a.z) * s
                        } else {
                            a.x + (b.x - a.x) * s
                        }
                    } else if use_z {
                        a.z
                    } else {
                        a.x
                    };
                    lo = lo.min(coord);
                    hi = hi.max(coord);
                }
            }
        }
        if hi > lo {
            hi - lo
        } else {
            0.0
        }
    };

    let mut max_w_front = 1e-6_f64;
    let mut max_w_left = 1e-6_f64;
    for step in 0..=20 {
        let y = (step as f64 / 20.0) * max_y;
        max_w_front = max_w_front.max(span_at(y, false));
        max_w_left = max_w_left.max(span_at(y, true));
    }
    let y80 = 0.80 * max_y;
    BoulderSilhouetteMetrics {
        width_at_80_frac_front: span_at(y80, false) / max_w_front,
        width_at_80_frac_left: span_at(y80, true) / max_w_left,
    }
}

/// Rasterize above-ground triangles (`y >= 0`) onto a deterministic binary ortho mask (XY or ZY)
/// over shared world bounds `[min_h, max_h] × [0, max_y]`, returning `(iou_front, iou_left)`.
pub fn measure_outline_pair_iou(tris_a: &[Triangle], tris_b: &[Triangle]) -> (f64, f64) {
    const RES: usize = 96;
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_z = f64::INFINITY;
    let mut max_z = f64::NEG_INFINITY;
    let mut max_y = 0.0_f64;
    for tris in [tris_a, tris_b] {
        for t in tris {
            for &v in &t.v {
                min_x = min_x.min(v.x);
                max_x = max_x.max(v.x);
                min_z = min_z.min(v.z);
                max_z = max_z.max(v.z);
                max_y = max_y.max(v.y);
            }
        }
    }
    let half_x = min_x.abs().max(max_x.abs()).max(0.05) * 1.04;
    let half_z = min_z.abs().max(max_z.abs()).max(0.05) * 1.04;
    let top_y = (max_y * 1.04).max(0.05);

    let raster = |tris: &[Triangle], use_z: bool, half_h: f64| -> Vec<bool> {
        let mut mask = vec![false; RES * RES];
        for t in tris {
            let p0 = (if use_z { t.v[0].z } else { t.v[0].x }, t.v[0].y);
            let p1 = (if use_z { t.v[1].z } else { t.v[1].x }, t.v[1].y);
            let p2 = (if use_z { t.v[2].z } else { t.v[2].x }, t.v[2].y);
            if p0.1 < 0.0 && p1.1 < 0.0 && p2.1 < 0.0 {
                continue;
            }
            let to_px = |p: (f64, f64)| -> (f64, f64) {
                (
                    ((p.0 + half_h) / (2.0 * half_h)) * (RES as f64),
                    (p.1 / top_y) * (RES as f64),
                )
            };
            let q0 = to_px(p0);
            let q1 = to_px(p1);
            let q2 = to_px(p2);
            let bx0 = q0.0.min(q1.0).min(q2.0).floor().max(0.0) as usize;
            let bx1 = (q0.0.max(q1.0).max(q2.0).ceil() as isize).clamp(0, (RES - 1) as isize) as usize;
            let by0 = q0.1.min(q1.1).min(q2.1).floor().max(0.0) as usize;
            let by1 = (q0.1.max(q1.1).max(q2.1).ceil() as isize).clamp(0, (RES - 1) as isize) as usize;
            let area = (q1.0 - q0.0) * (q2.1 - q0.1) - (q1.1 - q0.1) * (q2.0 - q0.0);
            if area.abs() < 1e-9 {
                continue;
            }
            let sign = area.signum();
            for py in by0..=by1 {
                let cy = py as f64 + 0.5;
                for px in bx0..=bx1 {
                    let cx = px as f64 + 0.5;
                    let w0 = ((q1.0 - q0.0) * (cy - q0.1) - (q1.1 - q0.1) * (cx - q0.0)) * sign;
                    let w1 = ((q2.0 - q1.0) * (cy - q1.1) - (q2.1 - q1.1) * (cx - q1.0)) * sign;
                    let w2 = ((q0.0 - q2.0) * (cy - q2.1) - (q0.1 - q2.1) * (cx - q2.0)) * sign;
                    if w0 >= -1e-6 && w1 >= -1e-6 && w2 >= -1e-6 {
                        mask[py * RES + px] = true;
                    }
                }
            }
        }
        mask
    };

    let iou_of = |a: &[bool], b: &[bool]| -> f64 {
        let mut inter = 0_usize;
        let mut uni = 0_usize;
        for (&pa, &pb) in a.iter().zip(b.iter()) {
            if pa && pb {
                inter += 1;
            }
            if pa || pb {
                uni += 1;
            }
        }
        if uni == 0 {
            1.0
        } else {
            inter as f64 / uni as f64
        }
    };

    let fa = raster(tris_a, false, half_x);
    let fb = raster(tris_b, false, half_x);
    let la = raster(tris_a, true, half_z);
    let lb = raster(tris_b, true, half_z);
    (iou_of(&fa, &fb), iou_of(&la, &lb))
}

/// Build a complete natural rock `Part` (`mw.rock(...)`).
pub fn build_rock_part(params: RockParams, build_seed: i64) -> Result<Part, String> {
    validate_positive_finite("width", params.width)?;
    validate_positive_finite("height", params.height)?;
    validate_non_negative_finite("sink", params.sink)?;
    if params.budget < 16 {
        return Err(format!(
            "budget: invalid value {}; must be at least 16 triangles",
            params.budget
        ));
    }
    let (def_round, def_facets, def_crags) = params.kind.default_knobs();
    let roundness = match params.roundness {
        Some(r) => {
            validate_finite("roundness", r)?;
            if !(0.0..=1.0).contains(&r) {
                return Err(format!("roundness: invalid value {r}; must be in [0.0, 1.0]"));
            }
            r
        }
        None => def_round,
    };
    let facets = params.facets.unwrap_or(def_facets);
    if facets > 24 {
        return Err(format!(
            "facets: invalid value {facets}; must be between 0 and 24"
        ));
    }
    let crags = match params.crags {
        Some(c) => {
            validate_finite("crags", c)?;
            if !(0.0..=1.0).contains(&c) {
                return Err(format!("crags: invalid value {c}; must be in [0.0, 1.0]"));
            }
            c
        }
        None => def_crags,
    };

    let label = params.name.as_deref().unwrap_or("rock");
    let eff_seed = params
        .seed
        .unwrap_or_else(|| derive_seed(build_seed, label, 0x524F_434B_u64));
    let mut rng = RockRng::new(eff_seed);

    let depth = match params.depth {
        Some(d) => {
            validate_positive_finite("depth", d)?;
            d
        }
        None => {
            let ratio = match params.kind {
                RockKind::Slab => rng.range(0.74, 0.92),
                RockKind::Outcrop => rng.range(0.60, 0.80),
                RockKind::Boulder => rng.range(0.76, 0.90),
                RockKind::Cobble => rng.range(0.72, 0.88),
                RockKind::Pebble => rng.range(0.68, 0.84),
            };
            params.width * ratio
        }
    };

    let sink = params.sink;
    let total_h = params.height + sink;
    let diag = (params.width * params.width + total_h * total_h + depth * depth).sqrt();

    // Choose high-res icosphere resolution: level 4 (5,120 tris) for detailed rocks so `bake_from`
    // captures crisp two-scale relief; level 3 (1,280 tris) only for tiny low-budget pebbles.
    let hi_levels = if params.kind == RockKind::Pebble && params.budget <= 120 {
        3
    } else {
        4
    };
    let (mut verts, faces) = build_icosphere(hi_levels);

    // -----------------------------------------------------------------------
    // 1. Seeded asymmetric multi-lobe low-bellied massing
    //    Shape the mass ITSELF so a sunk boulder has:
    //    - Widest girth at or just below y = 0, outward-sloping flanks (< 75° from horizontal),
    //      zero undercut and zero crease ring.
    //    - Full rounded shoulders & broad rounded crown (width at 80% height >= 40% of max width).
    //    - Four distinct seeded boulder archetypes (0: elongated whaleback erratic, 1: leaning
    //      hunched boulder, 2: sheared boulder with bold broken flat face, 3: saddled twin-hump)
    //      so seeds 0..3 differ unmistakably in plan and profile while keeping exact requested height.
    // -----------------------------------------------------------------------
    let boulder_arch = if params.kind == RockKind::Boulder {
        Some(eff_seed.rem_euclid(4) as usize)
    } else {
        None
    };

    // Archetype-tuned plan proportions & orientation so seeds visibly differ in front & left views
    // while staying close to requested `(width, depth)` and matching `params.height` exactly.
    let (eff_w, eff_d, yaw) = match boulder_arch {
        Some(0) => (
            params.width * rng.range(1.06, 1.11),
            depth * rng.range(0.94, 0.99),
            rng.range(-16.0, 16.0),
        ),
        Some(1) => (
            params.width * rng.range(0.89, 0.94),
            depth * rng.range(1.06, 1.11),
            rng.range(70.0, 110.0),
        ),
        Some(2) => (
            params.width * rng.range(0.94, 0.99),
            depth * rng.range(0.97, 1.02),
            rng.range(20.0, 44.0),
        ),
        Some(_) => (
            params.width * rng.range(1.08, 1.13),
            depth * rng.range(0.79, 0.84),
            rng.range(-18.0, 18.0),
        ),
        None => (params.width, depth, rng.range(0.0, 360.0)),
    };
    let rot_y = Mat3::from_axis_angle_deg(Vec3::new(0.0, 1.0, 0.0), yaw);

    struct Lobe {
        dir: Vec3,
        amp: f64,
        power: f64,
    }
    // Slabs keep slice 12b's tabular, planar-bedded shape exactly: every slice 12c boulder change
    // below (lobes, flare, curved broken faces, crag and joint depth) is skipped for `kind="slab"`,
    // drawing the same random numbers in the same order as 12b did.
    let slab = params.kind == RockKind::Slab;
    let lobe_count = 4_usize;
    let mut lobes = Vec::with_capacity(lobe_count);
    for i in 0..lobe_count {
        let base_ang = (i as f64) * (TAU / lobe_count as f64) + rng.range(-0.42, 0.42);
        let elev = match (i, slab) {
            (0, true) => rng.range(0.18, 0.52),
            (1, true) => rng.range(-0.22, 0.08),
            (2, true) => rng.range(-0.08, 0.28),
            (_, true) => rng.range(-0.28, 0.04),
            (0, false) => rng.range(0.14, 0.44),  // broad off-center upper shoulder hump
            (1, false) => rng.range(-0.18, 0.12), // broad low haunch
            (2, false) => rng.range(-0.04, 0.30), // chunky mid-flank lump
            (_, false) => rng.range(-0.22, 0.08), // opposite grounding foot lobe
        };
        let dir = Vec3::new(
            base_ang.cos() * elev.cos(),
            elev.sin(),
            base_ang.sin() * elev.cos(),
        )
        .normalize();
        let amp_base = match params.kind {
            RockKind::Boulder => rng.range(0.15, 0.25),
            RockKind::Slab => rng.range(0.14, 0.26),
            RockKind::Outcrop => rng.range(0.18, 0.32),
            RockKind::Cobble => rng.range(0.11, 0.20),
            RockKind::Pebble => rng.range(0.07, 0.14),
        };
        let (amp, power) = if slab {
            (amp_base * (1.10 - 0.30 * roundness), rng.range(1.6, 2.6))
        } else {
            (amp_base * (1.10 - 0.28 * roundness), rng.range(1.6, 2.5))
        };
        lobes.push(Lobe { dir, amp, power });
    }

    let (skew_lim, skew_mul) = if slab { (0.18, 1.12 - 0.30 * roundness) } else { (0.16, 1.10 - 0.28 * roundness) };
    let skew_x = rng.range(-skew_lim, skew_lim) * skew_mul;
    let skew_z = rng.range(-skew_lim, skew_lim) * skew_mul;
    let (crown_shift_x, crown_shift_z) = match boulder_arch {
        // 0: off-center broad whaleback dome (+X, -Z)
        Some(0) => (rng.range(0.32, 0.40), rng.range(-0.32, -0.22)),
        // 1: sturdy leaning hunched shoulder boulder (+Z)
        Some(1) => (rng.range(-0.14, 0.14), rng.range(0.36, 0.46)),
        // 2: chunky broad-shouldered erratic (-X, -Z)
        Some(2) => (rng.range(-0.32, -0.22), rng.range(-0.32, -0.22)),
        // 3: saddled twin-humped erratic (+Z, wide across X)
        Some(_) => (rng.range(-0.12, 0.12), rng.range(0.28, 0.38)),
        None if slab => (rng.range(-0.22, 0.22), rng.range(-0.22, 0.22)),
        None => (rng.range(-0.20, 0.20), rng.range(-0.20, 0.20)),
    };
    let pinch_ang = rng.range(0.0, TAU);
    let pinch_axis = Vec3::new(pinch_ang.cos(), 0.0, pinch_ang.sin());
    let pinch_str = if slab {
        rng.range(0.10, 0.22) * (1.08 - 0.28 * roundness)
    } else {
        rng.range(0.08, 0.16) * (1.06 - 0.28 * roundness)
    };
    // Twin-humped top saddle for Archetype 3 (distinct silhouette while spanning wide at 80% height).
    // Boulder-only values; slabs draw the same count so later draws stay in step.
    let saddle_offset = rng.range(-0.10, 0.12);
    let saddle_depth = rng.range(0.19, 0.24);
    let saddle_width = rng.range(0.24, 0.32);
    let saddle_tilt = rng.range(-0.07, 0.07);
    // Subtle bedding tilt for slabs & outcrops (2°..6°)
    let bed_tilt_x = rng.range(-0.08, 0.08);
    let bed_tilt_z = rng.range(-0.08, 0.08);

    let lump_seed = eff_seed.wrapping_add(101);
    let sink_frac = (sink / total_h.max(1e-4)).clamp(0.0, 0.45);
    // Widest girth sits at `y_belly_frac` of total height: right below y = 0 when sunk!
    let y_belly_u = if sink > 1e-4 {
        -0.52 + 0.12 * (1.0 - (sink_frac * 2.5).min(1.0))
    } else {
        -0.30
    };

    for v in &mut verts {
        let u = *v; // unit sphere direction
        let r_xy = u.x.hypot(u.z);
        let (ax, az) = if r_xy > 1e-8 {
            (u.x / r_xy, u.z / r_xy)
        } else {
            (1.0, 0.0)
        };

        // Plan-view and 3D multi-lobe smooth asymmetry (keeps low frequency silky smooth).
        // Whenever `sink > 0`, flatten the vertical sample coordinate below ground entry so upper
        // shoulder lobes NEVER bulge out over y = 0 and create a pinched/perched undercut!
        let u_asym = if sink > 1e-4 && !slab {
            let uy_eff = smoothstep(-0.12, 0.36, u.y) * u.y.max(0.0);
            Vec3::new(ax, uy_eff, az).normalize()
        } else {
            u
        };
        let mut r_asym = 1.0_f64;
        for lobe in &lobes {
            let d = u_asym.dot(lobe.dir).max(0.0);
            r_asym += lobe.amp * d.powf(lobe.power);
        }
        let macro_n = value_noise_3d(u_asym.scale(1.35), 1.10, lump_seed);
        r_asym += macro_n * (if slab { 0.14 } else { 0.15 } - 0.04 * roundness);
        let p_dot = u_asym.dot(pinch_axis);
        if p_dot > 0.0 {
            r_asym *= 1.0 - pinch_str * p_dot * p_dot;
        }

        // Kind-specific smooth vertical & radial dome/slab profile:
        let p = match params.kind {
            RockKind::Boulder | RockKind::Outcrop => {
                // Broad-shouldered rounded field boulder / outcrop dome with outward ground flare:
                // - `shoulder_dome(h) = (1 - h^3.4)^0.34` keeps full chunky shoulders all the way
                //   to 80% height (`width_at_80 >= 50%` of widest in BOTH front and left views at
                //   every proportion `h/w ∈ [0.5, 1.0]`, NEVER a peak or cone) and rounds smoothly
                //   over a broad crown.
                // - Localized outward ground flare `(1 + k*(1-h)^3.8) / (1 + k)` (`k = 0.22`)
                //   flares the base cleanly outward into `y = 0` in every view (`mean_slope < 75°`,
                //   zero undercut) without squeezing the upper shoulders inward.
                // - Below y = 0: C¹ quadratic continuation widening down to widest buried girth at
                //   `y_belly_m = -0.58 * sink`, then closing smoothly to `-sink`.
                let is_outcrop = params.kind == RockKind::Outcrop;
                let batter_k = if is_outcrop { 0.28 } else { 0.26 };
                let batter_pow = 4.0_f64;
                let batter_slope0 = (batter_k * batter_pow) / (1.0 + batter_k);
                let y_belly_m = if sink > 1e-4 {
                    -sink * 0.58
                } else {
                    params.height * 0.14
                };
                let (h_px, mut y_out, r_prof) = if u.y >= y_belly_u {
                    let t = ((u.y - y_belly_u) / (1.0 - y_belly_u)).clamp(0.0, 1.0);
                    let y_rel = y_belly_m + (params.height - y_belly_m) * t;
                    let y_above01 = ((y_rel.max(0.0)) / params.height.max(1e-4)).clamp(0.0, 1.0);
                    let r_val = if y_rel >= 0.0 {
                        let dome_pow = if boulder_arch == Some(2) { 3.9 } else { 3.6 };
                        let shoulder_dome = (1.0 - y_above01.powf(dome_pow)).max(0.0).powf(0.32);
                        let ground_batter = (1.0 + batter_k * (1.0 - y_above01).powf(batter_pow))
                            / (1.0 + batter_k);
                        shoulder_dome * ground_batter
                    } else {
                        // C¹ continuation across y = 0 down to widest buried girth at y_belly_m
                        let sub = ((0.0 - y_rel) / (-y_belly_m).max(1e-4)).clamp(0.0, 1.0);
                        let delta = 0.5 * batter_slope0 * (-y_belly_m) / params.height.max(1e-4);
                        1.0 + delta * (2.0 * sub - sub * sub)
                    };
                    (y_above01, y_rel, r_val)
                } else {
                    // Buried underside cap strictly below `y_belly_m`: closes cleanly down to -sink.
                    let b = ((y_belly_u - u.y) / (1.0 + y_belly_u).max(1e-4)).clamp(0.0, 1.0);
                    let y_bot_m = if sink > 1e-4 { -sink } else { 0.0 };
                    let y_rel = y_belly_m + (y_bot_m - y_belly_m) * b.powf(0.85);
                    let delta = if sink > 1e-4 {
                        0.5 * batter_slope0 * (-y_belly_m) / params.height.max(1e-4)
                    } else {
                        0.0
                    };
                    let r_belly = 1.0 + delta;
                    let r_cap = r_belly * (1.0 - b * b).max(0.0).sqrt();
                    (0.0, y_rel, r_cap)
                };

                let rad = r_prof * r_asym;
                let mut x = ax * rad;
                let mut z = az * rad;

                // Archetype-specific upper massing (starts strictly above ground entry so
                // ground flare and zero-undercut invariants hold on every seed!):
                let top_w = smoothstep(0.24, 0.90, h_px);
                match boulder_arch {
                    Some(0) => {
                        // Elongated whaleback: broad rounded dome crest shifted off-center
                        // with a gentle shoulder slope on the opposite end (keeps full top width!).
                        x += crown_shift_x * 0.56 * top_w;
                        z += crown_shift_z * 0.36 * top_w;
                        let slope_drop = smoothstep(-0.08, 0.88, -x) * smoothstep(0.45, 0.96, h_px);
                        y_out -= params.height * 0.10 * slope_drop;
                    }
                    Some(1) => {
                        // Sturdy leaning shoulder boulder (broad rounded top leaning above ground entry)
                        let lean_w = smoothstep(0.20, 0.86, h_px);
                        x += crown_shift_x * 0.56 * lean_w + skew_x * 0.24 * lean_w;
                        z += crown_shift_z * 0.62 * lean_w + skew_z * 0.24 * lean_w;
                    }
                    Some(2) => {
                        // Chunky broad-shouldered erratic with contrasting side massing & shoulder step
                        x += crown_shift_x * 0.56 * top_w;
                        z += crown_shift_z * 0.56 * top_w;
                        let step_drop = smoothstep(0.05, 0.88, x) * smoothstep(0.42, 0.95, h_px);
                        y_out -= params.height * 0.12 * step_drop;
                    }
                    Some(_) => {
                        // Broad twin-humped gently saddled erratic: clear top saddle
                        // between two wide rounded domes (preserves >= 55% width at 80% height!).
                        x += crown_shift_x * 0.48 * top_w;
                        z += crown_shift_z * 0.50 * top_w;
                        let along = x + z * 0.22 - saddle_offset;
                        let notch = (-(along / saddle_width).powi(2)).exp();
                        let crown_mask = smoothstep(0.46, 0.94, h_px);
                        y_out -= params.height * saddle_depth * notch * crown_mask;
                        y_out += params.height * saddle_tilt * x.clamp(-1.0, 1.0) * crown_mask;
                    }
                    None => {
                        let shift_mul = if is_outcrop { 0.52 } else { 0.36 };
                        x += crown_shift_x * shift_mul * top_w;
                        z += crown_shift_z * shift_mul * top_w;
                        x += skew_x * 0.20 * top_w;
                        z += skew_z * 0.20 * top_w;
                    }
                }
                let y_norm = ((y_out + sink) / total_h.max(1e-4)) * 2.0 - 1.0;
                Vec3::new(x, y_norm, z)
            }
            RockKind::Slab => {
                // Tabular planar-bedded slab (flat weathered top & bottom beds, steep fractured
                // sides with outward batter — NOT a puffy pillow or dumpling!).
                let sign_y = if u.y >= 0.0 { 1.0 } else { -1.0 };
                let ay = u.y.abs();
                // Flat planar top/bottom beds: vertices with |uy| > 0.35 flatten onto the bedding plane
                let y_flat = sign_y * (1.0 - (1.0 - ay).powf(2.7));
                // Broad tabular footprint with crisp weathered shoulder bevel
                let r_tab = (1.0 - ay.powf(4.2)).max(0.0).powf(0.26);
                // Slight outward batter toward bottom so slab sits heavy & grounded (12b's, also
                // when sunk: a stronger flare rounds the steps into mounds).
                let batter = 1.0 + 0.14 * smoothstep(0.50, -0.60, u.y);
                let rad = r_tab * batter * r_asym;
                let x = ax * rad;
                let z = az * rad;
                // Subtle natural geological bedding tilt
                let y_tilted = y_flat + (x * bed_tilt_x + z * bed_tilt_z) * 0.25;
                Vec3::new(x, y_tilted, z)
            }
            RockKind::Cobble | RockKind::Pebble => {
                // Water-worn oblate field/river stone. When `sink > 0`, flare smoothly outward
                // into `y = 0` with zero pinch/undercut (so a sunk cobble reads as embedded, not
                // perched on a tucked belly); when `sink == 0`, keep a gently flattened resting base.
                let is_peb = params.kind == RockKind::Pebble;
                if sink > 1e-4 {
                    let batter_k = 0.20_f64;
                    let batter_pow = 3.6_f64;
                    let batter_slope0 = (batter_k * batter_pow) / (1.0 + batter_k);
                    let y_belly_m = -sink * 0.58;
                    let (h_px, y_out, r_prof) = if u.y >= y_belly_u {
                        let t = ((u.y - y_belly_u) / (1.0 - y_belly_u)).clamp(0.0, 1.0);
                        let y_rel = y_belly_m + (params.height - y_belly_m) * t;
                        let y_above01 = ((y_rel.max(0.0)) / params.height.max(1e-4)).clamp(0.0, 1.0);
                        let r_val = if y_rel >= 0.0 {
                            let dome = (1.0 - y_above01.powf(3.0)).max(0.0).powf(0.38);
                            let flare = (1.0 + batter_k * (1.0 - y_above01).powf(batter_pow))
                                / (1.0 + batter_k);
                            dome * flare
                        } else {
                            let sub = ((0.0 - y_rel) / (-y_belly_m).max(1e-4)).clamp(0.0, 1.0);
                            let delta = 0.5 * batter_slope0 * (-y_belly_m) / params.height.max(1e-4);
                            1.0 + delta * (2.0 * sub - sub * sub)
                        };
                        (y_above01, y_rel, r_val)
                    } else {
                        let b = ((y_belly_u - u.y) / (1.0 + y_belly_u).max(1e-4)).clamp(0.0, 1.0);
                        let y_rel = y_belly_m + (-sink - y_belly_m) * b.powf(0.85);
                        let delta = 0.5 * batter_slope0 * (-y_belly_m) / params.height.max(1e-4);
                        let r_cap = (1.0 + delta) * (1.0 - b * b).max(0.0).sqrt();
                        (0.0, y_rel, r_cap)
                    };
                    let rad = r_prof * r_asym;
                    let mut x = ax * rad;
                    let mut z = az * rad;
                    let top_w = smoothstep(0.24, 0.88, h_px);
                    x += crown_shift_x * (if is_peb { 0.22 } else { 0.30 }) * top_w;
                    z += crown_shift_z * (if is_peb { 0.22 } else { 0.30 }) * top_w;
                    let y_norm = ((y_out + sink) / total_h.max(1e-4)) * 2.0 - 1.0;
                    Vec3::new(x, y_norm, z)
                } else {
                    let sign_y = if u.y >= 0.0 { 1.0 } else { -1.0 };
                    let ay = u.y.abs();
                    let y_pow = if is_peb { 0.80 } else { 0.72 };
                    let y_flat = sign_y * ay.powf(y_pow);
                    let r_oblate = (1.0 - ay.powf(2.4)).max(0.0).powf(0.42);
                    let batter = 1.0 + 0.08 * smoothstep(0.35, -0.45, u.y);
                    let rad = r_oblate * batter * r_asym;
                    let mut x = ax * rad;
                    let mut z = az * rad;
                    let top_w = smoothstep(-0.2, 0.85, u.y);
                    x += crown_shift_x * (if is_peb { 0.25 } else { 0.35 }) * top_w;
                    z += crown_shift_z * (if is_peb { 0.25 } else { 0.35 }) * top_w;
                    Vec3::new(x, y_flat, z)
                }
            }
        };

        // Rotate horizontally by seeded yaw, then scale to archetype (eff_w, total_h, eff_d)
        let pr = rot_y.mul_vec(p);
        *v = Vec3::new(
            pr.x * (eff_w * 0.5),
            pr.y * (total_h * 0.5),
            pr.z * (eff_d * 0.5),
        );
    }

    // Center & seat to archetype [-sink, height] BEFORE cutting planar cleavage facets so facet
    // normals and cut depths operate in true world-space proportions!
    fit_rock_to_box(&mut verts, eff_w, params.height, eff_d, sink);

    // -----------------------------------------------------------------------
    // 2. Localized, slightly curved, softened-edge broken rock faces
    //    - `facets=` controls EXACTLY how many broken faces are cut (never how big each face is).
    //    - Each broken face is laterally bounded to stay well under 1/3 of the rock's surface
    //      (~7-18%), has gentle natural curvature + subtle fracture step undulation (never one
    //      flat sawn plane), softened weathered edges, and protects the outward ground flare.
    //    Slabs keep 12b's crisp planar side cleavage and spall chips (`cut_slab_cleavage`).
    // -----------------------------------------------------------------------
    if facets > 0 && slab {
        cut_slab_cleavage(&mut verts, &mut rng, facets, roundness, crags, eff_seed);
    } else if facets > 0 {
        let mut planes: Vec<(Vec3, f64, f64, f64, f64)> = Vec::with_capacity(facets);
        let min_cos = if facets <= 4 {
            0.35
        } else if facets <= 8 {
            0.56
        } else {
            0.78
        };

        let mut attempts = 0_usize;
        while planes.len() < facets && attempts < facets * 80 {
            attempts += 1;
            let ang = rng.range(0.0, TAU);
            let ny = match params.kind {
                RockKind::Slab => rng.range(0.06, 0.34),
                RockKind::Boulder => rng.range(0.14, 0.54),
                RockKind::Outcrop => rng.range(0.14, 0.56),
                _ => rng.range(0.18, 0.52),
            };
            let h_xy = (1.0 - ny * ny).max(0.0).sqrt();
            let n = Vec3::new(ang.cos() * h_xy, ny, ang.sin() * h_xy).normalize();
            if planes.iter().all(|(p, _, _, _, _)| p.dot(n) < min_cos) {
                // Individual face depth, lateral radius, curvature, and softened edge bevel are
                // completely independent of `facets=`!
                let base_cut = match params.kind {
                    RockKind::Outcrop => rng.range(0.095, 0.145),
                    RockKind::Slab => rng.range(0.10, 0.16),
                    RockKind::Boulder => rng.range(0.075, 0.125),
                    _ => rng.range(0.055, 0.10),
                };
                let cut = base_cut * (1.08 - 0.30 * roundness);
                // Softened weathered transition around every broken face edge.
                let bev = 0.036 + 0.044 * roundness;
                // Localized patch radius keeps each broken face well under 1/3 of surface (~8-18%).
                let patch_r = rng.range(0.46, 0.62);
                // Slight natural cleavage curvature (gentle convex or shallow conchoidal spall).
                let curve_sign = if rng.f01() < 0.72 { 1.0 } else { -0.65 };
                let curve_k = curve_sign * rng.range(0.045, 0.095);
                planes.push((n, cut, bev, patch_r, curve_k));
            }
        }

        // Compute rock centroid once for lateral patch radius measurement.
        let mut centroid = Vec3::ZERO;
        for &v in &verts {
            centroid = centroid.add(v);
        }
        if !verts.is_empty() {
            centroid = centroid.scale(1.0 / (verts.len() as f64));
        }

        for (pi, &(n, cut_depth, bev_frac, patch_r_frac, curve_k)) in planes.iter().enumerate() {
            let mut d_min = f64::INFINITY;
            let mut d_max = f64::NEG_INFINITY;
            for &v in &verts {
                let d = v.dot(n);
                d_min = d_min.min(d);
                d_max = d_max.max(d);
            }
            let half_span = 0.5 * (d_max - d_min);
            if half_span <= 1e-6 {
                continue;
            }
            let d_cut = d_max - cut_depth * half_span;
            let bevel_k = bev_frac * half_span;
            let r_patch = patch_r_frac * half_span;
            let facet_seed = eff_seed.wrapping_add((pi as i64) * 313 + 701);

            for v in &mut verts {
                let d = v.dot(n);
                let p_rel = v.sub(centroid);
                let d_rel = p_rel.dot(n);
                let r_t = p_rel.sub(n.scale(d_rel)).length();
                let lat_w = 1.0 - smoothstep(r_patch * 0.52, r_patch * 1.04, r_t);
                if lat_w <= 1e-4 {
                    continue;
                }
                // Protect the outward ground flare near y = 0 when sunk so broken faces never
                // pinch or undercut the ground contact line.
                let ground_w = if sink > 1e-4 {
                    smoothstep(0.01, 0.12, v.y)
                } else {
                    1.0
                };
                if ground_w <= 1e-4 {
                    continue;
                }
                // Slight curvature across the face + subtle rocky fracture undulation.
                let curv_off = -curve_k * (r_t * r_t) / half_span.max(0.05);
                let wobble = value_noise_3d(*v, (half_span * 0.42).max(0.04), facet_seed)
                    * (0.022 * half_span * (0.45 + 0.55 * crags));
                let target_d = smin(d, d_cut + curv_off + wobble, bevel_k);
                if target_d < d {
                    *v = v.add(n.scale((target_d - d) * lat_w * ground_w));
                }
            }
        }
    }

    // For tabular slabs, reinforce planar upper & lower bedding planes lightly after side facets
    // so slabs read with real split stone beds instead of rounded pillows.
    if params.kind == RockKind::Slab {
        let (mn, mx) = bounds_of_verts(&verts);
        let h_slab = (mx.y - mn.y).max(1e-4);
        let top_cut = mx.y - h_slab * (0.09 + 0.05 * (1.0 - roundness));
        let bot_cut = mn.y + h_slab * 0.08;
        let bev = h_slab * (0.03 + 0.05 * roundness);
        let bed_n = Vec3::new(bed_tilt_x * 0.4, 1.0, bed_tilt_z * 0.4).normalize();
        let bed_seed = eff_seed.wrapping_add(1301);
        for v in &mut verts {
            let wobble = value_noise_3d(*v, (diag * 0.30).max(0.05), bed_seed) * (h_slab * 0.028);
            let d_top = v.dot(bed_n);
            let t_top = smin(d_top, top_cut + wobble, bev);
            if t_top < d_top {
                *v = v.add(bed_n.scale(t_top - d_top));
            }
            if v.y < bot_cut {
                let t_bot = -smin(-v.y, -bot_cut, bev * 0.8);
                v.y = t_bot;
            }
        }
    }

    // -----------------------------------------------------------------------
    // 3. Crisp geological sculpting on `high`:
    //    - Linear fracture joint cracks (sharp narrow V-grooves across the rock)
    //    - Crisp eroded ridged & terraced spall micro-relief (NO doughy smooth folds!)
    //    - Bedding ledges along side faces of slabs & outcrops
    // -----------------------------------------------------------------------
    let crag_seed = eff_seed.wrapping_add(4099);
    let crack_seed = eff_seed.wrapping_add(6173);
    let strata_seed = eff_seed.wrapping_add(8231);

    // Build 2-3 natural geological joint planes (sharp narrow fracture seams cutting across stone)
    let joint_count = match params.kind {
        RockKind::Boulder | RockKind::Outcrop => 3,
        RockKind::Slab => 2,
        RockKind::Cobble => 1,
        RockKind::Pebble => 0,
    };
    let mut joints: Vec<(Vec3, f64, f64)> = Vec::with_capacity(joint_count);
    for ji in 0..joint_count {
        let jn = rng.unit_vec();
        let offset = rng.range(-0.22, 0.22) * diag;
        let width = if slab {
            diag * rng.range(0.014, 0.024)
        } else {
            diag * rng.range(0.009, 0.015)
        };
        let _ = ji;
        joints.push((jn, offset, width));
    }

    let normals_hi = compute_vertex_normals(&verts, &faces);
    let (amp_crag, amp_joint) = if slab {
        (diag * (0.018 * crags), diag * (0.016 * (0.35 + 0.65 * crags)))
    } else {
        (diag * (0.020 * crags), diag * (0.0075 * (0.35 + 0.65 * crags)))
    };
    let scale_ridge_a = (diag * 0.14).max(0.022);
    let scale_ridge_b = (diag * 0.062).max(0.012);
    let scale_spall = (diag * 0.20).max(0.032);
    let strata_dir = Vec3::new(bed_tilt_x * 0.5, 1.0, bed_tilt_z * 0.5).normalize();

    for (v, n) in verts.iter_mut().zip(normals_hi.iter()) {
        // Fade gently only deep underground (well below y = 0) so the ground crossing is smooth.
        let y_fade = if sink > 1e-4 {
            smoothstep(-sink * 0.92, -sink * 0.35, v.y)
        } else {
            smoothstep(0.0, params.height * 0.06, v.y)
        };

        // Crisp eroded ridged rock detail (sharpened ridges & sharp pitted troughs, NOT soft sine folds)
        let r_a = ridged_noise_3d(*v, scale_ridge_a, crag_seed);
        let r_b = ridged_noise_3d(*v, scale_ridge_b, crag_seed ^ 0x2F11);
        // Quantize cellular field gently into tiny terraced rock spall steps
        let cell = cellular_noise_3d(*v, scale_spall, crack_seed ^ 0x55AA);
        let spall = (cell * 2.2).clamp(-1.0, 1.0);
        let micro_grit = value_noise_3d(*v, (diag * 0.038).max(0.008), crack_seed);

        let rock_field = match params.kind {
            RockKind::Outcrop => {
                let layers = layered_noise_3d(*v, (diag * 0.11).max(0.022), strata_seed, strata_dir);
                0.42 * layers + 0.36 * r_a + 0.24 * r_b + 0.18 * spall + 0.10 * micro_grit
            }
            RockKind::Slab => {
                // Keep planar top & bottom beds crisply flat; carve horizontal bedding steps on sides!
                let side_w = (1.0 - n.y.abs()).clamp(0.0, 1.0).powf(0.7);
                let layers = layered_noise_3d(*v, (diag * 0.095).max(0.020), strata_seed, strata_dir);
                let top_grain = 0.32 * r_b + 0.22 * micro_grit;
                side_w * (0.55 * layers + 0.35 * r_a + 0.20 * spall) + (1.0 - side_w) * top_grain
            }
            RockKind::Boulder => 0.44 * r_a + 0.30 * r_b + 0.22 * spall + 0.14 * micro_grit,
            RockKind::Cobble | RockKind::Pebble => 0.26 * r_b + 0.44 * micro_grit,
        };

        // Carve crisp narrow geological joint fracture lines
        let mut joint_cut = 0.0_f64;
        for (ji, &(jn, j_off, j_w)) in joints.iter().enumerate() {
            let wander = value_noise_3d(*v, (diag * 0.28).max(0.04), crack_seed + (ji as i64) * 97)
                * (diag * 0.055);
            let dist = (v.dot(jn) - j_off + wander).abs();
            let groove = (-((dist / j_w).powi(2))).exp();
            joint_cut = joint_cut.max(groove);
        }

        let joint_fade = if sink > 1e-4 {
            smoothstep(0.02, 0.14, v.y)
        } else {
            y_fade
        };
        let disp = rock_field * amp_crag * y_fade - joint_cut * amp_joint * joint_fade;
        *v = v.add(n.scale(disp));
    }

    // Final exact dimension fit (NO skirt extrusion, NO ring kink!) preserving archetype plan
    // proportions (`eff_w`, `eff_d`) while matching requested `params.height` and `-sink` exactly.
    fit_rock_to_box(&mut verts, eff_w, params.height, eff_d, sink);

    // -----------------------------------------------------------------------
    // 4. Build high-detail mesh, reduce cleanly to `budget`, attach `bake_from(high)`
    // -----------------------------------------------------------------------
    let mut high_tris = faces_to_triangles(&verts, &faces);
    // Crisp crease threshold so planar cleavage edges read cleanly at 2 m while rounded shoulders stay smooth.
    let smooth_crease = (28.0 + 18.0 * roundness).clamp(26.0, 50.0);
    compute_smooth_normals(&mut high_tris, smooth_crease);

    let (eff_color, eff_mat) = match (params.material, params.color) {
        (Some(m), _) => (m.preview_color(), Some(m)),
        (None, Some(c)) => (c, None),
        (None, None) => {
            let m = MaterialSpec::new(
                BaseMaterial::Granite,
                None,
                None,
                None,
                0.20,
                0.15,
                1.0,
                eff_seed,
            )?;
            (m.preview_color(), Some(m))
        }
    };

    let high_part = Part {
        name: Some(format!("{label}_high")),
        kind: PartKind::Rock,
        primitive: Primitive::Baked {
            triangles: high_tris.clone(),
            colors: vec![eff_color.clone()],
            palette_colors: vec![eff_color.clone()],
            textures: Vec::new(),
            has_baked_smooth: true,
            pinch_points: Vec::new(),
            curved_info: Vec::new(),
        },
        color: eff_color.clone(),
        transform: RigidTransform::IDENTITY,
        joint: None,
        texture: None,
        material: eff_mat.clone(),
        baked_materials: Vec::new(),
        baked_tri_materials: Vec::new(),
        from_copy_op: false,
        is_mirrored_copy: false,
        deforms: Vec::new(),
        smooth_crease: Some(smooth_crease),
        skin_binding: None,
        detail_tag: DetailTag::Main,
        outline: OutlineOverride::Inherit,
        glow: None,
        needs_general_unwrap: true,
        is_displaced: true,
        split_volume_ratio: None,
        bake_source: None,
        soft_covers: Vec::new(),
        cover_shell: None,
        baked_meta: None,
        decals: Vec::new(),
        stains: Vec::new(),
        auto_far_budget: None,
        game: crate::scene::PartGameMeta::fresh(),
    };

    let (mut low_tris, _) = if high_tris.len() > params.budget {
        simplify_triangles_qem(&high_tris, &[], params.budget)
    } else {
        (high_tris, Vec::new())
    };
    // Ensure flat/smooth normals are crisp and smooth shading matches high sculpt.
    compute_smooth_normals(&mut low_tris, smooth_crease);

    // Ensure low mesh bottom matches exact -sink (QEM can shift bottom by a sub-mm fraction).
    clamp_bottom_exact(&mut low_tris, -sink);

    let auto_far_budget = match params.far_budget {
        Some(0) => None,
        Some(b) => Some(b.max(24)),
        None => Some((params.budget / 8).clamp(64, 140)),
    };

    Ok(Part {
        name: params.name,
        kind: PartKind::Rock,
        primitive: Primitive::Baked {
            triangles: low_tris,
            colors: vec![eff_color.clone()],
            palette_colors: vec![eff_color.clone()],
            textures: Vec::new(),
            has_baked_smooth: true,
            pinch_points: Vec::new(),
            curved_info: Vec::new(),
        },
        color: eff_color,
        transform: RigidTransform::IDENTITY,
        joint: None,
        texture: None,
        material: eff_mat,
        baked_materials: Vec::new(),
        baked_tri_materials: Vec::new(),
        from_copy_op: false,
        is_mirrored_copy: false,
        deforms: Vec::new(),
        smooth_crease: Some(smooth_crease),
        skin_binding: None,
        detail_tag: DetailTag::Main,
        outline: OutlineOverride::Inherit,
        glow: None,
        needs_general_unwrap: true,
        is_displaced: true,
        split_volume_ratio: None,
        bake_source: Some(Box::new(high_part)),
        soft_covers: Vec::new(),
        cover_shell: None,
        baked_meta: None,
        decals: Vec::new(),
        stains: Vec::new(),
        auto_far_budget,
        game: crate::scene::PartGameMeta::fresh(),
    })
}

/// Center in XZ and scale smoothly to fit the requested visible `(target_w, target_h, target_d)`
/// with bottom at `y = -sink` (no extruded vertical skirt and no ring crease).
fn fit_rock_to_box(
    verts: &mut [Vec3],
    target_w: f64,
    target_h: f64,
    target_d: f64,
    sink: f64,
) {
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_z = f64::INFINITY;
    let mut max_z = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for &v in verts.iter() {
        min_y = min_y.min(v.y);
        max_y = max_y.max(v.y);
    }
    let total_h = target_h + sink;
    let cur_h = (max_y - min_y).max(1e-6);
    let sy = total_h / cur_h;
    // Measure visible XZ extent (above y = -0.005 once vertically seated)
    for &v in verts.iter() {
        let y_seated = (v.y - min_y) * sy - sink;
        if sink <= 1e-4 || y_seated >= -0.005 {
            min_x = min_x.min(v.x);
            max_x = max_x.max(v.x);
            min_z = min_z.min(v.z);
            max_z = max_z.max(v.z);
        }
    }
    if !min_x.is_finite() {
        let (mn, mx) = bounds_of_verts(verts);
        min_x = mn.x;
        max_x = mx.x;
        min_z = mn.z;
        max_z = mx.z;
    }

    let cx = 0.5 * (min_x + max_x);
    let cz = 0.5 * (min_z + max_z);
    let sx = target_w / (max_x - min_x).max(1e-6);
    let sz = target_d / (max_z - min_z).max(1e-6);

    for v in verts.iter_mut() {
        v.x = (v.x - cx) * sx;
        v.z = (v.z - cz) * sz;
        v.y = (v.y - min_y) * sy - sink;
    }
}

fn clamp_bottom_exact(tris: &mut [Triangle], target_min_y: f64) {
    let mut min_y = f64::INFINITY;
    for t in tris.iter() {
        for &v in &t.v {
            min_y = min_y.min(v.y);
        }
    }
    if !min_y.is_finite() {
        return;
    }
    let dy = target_min_y - min_y;
    if dy.abs() > 1e-9 && dy.abs() < 0.05 {
        for t in tris.iter_mut() {
            for v in &mut t.v {
                v.y += dy;
            }
        }
    }
}

/// Slice 12b's planar cleavage for `kind="slab"`: `facets` steep side joint planes plus four small
/// spall chips, each cut flat across the whole slab with a narrow bevel, so the slab stays tabular
/// with crisp split sides (slice 12c's local curved broken faces are for boulders).
fn cut_slab_cleavage(
    verts: &mut [Vec3],
    rng: &mut RockRng,
    facets: usize,
    roundness: f64,
    crags: f64,
    eff_seed: i64,
) {
    let mut planes: Vec<(Vec3, f64, f64)> = Vec::with_capacity(facets + 4);
    let min_cos = if facets <= 6 { 0.50 } else { 0.68 };
    let mut attempts = 0_usize;
    while planes.len() < facets && attempts < facets * 50 {
        attempts += 1;
        let ang = rng.range(0.0, TAU);
        let ny = rng.range(0.06, 0.34);
        let h_xy = (1.0 - ny * ny).max(0.0).sqrt();
        let n = Vec3::new(ang.cos() * h_xy, ny, ang.sin() * h_xy).normalize();
        if planes.iter().all(|(p, _, _)| p.dot(n) < min_cos) {
            let cut = rng.range(0.12, 0.20) * (1.10 - 0.36 * roundness);
            let bev = 0.014 + 0.034 * roundness;
            planes.push((n, cut, bev));
        }
    }
    let target_total = planes.len() + 4;
    let mut chip_attempts = 0_usize;
    while planes.len() < target_total && chip_attempts < 80 {
        chip_attempts += 1;
        let ang = rng.range(0.0, TAU);
        let ny = rng.range(0.22, 0.60);
        let h_xy = (1.0 - ny * ny).max(0.0).sqrt();
        let n = Vec3::new(ang.cos() * h_xy, ny, ang.sin() * h_xy).normalize();
        if planes.iter().all(|(p, _, _)| p.dot(n) < 0.84) {
            let cut = rng.range(0.03, 0.06) * (1.08 - 0.34 * roundness);
            let bev = 0.008 + 0.020 * roundness;
            planes.push((n, cut, bev));
        }
    }
    for (pi, &(n, cut_depth, bev_frac)) in planes.iter().enumerate() {
        let mut d_min = f64::INFINITY;
        let mut d_max = f64::NEG_INFINITY;
        for &v in verts.iter() {
            let d = v.dot(n);
            d_min = d_min.min(d);
            d_max = d_max.max(d);
        }
        let half_span = 0.5 * (d_max - d_min);
        if half_span <= 1e-6 {
            continue;
        }
        let d_cut = d_max - cut_depth * half_span;
        let bevel_k = bev_frac * half_span;
        let facet_seed = eff_seed.wrapping_add((pi as i64) * 313 + 701);
        for v in verts.iter_mut() {
            let d = v.dot(n);
            let wobble = value_noise_3d(*v, (half_span * 0.48).max(0.04), facet_seed)
                * (0.014 * half_span * (0.40 + 0.60 * crags));
            let target_d = smin(d, d_cut + wobble, bevel_k);
            if target_d < d {
                *v = v.add(n.scale(target_d - d));
            }
        }
    }
}

fn bounds_of_verts(verts: &[Vec3]) -> (Vec3, Vec3) {
    let mut mn = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut mx = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for &v in verts {
        mn.x = mn.x.min(v.x);
        mn.y = mn.y.min(v.y);
        mn.z = mn.z.min(v.z);
        mx.x = mx.x.max(v.x);
        mx.y = mx.y.max(v.y);
        mx.z = mx.z.max(v.z);
    }
    (mn, mx)
}

#[allow(dead_code)]
fn _keep_quantize_used(v: Vec3) -> (i64, i64, i64) {
    quantize_pos(v)
}
