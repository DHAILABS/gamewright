//! Soft directional surface cover (`soft`, `grain`, `sheltered`) and closed budgeted cover shells (`shell`).
//!
//! Keeps `soft == 0.0 && shell == 0.0` delegating to the original hard-face `cover()` path
//! so existing assets stay byte-for-byte identical.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::material::{world_fbm_3d, PbrSample};
use crate::math::{linear_to_srgb, value_noise_3d, Aabb, Color, Direction, Vec3};
use crate::rig::{compute_part_skin_data, Skeleton, SkinBinding};
use crate::scene::{
    derive_seed, intern_color_vec, intern_texture_vec, mix64, quantize_pos, validate_finite,
    validate_non_negative_finite, validate_positive_finite, ChipRole, Group, MeshNode, Part,
    PartMesh, SceneMesh, SceneNode, Triangle,
};
use crate::texture::TextureSpec;
use crate::uv::box_project_tri;

/// Organic cover surface kind for `cover(..., kind=...)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CoverKind {
    #[default]
    Plain,
    Snow,
    Dust,
    Lichen,
    Moss,
}

impl CoverKind {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "snow" => Ok(Self::Snow),
            "dust" => Ok(Self::Dust),
            "lichen" => Ok(Self::Lichen),
            "moss" => Ok(Self::Moss),
            _ => Err(format!(
                "kind: unknown cover kind {raw:?}; valid kinds are 'snow', 'dust', 'lichen', 'moss'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Snow => "snow",
            Self::Dust => "dust",
            Self::Lichen => "lichen",
            Self::Moss => "moss",
        }
    }

    pub fn is_organic(self) -> bool {
        matches!(self, Self::Lichen | Self::Moss)
    }
}

/// Result of calling `Part::cover_ex`: a single `Part` when recolouring in place (or when no faces
/// are covered), or a `Group` containing `[original_part, <part>_cover]` when `shell > 0`.
#[derive(Debug, Clone, PartialEq)]
pub enum CoverOutcome {
    Part(Part),
    Group(Group),
}

/// Deferred soft cover operation evaluated at asset build time (against the whole-asset shelter BVH).
#[derive(Debug, Clone, PartialEq)]
pub struct CoverOp {
    pub color: Color,
    pub facing: Direction,
    pub within_deg: f64,
    pub amount: f64,
    pub soft: f64,
    pub grain: f64,
    pub sheltered: bool,
    pub eff_seed: i64,
    pub kind: CoverKind,
    /// When `false` (default), any `part.stain(...)` keeps this cover out of its stain zone.
    pub over_stain: bool,
}

/// Angular soft-edge margin (degrees) beyond `within_deg` for organic `lichen` / `moss` covers.
pub const ORGANIC_COVER_EDGE_DEG: f64 = 4.0;

/// Deferred cover shell specification stored on `<part>_cover` parts until asset build time.
#[derive(Debug, Clone, PartialEq)]
pub struct CoverShellSpec {
    pub source_name: String,
    pub op: CoverOp,
    pub shell: f64,
}

/// Metadata recorded on a built cover-shell `PartMesh` so `report.json` can report shell triangles.
#[derive(Debug, Clone, PartialEq)]
pub struct CoverShellMeta {
    pub source_part: String,
    pub covered_faces: usize,
}

/// Crease angle threshold (degrees) for averaging vertex normals when computing soft cover weights.
/// Adjacent curved facets (< 75 deg, e.g. 5+ sided lathes/boughs/lofts) blend seamlessly across
/// shared edges, while sharp 90-degree box corners and 120-degree 3-sided boughs keep crisp normals.
const COVER_CREASE_DEG: f64 = 75.0;

#[inline]
fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    let span = edge1 - edge0;
    if span.abs() <= 1e-12 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / span).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn quant_cover(p: Vec3) -> (i64, i64, i64) {
    (
        (p.x * 1e5).round() as i64,
        (p.y * 1e5).round() as i64,
        (p.z * 1e5).round() as i64,
    )
}

#[inline]
fn lerp_lin(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[inline]
fn lerp_uv(a: [f64; 2], b: [f64; 2], t: f64) -> [f64; 2] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

#[inline]
fn tri_base_linear_colors(
    tri: &Triangle,
    colors: &[Color],
    textures: &[TextureSpec],
) -> [[f32; 3]; 3] {
    if let Some(vc) = tri.vertex_colors {
        vc
    } else if let Some(ti) = tri.texture_idx {
        if let Some(spec) = textures.get(ti) {
            let c = spec.color.to_linear_rgb();
            return [c, c, c];
        }
        let c = colors[tri.color_idx].to_linear_rgb();
        [c, c, c]
    } else {
        let c = colors[tri.color_idx].to_linear_rgb();
        [c, c, c]
    }
}

#[inline]
fn aabb_of_tri(v: [Vec3; 3]) -> Aabb {
    Aabb {
        min: Vec3::new(
            v[0].x.min(v[1].x).min(v[2].x),
            v[0].y.min(v[1].y).min(v[2].y),
            v[0].z.min(v[1].z).min(v[2].z),
        ),
        max: Vec3::new(
            v[0].x.max(v[1].x).max(v[2].x),
            v[0].y.max(v[1].y).max(v[2].y),
            v[0].z.max(v[1].z).max(v[2].z),
        ),
    }
}

#[inline]
fn aabb_of_triangles(tris: &[Triangle]) -> Aabb {
    let mut min_p = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut max_p = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for tri in tris {
        for v in &tri.v {
            min_p.x = min_p.x.min(v.x);
            min_p.y = min_p.y.min(v.y);
            min_p.z = min_p.z.min(v.z);
            max_p.x = max_p.x.max(v.x);
            max_p.y = max_p.y.max(v.y);
            max_p.z = max_p.z.max(v.z);
        }
    }
    if !min_p.x.is_finite() {
        Aabb {
            min: Vec3::ZERO,
            max: Vec3::ZERO,
        }
    } else {
        Aabb {
            min: min_p,
            max: max_p,
        }
    }
}

// =========================================================================
// Deterministic Whole-Asset Shelter BVH
// =========================================================================

#[derive(Debug, Clone, Copy)]
struct BvhTri {
    v0: Vec3,
    e1: Vec3,
    e2: Vec3,
    bounds: Aabb,
    centroid: Vec3,
}

#[derive(Debug, Clone)]
enum BvhNode {
    Leaf {
        bounds: Aabb,
        start: usize,
        count: usize,
    },
    Internal {
        bounds: Aabb,
        left: usize,
        right: usize,
    },
}

/// Lightweight deterministic AABB BVH over an asset's base triangles for shelter raycasts.
#[derive(Debug, Clone)]
pub struct ShelterBvh {
    tris: Vec<BvhTri>,
    nodes: Vec<BvhNode>,
}

impl ShelterBvh {
    pub fn build(triangles: &[Triangle]) -> Self {
        let mut tris: Vec<BvhTri> = triangles
            .iter()
            .filter_map(|t| {
                let e1 = t.v[1].sub(t.v[0]);
                let e2 = t.v[2].sub(t.v[0]);
                if e1.cross(e2).length_sq() <= 1e-18 {
                    return None;
                }
                let bounds = aabb_of_tri(t.v);
                let centroid = t.v[0].add(t.v[1]).add(t.v[2]).scale(1.0 / 3.0);
                Some(BvhTri {
                    v0: t.v[0],
                    e1,
                    e2,
                    bounds,
                    centroid,
                })
            })
            .collect();

        let mut nodes = Vec::new();
        if !tris.is_empty() {
            let len = tris.len();
            Self::build_node(&mut tris, &mut nodes, 0, len);
        }
        Self { tris, nodes }
    }

    fn build_node(
        tris: &mut [BvhTri],
        nodes: &mut Vec<BvhNode>,
        start: usize,
        end: usize,
    ) -> usize {
        let mut bounds = tris[start].bounds;
        let mut c_min = tris[start].centroid;
        let mut c_max = tris[start].centroid;
        for t in &tris[(start + 1)..end] {
            bounds = bounds.union(t.bounds);
            c_min.x = c_min.x.min(t.centroid.x);
            c_min.y = c_min.y.min(t.centroid.y);
            c_min.z = c_min.z.min(t.centroid.z);
            c_max.x = c_max.x.max(t.centroid.x);
            c_max.y = c_max.y.max(t.centroid.y);
            c_max.z = c_max.z.max(t.centroid.z);
        }

        let count = end - start;
        let node_idx = nodes.len();
        if count <= 8 {
            nodes.push(BvhNode::Leaf {
                bounds,
                start,
                count,
            });
            return node_idx;
        }

        let ex = c_max.x - c_min.x;
        let ey = c_max.y - c_min.y;
        let ez = c_max.z - c_min.z;
        let axis = if ex >= ey && ex >= ez {
            0
        } else if ey >= ez {
            1
        } else {
            2
        };

        let mid = start + count / 2;
        tris[start..end].select_nth_unstable_by(mid - start, |a, b| {
            let va = match axis {
                0 => a.centroid.x,
                1 => a.centroid.y,
                _ => a.centroid.z,
            };
            let vb = match axis {
                0 => b.centroid.x,
                1 => b.centroid.y,
                _ => b.centroid.z,
            };
            va.total_cmp(&vb)
        });

        nodes.push(BvhNode::Leaf {
            bounds,
            start: 0,
            count: 0,
        });
        let left = Self::build_node(tris, nodes, start, mid);
        let right = Self::build_node(tris, nodes, mid, end);
        nodes[node_idx] = BvhNode::Internal {
            bounds,
            left,
            right,
        };
        node_idx
    }

    #[inline]
    fn ray_hits_aabb(origin: Vec3, inv_dir: Vec3, b: Aabb, t_min: f64) -> bool {
        let mut t0 = t_min;
        let mut t1 = f64::INFINITY;

        for axis in 0..3 {
            let (o, inv, lo, hi) = match axis {
                0 => (origin.x, inv_dir.x, b.min.x, b.max.x),
                1 => (origin.y, inv_dir.y, b.min.y, b.max.y),
                _ => (origin.z, inv_dir.z, b.min.z, b.max.z),
            };
            if !inv.is_finite() {
                if o < lo - 1e-9 || o > hi + 1e-9 {
                    return false;
                }
            } else {
                let mut near = (lo - o) * inv;
                let mut far = (hi - o) * inv;
                if near > far {
                    std::mem::swap(&mut near, &mut far);
                }
                t0 = t0.max(near);
                t1 = t1.min(far);
                if t1 < t0 {
                    return false;
                }
            }
        }
        true
    }

    #[inline]
    fn ray_hits_tri(origin: Vec3, dir: Vec3, tri: &BvhTri, t_min: f64) -> bool {
        let pvec = dir.cross(tri.e2);
        let det = tri.e1.dot(pvec);
        if det.abs() < 1e-12 {
            return false;
        }
        let inv_det = 1.0 / det;
        let tvec = origin.sub(tri.v0);
        let u = tvec.dot(pvec) * inv_det;
        if !(-1e-7..=1.0 + 1e-7).contains(&u) {
            return false;
        }
        let qvec = tvec.cross(tri.e1);
        let v = dir.dot(qvec) * inv_det;
        if v < -1e-7 || u + v > 1.0 + 1e-7 {
            return false;
        }
        let t = tri.e2.dot(qvec) * inv_det;
        t >= t_min
    }

    pub fn any_hit(&self, origin: Vec3, dir: Vec3, t_min: f64) -> bool {
        if self.nodes.is_empty() {
            return false;
        }
        let inv_dir = Vec3::new(
            if dir.x.abs() > 1e-12 {
                1.0 / dir.x
            } else {
                f64::INFINITY
            },
            if dir.y.abs() > 1e-12 {
                1.0 / dir.y
            } else {
                f64::INFINITY
            },
            if dir.z.abs() > 1e-12 {
                1.0 / dir.z
            } else {
                f64::INFINITY
            },
        );

        let mut stack = [0_usize; 64];
        let mut sp = 0_usize;
        stack[sp] = 0;
        sp += 1;

        while sp > 0 {
            sp -= 1;
            let idx = stack[sp];
            match self.nodes[idx] {
                BvhNode::Leaf {
                    bounds,
                    start,
                    count,
                } => {
                    if !Self::ray_hits_aabb(origin, inv_dir, bounds, t_min) {
                        continue;
                    }
                    for tri in &self.tris[start..(start + count)] {
                        if Self::ray_hits_tri(origin, dir, tri, t_min) {
                            return true;
                        }
                    }
                }
                BvhNode::Internal {
                    bounds,
                    left,
                    right,
                } => {
                    if !Self::ray_hits_aabb(origin, inv_dir, bounds, t_min) {
                        continue;
                    }
                    if sp + 2 <= stack.len() {
                        stack[sp] = right;
                        stack[sp + 1] = left;
                        sp += 2;
                    }
                }
            }
        }
        false
    }

    /// Deterministic 5-ray sky exposure from `pos` toward `facing_dir`:
    /// 1 straight ray + 4 rays tilted 14 deg in orthogonal directions.
    /// Returns fraction of unblocked rays in `[0.0, 1.0]`.
    pub fn exposure_at(&self, pos: Vec3, face_normal: Vec3, facing_dir: Vec3) -> f64 {
        if self.nodes.is_empty() {
            return 1.0;
        }
        let ref_v = if facing_dir.y.abs() < 0.9 {
            Vec3::new(0.0, 1.0, 0.0)
        } else {
            Vec3::new(1.0, 0.0, 0.0)
        };
        let u = facing_dir.cross(ref_v).normalize();
        let v = facing_dir.cross(u).normalize();
        let tilt = 10.0_f64.to_radians();
        let ct = tilt.cos();
        let st = tilt.sin();

        let rays = [
            facing_dir,
            facing_dir.scale(ct).add(u.scale(st)).normalize(),
            facing_dir.scale(ct).sub(u.scale(st)).normalize(),
            facing_dir.scale(ct).add(v.scale(st)).normalize(),
            facing_dir.scale(ct).sub(v.scale(st)).normalize(),
        ];

        // Offset slightly off the surface to avoid self-intersection on the starting face or touching seam.
        let origin = pos.add(face_normal.scale(0.004)).add(facing_dir.scale(0.004));
        let straight_open = !self.any_hit(origin, rays[0], 0.01);
        let mut tilted_open = 0_u32;
        for &dir in &rays[1..] {
            if !self.any_hit(origin, dir, 0.01) {
                tilted_open += 1;
            }
        }
        if !straight_open && tilted_open <= 1 {
            return 0.0;
        }
        let open = (straight_open as u32) + tilted_open;
        open as f64 / 5.0
    }
}

// =========================================================================
// Crease-aware corner normals & soft patch field
// =========================================================================

fn compute_cover_corner_normals(triangles: &[Triangle]) -> Vec<[Vec3; 3]> {
    if triangles.is_empty() {
        return Vec::new();
    }
    let cos_crease = COVER_CREASE_DEG.to_radians().cos();
    let mut buckets: HashMap<(i64, i64, i64), Vec<(usize, f64, Vec3)>> =
        HashMap::with_capacity(triangles.len());

    for (ti, tri) in triangles.iter().enumerate() {
        for ci in 0..3 {
            let v = tri.v[ci];
            let e1 = tri.v[(ci + 1) % 3].sub(v).normalize();
            let e2 = tri.v[(ci + 2) % 3].sub(v).normalize();
            let corner_angle = e1.dot(e2).clamp(-1.0, 1.0).acos().max(1e-4);
            buckets
                .entry(quant_cover(v))
                .or_default()
                .push((ti, corner_angle, tri.normal));
        }
    }

    let mut out = Vec::with_capacity(triangles.len());
    for (ti, tri) in triangles.iter().enumerate() {
        let base_n = tri.normal;
        let mut cn = [base_n; 3];
        for ci in 0..3 {
            let key = quant_cover(tri.v[ci]);
            let mut acc = Vec3::ZERO;
            if let Some(neighbors) = buckets.get(&key) {
                for &(other_ti, weight, other_n) in neighbors {
                    if other_ti == ti || base_n.dot(other_n) > cos_crease {
                        acc = acc.add(other_n.scale(weight));
                    }
                }
            }
            let len = acc.length();
            cn[ci] = if len > 1e-12 {
                acc.scale(1.0 / len)
            } else {
                base_n
            };
        }
        out.push(cn);
    }
    out
}

#[derive(Debug, Clone, Copy)]
struct SoftFieldParams {
    facing_dir: Vec3,
    within_deg: f64,
    border_half: f64,
    grain: f64,
    eff_seed: i64,
    amount: f64,
    gate_lo: f64,
    gate_hi: f64,
    kind: CoverKind,
}

#[inline]
fn eval_plain_soft_cover_weight(
    field: &SoftFieldParams,
    pos: Vec3,
    normal: Vec3,
    tile_x: Option<f64>,
    with_warp: bool,
) -> f64 {
    if field.amount <= 1e-12 {
        return 0.0;
    }
    let d = normal.dot(field.facing_dir);
    if d <= field.gate_lo {
        return 0.0;
    }
    let gate = smoothstep(field.gate_lo, field.gate_hi, d);
    if field.amount >= 1.0 - 1e-6 {
        return gate;
    }
    let sample_pos = if with_warp {
        let s = field.eff_seed as u64;
        let wp = [pos.x, pos.y, pos.z];
        let warp = (world_fbm_3d(
            wp,
            (1.0 / (field.grain * 0.45)).clamp(3.0, 32.0),
            2,
            tile_x,
            s ^ 0x6201,
        ) - 0.5)
            * field.grain
            * 0.45;
        Vec3::new(pos.x + warp, pos.y + warp * 0.5, pos.z - warp)
    } else {
        pos
    };
    // Map zero-mean 3D value noise (sigma ~ 0.16) through a smooth CDF onto ~Uniform[0, 1]
    // so `amount` acts monotonically and roughly linearly as the share of eligible surface covered.
    let n_raw = value_noise_3d(sample_pos, field.grain, field.eff_seed);
    let fine = if with_warp {
        let s = field.eff_seed as u64;
        let wp = [pos.x, pos.y, pos.z];
        (world_fbm_3d(
            wp,
            (1.0 / (field.grain * 0.22)).clamp(6.0, 48.0),
            2,
            tile_x,
            s ^ 0x6202,
        ) - 0.5)
            * 0.14
    } else {
        0.0
    };
    // `value_noise_3d` has std ~ 0.228; `0.5 * (1 + tanh(2.85 * x))` matches its empirical CDF
    // so `amount` acts monotonically and closely linearly as the covered share of eligible area.
    let cdf = 0.5 * (1.0 + ((n_raw + fine) * 2.85).tanh());
    let thresh = (1.0 - field.amount).clamp(0.0, 1.0);
    let max_half = (0.45 * field.amount.min(1.0 - field.amount)).max(0.008);
    let half = (field.border_half * 1.15).min(max_half).max(0.008);
    let patch_w = smoothstep(thresh - half, thresh + half, cdf);
    patch_w * gate
}

#[inline]
fn organic_angle_gate(normal: Vec3, facing_dir: Vec3, within_deg: f64) -> f64 {
    let angle_deg = normal.dot(facing_dir).clamp(-1.0, 1.0).acos().to_degrees();
    let edge_out = (within_deg + ORGANIC_COVER_EDGE_DEG).min(180.0);
    if angle_deg >= edge_out {
        return 0.0;
    }
    let edge_in = (within_deg - 3.0).max(0.0);
    if edge_out - edge_in <= 1e-6 {
        return 1.0;
    }
    1.0 - smoothstep(edge_in, edge_out, angle_deg)
}

#[inline]
fn smin_f64(a: f64, b: f64, k: f64) -> f64 {
    if k <= 1e-9 {
        return a.min(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

impl SoftFieldParams {
    fn from_op(op: &CoverOp) -> Self {
        let facing_dir = op.facing.unit_vec();
        let cos_w = op.within_deg.to_radians().cos();
        let eff_soft = if op.kind.is_organic() {
            op.soft.max(0.32)
        } else {
            op.soft
        };
        let border_half = (0.14 * eff_soft).max(1e-4);
        let (gate_lo, gate_hi) = match op.kind {
            // Organic kinds (`lichen`, `moss`) obey `within_deg` strictly (slice 12c).
            CoverKind::Lichen | CoverKind::Moss => {
                let lo = (op.within_deg + ORGANIC_COVER_EDGE_DEG)
                    .min(180.0)
                    .to_radians()
                    .cos();
                let hi = (op.within_deg - 3.0).max(0.0).to_radians().cos();
                (lo, hi.max(lo + 1e-4))
            }
            // Powdery dust keeps slice 12c's gate.
            CoverKind::Dust => {
                let lo = (cos_w - 0.55).max(0.05);
                let hi = (lo + 0.20).min(0.95);
                (lo, hi)
            }
            // Plain and snow (slice 9b): a smooth eligibility gate up to `cos_w`, 1.0 inside
            // `within`, so `amount` alone sets the covered share.
            CoverKind::Plain | CoverKind::Snow => {
                let lo = (cos_w - 0.55 * eff_soft.max(0.25)).max(0.02);
                let hi = (cos_w - 0.08 * eff_soft).clamp(lo + 0.08, 0.92);
                (lo, hi)
            }
        };
        Self {
            facing_dir,
            within_deg: op.within_deg,
            border_half,
            grain: op.grain,
            eff_seed: op.eff_seed,
            amount: op.amount,
            gate_lo,
            gate_hi,
            kind: op.kind,
        }
    }

    #[inline]
    fn raw_weight_at(&self, pos: Vec3, normal: Vec3) -> f64 {
        if self.amount <= 1e-12 {
            return 0.0;
        }
        match self.kind {
            CoverKind::Lichen => {
                let (w, _, _) = eval_lichen_pattern(self, pos, normal, normal, None);
                w
            }
            CoverKind::Moss => {
                let (w, _, _) = eval_moss_pattern(self, pos, normal, normal, 0.0, 1.0, None);
                w
            }
            CoverKind::Dust => {
                // Fine powdery dusting: thickest on surfaces facing `facing_dir`, fading smoothly
                // down sloping sides with fine powdery grain (never binary camo patches).
                let d_up = normal.dot(self.facing_dir);
                let cos_lo = (self.gate_lo - 0.12).max(0.0);
                if d_up <= cos_lo {
                    return 0.0;
                }
                let dir_w = smoothstep(cos_lo, 0.98, d_up).powf(1.45);
                let s = self.eff_seed as u64;
                let wp = [pos.x, pos.y, pos.z];
                let freq_fine = (1.0 / (self.grain * 0.28).max(0.004)).clamp(12.0, 96.0);
                let freq_macro = (1.0 / (self.grain * 1.6).max(0.02)).clamp(3.0, 24.0);
                let f_fine = world_fbm_3d(wp, freq_fine, 3, None, s ^ 0xD057_01);
                let f_macro = world_fbm_3d(wp, freq_macro, 2, None, s ^ 0xD057_02);
                let powder = (0.58 + 0.42 * f_fine) * (0.72 + 0.36 * f_macro);
                (dir_w * powder * self.amount).clamp(0.0, 0.85)
            }
            CoverKind::Plain | CoverKind::Snow => {
                eval_plain_soft_cover_weight(self, pos, normal, None, false)
            }
        }
    }

    #[inline]
    fn weight_at(&self, pos: Vec3, cover_normal: Vec3, face_normal: Vec3, bvh: Option<&ShelterBvh>) -> f64 {
        let w_raw = self.raw_weight_at(pos, cover_normal);
        if w_raw <= 1e-7 {
            return 0.0;
        }
        match bvh {
            Some(shelter) => w_raw * shelter.exposure_at(pos, face_normal, self.facing_dir),
            None => w_raw,
        }
    }
}

// =========================================================================
// Per-Texel Organic Cover Fields: Lichen Colonies, Moss Cushions, Soft Cover
// =========================================================================

#[inline]
fn u64_to_unit(v: u64) -> f64 {
    ((v >> 11) as f64) * (1.0 / ((1_u64 << 53) as f64))
}

#[inline]
fn hash_cell_3d(ix: i64, iy: i64, iz: i64, seed: u64) -> u64 {
    let mut h = seed ^ 0x9E37_79B9_7F4A_7C15;
    h = mix64(h ^ (ix as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9));
    h = mix64(h ^ (iy as u64).wrapping_mul(0x94D0_49BB_1331_11EB));
    mix64(h ^ (iz as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93))
}

#[inline]
fn facing_tangent_basis(facing_dir: Vec3) -> (Vec3, Vec3) {
    let ref_v = if facing_dir.y.abs() < 0.9 {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        Vec3::new(1.0, 0.0, 0.0)
    };
    let ex = ref_v.cross(facing_dir).normalize();
    let ez = facing_dir.cross(ex).normalize();
    (ex, ez)
}

#[inline]
fn desat_lin(c: [f32; 3], amount: f32) -> [f32; 3] {
    let luma = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let t = amount.clamp(0.0, 1.0);
    [
        c[0] + (luma - c[0]) * t,
        c[1] + (luma - c[1]) * t,
        c[2] + (luma - c[2]) * t,
    ]
}

/// Evaluate discrete, ragged-lobed crustose lichen colonies at world position `pos`:
/// - Strictly bounded by `facing` and `within_deg` (soft angular edge <= `ORGANIC_COVER_EDGE_DEG`)
/// - 3-tier 27-neighbor discrete thallus colonies from ~2 cm to ~14 cm (a hand's width), with
///   deeply scalloped multi-harmonic lobed edges, merging organically where dense, leaving bare
///   stone between, and very few isolated specks
/// - Returns `(mask [0..1], raised_height [0..1], tone [0..1])`.
fn eval_lichen_pattern(
    field: &SoftFieldParams,
    pos: Vec3,
    normal: Vec3,
    geom_normal: Vec3,
    tile_x: Option<f64>,
) -> (f64, f64, f64) {
    let gate = organic_angle_gate(normal, field.facing_dir, field.within_deg)
        .min(organic_angle_gate(geom_normal, field.facing_dir, field.within_deg));
    if gate <= 1e-4 {
        return (0.0, 0.0, 0.5);
    }

    let s = field.eff_seed as u64;
    let wp = [pos.x, pos.y, pos.z];
    let g = field.grain.clamp(0.05, 0.40);
    let amt = field.amount.clamp(0.01, 1.0);
    let (ex, ez) = facing_tangent_basis(field.facing_dir);

    // Broad organic colonization zones (~25-40 cm) + subtle prevailing weather bias so colonies
    // cluster realistically across the top dome with crisp bare granite windows between colonies.
    let wind_ang = u64_to_unit(mix64(s ^ 0x7109_ABCD)) * std::f64::consts::TAU;
    let wind_dir = Vec3::new(wind_ang.cos(), 0.0, wind_ang.sin());
    let weather = (0.90 + 0.14 * normal.dot(wind_dir)).clamp(0.72, 1.08);
    let zone_raw = world_fbm_3d(wp, (1.0 / (g * 2.0)).clamp(1.6, 8.0), 2, tile_x, s ^ 0x7111);
    let colony_zone = ((zone_raw - 0.5) * 1.9 + 0.5).clamp(0.0, 1.0);

    // Fine scalloped rim crinkle & granular crustose areola micro-texture.
    let fine_edge = (world_fbm_3d(wp, 54.0, 2, tile_x, s ^ 0x7112) - 0.5) * 0.16;
    let areola = ((world_fbm_3d(wp, 86.0, 2, tile_x, s ^ 0x7104) - 0.5) * 2.5 + 0.5).clamp(0.0, 1.0);

    // Three discrete colony tiers (27-neighbor search -> zero cell wall clipping, natural merging):
    // 0: mature hand-width crustose thalli (~7-12 cm across)
    // 1: medium lobed colonies (~4-7 cm across)
    // 2: sparse small young colonies (~2-3.5 cm across), clustering near mature zones (few lone specks)
    let tiers: [(f64, f64, f64, f64, f64, f64, u64); 3] = [
        (
            (g * 0.78).clamp(0.080, 0.15),
            0.36,
            0.52,
            0.36 + 0.65 * amt,
            0.55 + 0.90 * colony_zone,
            0.0,
            0x71A1_0001,
        ),
        (
            (g * 0.44).clamp(0.046, 0.086),
            0.34,
            0.48,
            0.30 + 0.58 * amt,
            0.45 + 0.95 * colony_zone,
            0.10,
            0x71B2_0002,
        ),
        (
            (g * 0.26).clamp(0.028, 0.052),
            0.28,
            0.40,
            0.08 + 0.30 * amt,
            smoothstep(0.28, 0.75, colony_zone),
            0.28,
            0x71C3_0003,
        ),
    ];

    let mut best_sd = 4.0_f64;
    let mut tone_num = 0.0_f64;
    let mut tone_den = 0.0_f64;

    for &(cell_sz, r_lo, r_hi, p_amt, p_zone, min_zone, salt) in &tiers {
        if colony_zone < min_zone && amt < 0.75 {
            continue;
        }
        let p_spawn = (p_amt * p_zone * weather).clamp(0.0, 0.92);
        if p_spawn <= 1e-4 {
            continue;
        }
        let inv_c = 1.0 / cell_sz;
        let ix = (pos.x * inv_c).floor() as i64;
        let iy = (pos.y * inv_c).floor() as i64;
        let iz = (pos.z * inv_c).floor() as i64;
        let tile_cells = tile_x.and_then(|t| {
            let n = (t * inv_c).round() as i64;
            if n >= 1 { Some(n) } else { None }
        });
        let r_max = cell_sz * r_hi * 1.75;
        let r_max_sq = r_max * r_max;

        for dz in -1..=1 {
            let cz = iz + dz;
            for dy in -1..=1 {
                let cy = iy + dy;
                for dx in -1..=1 {
                    let cx_raw = ix + dx;
                    let cx_h = match tile_cells {
                        Some(nc) => cx_raw.rem_euclid(nc),
                        None => cx_raw,
                    };
                    let h0 = hash_cell_3d(cx_h, cy, cz, s ^ salt);
                    if u64_to_unit(h0) >= p_spawn {
                        continue;
                    }
                    let h1 = mix64(h0 ^ 0x1111_2222_3333_4444);
                    let h2 = mix64(h1 ^ 0x5555_6666_7777_8888);
                    let jx = 0.15 + 0.70 * u64_to_unit(h1);
                    let jy = 0.15 + 0.70 * u64_to_unit(h2);
                    let jz = 0.15 + 0.70 * u64_to_unit(mix64(h2 ^ 0x9999_AAAA_BBBB_CCCC));
                    let c_pos = Vec3::new(
                        (cx_raw as f64 + jx) * cell_sz,
                        (cy as f64 + jy) * cell_sz,
                        (cz as f64 + jz) * cell_sz,
                    );
                    let dv = pos.sub(c_pos);
                    if dv.length_sq() > r_max_sq {
                        continue;
                    }

                    let h3 = mix64(h2 ^ 0xF00D_CAFE_1234_5678);
                    let h4 = mix64(h3 ^ 0xCAFE_BABE_8765_4321);
                    let r0 = cell_sz * (r_lo + (r_hi - r_lo) * u64_to_unit(h3));

                    // Project into plane orthogonal to `facing_dir`, rotate by seeded yaw, apply
                    // elliptical aspect so colonies are organic non-circular thalli.
                    let tx0 = dv.dot(ex);
                    let tz0 = dv.dot(ez);
                    let dn = dv.dot(field.facing_dir);
                    let yaw = u64_to_unit(h4) * std::f64::consts::TAU;
                    let (sy, cy_a) = yaw.sin_cos();
                    let rx = tx0 * cy_a + tz0 * sy;
                    let rz = -tx0 * sy + tz0 * cy_a;
                    let aspect = 0.78 + 0.44 * u64_to_unit(mix64(h4 ^ 0x1357_9BDF));
                    let lx = rx / aspect;
                    let lz = rz * aspect;
                    let dist = (lx * lx + lz * lz + (dn * 0.58).powi(2)).sqrt();
                    let theta = lz.atan2(lx);

                    // Deeply scalloped multi-harmonic crustose lobes + fine edge crenulation.
                    let ph3 = u64_to_unit(mix64(h3 ^ 0x3333)) * std::f64::consts::TAU;
                    let ph5 = u64_to_unit(mix64(h3 ^ 0x5555)) * std::f64::consts::TAU;
                    let ph7 = u64_to_unit(mix64(h3 ^ 0x7777)) * std::f64::consts::TAU;
                    let ph11 = u64_to_unit(mix64(h3 ^ 0xBBBB)) * std::f64::consts::TAU;
                    let lobes = 1.0
                        + 0.16 * (3.0 * theta + ph3).cos()
                        + 0.12 * (5.0 * theta + ph5).cos()
                        + 0.08 * (7.0 * theta + ph7).cos()
                        + 0.04 * (11.0 * theta + ph11).cos()
                        + fine_edge;
                    let r_eff = (r0 * lobes).max(r0 * 0.45);
                    let sd = dist / r_eff;
                    if sd < 1.25 {
                        // Crisp smooth union merges touching dense colonies without bloating.
                        best_sd = smin_f64(best_sd, sd, 0.08);
                        // Assign each colony one of 3 natural crustose tones (aged dark olive,
                        // mid thallus body, pale young crust).
                        let t_u = u64_to_unit(mix64(h4 ^ 0x2468_ACE0));
                        let col_tone = if t_u < 0.28 {
                            0.14
                        } else if t_u < 0.74 {
                            0.50
                        } else {
                            0.84
                        };
                        let w_t = (-((sd - 0.35).max(0.0) * 5.0)).exp();
                        tone_num += col_tone * w_t;
                        tone_den += w_t;
                    }
                }
            }
        }
    }

    // Crisp, distinct lobed thallus edge (never blurry paint spray).
    let raw_mask = 1.0 - smoothstep(0.90, 1.02, best_sd);
    let mask = (raw_mask * gate).clamp(0.0, 1.0);
    if mask <= 1e-4 {
        return (0.0, 0.0, 0.5);
    }

    // Raised crustose plateau with subtle granular interior relief and crisp raised margin.
    let height =
        ((1.0 - smoothstep(0.78, 1.02, best_sd)) * gate * (0.74 + 0.26 * areola)).clamp(0.0, 1.0);

    let base_tone = if tone_den > 1e-6 {
        tone_num / tone_den
    } else {
        0.50
    };
    let rim_glow = smoothstep(0.66, 0.90, best_sd) * (1.0 - smoothstep(0.95, 1.02, best_sd));
    let tone = (base_tone + 0.14 * rim_glow + 0.18 * (areola - 0.5)).clamp(0.0, 1.0);
    (mask, height, tone)
}

/// Evaluate soft irregular moss cushions in crevices and on upward stone ledges:
/// strictly bounded by `facing` and `within_deg` (soft edge <= `ORGANIC_COVER_EDGE_DEG`).
/// Returns `(mask [0..1], tone [0=crevice shadow, 0.5=mid, 1=soft cushion tip], grad_world)`.
fn eval_moss_pattern(
    field: &SoftFieldParams,
    pos: Vec3,
    normal: Vec3,
    geom_normal: Vec3,
    cavity: f32,
    ao: f32,
    tile_x: Option<f64>,
) -> (f64, f64, Vec3) {
    let angle_gate = organic_angle_gate(normal, field.facing_dir, field.within_deg)
        .min(organic_angle_gate(geom_normal, field.facing_dir, field.within_deg));
    if angle_gate <= 1e-4 {
        return (0.0, 0.5, Vec3::ZERO);
    }
    // Inside the allowed `facing`/`within` cone, moss favours upward shelves and recessed crevices.
    let crev_raw = ((cavity as f64) * 1.15).max(((1.0 - ao) as f64) * 1.08).clamp(0.0, 1.0);
    let crev_sig = smoothstep(0.32, 0.78, crev_raw);
    let site = (angle_gate * (0.78 + 0.45 * crev_sig)).clamp(0.0, 1.25);
    if site <= 1e-4 {
        return (0.0, 0.5, Vec3::ZERO);
    }

    let s = field.eff_seed as u64;
    let wp = [pos.x, pos.y, pos.z];
    let g = field.grain.clamp(0.05, 0.60);

    // 3D domain warp for feathery organic moss cushions (zero circular dots!)
    let wf = (1.0 / (g * 0.55)).clamp(3.5, 30.0);
    let wx = (world_fbm_3d(wp, wf, 2, tile_x, s ^ 0x7501) - 0.5) * g * 0.65;
    let wy = (world_fbm_3d(wp, wf, 2, tile_x, s ^ 0x7502) - 0.5) * g * 0.65;
    let wz = (world_fbm_3d(wp, wf, 2, tile_x, s ^ 0x7504) - 0.5) * g * 0.65;
    let qp = [pos.x + wx, pos.y + wy, pos.z + wz];

    let cluster_raw = world_fbm_3d(qp, (1.0 / (g * 1.6)).clamp(1.2, 12.0), 3, tile_x, s ^ 0x7511);
    let cluster = ((cluster_raw - 0.5) * 2.6 + 0.5).clamp(0.0, 1.0);
    let cushion = ((world_fbm_3d(qp, (1.0 / (g * 0.45)).clamp(4.0, 36.0), 3, tile_x, s ^ 0x7512) - 0.5) * 2.5 + 0.5)
        .clamp(0.0, 1.0);
    let tuft = ((world_fbm_3d(wp, 88.0, 2, tile_x, s ^ 0x7503) - 0.5) * 2.5 + 0.5).clamp(0.0, 1.0);

    let amt = field.amount.clamp(0.02, 1.0);
    let dens = (0.36 + 0.68 * amt) * site * (0.42 + 0.80 * cluster);
    let thresh = (0.82 - 0.62 * dens).clamp(0.16, 0.90);
    let mask = (smoothstep(thresh - 0.08, thresh + 0.08, cushion + (tuft - 0.5) * 0.20) * angle_gate)
        .clamp(0.0, 1.0);
    if mask <= 1e-4 {
        return (0.0, 0.5, Vec3::ZERO);
    }
    let puff = smoothstep(0.15, 0.95, mask);
    let tone = (0.16 + 0.56 * puff + 0.28 * (tuft - 0.5) - 0.18 * (1.0 - ao as f64)).clamp(0.0, 1.0);
    (mask, tone, Vec3::ZERO)
}

/// Evaluate combined soft-cover mask weight in `[0, 1]` at world point `pos` with surface normal
/// `normal` (used by `style="neutral"` `masks=["cover"]` so lichen, moss, and soft cover all feed
/// the `cover` vertex-colour mask channel cleanly).
#[allow(clippy::too_many_arguments)]
pub fn eval_soft_covers_mask_at(
    covers: &[CoverOp],
    stains: &[crate::stain::StainOp],
    pos: Vec3,
    normal: Vec3,
    cavity: f32,
    ao: f32,
    shelter: Option<&ShelterBvh>,
    tile_x: Option<f64>,
) -> f32 {
    let stain_excl = crate::stain::eval_stains_exclusion(stains, pos, normal, cavity, tile_x) as f64;
    let mut combined = 0.0_f64;
    for op in covers {
        let stain_keep = if op.over_stain { 1.0 } else { (1.0 - stain_excl).clamp(0.0, 1.0) };
        if stain_keep <= 1e-4 {
            continue;
        }
        let field = SoftFieldParams::from_op(op);
        let sh = if op.sheltered { shelter } else { None };
        let mut mask = match op.kind {
            CoverKind::Lichen => eval_lichen_pattern(&field, pos, normal, normal, tile_x).0,
            CoverKind::Moss => eval_moss_pattern(&field, pos, normal, normal, cavity, ao, tile_x).0,
            CoverKind::Plain | CoverKind::Snow | CoverKind::Dust => {
                eval_plain_soft_cover_weight(&field, pos, normal, tile_x, true)
            }
        };
        mask *= stain_keep;
        if mask <= 1e-4 {
            continue;
        }
        if let Some(sbvh) = sh {
            mask *= sbvh.exposure_at(pos, normal, field.facing_dir);
        }
        combined = 1.0 - (1.0 - combined) * (1.0 - mask.clamp(0.0, 1.0));
    }
    combined.clamp(0.0, 1.0) as f32
}

#[inline]
fn lichen_three_tone_linear(base_lin: [f32; 3], tone: f64) -> [f32; 3] {
    // Three natural crustose lichen tones centred on `base_lin`, NEVER lighter or more saturated
    // on average (mean linear brightness ~0.86 * base_lin; saturation strictly <= base_lin).
    let muted = desat_lin(base_lin, 0.05);
    let dusty = desat_lin(base_lin, 0.16);
    let dark_tone = [
        (muted[0] * 0.60).clamp(0.0, 1.0),
        (muted[1] * 0.62).clamp(0.0, 1.0),
        (muted[2] * 0.58).clamp(0.0, 1.0),
    ];
    let mid_tone = [
        (muted[0] * 0.90).clamp(0.0, 1.0),
        (muted[1] * 0.91).clamp(0.0, 1.0),
        (muted[2] * 0.86).clamp(0.0, 1.0),
    ];
    let pale_tone = [
        (dusty[0] * 1.05).clamp(0.0, 1.0),
        (dusty[1] * 1.04).clamp(0.0, 1.0),
        (dusty[2] * 0.99).clamp(0.0, 1.0),
    ];
    if tone < 0.5 {
        lerp_lin(dark_tone, mid_tone, (tone * 2.0) as f32)
    } else {
        lerp_lin(mid_tone, pale_tone, ((tone - 0.5) * 2.0) as f32)
    }
}

/// Evaluate per-texel soft cover (including `lichen`, `moss`, and noise-broken `snow`/`dust`)
/// and composite directly onto a `PbrSample` in `bake.rs` — never following coarse triangle edges.
#[allow(clippy::too_many_arguments)]
pub fn apply_soft_covers_to_pbr_sample(
    covers: &[CoverOp],
    stains: &[crate::stain::StainOp],
    pos: Vec3,
    normal: Vec3,
    geom_normal: Vec3,
    t_mat: Vec3,
    b_mat: Vec3,
    ao: f32,
    cavity: f32,
    shelter: Option<&ShelterBvh>,
    tile_x: Option<f64>,
    sample: &mut PbrSample,
) {
    let stain_excl = crate::stain::eval_stains_exclusion(stains, pos, normal, cavity, tile_x) as f64;
    for op in covers {
        let stain_keep = if op.over_stain { 1.0 } else { (1.0 - stain_excl).clamp(0.0, 1.0) };
        if stain_keep <= 1e-4 {
            continue;
        }
        let field = SoftFieldParams::from_op(op);
        let sh = if op.sheltered { shelter } else { None };
        let base_lin = op.color.to_linear_rgb();

        match op.kind {
            CoverKind::Lichen => {
                let (mut mask, h0, tone) =
                    eval_lichen_pattern(&field, pos, normal, geom_normal, tile_x);
                mask *= stain_keep;
                if mask <= 1e-4 {
                    continue;
                }
                if let Some(sbvh) = sh {
                    mask *= sbvh.exposure_at(pos, normal, field.facing_dir);
                }
                if mask <= 1e-4 {
                    continue;
                }
                let cov_col = lichen_three_tone_linear(base_lin, tone);
                let w = (mask * 0.90).clamp(0.0, 0.92) as f32;
                sample.base_color = lerp_lin(sample.base_color, cov_col, w);
                // Dry powdery crustose lichen is distinctly rougher than bare granite (~0.93..0.98).
                let target_r = (0.93 + 0.05 * (1.0 - tone as f32)).clamp(0.90, 0.98);
                sample.roughness = (sample.roughness * (1.0 - w) + target_r * w).clamp(0.04, 1.0);
                sample.metalness = (sample.metalness * (1.0 - w)).clamp(0.0, 1.0);

                // Crisp raised thallus rim + crusty granular interior relief in tangent space.
                let eps = 0.0025_f64;
                let pu = pos.add(t_mat.scale(eps));
                let pv = pos.add(b_mat.scale(eps));
                let hu = eval_lichen_pattern(&field, pu, normal, geom_normal, tile_x).1 * stain_keep;
                let hv = eval_lichen_pattern(&field, pv, normal, geom_normal, tile_x).1 * stain_keep;
                let h_center = h0 * stain_keep;
                let dx = (-(hu - h_center) * 2.15) as f32;
                let dy = (-(hv - h_center) * 2.15) as f32;
                let nx = sample.micro_normal[0] * (1.0 - 0.50 * w) + dx;
                let ny = sample.micro_normal[1] * (1.0 - 0.50 * w) + dy;
                let nz = sample.micro_normal[2].max(0.18);
                let nl = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
                sample.micro_normal = [nx / nl, ny / nl, nz / nl];
            }
            CoverKind::Moss => {
                let (mut mask, tone, _) =
                    eval_moss_pattern(&field, pos, normal, geom_normal, cavity, ao, tile_x);
                mask *= stain_keep;
                if mask <= 1e-4 {
                    continue;
                }
                if let Some(sbvh) = sh {
                    mask *= sbvh.exposure_at(pos, normal, field.facing_dir);
                }
                if mask <= 1e-4 {
                    continue;
                }
                let muted = desat_lin(base_lin, 0.12);
                let deep_moss = [
                    (muted[0] * 0.30).clamp(0.0, 1.0),
                    (muted[1] * 0.34).clamp(0.0, 1.0),
                    (muted[2] * 0.27).clamp(0.0, 1.0),
                ];
                let mid_moss = [
                    (muted[0] * 0.56).clamp(0.0, 1.0),
                    (muted[1] * 0.58).clamp(0.0, 1.0),
                    (muted[2] * 0.50).clamp(0.0, 1.0),
                ];
                let tip_moss = [
                    (muted[0] * 0.78).clamp(0.0, 1.0),
                    (muted[1] * 0.78).clamp(0.0, 1.0),
                    (muted[2] * 0.66).clamp(0.0, 1.0),
                ];
                let cov_col = if tone < 0.5 {
                    lerp_lin(deep_moss, mid_moss, (tone * 2.0) as f32)
                } else {
                    lerp_lin(mid_moss, tip_moss, ((tone - 0.5) * 2.0) as f32)
                };
                let w = (mask * 0.90).clamp(0.0, 0.92) as f32;
                sample.base_color = lerp_lin(sample.base_color, cov_col, w);
                let target_r = (0.93 + 0.05 * (1.0 - tone as f32)).clamp(0.86, 0.99);
                sample.roughness = (sample.roughness * (1.0 - w) + target_r * w).clamp(0.04, 1.0);
                sample.metalness = (sample.metalness * (1.0 - w)).clamp(0.0, 1.0);

                // Puffed cushion edge + velvety tuft micro-relief in tangent-space normal map.
                let eps = 0.004_f64;
                let s_n = (op.eff_seed as u64) ^ 0x7503;
                let h0 = world_fbm_3d([pos.x, pos.y, pos.z], 88.0, 2, tile_x, s_n);
                let pu = pos.add(t_mat.scale(eps));
                let pv = pos.add(b_mat.scale(eps));
                let mu = eval_moss_pattern(&field, pu, normal, geom_normal, cavity, ao, tile_x).0;
                let mv = eval_moss_pattern(&field, pv, normal, geom_normal, cavity, ao, tile_x).0;
                let hu = world_fbm_3d([pu.x, pu.y, pu.z], 88.0, 2, tile_x, s_n);
                let hv = world_fbm_3d([pv.x, pv.y, pv.z], 88.0, 2, tile_x, s_n);
                let dx = (-(mu - mask) * 1.35 - (hu - h0) * 1.9) as f32 * w;
                let dy = (-(mv - mask) * 1.35 - (hv - h0) * 1.9) as f32 * w;
                let nx = sample.micro_normal[0] * (1.0 - 0.60 * w) + dx;
                let ny = sample.micro_normal[1] * (1.0 - 0.60 * w) + dy;
                let nz = sample.micro_normal[2].max(0.18);
                let nl = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
                sample.micro_normal = [nx / nl, ny / nl, nz / nl];
            }
            CoverKind::Dust => {
                // Fine powdery dusting: thickest on top, fading smoothly down the sides with
                // fine powdery texture (never hard-edged blotches or camo patches).
                let d_up = normal.dot(field.facing_dir);
                let cos_lo = (field.gate_lo - 0.12).max(0.0);
                if d_up <= cos_lo {
                    continue;
                }
                let dir_w = smoothstep(cos_lo, 0.98, d_up).powf(1.45);
                let s = op.eff_seed as u64;
                let wp = [pos.x, pos.y, pos.z];
                let freq_fine = (1.0 / (field.grain * 0.28).max(0.004)).clamp(12.0, 96.0);
                let freq_macro = (1.0 / (field.grain * 1.6).max(0.02)).clamp(3.0, 24.0);
                let f_fine = world_fbm_3d(wp, freq_fine, 3, tile_x, s ^ 0xD057_01);
                let f_macro = world_fbm_3d(wp, freq_macro, 2, tile_x, s ^ 0xD057_02);
                let f_speck = world_fbm_3d(wp, (freq_fine * 2.1).clamp(24.0, 140.0), 2, tile_x, s ^ 0xD057_03);
                let powder = (0.52 + 0.34 * f_fine + 0.24 * f_speck) * (0.74 + 0.34 * f_macro);
                let mut mask = (dir_w * powder * op.amount).clamp(0.0, 0.85);
                if let Some(sbvh) = sh {
                    mask *= sbvh.exposure_at(pos, normal, field.facing_dir);
                }
                if mask <= 1e-4 {
                    continue;
                }
                let w = mask as f32;
                let shade = 0.94 + 0.10 * (f_fine as f32 - 0.5);
                let cov_col = [
                    (base_lin[0] * shade).clamp(0.0, 1.0),
                    (base_lin[1] * shade).clamp(0.0, 1.0),
                    (base_lin[2] * shade).clamp(0.0, 1.0),
                ];
                sample.base_color = lerp_lin(sample.base_color, cov_col, w);
                let target_r = (0.90 + 0.08 * (1.0 - f_fine as f32)).clamp(0.84, 0.98);
                sample.roughness = (sample.roughness * (1.0 - w) + target_r * w).clamp(0.04, 1.0);
                sample.metalness = (sample.metalness * (1.0 - w)).clamp(0.0, 1.0);
            }
            CoverKind::Plain | CoverKind::Snow => {
                // Noise-broken per-texel soft cover (never follows coarse triangle edges).
                let s = op.eff_seed as u64;
                let wp = [pos.x, pos.y, pos.z];
                let mut mask =
                    eval_plain_soft_cover_weight(&field, pos, normal, tile_x, true) * stain_keep;
                if mask <= 1e-4 {
                    continue;
                }
                if let Some(sbvh) = sh {
                    mask *= sbvh.exposure_at(pos, normal, field.facing_dir);
                }
                if mask <= 1e-4 {
                    continue;
                }
                let w = mask.clamp(0.0, 1.0) as f32;
                let grain_n = world_fbm_3d(wp, 34.0, 2, tile_x, s ^ 0x6203) as f32;
                let shade = 0.94 + 0.12 * (grain_n - 0.5);
                let cov_col = [
                    (base_lin[0] * shade).clamp(0.0, 1.0),
                    (base_lin[1] * shade).clamp(0.0, 1.0),
                    (base_lin[2] * shade).clamp(0.0, 1.0),
                ];
                sample.base_color = lerp_lin(sample.base_color, cov_col, w);
                let target_r = (0.85 + 0.10 * (1.0 - grain_n)).clamp(0.76, 0.96);
                sample.roughness = (sample.roughness * (1.0 - w) + target_r * w).clamp(0.04, 1.0);
                sample.metalness = (sample.metalness * (1.0 - w)).clamp(0.0, 1.0);
            }
        }
    }
}

/// Evaluate per-texel soft cover in `painted` style (`srgb` in `[0, 1]`).
#[allow(clippy::too_many_arguments)]
pub fn apply_soft_covers_to_painted_srgb(
    covers: &[CoverOp],
    stains: &[crate::stain::StainOp],
    pos: Vec3,
    normal: Vec3,
    geom_normal: Vec3,
    ao: f32,
    cavity: f32,
    shelter: Option<&ShelterBvh>,
    tile_x: Option<f64>,
    srgb: &mut [f32; 3],
) {
    let stain_excl = crate::stain::eval_stains_exclusion(stains, pos, normal, cavity, tile_x) as f64;
    for op in covers {
        let stain_keep = if op.over_stain { 1.0 } else { (1.0 - stain_excl).clamp(0.0, 1.0) };
        if stain_keep <= 1e-4 {
            continue;
        }
        let field = SoftFieldParams::from_op(op);
        let sh = if op.sheltered { shelter } else { None };
        let base_lin = op.color.to_linear_rgb();
        let (mut mask, tone) = match op.kind {
            CoverKind::Lichen => {
                let (m, _, t) = eval_lichen_pattern(&field, pos, normal, geom_normal, tile_x);
                (m, t)
            }
            CoverKind::Moss => {
                let (m, t, _) =
                    eval_moss_pattern(&field, pos, normal, geom_normal, cavity, ao, tile_x);
                (m, t)
            }
            CoverKind::Dust => {
                let d_up = normal.dot(field.facing_dir);
                let cos_lo = (field.gate_lo - 0.12).max(0.0);
                if d_up <= cos_lo {
                    (0.0, 0.5)
                } else {
                    let dir_w = smoothstep(cos_lo, 0.98, d_up).powf(1.45);
                    let s = op.eff_seed as u64;
                    let wp = [pos.x, pos.y, pos.z];
                    let freq_fine = (1.0 / (field.grain * 0.28).max(0.004)).clamp(12.0, 96.0);
                    let freq_macro = (1.0 / (field.grain * 1.6).max(0.02)).clamp(3.0, 24.0);
                    let f_fine = world_fbm_3d(wp, freq_fine, 3, tile_x, s ^ 0xD057_01);
                    let f_macro = world_fbm_3d(wp, freq_macro, 2, tile_x, s ^ 0xD057_02);
                    let powder = (0.58 + 0.42 * f_fine) * (0.72 + 0.36 * f_macro);
                    ((dir_w * powder * op.amount).clamp(0.0, 0.85), 0.72)
                }
            }
            CoverKind::Plain | CoverKind::Snow => {
                let m = eval_plain_soft_cover_weight(&field, pos, normal, tile_x, true);
                let s = op.eff_seed as u64;
                let wp = [pos.x, pos.y, pos.z];
                let dab = world_fbm_3d(wp, (1.0 / (field.grain * 0.35)).clamp(4.0, 36.0), 2, tile_x, s ^ 0x6209);
                (m, (0.35 + 0.55 * dab).clamp(0.15, 0.92))
            }
        };
        mask *= stain_keep;
        if mask <= 1e-4 {
            continue;
        }
        if let Some(sbvh) = sh {
            mask *= sbvh.exposure_at(pos, normal, field.facing_dir);
        }
        if mask <= 1e-4 {
            continue;
        }
        if op.kind == CoverKind::Moss {
            // Painterly moss (slice 9b): crisp tufted clumps, subtle dark contact shadow just under the outer
            // fringe, warm sunlit olive tips, and rich cool-green shaded crevices.
            let muted = desat_lin(base_lin, 0.10);
            let rim = (smoothstep(0.03, 0.20, mask) * (1.0 - smoothstep(0.20, 0.46, mask))) as f32;
            if rim > 1e-4 {
                let dark = 1.0 - 0.18 * rim;
                srgb[0] *= dark;
                srgb[1] *= dark;
                srgb[2] *= (dark + 0.03 * rim).min(1.0);
            }
            let tuft_w = smoothstep(0.10, 0.72, mask).clamp(0.0, 1.0) as f32;
            if tuft_w <= 1e-4 {
                continue;
            }
            let up_light = (normal.y * 0.5 + 0.5).clamp(0.0, 1.0) as f32;
            let tip = (tone as f32 * 0.72 + up_light * 0.28).clamp(0.0, 1.0);
            let mul = (0.44 + 0.52 * tip) * (0.72 + 0.28 * ao);
            // Warm yellow-olive lift on sunlit tips; cooler deep moss in crevices/shadows
            let r_lin = (muted[0] * mul * (0.90 + 0.20 * tip)).clamp(0.0, 1.0);
            let g_lin = (muted[1] * mul * (0.94 + 0.14 * tip)).clamp(0.0, 1.0);
            let b_lin = (muted[2] * mul * (1.08 - 0.22 * tip)).clamp(0.0, 1.0);
            let cov_srgb = [
                linear_to_srgb(r_lin),
                linear_to_srgb(g_lin),
                linear_to_srgb(b_lin),
            ];
            *srgb = lerp_lin(*srgb, cov_srgb, tuft_w);
            continue;
        }
        // Lichen (slice 12c's three tones) and plain/snow/dust.
        let cov_lin = if op.kind == CoverKind::Lichen {
            let c = lichen_three_tone_linear(base_lin, tone);
            let ao_m = 0.76 + 0.24 * ao;
            [
                (c[0] * ao_m).clamp(0.0, 1.0),
                (c[1] * ao_m).clamp(0.0, 1.0),
                (c[2] * ao_m).clamp(0.0, 1.0),
            ]
        } else {
            let muted = desat_lin(base_lin, if op.kind.is_organic() { 0.14 } else { 0.0 });
            let mul = (0.56 + 0.34 * tone as f32) * (0.76 + 0.24 * ao);
            [
                (muted[0] * mul).clamp(0.0, 1.0),
                (muted[1] * mul).clamp(0.0, 1.0),
                (muted[2] * mul).clamp(0.0, 1.0),
            ]
        };
        let cov_srgb = [
            linear_to_srgb(cov_lin[0]),
            linear_to_srgb(cov_lin[1]),
            linear_to_srgb(cov_lin[2]),
        ];
        let w = mask.clamp(0.0, 1.0) as f32;
        *srgb = lerp_lin(*srgb, cov_srgb, w);
    }
}

/// Evaluate per-texel soft cover in linear RGB for software rendering (e.g. 60 m `far` tiles).
pub fn apply_soft_covers_to_linear_rgb(
    covers: &[CoverOp],
    stains: &[crate::stain::StainOp],
    pos: Vec3,
    normal: Vec3,
    tile_x: Option<f64>,
    lin: &mut [f32; 3],
) {
    let stain_excl = crate::stain::eval_stains_exclusion(stains, pos, normal, 0.0, tile_x) as f64;
    for op in covers {
        let stain_keep = if op.over_stain { 1.0 } else { (1.0 - stain_excl).clamp(0.0, 1.0) };
        if stain_keep <= 1e-4 {
            continue;
        }
        let field = SoftFieldParams::from_op(op);
        let base_lin = op.color.to_linear_rgb();
        let (mut mask, tone) = match op.kind {
            CoverKind::Lichen => {
                let (m, _, t) = eval_lichen_pattern(&field, pos, normal, normal, tile_x);
                (m, t)
            }
            CoverKind::Moss => {
                let (m, t, _) = eval_moss_pattern(&field, pos, normal, normal, 0.0, 1.0, tile_x);
                (m, t)
            }
            CoverKind::Plain | CoverKind::Snow | CoverKind::Dust => {
                (field.raw_weight_at(pos, normal), 0.5)
            }
        };
        mask *= stain_keep;
        if mask <= 1e-4 {
            continue;
        }
        let cov_col = if op.kind == CoverKind::Lichen {
            lichen_three_tone_linear(base_lin, tone)
        } else {
            let muted = desat_lin(base_lin, if op.kind.is_organic() { 0.14 } else { 0.0 });
            let mul = (0.48 + 0.32 * tone as f32).clamp(0.38, 0.88);
            [
                (muted[0] * mul).clamp(0.0, 1.0),
                (muted[1] * mul).clamp(0.0, 1.0),
                (muted[2] * mul).clamp(0.0, 1.0),
            ]
        };
        let w = (mask * 0.90).clamp(0.0, 0.92) as f32;
        *lin = lerp_lin(*lin, cov_col, w);
    }
}

/// Build an optional whole-scene `ShelterBvh` if any mesh in `scene` has sheltered per-texel soft covers.
pub fn build_scene_shelter_bvh(scene: &SceneMesh) -> Option<ShelterBvh> {
    let needs = scene
        .meshes
        .iter()
        .any(|pm| pm.soft_covers.iter().any(|op| op.sheltered));
    if !needs {
        return None;
    }
    let mut all_tris: Vec<Triangle> = Vec::new();
    for pm in &scene.meshes {
        if pm.cover_shell_meta.is_none() {
            all_tris.extend_from_slice(&pm.triangles);
        }
    }
    if let Some(tile_len) = scene.tile.filter(|&t| t.is_finite() && t > 0.0) {
        let base_count = all_tris.len();
        all_tris.reserve(base_count * 2);
        for dx in [-tile_len, tile_len] {
            let shift = Vec3::new(dx, 0.0, 0.0);
            for ti in 0..base_count {
                let mut shifted = all_tris[ti];
                shifted.v = shifted.v.map(|p| p.add(shift));
                all_tris.push(shifted);
            }
        }
    }
    Some(ShelterBvh::build(&all_tris))
}

// =========================================================================
// Watertight Multi-Pass Border-Crossing Subdivision (strictly <= 2x tris)
// =========================================================================

#[derive(Debug, Clone, Copy)]
struct SubdivTri {
    v: [Vec3; 3],
    normal: Vec3,
    v_normals: [Vec3; 3],
    cover_normals: [Vec3; 3],
    base_colors: [[f32; 3]; 3],
    uv: [[f64; 2]; 3],
    orig_color_idx: usize,
    had_vertex_colors: bool,
    texture_idx: Option<usize>,
    chip_role: ChipRole,
    orig_mat_idx: Option<usize>,
    prev_cov_w: [f32; 3],
    prev_cov_rgb: [[f32; 3]; 3],
    /// Index of the source triangle in the mesh before subdivision.
    orig_tri: u32,
}

#[inline]
fn canonical_edge_key(
    a: (i64, i64, i64),
    b: (i64, i64, i64),
) -> ((i64, i64, i64), (i64, i64, i64)) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

/// Evaluate the best split parameter `t` in `[0.15, 0.85]` along canonical edge `p0 -> p1`
/// and a priority score indicating how strongly the cover border crosses or varies along the edge.
#[allow(clippy::too_many_arguments)]
fn analyze_edge_for_split(
    p0: Vec3,
    p1: Vec3,
    cn0: Vec3,
    cn1: Vec3,
    face_normal: Vec3,
    w0: f64,
    w1: f64,
    field: &SoftFieldParams,
    bvh: Option<&ShelterBvh>,
) -> (f64, f64) {
    let edge_len = p1.sub(p0).length();
    if edge_len <= 1e-6 {
        return (0.5, 0.0);
    }
    let samples = ((edge_len / (field.grain * 0.5)).ceil() as usize).clamp(5, 17);
    let eval_t = |t: f64| -> f64 {
        let p = p0.add(p1.sub(p0).scale(t));
        let cn_raw = cn0.scale(1.0 - t).add(cn1.scale(t));
        let cn = if cn_raw.length_sq() > 1e-18 {
            cn_raw.normalize()
        } else {
            face_normal
        };
        field.weight_at(p, cn, face_normal, bvh)
    };

    let mut prev_t = 0.0;
    let mut prev_w = w0;
    let mut best_dev = 0.0_f64;
    let mut best_dev_t = 0.5_f64;
    let mut crossing_t: Option<f64> = None;
    let mut crossing_strength = 0.0_f64;
    let mut min_w = w0.min(w1);
    let mut max_w = w0.max(w1);

    for i in 1..=samples {
        let t = i as f64 / (samples + 1) as f64;
        let wt = eval_t(t);
        min_w = min_w.min(wt);
        max_w = max_w.max(wt);

        let lin = w0 + (w1 - w0) * t;
        let dev = (wt - lin).abs();
        if dev > best_dev {
            best_dev = dev;
            best_dev_t = t;
        }

        // Check for a threshold (0.5) crossing between (prev_t, prev_w) and (t, wt).
        if (prev_w - 0.5) * (wt - 0.5) <= 0.0 && (prev_w - wt).abs() > 0.04 {
            let jump = (prev_w - wt).abs();
            if jump > crossing_strength {
                crossing_strength = jump;
                // Refine crossing location with 3 bisection steps so the split vertex sits right on the border.
                let mut a_t = prev_t;
                let mut b_t = t;
                let mut a_w = prev_w;
                for _ in 0..3 {
                    let m_t = 0.5 * (a_t + b_t);
                    let m_w = eval_t(m_t);
                    if (a_w - 0.5) * (m_w - 0.5) <= 0.0 {
                        b_t = m_t;
                    } else {
                        a_t = m_t;
                        a_w = m_w;
                    }
                }
                crossing_t = Some(0.5 * (a_t + b_t));
            }
        }
        prev_t = t;
        prev_w = wt;
    }
    // Check final interval (prev_t .. 1.0) for crossing as well.
    if (prev_w - 0.5) * (w1 - 0.5) <= 0.0 && (prev_w - w1).abs() > 0.04 {
        let jump = (prev_w - w1).abs();
        if jump > crossing_strength {
            let mut a_t = prev_t;
            let mut b_t = 1.0;
            let mut a_w = prev_w;
            for _ in 0..3 {
                let m_t = 0.5 * (a_t + b_t);
                let m_w = eval_t(m_t);
                if (a_w - 0.5) * (m_w - 0.5) <= 0.0 {
                    b_t = m_t;
                } else {
                    a_t = m_t;
                    a_w = m_w;
                }
            }
            crossing_t = Some(0.5 * (a_t + b_t));
        }
    }

    let range = max_w - min_w;
    let end_diff = (w0 - w1).abs();
    if range < 0.08 && best_dev < 0.04 {
        return (0.5, 0.0);
    }

    let same_side = (w0 >= 0.5 && w1 >= 0.5) || (w0 < 0.5 && w1 < 0.5);
    let chosen_t = if same_side && best_dev > 0.15 {
        best_dev_t
    } else if let Some(ct) = crossing_t {
        // Splitting right at w=0.5 on a 1->0 edge barely changes linear interpolation and causes
        // long grey-green fades. Placing the split on the knee of the larger side keeps the
        // covered/bare interior pure and concentrates the soft blend into a narrow border.
        let knee_offset = (field.grain * 0.25 / edge_len).clamp(0.05, 0.16);
        let t_lo = (ct - knee_offset).clamp(0.15, 0.85);
        let t_hi = (ct + knee_offset).clamp(0.15, 0.85);
        let dev_lo = (eval_t(t_lo) - (w0 + (w1 - w0) * t_lo)).abs();
        let dev_hi = (eval_t(t_hi) - (w0 + (w1 - w0) * t_hi)).abs();
        if dev_lo >= dev_hi {
            t_lo
        } else {
            t_hi
        }
    } else if best_dev > 0.08 {
        best_dev_t
    } else {
        0.5
    };

    let t_clamped = chosen_t.clamp(0.15, 0.85);
    let border_bonus = if crossing_t.is_some() { 0.45 } else { 0.0 };
    let score = (best_dev * 2.5 + end_diff * 0.8 + border_bonus) * edge_len.max(0.05);
    (t_clamped, score)
}

/// Multi-pass watertight edge-based subdivision that spends up to `+orig_tris.len()` triangles
/// (strictly <= 2x total) along patch/shelter borders inside faces.
fn subdivide_for_soft_cover(
    pm: &PartMesh,
    field: &SoftFieldParams,
    bvh: Option<&ShelterBvh>,
    allowed: Option<&[bool]>,
    budget_override: Option<usize>,
) -> (Vec<SubdivTri>, Vec<[f64; 3]>) {
    let n_orig = pm.triangles.len();
    let corner_normals = compute_cover_corner_normals(&pm.triangles);
    // Slice 12c: a merged part's leaf covers reach only that leaf's triangles.
    let tri_allowed = |ti: u32| allowed.is_none_or(|m| m.get(ti as usize).copied().unwrap_or(false));

    let mut work: Vec<SubdivTri> = Vec::with_capacity(n_orig);
    let mut weights: Vec<[f64; 3]> = Vec::with_capacity(n_orig);

    for (ti, tri) in pm.triangles.iter().enumerate() {
        let cn = corner_normals[ti];
        let ws = if tri_allowed(ti as u32) {
            [
                field.weight_at(tri.v[0], cn[0], tri.normal, bvh),
                field.weight_at(tri.v[1], cn[1], tri.normal, bvh),
                field.weight_at(tri.v[2], cn[2], tri.normal, bvh),
            ]
        } else {
            [0.0; 3]
        };
        let orig_mat_idx = pm.tri_material.get(ti).copied().flatten();
        let (prev_cov_w, prev_cov_rgb) = pm
            .tri_cover_blend
            .get(ti)
            .copied()
            .unwrap_or(([0.0; 3], [[0.0; 3]; 3]));
        work.push(SubdivTri {
            v: tri.v,
            normal: tri.normal,
            v_normals: tri.v_normals,
            cover_normals: cn,
            base_colors: tri_base_linear_colors(tri, &pm.colors, &pm.textures),
            uv: tri.uv,
            orig_color_idx: tri.color_idx,
            had_vertex_colors: tri.vertex_colors.is_some(),
            texture_idx: tri.texture_idx,
            chip_role: tri.chip_role,
            orig_mat_idx,
            prev_cov_w,
            prev_cov_rgb,
            orig_tri: ti as u32,
        });
        weights.push(ws);
    }

    if n_orig == 0 || field.amount <= 1e-12 {
        return (work, weights);
    }

    type EdgeKey = ((i64, i64, i64), (i64, i64, i64));
    // Organic cover kinds (`lichen`, `moss`) subdivide border regions more finely in flat/toon
    // so curved rosette/cushion edges never trace coarse triangle lines; plain snow/dust keeps
    // Slice 7b's strict <= 2x triangle limit.
    let (mut remaining_budget, max_passes) = match budget_override {
        Some(b) => (b, if b == 0 { 0_usize } else { 3_usize }),
        None => {
            // Keep the "at most doubling" guarantee per part (<= 2x base triangles) in every style that subdivides.
            (n_orig, if field.kind.is_organic() { 4_usize } else { 3_usize })
        }
    };

    for _pass in 0..max_passes {
        if remaining_budget == 0 {
            break;
        }
        // Map canonical undirected edge -> (incident_tri_count, best_score, best_t_canonical)
        let mut edge_info: HashMap<EdgeKey, (usize, f64, f64)> =
            HashMap::with_capacity(work.len() * 2);

        for (ti, st) in work.iter().enumerate() {
            // Quick skip: if face points sharply away from facing and all corners are bare, skip edge sampling.
            let max_dot = st.cover_normals[0]
                .dot(field.facing_dir)
                .max(st.cover_normals[1].dot(field.facing_dir))
                .max(st.cover_normals[2].dot(field.facing_dir));
            if max_dot <= field.gate_lo {
                continue;
            }
            let qs = [
                quantize_pos(st.v[0]),
                quantize_pos(st.v[1]),
                quantize_pos(st.v[2]),
            ];
            let ws = weights[ti];
            for e in 0..3 {
                let a = e;
                let b = (e + 1) % 3;
                let (key, p0, p1, cn0, cn1, w0, w1) = if qs[a] <= qs[b] {
                    (
                        (qs[a], qs[b]),
                        st.v[a],
                        st.v[b],
                        st.cover_normals[a],
                        st.cover_normals[b],
                        ws[a],
                        ws[b],
                    )
                } else {
                    (
                        (qs[b], qs[a]),
                        st.v[b],
                        st.v[a],
                        st.cover_normals[b],
                        st.cover_normals[a],
                        ws[b],
                        ws[a],
                    )
                };
                let (t_best, score) =
                    analyze_edge_for_split(p0, p1, cn0, cn1, st.normal, w0, w1, field, bvh);
                let entry = edge_info.entry(key).or_insert((0, 0.0, 0.5));
                entry.0 += 1;
                if score > entry.1 {
                    entry.1 = score;
                    entry.2 = t_best;
                }
            }
        }

        // Also count bare incident triangles sharing any candidate edge so watertight splitting
        // budgets their exact degree too!
        let mut full_deg: HashMap<EdgeKey, usize> = HashMap::new();
        for st in &work {
            let qs = [
                quantize_pos(st.v[0]),
                quantize_pos(st.v[1]),
                quantize_pos(st.v[2]),
            ];
            for e in 0..3 {
                let key = canonical_edge_key(qs[e], qs[(e + 1) % 3]);
                if edge_info.contains_key(&key) {
                    *full_deg.entry(key).or_insert(0) += 1;
                }
            }
        }

        let mut candidates: Vec<(f64, usize, f64, EdgeKey)> = edge_info
            .into_iter()
            .filter_map(|(k, (_cnt, score, t_canon))| {
                if score > 0.0 {
                    let deg = *full_deg.get(&k).unwrap_or(&1);
                    Some((score, deg, t_canon, k))
                } else {
                    None
                }
            })
            .collect();

        if candidates.is_empty() {
            break;
        }

        candidates.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.3.cmp(&b.3)));

        let mut split_edges: HashMap<EdgeKey, f64> = HashMap::new();
        let mut added_this_pass = 0_usize;
        for &(_, deg, t_canon, key) in &candidates {
            if added_this_pass + deg <= remaining_budget {
                split_edges.insert(key, t_canon);
                added_this_pass += deg;
                if added_this_pass == remaining_budget {
                    break;
                }
            }
        }

        if split_edges.is_empty() {
            break;
        }

        let mut next_tris: Vec<SubdivTri> = Vec::with_capacity(work.len() + added_this_pass);
        let mut next_weights: Vec<[f64; 3]> = Vec::with_capacity(work.len() + added_this_pass);

        let make_split_pt = |st: &SubdivTri,
                             qa: (i64, i64, i64),
                             qb: (i64, i64, i64),
                             a: usize,
                             b: usize,
                             t_canon: f64|
         -> (Vec3, Vec3, Vec3, [f32; 3], [f64; 2], f64, f32, [f32; 3]) {
            let t = if qa <= qb { t_canon } else { 1.0 - t_canon };
            let pos = st.v[a].add(st.v[b].sub(st.v[a]).scale(t));
            let vn_raw = st.v_normals[a].scale(1.0 - t).add(st.v_normals[b].scale(t));
            let vn = if vn_raw.length_sq() > 1e-18 {
                vn_raw.normalize()
            } else {
                st.normal
            };
            let cn_raw = st.cover_normals[a]
                .scale(1.0 - t)
                .add(st.cover_normals[b].scale(t));
            let cn = if cn_raw.length_sq() > 1e-18 {
                cn_raw.normalize()
            } else {
                st.normal
            };
            let col = lerp_lin(st.base_colors[a], st.base_colors[b], t as f32);
            let uv = lerp_uv(st.uv[a], st.uv[b], t);
            let w = if tri_allowed(st.orig_tri) {
                field.weight_at(pos, cn, st.normal, bvh)
            } else {
                0.0
            };
            let pcw = st.prev_cov_w[a] * (1.0 - t as f32) + st.prev_cov_w[b] * (t as f32);
            let pcr = lerp_lin(st.prev_cov_rgb[a], st.prev_cov_rgb[b], t as f32);
            (pos, vn, cn, col, uv, w, pcw, pcr)
        };

        let push_sub = |out_t: &mut Vec<SubdivTri>,
                        out_w: &mut Vec<[f64; 3]>,
                        st: &SubdivTri,
                        v: [Vec3; 3],
                        v_normals: [Vec3; 3],
                        cover_normals: [Vec3; 3],
                        base_colors: [[f32; 3]; 3],
                        uv: [[f64; 2]; 3],
                        w: [f64; 3],
                        prev_cov_w: [f32; 3],
                        prev_cov_rgb: [[f32; 3]; 3]| {
            out_t.push(SubdivTri {
                v,
                normal: st.normal,
                v_normals,
                cover_normals,
                base_colors,
                uv,
                orig_color_idx: st.orig_color_idx,
                had_vertex_colors: st.had_vertex_colors,
                texture_idx: st.texture_idx,
                chip_role: st.chip_role,
                orig_mat_idx: st.orig_mat_idx,
                prev_cov_w,
                prev_cov_rgb,
                orig_tri: st.orig_tri,
            });
            out_w.push(w);
        };

        for (ti, st) in work.iter().enumerate() {
            let qs = [
                quantize_pos(st.v[0]),
                quantize_pos(st.v[1]),
                quantize_pos(st.v[2]),
            ];
            let ws = weights[ti];
            let t0 = split_edges.get(&canonical_edge_key(qs[0], qs[1])).copied();
            let t1 = split_edges.get(&canonical_edge_key(qs[1], qs[2])).copied();
            let t2 = split_edges.get(&canonical_edge_key(qs[2], qs[0])).copied();

            let count = (t0.is_some() as u8) + (t1.is_some() as u8) + (t2.is_some() as u8);
            match count {
                0 => {
                    next_tris.push(*st);
                    next_weights.push(ws);
                }
                1 => {
                    let (a, b, c, tc) = if let Some(t) = t0 {
                        (0, 1, 2, t)
                    } else if let Some(t) = t1 {
                        (1, 2, 0, t)
                    } else {
                        (2, 0, 1, t2.unwrap())
                    };
                    let (mp, mvn, mcn, mc, muv, mw, mpcw, mpcr) =
                        make_split_pt(st, qs[a], qs[b], a, b, tc);
                    push_sub(
                        &mut next_tris,
                        &mut next_weights,
                        st,
                        [st.v[a], mp, st.v[c]],
                        [st.v_normals[a], mvn, st.v_normals[c]],
                        [st.cover_normals[a], mcn, st.cover_normals[c]],
                        [st.base_colors[a], mc, st.base_colors[c]],
                        [st.uv[a], muv, st.uv[c]],
                        [ws[a], mw, ws[c]],
                        [st.prev_cov_w[a], mpcw, st.prev_cov_w[c]],
                        [st.prev_cov_rgb[a], mpcr, st.prev_cov_rgb[c]],
                    );
                    push_sub(
                        &mut next_tris,
                        &mut next_weights,
                        st,
                        [mp, st.v[b], st.v[c]],
                        [mvn, st.v_normals[b], st.v_normals[c]],
                        [mcn, st.cover_normals[b], st.cover_normals[c]],
                        [mc, st.base_colors[b], st.base_colors[c]],
                        [muv, st.uv[b], st.uv[c]],
                        [mw, ws[b], ws[c]],
                        [mpcw, st.prev_cov_w[b], st.prev_cov_w[c]],
                        [mpcr, st.prev_cov_rgb[b], st.prev_cov_rgb[c]],
                    );
                }
                2 => {
                    let (a, b, c, tc1, tc2) = if t2.is_none() {
                        (0, 1, 2, t0.unwrap(), t1.unwrap())
                    } else if t0.is_none() {
                        (1, 2, 0, t1.unwrap(), t2.unwrap())
                    } else {
                        (2, 0, 1, t2.unwrap(), t0.unwrap())
                    };
                    let (m1p, m1vn, m1cn, m1c, m1uv, m1w, m1pcw, m1pcr) =
                        make_split_pt(st, qs[a], qs[b], a, b, tc1);
                    let (m2p, m2vn, m2cn, m2c, m2uv, m2w, m2pcw, m2pcr) =
                        make_split_pt(st, qs[b], qs[c], b, c, tc2);
                    push_sub(
                        &mut next_tris,
                        &mut next_weights,
                        st,
                        [m1p, st.v[b], m2p],
                        [m1vn, st.v_normals[b], m2vn],
                        [m1cn, st.cover_normals[b], m2cn],
                        [m1c, st.base_colors[b], m2c],
                        [m1uv, st.uv[b], m2uv],
                        [m1w, ws[b], m2w],
                        [m1pcw, st.prev_cov_w[b], m2pcw],
                        [m1pcr, st.prev_cov_rgb[b], m2pcr],
                    );
                    let d_a_m2 = st.v[a].sub(m2p).length_sq();
                    let d_c_m1 = st.v[c].sub(m1p).length_sq();
                    if d_a_m2 <= d_c_m1 {
                        push_sub(
                            &mut next_tris,
                            &mut next_weights,
                            st,
                            [st.v[a], m1p, m2p],
                            [st.v_normals[a], m1vn, m2vn],
                            [st.cover_normals[a], m1cn, m2cn],
                            [st.base_colors[a], m1c, m2c],
                            [st.uv[a], m1uv, m2uv],
                            [ws[a], m1w, m2w],
                            [st.prev_cov_w[a], m1pcw, m2pcw],
                            [st.prev_cov_rgb[a], m1pcr, m2pcr],
                        );
                        push_sub(
                            &mut next_tris,
                            &mut next_weights,
                            st,
                            [st.v[a], m2p, st.v[c]],
                            [st.v_normals[a], m2vn, st.v_normals[c]],
                            [st.cover_normals[a], m2cn, st.cover_normals[c]],
                            [st.base_colors[a], m2c, st.base_colors[c]],
                            [st.uv[a], m2uv, st.uv[c]],
                            [ws[a], m2w, ws[c]],
                            [st.prev_cov_w[a], m2pcw, st.prev_cov_w[c]],
                            [st.prev_cov_rgb[a], m2pcr, st.prev_cov_rgb[c]],
                        );
                    } else {
                        push_sub(
                            &mut next_tris,
                            &mut next_weights,
                            st,
                            [st.v[a], m1p, st.v[c]],
                            [st.v_normals[a], m1vn, st.v_normals[c]],
                            [st.cover_normals[a], m1cn, st.cover_normals[c]],
                            [st.base_colors[a], m1c, st.base_colors[c]],
                            [st.uv[a], m1uv, st.uv[c]],
                            [ws[a], m1w, ws[c]],
                            [st.prev_cov_w[a], m1pcw, st.prev_cov_w[c]],
                            [st.prev_cov_rgb[a], m1pcr, st.prev_cov_rgb[c]],
                        );
                        push_sub(
                            &mut next_tris,
                            &mut next_weights,
                            st,
                            [m1p, m2p, st.v[c]],
                            [m1vn, m2vn, st.v_normals[c]],
                            [m1cn, m2cn, st.cover_normals[c]],
                            [m1c, m2c, st.base_colors[c]],
                            [m1uv, m2uv, st.uv[c]],
                            [m1w, m2w, ws[c]],
                            [m1pcw, m2pcw, st.prev_cov_w[c]],
                            [m1pcr, m2pcr, st.prev_cov_rgb[c]],
                        );
                    }
                }
                3 => {
                    let (m0p, m0vn, m0cn, m0c, m0uv, m0w, m0pcw, m0pcr) =
                        make_split_pt(st, qs[0], qs[1], 0, 1, t0.unwrap());
                    let (m1p, m1vn, m1cn, m1c, m1uv, m1w, m1pcw, m1pcr) =
                        make_split_pt(st, qs[1], qs[2], 1, 2, t1.unwrap());
                    let (m2p, m2vn, m2cn, m2c, m2uv, m2w, m2pcw, m2pcr) =
                        make_split_pt(st, qs[2], qs[0], 2, 0, t2.unwrap());
                    push_sub(
                        &mut next_tris,
                        &mut next_weights,
                        st,
                        [st.v[0], m0p, m2p],
                        [st.v_normals[0], m0vn, m2vn],
                        [st.cover_normals[0], m0cn, m2cn],
                        [st.base_colors[0], m0c, m2c],
                        [st.uv[0], m0uv, m2uv],
                        [ws[0], m0w, m2w],
                        [st.prev_cov_w[0], m0pcw, m2pcw],
                        [st.prev_cov_rgb[0], m0pcr, m2pcr],
                    );
                    push_sub(
                        &mut next_tris,
                        &mut next_weights,
                        st,
                        [m0p, st.v[1], m1p],
                        [m0vn, st.v_normals[1], m1vn],
                        [m0cn, st.cover_normals[1], m1cn],
                        [m0c, st.base_colors[1], m1c],
                        [m0uv, st.uv[1], m1uv],
                        [m0w, ws[1], m1w],
                        [m0pcw, st.prev_cov_w[1], m1pcw],
                        [m0pcr, st.prev_cov_rgb[1], m1pcr],
                    );
                    push_sub(
                        &mut next_tris,
                        &mut next_weights,
                        st,
                        [m2p, m1p, st.v[2]],
                        [m2vn, m1vn, st.v_normals[2]],
                        [m2cn, m1cn, st.cover_normals[2]],
                        [m2c, m1c, st.base_colors[2]],
                        [m2uv, m1uv, st.uv[2]],
                        [m2w, m1w, ws[2]],
                        [m2pcw, m1pcw, st.prev_cov_w[2]],
                        [m2pcr, m1pcr, st.prev_cov_rgb[2]],
                    );
                    push_sub(
                        &mut next_tris,
                        &mut next_weights,
                        st,
                        [m0p, m1p, m2p],
                        [m0vn, m1vn, m2vn],
                        [m0cn, m1cn, m2cn],
                        [m0c, m1c, m2c],
                        [m0uv, m1uv, m2uv],
                        [m0w, m1w, m2w],
                        [m0pcw, m1pcw, m2pcw],
                        [m0pcr, m1pcr, m2pcr],
                    );
                }
                _ => unreachable!(),
            }
        }

        remaining_budget = remaining_budget.saturating_sub(added_this_pass);
        work = next_tris;
        weights = next_weights;
    }

    (work, weights)
}

/// The refinement budget for op `idx` of `n_ops` chained covers, so that together they never
/// take a part past `max_total` triangles (slice 9b: "at most doubling" per part, for any number
/// of covers). `None` for a single cover keeps the per-cover default.
fn chained_cover_budget(n_ops: usize, idx: usize, current: usize, max_total: usize) -> Option<usize> {
    if n_ops <= 1 {
        return None;
    }
    let remaining_ops = n_ops - idx;
    let avail = max_total.saturating_sub(current);
    Some(if remaining_ops <= 1 {
        avail
    } else {
        (avail / remaining_ops).max(if avail > 0 { 1 } else { 0 })
    })
}

/// Apply one or more soft `CoverOp`s onto `pm` with a SINGLE refinement budget bounded to at most
/// doubling `pm.triangles.len()` (holding the "at most doubling" promise per part regardless of
/// how many soft covers are chained on it). A merged part's cover sets (slice 12c) stay aligned
/// with the subdivided triangles.
pub fn apply_soft_covers_batch_to_mesh(
    pm: &mut PartMesh,
    ops: &[CoverOp],
    bvh: Option<&ShelterBvh>,
) {
    let n = ops.iter().filter(|op| op.amount > 1e-12).count();
    let mut share = CoverBudget::new(pm.triangles.len(), n);
    apply_soft_covers_batch_shared(pm, ops, bvh, &mut share);
}

/// One "at most doubling" refinement budget shared by every subdividing cover of a part: its
/// part-wide covers and, for a merged part, its leaves' covers (slice 9b, round 4).
pub(crate) struct CoverBudget {
    max_total: usize,
    n_ops: usize,
    next: usize,
    /// Slice 27: the part's share of the asset's headroom caps it below doubling.
    capped: bool,
}

impl CoverBudget {
    pub(crate) fn new(base_tris: usize, n_ops: usize) -> Self {
        CoverBudget { max_total: base_tris.saturating_mul(2), n_ops, next: 0, capped: false }
    }

    /// As [`CoverBudget::new`], the covers together adding at most `extra` triangles when given
    /// (slice 27: the part's share of the asset budget's headroom, see
    /// `resolve_scene_covers_budgeted`). One rule: a part's covers share one budget, which is
    /// "at most doubling" and, inside an asset budget, at most the part's share of the headroom.
    pub(crate) fn new_capped(base_tris: usize, n_ops: usize, extra: Option<usize>) -> Self {
        let doubling = base_tris.saturating_mul(2);
        match extra {
            Some(e) => CoverBudget {
                max_total: doubling.min(base_tris.saturating_add(e)),
                n_ops,
                next: 0,
                capped: true,
            },
            None => Self::new(base_tris, n_ops),
        }
    }

    fn take(&mut self, current: usize) -> Option<usize> {
        if self.capped && self.n_ops <= 1 {
            self.next += 1;
            return Some(self.max_total.saturating_sub(current));
        }
        let b = chained_cover_budget(self.n_ops, self.next.min(self.n_ops.saturating_sub(1)), current, self.max_total);
        self.next += 1;
        b
    }
}

/// The number of a merged part's leaf covers that subdivide (see `resolve_merged_cover_sets`).
pub(crate) fn merged_subdividing_cover_count(pm: &PartMesh, is_baked: bool) -> usize {
    match pm.merged_covers.as_ref() {
        Some(cs) if cs.fits(pm.triangles.len()) => cs
            .sets
            .iter()
            .flat_map(|s| s.covers.iter())
            .filter(|op| op.amount > 1e-12 && !(is_baked && op.kind.is_organic()))
            .count(),
        _ => 0,
    }
}

pub(crate) fn apply_soft_covers_batch_shared(
    pm: &mut PartMesh,
    ops: &[CoverOp],
    bvh: Option<&ShelterBvh>,
    share: &mut CoverBudget,
) {
    let active: Vec<&CoverOp> = ops.iter().filter(|op| op.amount > 1e-12).collect();
    if active.is_empty() {
        return;
    }
    let sets = pm
        .merged_covers
        .take()
        .filter(|cs| cs.fits(pm.triangles.len()));
    let mut tri_set: Option<Vec<u32>> = sets.as_ref().map(|cs| cs.tri_set.clone());
    for op in active.iter() {
        let budget = share.take(pm.triangles.len());
        let origin = apply_soft_cover_to_mesh_masked_budget(pm, op, bvh, None, None, budget);
        if let Some(ts) = tri_set.as_mut() {
            *ts = origin.iter().map(|&o| ts[o as usize]).collect();
        }
    }
    pm.merged_covers = sets.map(|cs| {
        std::sync::Arc::new(crate::scene::CoverSets {
            sets: cs.sets.clone(),
            tri_set: tri_set.unwrap_or_default(),
        })
    });
}

/// Apply a single soft `CoverOp` directly onto a `PartMesh`, using optional whole-asset `ShelterBvh`.
pub fn apply_soft_cover_to_mesh(pm: &mut PartMesh, op: &CoverOp, bvh: Option<&ShelterBvh>) {
    apply_soft_cover_to_mesh_masked(pm, op, bvh, None, None);
}

/// Apply a soft `CoverOp` to the triangles of `pm` where `allowed` is true (all when `None`),
/// keeping cover out of `stains` (default: the mesh's own). Returns, for every resulting
/// triangle, the index of the triangle it came from.
pub fn apply_soft_cover_to_mesh_masked(
    pm: &mut PartMesh,
    op: &CoverOp,
    bvh: Option<&ShelterBvh>,
    allowed: Option<&[bool]>,
    stains: Option<&[crate::stain::StainOp]>,
) -> Vec<u32> {
    apply_soft_cover_to_mesh_masked_budget(pm, op, bvh, allowed, stains, None)
}

/// `apply_soft_cover_to_mesh_masked` with an optional refinement budget (chained covers).
fn apply_soft_cover_to_mesh_masked_budget(
    pm: &mut PartMesh,
    op: &CoverOp,
    bvh: Option<&ShelterBvh>,
    allowed: Option<&[bool]>,
    stains: Option<&[crate::stain::StainOp]>,
    budget_override: Option<usize>,
) -> Vec<u32> {
    let shelter = if op.sheltered { bvh } else { None };
    let field = SoftFieldParams::from_op(op);
    let (sub_tris, sub_weights) =
        subdivide_for_soft_cover(pm, &field, shelter, allowed, budget_override);
    let mut orig_tris: Vec<u32> = Vec::with_capacity(sub_tris.len());
    let excl_stains: Vec<crate::stain::StainOp> = match stains {
        Some(s) => s.to_vec(),
        None => pm.stains.clone(),
    };
    let cover_lin = op.color.to_linear_rgb();

    let white_carrier = Color {
        r: 255,
        g: 255,
        b: 255,
        hex: "#ffffff".to_string(),
        name: Some("white".to_string()),
    };

    let mut any_covered = false;
    let had_tri_mat = !pm.tri_material.is_empty();
    let mut new_tris = Vec::with_capacity(sub_tris.len());
    let mut new_tri_mat: Vec<Option<usize>> = if had_tri_mat {
        Vec::with_capacity(sub_tris.len())
    } else {
        Vec::new()
    };
    let mut new_cover_blend: Vec<([f32; 3], [[f32; 3]; 3])> = Vec::with_capacity(sub_tris.len());
    for (st, ws) in sub_tris.into_iter().zip(sub_weights.into_iter()) {
        orig_tris.push(st.orig_tri);
        if had_tri_mat {
            new_tri_mat.push(st.orig_mat_idx);
        }
        let mut ws = ws;
        if !op.over_stain && !excl_stains.is_empty() {
            for k in 0..3 {
                let excl = crate::stain::eval_stains_exclusion(
                    &excl_stains,
                    st.v[k],
                    st.cover_normals[k],
                    0.0,
                    None,
                ) as f64;
                ws[k] *= (1.0 - excl).clamp(0.0, 1.0);
            }
        }
        let mut out_w = [0.0_f32; 3];
        let mut out_c = [[0.0_f32; 3]; 3];
        for k in 0..3 {
            let pw = st.prev_cov_w[k].clamp(0.0, 1.0);
            let nw = (ws[k] as f32).clamp(0.0, 1.0);
            let cw = 1.0 - (1.0 - pw) * (1.0 - nw);
            out_w[k] = cw;
            if cw > 1e-6 {
                let pc = st.prev_cov_rgb[k];
                let w_prev = pw * (1.0 - nw);
                out_c[k] = [
                    (pc[0] * w_prev + cover_lin[0] * nw) / cw,
                    (pc[1] * w_prev + cover_lin[1] * nw) / cw,
                    (pc[2] * w_prev + cover_lin[2] * nw) / cw,
                ];
            }
        }
        new_cover_blend.push((out_w, out_c));

        let max_w = ws[0].max(ws[1]).max(ws[2]);
        if max_w > 1e-6 {
            any_covered = true;
            let vertex_cov_col = |k: usize| -> [f32; 3] {
                if op.kind == CoverKind::Lichen {
                    let (_, _, tone) =
                        eval_lichen_pattern(&field, st.v[k], st.cover_normals[k], st.cover_normals[k], None);
                    lichen_three_tone_linear(cover_lin, tone)
                } else if op.kind == CoverKind::Moss {
                    let (_, tone, _) = eval_moss_pattern(
                        &field,
                        st.v[k],
                        st.cover_normals[k],
                        st.cover_normals[k],
                        0.0,
                        1.0,
                        None,
                    );
                    let mul = (0.68 + 0.58 * tone as f32).clamp(0.45, 1.28);
                    [
                        (cover_lin[0] * mul).clamp(0.0, 1.0),
                        (cover_lin[1] * mul).clamp(0.0, 1.0),
                        (cover_lin[2] * mul).clamp(0.0, 1.0),
                    ]
                } else {
                    cover_lin
                }
            };
            let vc = [
                lerp_lin(st.base_colors[0], vertex_cov_col(0), ws[0] as f32),
                lerp_lin(st.base_colors[1], vertex_cov_col(1), ws[1] as f32),
                lerp_lin(st.base_colors[2], vertex_cov_col(2), ws[2] as f32),
            ];
            // On textured faces, bind to a neutral white carrier of the same TextureSpec so
            // `baseColorFactor * baseColorTexture * COLOR_0` blends the cover colour cleanly over
            // the texture without double-multiplying the base shade (sharing the baked JPEG).
            let tex_idx = st.texture_idx.map(|old_ti| {
                let mut carrier = pm.textures[old_ti].clone();
                carrier.color = white_carrier.clone();
                intern_texture_vec(&mut pm.textures, &carrier)
            });
            new_tris.push(Triangle {
                v: st.v,
                normal: st.normal,
                v_normals: st.v_normals,
                color_idx: 0,
                vertex_colors: Some(vc),
                uv: st.uv,
                texture_idx: tex_idx,
                chip_role: st.chip_role,
            });
        } else {
            new_tris.push(Triangle {
                v: st.v,
                normal: st.normal,
                v_normals: st.v_normals,
                color_idx: st.orig_color_idx,
                vertex_colors: if st.had_vertex_colors {
                    Some(st.base_colors)
                } else {
                    None
                },
                uv: st.uv,
                texture_idx: st.texture_idx,
                chip_role: st.chip_role,
            });
        }
    }

    if any_covered {
        intern_color_vec(&mut pm.palette_colors, &op.color);
        pm.tri_cover_blend = new_cover_blend;
    } else if !pm.tri_cover_blend.is_empty() {
        pm.tri_cover_blend = new_cover_blend;
    }
    if had_tri_mat {
        pm.tri_material = new_tri_mat;
    }
    pm.triangles = new_tris;
    orig_tris
}

/// Apply a part-wide cover to every triangle, keeping a merged part's cover sets aligned with
/// the subdivided triangles.
#[allow(dead_code)]
fn apply_part_cover_keeping_sets(pm: &mut PartMesh, op: &CoverOp, bvh: Option<&ShelterBvh>) {
    apply_soft_covers_batch_to_mesh(pm, std::slice::from_ref(op), bvh);
}

/// Resolve a merged part's per-triangle cover sets (slice 12c). Organic covers in baked styles
/// stay deferred per texel; every other cover is applied to its own leaf's triangles only.
/// Part-wide covers already deferred on the mesh (`pm.soft_covers`) and part-wide stains apply
/// to every set. Afterwards `soft_covers` and `stains` hold the union, for code that only asks
/// whether a mesh has covers.
pub fn resolve_merged_cover_sets(pm: &mut PartMesh, is_baked: bool, bvh: Option<&ShelterBvh>) -> bool {
    let n = merged_subdividing_cover_count(pm, is_baked);
    let mut share = CoverBudget::new(pm.triangles.len(), n);
    resolve_merged_cover_sets_shared(pm, is_baked, bvh, &mut share)
}

pub(crate) fn resolve_merged_cover_sets_shared(
    pm: &mut PartMesh,
    is_baked: bool,
    bvh: Option<&ShelterBvh>,
    share: &mut CoverBudget,
) -> bool {
    let Some(cs) = pm.merged_covers.take() else {
        return false;
    };
    if !cs.fits(pm.triangles.len()) {
        return false;
    }
    let mut tri_set = cs.tri_set.clone();
    let mut sets: Vec<crate::scene::CoverSet> = Vec::with_capacity(cs.sets.len());
    let mut modified = false;
    // Slice 9b: the leaves' covers share one "at most doubling" budget for the merged part
    // (`share`, together with the part-wide covers).
    for (k, set) in cs.sets.iter().enumerate() {
        let mut all_stains = pm.stains.clone();
        all_stains.extend(set.stains.iter().cloned());
        let mut deferred = pm.soft_covers.clone();
        for op in &set.covers {
            if op.amount <= 1e-12 {
                continue;
            }
            intern_color_vec(&mut pm.palette_colors, &op.color);
            if is_baked && op.kind.is_organic() {
                deferred.push(op.clone());
                continue;
            }
            let allowed: Vec<bool> = tri_set.iter().map(|&s| s as usize == k).collect();
            let budget = share.take(pm.triangles.len());
            let origin = apply_soft_cover_to_mesh_masked_budget(
                pm,
                op,
                bvh,
                Some(&allowed),
                Some(&all_stains),
                budget,
            );
            tri_set = origin.iter().map(|&o| tri_set[o as usize]).collect();
            modified = true;
            if is_baked {
                deferred.push(op.clone());
            }
        }
        sets.push(crate::scene::CoverSet {
            covers: deferred,
            stains: all_stains,
        });
    }
    let mut union_covers: Vec<CoverOp> = Vec::new();
    let mut union_stains: Vec<crate::stain::StainOp> = Vec::new();
    for s in &sets {
        for op in &s.covers {
            if !union_covers.contains(op) {
                union_covers.push(op.clone());
            }
        }
        for st in &s.stains {
            if !union_stains.contains(st) {
                union_stains.push(st.clone());
            }
        }
    }
    pm.soft_covers = union_covers;
    pm.stains = union_stains;
    pm.merged_covers = Some(std::sync::Arc::new(crate::scene::CoverSets { sets, tri_set }));
    modified
}

// =========================================================================
// Closed, Budgeted Cover Shell Builder (<= ~1.5x covered faces)
// =========================================================================

fn select_hard_cover_triangles(
    pm: &PartMesh,
    facing: Direction,
    within_deg: f64,
    amount: f64,
    eff_seed: i64,
    shape_bounds: Aabb,
) -> Vec<usize> {
    let facing_dir = facing.unit_vec();
    let cos_thresh = within_deg.to_radians().cos();

    let qualifying: Vec<usize> = pm
        .triangles
        .iter()
        .enumerate()
        .filter_map(|(i, tri)| {
            if tri.normal.dot(facing_dir) >= cos_thresh - 1e-9 {
                Some(i)
            } else {
                None
            }
        })
        .collect();

    if amount <= 1e-12 || qualifying.is_empty() {
        Vec::new()
    } else if amount >= 1.0 - 1e-12 {
        qualifying
    } else {
        let (sx, sy, sz) = shape_bounds.size();
        let diag = (sx * sx + sy * sy + sz * sz).sqrt();
        let patch_scale = (diag * 0.25).max(0.12);
        let target_count = ((qualifying.len() as f64) * amount)
            .round()
            .clamp(1.0, qualifying.len() as f64) as usize;
        let mut scored: Vec<(f64, u64, usize)> = qualifying
            .into_iter()
            .map(|ti| {
                let tri = &pm.triangles[ti];
                let centroid = tri.v[0].add(tri.v[1]).add(tri.v[2]).scale(1.0 / 3.0);
                let score = value_noise_3d(centroid, patch_scale, eff_seed);
                let tie = mix64(
                    (eff_seed as u64) ^ ((ti as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)),
                );
                (score, tie, ti)
            })
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        scored
            .into_iter()
            .take(target_count)
            .map(|(_, _, ti)| ti)
            .collect()
    }
}

#[inline]
fn make_shell_tri(
    a: Vec3,
    b: Vec3,
    c: Vec3,
    fallback_n: Vec3,
    vc: Option<[[f32; 3]; 3]>,
) -> Triangle {
    let cross = b.sub(a).cross(c.sub(a));
    let len = cross.length();
    let normal = if len > 1e-12 {
        cross.scale(1.0 / len)
    } else {
        fallback_n
    };
    let uv = box_project_tri([a, b, c], normal);
    Triangle {
        v: [a, b, c],
        normal,
        v_normals: [normal, normal, normal],
        color_idx: 0,
        vertex_colors: vc,
        uv,
        texture_idx: None,
        chip_role: ChipRole::None,
    }
}

/// Extract a single simple directed boundary cycle from unmatched boundary half-edges `(u -> v)`.
/// Returns `Some(ordered_loop)` if and only if the boundary is one simple closed cycle of >= 3 distinct vertices.
fn extract_simple_boundary_cycle(boundary_edges: &[(usize, usize)]) -> Option<Vec<usize>> {
    if boundary_edges.len() < 3 {
        return None;
    }
    let mut next_map: HashMap<usize, usize> = HashMap::with_capacity(boundary_edges.len());
    let mut in_deg: HashMap<usize, usize> = HashMap::with_capacity(boundary_edges.len());
    for &(u, v) in boundary_edges {
        if u == v || next_map.insert(u, v).is_some() {
            return None;
        }
        *in_deg.entry(v).or_insert(0) += 1;
    }
    if in_deg.len() != next_map.len() || in_deg.values().any(|&d| d != 1) {
        return None;
    }
    let start = boundary_edges[0].0;
    let mut cycle = Vec::with_capacity(boundary_edges.len());
    let mut cur = start;
    for _ in 0..boundary_edges.len() {
        cycle.push(cur);
        cur = *next_map.get(&cur)?;
    }
    if cur == start && cycle.len() == boundary_edges.len() {
        Some(cycle)
    } else {
        None
    }
}

/// Build a closed, budgeted cover shell mesh from a base `PartMesh` and `CoverShellSpec`.
/// Returns `(shell_part_mesh, covered_faces_count)`. If no faces qualify, `triangles` is empty.
pub fn build_cover_shell_mesh(
    base_pm: &PartMesh,
    spec: &CoverShellSpec,
    bvh: Option<&ShelterBvh>,
) -> (PartMesh, usize) {
    let op = &spec.op;
    let shell = spec.shell;
    let empty_pm = |pm: &PartMesh| PartMesh {
        name: pm.name.clone(),
        path: pm.path.clone(),
        colors: vec![op.color.clone()],
        palette_colors: vec![op.color.clone()],
        textures: Vec::new(),
        materials: Vec::new(),
        tri_material: Vec::new(),
        copy_signature: 0,
        from_copy_op: false,
        is_mirrored_copy: false,
        texels: crate::texels::TexelOpts::default(),
        bounds: pm.bounds,
        triangles: Vec::new(),
        is_smooth: pm.is_smooth,
        crease_deg: pm.crease_deg,
        pinch_points: Vec::new(),
        curved_info: Vec::new(),
        skin_data: None,
        detail_tag: pm.detail_tag,
        outline: pm.outline,
        glow: pm.glow.clone(),
        needs_general_unwrap: pm.needs_general_unwrap,
        is_displaced: pm.is_displaced,
        split_volume_ratio: None,
        bake_source: None,
        tri_cover_blend: Vec::new(),
        cover_shell_meta: None,
        decals: Vec::new(),
        soft_covers: Vec::new(),
        stains: Vec::new(),
        soft_meta: None,
        gradient_spec: None,
        part_kind: crate::scene::PartKind::Merged,
        part_transform: crate::math::RigidTransform::IDENTITY,
        source_id: 0,
        library_tag: 0,
        collision_override: None,
        morph_targets: Vec::new(),
        merged_covers: None,
        tri_point_ids: Vec::new(),
        tri_body_point_ids: Vec::new(),
        head_tri_mask: Vec::new(),
        person_nipple_spec: None,
        person_face_spec: None,
        joint_offsets: std::collections::BTreeMap::new(),
    };

    if op.amount <= 1e-12 || shell <= 0.0 || base_pm.triangles.is_empty() {
        return (empty_pm(base_pm), 0);
    }

    let soft_mode = op.soft > 0.0;
    let shelter = if soft_mode && op.sheltered { bvh } else { None };
    let facing_dir = op.facing.unit_vec();

    // 1. Select qualifying faces directly on the base mesh (no pre-subdivision blowup).
    let mut patch_tris: Vec<([Vec3; 3], Vec3, [f64; 3], [[f32; 3]; 3], f64)> = Vec::new();
    if soft_mode {
        let field = SoftFieldParams::from_op(op);
        let corner_normals = compute_cover_corner_normals(&base_pm.triangles);
        for (ti, tri) in base_pm.triangles.iter().enumerate() {
            // Only include faces whose own geometric normal actually faces the cover direction
            // (prevents vertical fascia/side faces meeting a slope at <75 deg from getting shells).
            if tri.normal.dot(facing_dir) <= field.gate_lo {
                continue;
            }
            let cn = corner_normals[ti];
            // On sharp hard-edged faces (e.g. pitched roof slabs / flat hearth boxes where the
            // 3-face-averaged corner normal is diluted below 0.85), use the triangle's own normal
            // for eligibility so flat roofs and ledges don't lose their cover shell at corners.
            let n_for = |k: usize| {
                if tri.normal.dot(cn[k]) < 0.85 {
                    tri.normal
                } else {
                    cn[k]
                }
            };
            let ws = [
                field.weight_at(tri.v[0], n_for(0), tri.normal, shelter),
                field.weight_at(tri.v[1], n_for(1), tri.normal, shelter),
                field.weight_at(tri.v[2], n_for(2), tri.normal, shelter),
            ];
            let centroid = tri.v[0].add(tri.v[1]).add(tri.v[2]).scale(1.0 / 3.0);
            let wc = field.weight_at(centroid, tri.normal, tri.normal, shelter);
            let m01 = field.weight_at(tri.v[0].add(tri.v[1]).scale(0.5), tri.normal, tri.normal, shelter);
            let m12 = field.weight_at(tri.v[1].add(tri.v[2]).scale(0.5), tri.normal, tri.normal, shelter);
            let m20 = field.weight_at(tri.v[2].add(tri.v[0]).scale(0.5), tri.normal, tri.normal, shelter);
            let max_w = ws[0].max(ws[1]).max(ws[2]).max(wc).max(m01).max(m12).max(m20);
            if max_w > 0.08 {
                let area = 0.5 * tri.v[1].sub(tri.v[0]).cross(tri.v[2].sub(tri.v[0])).length();
                let priority = area * (0.25 * (ws[0] + ws[1] + ws[2] + wc));
                let bc = tri_base_linear_colors(tri, &base_pm.colors, &base_pm.textures);
                patch_tris.push((tri.v, tri.normal, ws, bc, priority));
            }
        }
    } else {
        let selected = select_hard_cover_triangles(
            base_pm,
            op.facing,
            op.within_deg,
            op.amount,
            op.eff_seed,
            base_pm.bounds,
        );
        for ti in selected {
            let tri = &base_pm.triangles[ti];
            let area = 0.5 * tri.v[1].sub(tri.v[0]).cross(tri.v[2].sub(tri.v[0])).length();
            let bc = tri_base_linear_colors(tri, &base_pm.colors, &base_pm.textures);
            patch_tris.push((tri.v, tri.normal, [1.0, 1.0, 1.0], bc, area));
        }
    }

    let covered_faces = patch_tris.len();
    if covered_faces == 0 {
        return (empty_pm(base_pm), 0);
    }

    // 2. Weld vertices across all qualifying triangles.
    let mut key_to_vid: HashMap<(i64, i64, i64), usize> = HashMap::new();
    let mut bottom_pos: Vec<Vec3> = Vec::new();
    let mut normal_acc: Vec<Vec3> = Vec::new();
    let mut weight_acc: Vec<(f64, usize)> = Vec::new();
    let mut base_col_acc: Vec<([f64; 3], usize)> = Vec::new();
    let mut indexed_tris: Vec<([usize; 3], Vec3, f64)> = Vec::with_capacity(covered_faces);

    for &(vs, fnrm, ws, bcs, priority) in &patch_tris {
        let mut idx = [0_usize; 3];
        for k in 0..3 {
            let key = quantize_pos(vs[k]);
            let vid = match key_to_vid.get(&key) {
                Some(&id) => id,
                None => {
                    let id = bottom_pos.len();
                    key_to_vid.insert(key, id);
                    bottom_pos.push(vs[k]);
                    normal_acc.push(Vec3::ZERO);
                    weight_acc.push((0.0, 0));
                    base_col_acc.push(([0.0, 0.0, 0.0], 0));
                    id
                }
            };
            idx[k] = vid;
            let a = vs[k];
            let b = vs[(k + 1) % 3];
            let c = vs[(k + 2) % 3];
            let e1 = b.sub(a);
            let e2 = c.sub(a);
            let l1 = e1.length();
            let l2 = e2.length();
            let ang = if l1 > 1e-12 && l2 > 1e-12 {
                (e1.dot(e2) / (l1 * l2)).clamp(-1.0, 1.0).acos().max(1e-4)
            } else {
                1.0
            };
            normal_acc[vid] = normal_acc[vid].add(fnrm.scale(ang));
            weight_acc[vid].0 += ws[k];
            weight_acc[vid].1 += 1;
            base_col_acc[vid].0[0] += bcs[k][0] as f64;
            base_col_acc[vid].0[1] += bcs[k][1] as f64;
            base_col_acc[vid].0[2] += bcs[k][2] as f64;
            base_col_acc[vid].1 += 1;
        }
        indexed_tris.push((idx, fnrm, priority));
    }

    let n_verts = bottom_pos.len();
    let cover_lin = op.color.to_linear_rgb();
    let mut vert_dir = Vec::with_capacity(n_verts);
    let mut vert_w = Vec::with_capacity(n_verts);
    let mut vert_vc = Vec::with_capacity(n_verts);

    for vid in 0..n_verts {
        let avg_w = if weight_acc[vid].1 > 0 {
            (weight_acc[vid].0 / weight_acc[vid].1 as f64).clamp(0.0, 1.0)
        } else {
            1.0
        };
        vert_w.push(avg_w);
        let n_raw = normal_acc[vid];
        vert_dir.push(if n_raw.length_sq() > 1e-18 {
            n_raw.normalize()
        } else {
            facing_dir
        });
        if soft_mode {
            let cnt = base_col_acc[vid].1.max(1) as f64;
            let avg_base = [
                (base_col_acc[vid].0[0] / cnt) as f32,
                (base_col_acc[vid].0[1] / cnt) as f32,
                (base_col_acc[vid].0[2] / cnt) as f32,
            ];
            let blend_t = smoothstep(0.0, 0.25, avg_w) as f32;
            vert_vc.push(lerp_lin(avg_base, cover_lin, blend_t));
        } else {
            vert_vc.push(cover_lin);
        }
    }

    // 3. Split covered faces into edge-connected components so each patch gets an optimal closed shell.
    let mut edge_to_tris: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for (ti, &(idx, _, _)) in indexed_tris.iter().enumerate() {
        for (u, v) in [(idx[0], idx[1]), (idx[1], idx[2]), (idx[2], idx[0])] {
            let key = if u <= v { (u, v) } else { (v, u) };
            edge_to_tris.entry(key).or_default().push(ti);
        }
    }

    let mut visited = vec![false; covered_faces];
    let mut components: Vec<(f64, Vec<usize>)> = Vec::new();
    let mut queue = VecDeque::new();
    for start in 0..covered_faces {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        queue.push_back(start);
        let mut comp = Vec::new();
        let mut comp_priority = 0.0_f64;
        while let Some(cur) = queue.pop_front() {
            comp.push(cur);
            comp_priority += indexed_tris[cur].2;
            let idx = indexed_tris[cur].0;
            for (u, v) in [(idx[0], idx[1]), (idx[1], idx[2]), (idx[2], idx[0])] {
                let key = if u <= v { (u, v) } else { (v, u) };
                if let Some(adj) = edge_to_tris.get(&key) {
                    for &nb in adj {
                        if !visited[nb] {
                            visited[nb] = true;
                            queue.push_back(nb);
                        }
                    }
                }
            }
        }
        components.push((comp_priority, comp));
    }

    // Prioritize highest-exposure, largest, snowiest components first so budget cuts drop tiny hidden slivers.
    components.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1[0].cmp(&b.1[0])));

    // Budget: keep shell within ~1.5x covered faces (floor 12 tris for tiny 1-4 tri roof slabs).
    let max_shell_tris = ((covered_faces as f64) * 1.5).ceil().max(12.0) as usize;
    let is_single_small_slab = components.len() == 1 && covered_faces <= 4;

    let mut shell_tris: Vec<Triangle> = Vec::with_capacity(max_shell_tris.min(covered_faces * 2));

    for (_prio, comp) in components {
        let comp_tris = build_component_closed_shell(
            &comp,
            &indexed_tris,
            &bottom_pos,
            &vert_dir,
            &vert_w,
            &vert_vc,
            cover_lin,
            facing_dir,
            shell,
            soft_mode,
            is_single_small_slab,
        );
        if comp_tris.is_empty() {
            continue;
        }
        if !shell_tris.is_empty() && shell_tris.len() + comp_tris.len() > max_shell_tris {
            continue;
        }
        shell_tris.extend(comp_tris);
        if shell_tris.len() >= max_shell_tris {
            break;
        }
    }

    if shell_tris.is_empty() {
        return (empty_pm(base_pm), 0);
    }

    let bounds = aabb_of_triangles(&shell_tris);
    let mut palette_colors = vec![op.color.clone()];
    if soft_mode {
        for c in &base_pm.palette_colors {
            intern_color_vec(&mut palette_colors, c);
        }
    }

    let out_pm = PartMesh {
        name: base_pm.name.clone(),
        path: base_pm.path.clone(),
        colors: vec![op.color.clone()],
        palette_colors,
        textures: Vec::new(),
        materials: Vec::new(),
        tri_material: Vec::new(),
        copy_signature: 0,
        from_copy_op: false,
        is_mirrored_copy: false,
        texels: crate::texels::TexelOpts::default(),
        bounds,
        triangles: shell_tris,
        is_smooth: base_pm.is_smooth,
        crease_deg: base_pm.crease_deg,
        pinch_points: Vec::new(),
        curved_info: Vec::new(),
        skin_data: None,
        detail_tag: base_pm.detail_tag,
        outline: base_pm.outline,
        glow: base_pm.glow.clone(),
        needs_general_unwrap: base_pm.needs_general_unwrap,
        is_displaced: base_pm.is_displaced,
        split_volume_ratio: None,
        bake_source: None,
        tri_cover_blend: Vec::new(),
        cover_shell_meta: Some(CoverShellMeta {
            source_part: spec.source_name.clone(),
            covered_faces,
        }),
        decals: Vec::new(),
        soft_covers: Vec::new(),
        stains: Vec::new(),
        soft_meta: None,
        gradient_spec: None,
        part_kind: crate::scene::PartKind::Merged,
        part_transform: crate::math::RigidTransform::IDENTITY,
        source_id: 0,
        library_tag: 0,
        collision_override: None,
        morph_targets: Vec::new(),
        merged_covers: None,
        tri_point_ids: Vec::new(),
        tri_body_point_ids: Vec::new(),
        head_tri_mask: Vec::new(),
        person_nipple_spec: None,
        person_face_spec: None,
        joint_offsets: std::collections::BTreeMap::new(),
    };
    (out_pm, covered_faces)
}

#[allow(clippy::too_many_arguments)]
fn build_component_closed_shell(
    comp: &[usize],
    indexed_tris: &[([usize; 3], Vec3, f64)],
    bottom_pos: &[Vec3],
    vert_dir: &[Vec3],
    vert_w: &[f64],
    vert_vc: &[[f32; 3]],
    cover_lin: [f32; 3],
    facing_dir: Vec3,
    shell: f64,
    soft_mode: bool,
    prefer_flat_slab: bool,
) -> Vec<Triangle> {
    let mut directed_edges: HashMap<(usize, usize), usize> = HashMap::new();
    let mut edge_order: Vec<(usize, usize)> = Vec::new();
    let mut comp_verts: HashSet<usize> = HashSet::new();

    for &ti in comp {
        let [a, b, c] = indexed_tris[ti].0;
        comp_verts.insert(a);
        comp_verts.insert(b);
        comp_verts.insert(c);
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let entry = directed_edges.entry((u, v)).or_insert(0);
            if *entry == 0 {
                edge_order.push((u, v));
            }
            *entry += 1;
        }
    }

    let mut boundary_edges: Vec<(usize, usize)> = Vec::new();
    let mut boundary_verts: HashSet<usize> = HashSet::new();
    for &(u, v) in &edge_order {
        let fwd = *directed_edges.get(&(u, v)).unwrap_or(&0);
        let rev = *directed_edges.get(&(v, u)).unwrap_or(&0);
        if fwd > rev {
            for _ in 0..(fwd - rev) {
                boundary_edges.push((u, v));
            }
            boundary_verts.insert(u);
            boundary_verts.insert(v);
        }
    }

    let has_interior = comp_verts.len() > boundary_verts.len();
    let simple_cycle = extract_simple_boundary_cycle(&boundary_edges);

    // Strategy A: Connected component with interior vertices & simple boundary cycle.
    // Boundary stays flush (h = 0), interior rises to +shell -> top (K tris) + boundary fan cap (B - 2 tris)
    // = K + B - 2 triangles (typically 1.15x - 1.45x K), 100% closed with zero side skirts needed!
    if has_interior {
        if let Some(cycle) = simple_cycle {
            let mut out = Vec::with_capacity(comp.len() + cycle.len().saturating_sub(2));
            let pos_top = |vid: usize| -> Vec3 {
                if boundary_verts.contains(&vid) {
                    bottom_pos[vid]
                } else {
                    let h = if soft_mode {
                        shell * (0.45 + 0.55 * vert_w[vid])
                    } else {
                        shell
                    };
                    bottom_pos[vid].add(vert_dir[vid].scale(h))
                }
            };
            for &ti in comp {
                let ([a, b, c], fnrm, _) = indexed_tris[ti];
                let vc = if soft_mode {
                    Some([vert_vc[a], vert_vc[b], vert_vc[c]])
                } else {
                    None
                };
                out.push(make_shell_tri(pos_top(a), pos_top(b), pos_top(c), fnrm, vc));
            }
            let v0 = cycle[0];
            for k in 1..(cycle.len() - 1) {
                let va = cycle[k + 1];
                let vb = cycle[k];
                let vc = if soft_mode {
                    Some([vert_vc[v0], vert_vc[va], vert_vc[vb]])
                } else {
                    None
                };
                out.push(make_shell_tri(
                    bottom_pos[v0],
                    bottom_pos[va],
                    bottom_pos[vb],
                    facing_dir.scale(-1.0),
                    vc,
                ));
            }
            return out;
        }
    }

    // Strategy B: No interior vertices & simple boundary cycle (e.g., isolated 1-tri spray or 2-tri bough arm).
    // When NOT a single small roof slab, build a closed pillowed tent (B top tris + B - 2 bottom fan = 2B - 2 tris:
    // 4 tris for a triangle, 6 tris for a quad — half the cost of a full extruded slab!).
    if !prefer_flat_slab {
        if let Some(cycle) = simple_cycle {
            let b_len = cycle.len();
            let mut sum_p = Vec3::ZERO;
            let mut sum_n = Vec3::ZERO;
            for &vid in &cycle {
                sum_p = sum_p.add(bottom_pos[vid]);
                sum_n = sum_n.add(vert_dir[vid]);
            }
            let c_bot = sum_p.scale(1.0 / b_len as f64);
            let n_avg = if sum_n.length_sq() > 1e-18 {
                sum_n.normalize()
            } else {
                facing_dir
            };
            let apex = c_bot.add(n_avg.scale(shell));

            let mut out = Vec::with_capacity(2 * b_len - 2);
            for k in 0..b_len {
                let u = cycle[k];
                let v = cycle[(k + 1) % b_len];
                let vc = if soft_mode {
                    Some([vert_vc[u], vert_vc[v], cover_lin])
                } else {
                    None
                };
                out.push(make_shell_tri(bottom_pos[u], bottom_pos[v], apex, n_avg, vc));
            }
            let v0 = cycle[0];
            for k in 1..(b_len - 1) {
                let va = cycle[k + 1];
                let vb = cycle[k];
                let vc = if soft_mode {
                    Some([vert_vc[v0], vert_vc[va], vert_vc[vb]])
                } else {
                    None
                };
                out.push(make_shell_tri(
                    bottom_pos[v0],
                    bottom_pos[va],
                    bottom_pos[vb],
                    n_avg.scale(-1.0),
                    vc,
                ));
            }
            return out;
        }
    }

    // Strategy C: Single small roof slab (prefer_flat_slab) or complex multi-loop boundary with holes.
    // Emit full closed extruded slab (top + bottom + side skirts).
    let mut out = Vec::with_capacity(comp.len() * 2 + boundary_edges.len() * 2);
    let top_of = |vid: usize| -> Vec3 {
        let h = if soft_mode {
            shell * (0.65 + 0.35 * vert_w[vid])
        } else {
            shell
        };
        bottom_pos[vid].add(vert_dir[vid].scale(h))
    };

    for &ti in comp {
        let ([a, b, c], fnrm, _) = indexed_tris[ti];
        let vc_top = if soft_mode {
            Some([cover_lin, cover_lin, cover_lin])
        } else {
            None
        };
        let vc_bot = vc_top;
        out.push(make_shell_tri(top_of(a), top_of(b), top_of(c), fnrm, vc_top));
        out.push(make_shell_tri(
            bottom_pos[a],
            bottom_pos[c],
            bottom_pos[b],
            fnrm.scale(-1.0),
            vc_bot,
        ));
    }

    for &(u, v) in &boundary_edges {
        let vc_side = if soft_mode {
            Some([cover_lin, cover_lin, cover_lin])
        } else {
            None
        };
        out.push(make_shell_tri(
            bottom_pos[u],
            bottom_pos[v],
            top_of(v),
            facing_dir,
            vc_side,
        ));
        out.push(make_shell_tri(
            bottom_pos[u],
            top_of(v),
            top_of(u),
            facing_dir,
            vc_side,
        ));
    }
    out
}

// =========================================================================
// Asset-wide & Single-Part Resolution Entry Points
// =========================================================================

pub struct DeferredPartCoverMeta {
    pub soft_covers: Vec<CoverOp>,
    pub cover_shell: Option<CoverShellSpec>,
    pub skin_binding: Option<SkinBinding>,
}

/// Resolve deferred soft covers and cover shells for a single standalone `Part::build_mesh()` call.
pub fn resolve_single_part_covers(
    pm: &mut PartMesh,
    soft_covers: &[CoverOp],
    cover_shell: Option<&CoverShellSpec>,
) {
    let needs_shelter = soft_covers.iter().any(|op| op.sheltered)
        || cover_shell.is_some_and(|s| s.op.soft > 0.0 && s.op.sheltered);
    let bvh = if needs_shelter {
        Some(ShelterBvh::build(&pm.triangles))
    } else {
        None
    };

    if let Some(spec) = cover_shell {
        let (shell_pm, _) = build_cover_shell_mesh(pm, spec, bvh.as_ref());
        *pm = shell_pm;
        return;
    }

    apply_soft_covers_batch_to_mesh(pm, soft_covers, bvh.as_ref());
}

/// Resolve all deferred soft covers and cover shells across an entire `Asset` against its
/// whole-asset shelter BVH (including `-tile` and `+tile` copies along X when `tile` is set),
/// recomputing skin data on modified parts and removing empty shells.
pub fn resolve_scene_covers(
    meshes: &mut Vec<PartMesh>,
    root_nodes: &mut Vec<MeshNode>,
    meta: &[DeferredPartCoverMeta],
    skeletons: &[Skeleton],
    tile: Option<f64>,
) {
    resolve_scene_covers_for_style(meshes, root_nodes, meta, skeletons, tile, false);
}

/// Style-aware cover resolution:
/// - In baked styles (`is_baked = true`, i.e. `realistic` and `painted`), non-shell soft covers
///   are kept on `PartMesh::soft_covers` and evaluated per texel in the atlas baker (never along
///   triangle edges!), while `shell > 0` cover shells still build closed offset shell geometry.
/// - In non-baked styles (`flat`, `toon`), soft covers subdivide border regions cleanly and write
///   `COLOR_0` vertex colours.
pub fn resolve_scene_covers_for_style(
    meshes: &mut Vec<PartMesh>,
    root_nodes: &mut Vec<MeshNode>,
    meta: &[DeferredPartCoverMeta],
    skeletons: &[Skeleton],
    tile: Option<f64>,
    is_baked: bool,
) {
    resolve_scene_covers_inner(meshes, root_nodes, meta, skeletons, tile, is_baked, None);
}

/// As [`resolve_scene_covers_for_style`], keeping the triangles that flat and toon covers add
/// (subdivided so their edges follow the cover, written as vertex colour) inside the asset's
/// `budget`. A scene that fits its budget with the covers' own limits resolves exactly as before;
/// one that would not is resolved again with each covered part's one cover budget (slice 9b's
/// shared "at most doubling" budget, [`CoverBudget`]) also capped by the part's share of the
/// headroom (the budget less the uncovered triangles, shared by triangle count), so the covers
/// draw coarser edges instead of failing `over_budget`. Baked styles add no cover triangles.
pub fn resolve_scene_covers_budgeted(
    meshes: &mut Vec<PartMesh>,
    root_nodes: &mut Vec<MeshNode>,
    meta: &[DeferredPartCoverMeta],
    skeletons: &[Skeleton],
    tile: Option<f64>,
    is_baked: bool,
    budget: Option<usize>,
) {
    let Some(budget) = budget.filter(|_| !is_baked) else {
        resolve_scene_covers_inner(meshes, root_nodes, meta, skeletons, tile, is_baked, None);
        return;
    };
    let ops_per_mesh: Vec<usize> = meshes
        .iter()
        .enumerate()
        .map(|(idx, pm)| {
            if meta[idx].cover_shell.is_some() {
                return 0;
            }
            let own = meta[idx].soft_covers.iter().filter(|op| op.amount > 1e-12).count();
            let merged = pm.merged_covers.as_ref().map_or(0, |cs| {
                cs.sets.iter().map(|s| s.covers.iter().filter(|op| op.amount > 1e-12).count()).sum()
            });
            own + merged
        })
        .collect();
    if ops_per_mesh.iter().all(|&n| n == 0) {
        resolve_scene_covers_inner(meshes, root_nodes, meta, skeletons, tile, is_baked, None);
        return;
    }
    let base_meshes = meshes.clone();
    let base_nodes = root_nodes.clone();
    resolve_scene_covers_inner(meshes, root_nodes, meta, skeletons, tile, is_baked, None);
    let total: usize = meshes.iter().map(|m| m.triangles.len()).sum();
    if total <= budget {
        return;
    }
    let base_total: usize = base_meshes.iter().map(|m| m.triangles.len()).sum();
    let headroom = budget.saturating_sub(base_total);
    let covered_tris: usize = base_meshes
        .iter()
        .zip(&ops_per_mesh)
        .filter(|(_, &n)| n > 0)
        .map(|(m, _)| m.triangles.len())
        .sum();
    let caps: Vec<Option<usize>> = base_meshes
        .iter()
        .zip(&ops_per_mesh)
        .map(|(m, &n)| (n > 0).then(|| headroom * m.triangles.len() / covered_tris.max(1)))
        .collect();
    *meshes = base_meshes;
    *root_nodes = base_nodes;
    resolve_scene_covers_inner(meshes, root_nodes, meta, skeletons, tile, is_baked, Some(&caps));
}

fn resolve_scene_covers_inner(
    meshes: &mut Vec<PartMesh>,
    root_nodes: &mut Vec<MeshNode>,
    meta: &[DeferredPartCoverMeta],
    skeletons: &[Skeleton],
    tile: Option<f64>,
    is_baked: bool,
    caps: Option<&[Option<usize>]>,
) {
    let any_merged_sets = meshes.iter().any(|pm| pm.merged_covers.is_some());
    let any_work = any_merged_sets
        || meta
            .iter()
            .any(|m| !m.soft_covers.is_empty() || m.cover_shell.is_some());
    if !any_work {
        return;
    }

    let needs_shelter = meta.iter().any(|m| {
        m.soft_covers
            .iter()
            .any(|op| op.sheltered && !(is_baked && op.kind.is_organic()))
            || m.cover_shell
                .as_ref()
                .is_some_and(|s| s.op.soft > 0.0 && s.op.sheltered)
    }) || meshes.iter().any(|pm| {
        pm.merged_covers.as_ref().is_some_and(|cs| {
            cs.sets.iter().any(|s| {
                s.covers
                    .iter()
                    .any(|op| op.sheltered && !(is_baked && op.kind.is_organic()))
            })
        })
    });

    // Build whole-asset shelter BVH from all non-cover-shell base geometry!
    // When `tile=` is set, include copies continuing at `-tile` and `+tile` along X so overhead
    // overhangs from neighbouring tile instances count as shelter only if they actually block rays.
    let bvh = if needs_shelter {
        let mut all_tris: Vec<Triangle> = Vec::new();
        for (idx, pm) in meshes.iter().enumerate() {
            if meta[idx].cover_shell.is_none() {
                all_tris.extend_from_slice(&pm.triangles);
            }
        }
        if let Some(tile_len) = tile.filter(|&t| t.is_finite() && t > 0.0) {
            let base_count = all_tris.len();
            all_tris.reserve(base_count * 2);
            for dx in [-tile_len, tile_len] {
                let shift = Vec3::new(dx, 0.0, 0.0);
                for ti in 0..base_count {
                    let mut shifted = all_tris[ti];
                    shifted.v = shifted.v.map(|p| p.add(shift));
                    all_tris.push(shifted);
                }
            }
        }
        Some(ShelterBvh::build(&all_tris))
    } else {
        None
    };

    let mut removed = vec![false; meshes.len()];

    for idx in 0..meshes.len() {
        let m = &meta[idx];
        let mut modified = false;
        let cap = caps.and_then(|c| c.get(idx).copied().flatten());
        // Slice 9b round 4: part-wide and leaf covers share one doubling budget from the
        // uncovered triangle count.
        let n_leaf_ops = if m.cover_shell.is_none() {
            merged_subdividing_cover_count(&meshes[idx], is_baked)
        } else {
            0
        };
        let n_wide_ops = if m.cover_shell.is_none() {
            m.soft_covers
                .iter()
                .filter(|op| {
                    op.amount > 1e-12
                        && !(is_baked && (op.kind.is_organic() || op.kind == CoverKind::Dust))
                })
                .count()
        } else {
            0
        };
        let mut share =
            CoverBudget::new_capped(meshes[idx].triangles.len(), n_leaf_ops + n_wide_ops, cap);

        if let Some(ref spec) = m.cover_shell {
            let (shell_pm, _) = build_cover_shell_mesh(&meshes[idx], spec, bvh.as_ref());
            if shell_pm.triangles.is_empty() {
                removed[idx] = true;
            } else {
                meshes[idx] = shell_pm;
                modified = true;
            }
        } else if !m.soft_covers.is_empty() {
            let mut subdiv_ops: Vec<CoverOp> = Vec::new();
            for op in &m.soft_covers {
                if op.amount <= 1e-12 {
                    continue;
                }
                if is_baked && (op.kind.is_organic() || op.kind == CoverKind::Dust) {
                    intern_color_vec(&mut meshes[idx].palette_colors, &op.color);
                    meshes[idx].soft_covers.push(op.clone());
                } else if is_baked {
                    subdiv_ops.push(op.clone());
                    meshes[idx].soft_covers.push(op.clone());
                } else {
                    subdiv_ops.push(op.clone());
                }
            }
            if !subdiv_ops.is_empty() {
                apply_soft_covers_batch_shared(&mut meshes[idx], &subdiv_ops, bvh.as_ref(), &mut share);
                modified = true;
            }
        }
        if m.cover_shell.is_none() && meshes[idx].merged_covers.is_some() {
            modified |= resolve_merged_cover_sets_shared(
                &mut meshes[idx],
                is_baked,
                bvh.as_ref(),
                &mut share,
            );
        }

        if modified && !removed[idx] {
            if let Some(ref binding) = m.skin_binding {
                let first_bone = binding.first_bone();
                if let Some((si, _)) = skeletons.iter().enumerate().find_map(|(si, sk)| {
                    sk.bone_index(first_bone).map(|bi| (si, bi))
                }) {
                    if let Ok(sd) =
                        compute_part_skin_data(&skeletons[si], si, binding, &meshes[idx].triangles)
                    {
                        meshes[idx].skin_data = Some(sd);
                    }
                }
            }
        }
    }

    if removed.iter().any(|&r| r) {
        let mut index_map: Vec<Option<usize>> = vec![None; meshes.len()];
        let mut compacted = Vec::with_capacity(meshes.len());
        for (old_idx, pm) in meshes.drain(..).enumerate() {
            if !removed[old_idx] {
                index_map[old_idx] = Some(compacted.len());
                compacted.push(pm);
            }
        }
        *meshes = compacted;
        prune_and_remap_mesh_nodes(root_nodes, &index_map);
    }
}

fn prune_and_remap_mesh_nodes(nodes: &mut Vec<MeshNode>, index_map: &[Option<usize>]) {
    let mut kept = Vec::with_capacity(nodes.len());
    for node in nodes.drain(..) {
        match node {
            MeshNode::Part {
                name,
                mesh_index,
                joint,
            } => {
                if let Some(new_idx) = index_map[mesh_index] {
                    kept.push(MeshNode::Part {
                        name,
                        mesh_index: new_idx,
                        joint,
                    });
                }
            }
            MeshNode::Group {
                name,
                mut children,
                joint,
            } => {
                prune_and_remap_mesh_nodes(&mut children, index_map);
                if !children.is_empty() {
                    kept.push(MeshNode::Group {
                        name,
                        children,
                        joint,
                    });
                }
            }
            MeshNode::Socket { .. } => kept.push(node),
        }
    }
    *nodes = kept;
}

// =========================================================================
// Public Part / Group Cover Entry Points
// =========================================================================

pub(crate) fn validate_cover_params(
    within_deg: f64,
    amount: f64,
    soft: f64,
    shell: f64,
    grain: f64,
) -> Result<(), String> {
    validate_finite("within", within_deg)?;
    if !(0.0..=180.0).contains(&within_deg) {
        return Err(format!(
            "within: invalid value {within_deg}; must be between 0 and 180 degrees"
        ));
    }
    validate_finite("amount", amount)?;
    if !(0.0..=1.0).contains(&amount) {
        return Err(format!(
            "amount: invalid value {amount}; must be between 0.0 and 1.0"
        ));
    }
    validate_finite("soft", soft)?;
    if !(0.0..=1.0).contains(&soft) {
        return Err(format!(
            "soft: invalid value {soft}; must be between 0.0 and 1.0"
        ));
    }
    validate_non_negative_finite("shell", shell)?;
    validate_positive_finite("grain", grain)?;
    Ok(())
}

/// Apply `cover(..., soft=, shell=, grain=, sheltered=)` to a `Part`.
#[allow(clippy::too_many_arguments)]
pub fn part_cover_ex(
    part: &Part,
    color: Color,
    facing: Direction,
    within_deg: f64,
    amount: f64,
    soft: f64,
    shell: f64,
    grain: f64,
    sheltered: bool,
    seed: Option<i64>,
    build_seed: i64,
) -> Result<CoverOutcome, String> {
    part_cover_ex_with_kind(
        part,
        color,
        facing,
        within_deg,
        amount,
        soft,
        shell,
        grain,
        sheltered,
        CoverKind::Plain,
        seed,
        build_seed,
    )
}

/// Apply `cover(..., soft=, shell=, grain=, sheltered=, kind=)` to a `Part`.
#[allow(clippy::too_many_arguments)]
pub fn part_cover_ex_with_kind(
    part: &Part,
    color: Color,
    facing: Direction,
    within_deg: f64,
    amount: f64,
    soft: f64,
    shell: f64,
    grain: f64,
    sheltered: bool,
    kind: CoverKind,
    seed: Option<i64>,
    build_seed: i64,
) -> Result<CoverOutcome, String> {
    part_cover_ex_full(
        part,
        color,
        facing,
        within_deg,
        amount,
        soft,
        shell,
        grain,
        sheltered,
        kind,
        false,
        seed,
        build_seed,
    )
}

/// Apply `cover(..., soft=, shell=, grain=, sheltered=, kind=, over_stain=)` to a `Part`.
#[allow(clippy::too_many_arguments)]
pub fn part_cover_ex_full(
    part: &Part,
    color: Color,
    facing: Direction,
    within_deg: f64,
    amount: f64,
    soft: f64,
    shell: f64,
    grain: f64,
    sheltered: bool,
    kind: CoverKind,
    over_stain: bool,
    seed: Option<i64>,
    build_seed: i64,
) -> Result<CoverOutcome, String> {
    validate_cover_params(within_deg, amount, soft, shell, grain)?;
    let is_soft_kind = kind.is_organic() || kind == CoverKind::Dust;
    if soft == 0.0 && shell == 0.0 && !is_soft_kind {
        return part
            .cover(color, facing, within_deg, amount, seed, build_seed)
            .map(CoverOutcome::Part);
    }

    let eff_soft = if is_soft_kind && soft == 0.0 {
        0.35
    } else {
        soft
    };
    let label = part.name.as_deref().unwrap_or_else(|| part.kind.prefix());
    let eff_seed = seed.unwrap_or_else(|| derive_seed(build_seed, label, 0xC0AE_4ED1_u64));
    let op = CoverOp {
        color: color.clone(),
        facing,
        within_deg,
        amount,
        soft: eff_soft,
        grain,
        sheltered: eff_soft > 0.0 && sheltered,
        eff_seed,
        kind,
        over_stain,
    };

    if shell == 0.0 {
        let mut next = part.clone();
        next.soft_covers.push(op);
        return Ok(CoverOutcome::Part(next));
    }

    // Check quickly if the part has any qualifying faces at all (when unsheltered & soft==0, or empty amount)
    if amount <= 1e-12 {
        return Ok(CoverOutcome::Part(part.clone()));
    }

    let cover_name = format!("{label}_cover");
    let mut shell_part = part.clone();
    shell_part.name = Some(cover_name);
    shell_part.color = color;
    shell_part.joint = None;
    shell_part.texture = None;
    shell_part.material = None;
    shell_part.baked_materials.clear();
    shell_part.baked_tri_materials.clear();
    shell_part.from_copy_op = false;
    shell_part.is_mirrored_copy = false;
    shell_part.glow = None;
    shell_part.split_volume_ratio = None;
    shell_part.bake_source = None;
    shell_part.soft_covers.clear();
    shell_part.stains.clear();
    shell_part.auto_far_budget = None;
    shell_part.cover_shell = Some(CoverShellSpec {
        source_name: label.to_string(),
        op,
        shell,
    });

    let mut orig = part.clone();
    let carried_joint = orig.joint.take();
    let mut grp = Group::new(
        format!("{label}_covered"),
        vec![SceneNode::Part(orig), SceneNode::Part(shell_part)],
    )?;
    grp.joint = carried_joint;
    Ok(CoverOutcome::Group(grp))
}

/// Apply `cover(..., soft=, shell=, grain=, sheltered=)` recursively to a `Group`.
#[allow(clippy::too_many_arguments)]
pub fn group_cover_ex(
    group: &Group,
    color: Color,
    facing: Direction,
    within_deg: f64,
    amount: f64,
    soft: f64,
    shell: f64,
    grain: f64,
    sheltered: bool,
    seed: Option<i64>,
    build_seed: i64,
) -> Result<Group, String> {
    group_cover_ex_with_kind(
        group,
        color,
        facing,
        within_deg,
        amount,
        soft,
        shell,
        grain,
        sheltered,
        CoverKind::Plain,
        seed,
        build_seed,
    )
}

/// Apply `cover(..., soft=, shell=, grain=, sheltered=, kind=)` recursively to a `Group`.
#[allow(clippy::too_many_arguments)]
pub fn group_cover_ex_with_kind(
    group: &Group,
    color: Color,
    facing: Direction,
    within_deg: f64,
    amount: f64,
    soft: f64,
    shell: f64,
    grain: f64,
    sheltered: bool,
    kind: CoverKind,
    seed: Option<i64>,
    build_seed: i64,
) -> Result<Group, String> {
    group_cover_ex_full(
        group,
        color,
        facing,
        within_deg,
        amount,
        soft,
        shell,
        grain,
        sheltered,
        kind,
        false,
        seed,
        build_seed,
    )
}

/// Apply `cover(..., soft=, shell=, grain=, sheltered=, kind=, over_stain=)` recursively to a `Group`.
#[allow(clippy::too_many_arguments)]
pub fn group_cover_ex_full(
    group: &Group,
    color: Color,
    facing: Direction,
    within_deg: f64,
    amount: f64,
    soft: f64,
    shell: f64,
    grain: f64,
    sheltered: bool,
    kind: CoverKind,
    over_stain: bool,
    seed: Option<i64>,
    build_seed: i64,
) -> Result<Group, String> {
    validate_cover_params(within_deg, amount, soft, shell, grain)?;
    let is_soft_kind = kind.is_organic() || kind == CoverKind::Dust;
    if soft == 0.0 && shell == 0.0 && !is_soft_kind {
        return group.cover(color, facing, within_deg, amount, seed, build_seed);
    }

    let eff_soft = if is_soft_kind && soft == 0.0 {
        0.35
    } else {
        soft
    };
    let eff_seed = seed.unwrap_or_else(|| derive_seed(build_seed, &group.name, 0xC0AE_4ED1_u64));
    let mut used_cover_names: HashSet<String> = HashSet::new();
    Ok(apply_group_cover_ex(
        group,
        &color,
        facing,
        within_deg,
        amount,
        eff_soft,
        shell,
        grain,
        sheltered,
        kind,
        over_stain,
        eff_seed,
        &mut used_cover_names,
    ))
}

#[allow(clippy::too_many_arguments)]
fn apply_group_cover_ex(
    group: &Group,
    color: &Color,
    facing: Direction,
    within_deg: f64,
    amount: f64,
    soft: f64,
    shell: f64,
    grain: f64,
    sheltered: bool,
    kind: CoverKind,
    over_stain: bool,
    eff_seed: i64,
    used_cover_names: &mut HashSet<String>,
) -> Group {
    let mut children = Vec::with_capacity(group.children.len());
    for c in &group.children {
        match c {
            SceneNode::Part(p) => {
                let base_label = p.name.as_deref().unwrap_or_else(|| p.kind.prefix());
                let op = CoverOp {
                    color: color.clone(),
                    facing,
                    within_deg,
                    amount,
                    soft,
                    grain,
                    sheltered: soft > 0.0 && sheltered,
                    eff_seed,
                    kind,
                    over_stain,
                };
                if shell == 0.0 {
                    let mut next = p.clone();
                    next.soft_covers.push(op);
                    children.push(SceneNode::Part(next));
                } else if amount <= 1e-12 {
                    children.push(SceneNode::Part(p.clone()));
                } else {
                    let mut cover_name = format!("{base_label}_cover");
                    if !used_cover_names.insert(cover_name.clone()) {
                        let mut k = 2_usize;
                        loop {
                            let cand = format!("{base_label}_{k}_cover");
                            if used_cover_names.insert(cand.clone()) {
                                cover_name = cand;
                                break;
                            }
                            k += 1;
                        }
                    }
                    let mut shell_part = p.clone();
                    shell_part.name = Some(cover_name);
                    shell_part.color = color.clone();
                    shell_part.joint = None;
                    shell_part.texture = None;
                    shell_part.material = None;
                    shell_part.baked_materials.clear();
                    shell_part.baked_tri_materials.clear();
                    shell_part.from_copy_op = false;
                    shell_part.is_mirrored_copy = false;
                    shell_part.glow = None;
                    shell_part.split_volume_ratio = None;
                    shell_part.bake_source = None;
                    shell_part.soft_covers.clear();
                    shell_part.stains.clear();
                    shell_part.auto_far_budget = None;
                    shell_part.cover_shell = Some(CoverShellSpec {
                        source_name: base_label.to_string(),
                        op,
                        shell,
                    });

                    if p.joint.is_some() {
                        let mut orig = p.clone();
                        let carried_joint = orig.joint.take();
                        let grp = Group {
                            name: format!("{base_label}_covered"),
                            children: vec![SceneNode::Part(orig), SceneNode::Part(shell_part)],
                            joint: carried_joint,
                            ridge_line: None,
                        };
                        children.push(SceneNode::Group(grp));
                    } else {
                        children.push(SceneNode::Part(p.clone()));
                        children.push(SceneNode::Part(shell_part));
                    }
                }
            }
            SceneNode::Group(g) => {
                children.push(SceneNode::Group(apply_group_cover_ex(
                    g,
                    color,
                    facing,
                    within_deg,
                    amount,
                    soft,
                    shell,
                    grain,
                    sheltered,
                    kind,
                    over_stain,
                    eff_seed,
                    used_cover_names,
                )));
            }
            SceneNode::Socket(s) => children.push(SceneNode::Socket(s.clone())),
            SceneNode::Skeleton(sk) => children.push(SceneNode::Skeleton(sk.clone())),
            SceneNode::Collider(c) => children.push(SceneNode::Collider(c.clone())),
        }
    }

    Group {
        name: group.name.clone(),
        children,
        joint: group.joint.clone(),
        ridge_line: group.ridge_line,
    }
}
