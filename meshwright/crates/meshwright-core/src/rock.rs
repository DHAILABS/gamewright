use std::collections::{HashMap, HashSet, VecDeque};
use std::f64::consts::PI;
use std::sync::Arc;

use crate::material::MaterialSpec;
use crate::math::{value_noise_3d, Aabb, DetRng, Direction, Mat3, RigidTransform, Vec3};
use crate::scene::{
    validate_name, validate_non_negative_finite, validate_positive_finite, BakedMeta, ChipRole,
    DetailReplay, Group, Part, PartMesh, Primitive, SceneNode, Triangle,
};
use crate::smooth::compute_smooth_normals;

pub use crate::toon::DetailTag;

/// Displacement field kind for `shape.displace(..., kind=...)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DisplaceKind {
    #[default]
    Smooth,
    Ridged,
    Cellular,
    Layered,
}

impl DisplaceKind {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "smooth" => Ok(Self::Smooth),
            "ridged" => Ok(Self::Ridged),
            "cellular" => Ok(Self::Cellular),
            "layered" => Ok(Self::Layered),
            _ => Err(format!(
                "kind: unknown displace kind {raw:?}; valid kinds are 'smooth', 'ridged', 'cellular', 'layered'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Smooth => "smooth",
            Self::Ridged => "ridged",
            Self::Cellular => "cellular",
            Self::Layered => "layered",
        }
    }
}

// ---------------------------------------------------------------------------
// Deterministic noise fields for ridged, cellular, and layered displacement
// ---------------------------------------------------------------------------

#[inline]
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[inline]
fn hash_cell_3d(ix: i64, iy: i64, iz: i64, seed: u64) -> u64 {
    let mut h = seed ^ 0x517c_c1b7_2722_0a95;
    h = splitmix64(h ^ (ix as u64).wrapping_mul(0x9e37_79b1_85eb_ca87));
    h = splitmix64(h ^ (iy as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f));
    h = splitmix64(h ^ (iz as u64).wrapping_mul(0x1656_67b1_9e37_79f9));
    h
}

#[inline]
fn u64_to_unit(v: u64) -> f64 {
    ((v >> 11) as f64) * (1.0 / ((1_u64 << 53) as f64))
}

#[inline]
fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Multi-octave ridged multifractal noise in `[-1.0, 1.0]` producing sharp stone crests.
pub fn ridged_noise_3d(p: Vec3, scale: f64, seed: i64) -> f64 {
    let mut sum = 0.0_f64;
    let mut amp = 0.56_f64;
    let mut amp_sum = 0.0_f64;
    let mut freq = 1.0_f64;
    let mut weight = 1.0_f64;
    for oct in 0..3_i64 {
        let oct_seed = seed.wrapping_add(oct.wrapping_mul(0x27d4_eb2d_i64));
        let shifted = Vec3::new(
            p.x * freq + (oct as f64) * 13.7,
            p.y * freq + (oct as f64) * 29.3,
            p.z * freq + (oct as f64) * 7.9,
        );
        let raw = value_noise_3d(shifted, scale, oct_seed);
        let mut ridge = 1.0 - raw.abs();
        ridge *= ridge;
        ridge *= weight;
        weight = (ridge * 1.6).clamp(0.15, 1.0);
        sum += ridge * amp;
        amp_sum += amp;
        freq *= 2.05;
        amp *= 0.48;
    }
    let norm = (sum / amp_sum.max(1e-9)).clamp(0.0, 1.0);
    (norm * 2.0 - 1.0).clamp(-1.0, 1.0)
}

/// 3D Worley / Voronoi cellular crack field in `[-1.0, 1.0]` with sharp valleys along cell borders.
pub fn cellular_noise_3d(p: Vec3, scale: f64, seed: i64) -> f64 {
    let inv = 1.0 / scale;
    let px = p.x * inv;
    let py = p.y * inv;
    let pz = p.z * inv;
    let cx = px.floor() as i64;
    let cy = py.floor() as i64;
    let cz = pz.floor() as i64;
    let s = seed as u64;

    let mut f1 = f64::INFINITY;
    let mut f2 = f64::INFINITY;

    for dx in -1..=1 {
        for dy in -1..=1 {
            for dz in -1..=1 {
                let ix = cx + dx;
                let iy = cy + dy;
                let iz = cz + dz;
                let h0 = hash_cell_3d(ix, iy, iz, s);
                let h1 = splitmix64(h0);
                let h2 = splitmix64(h1);
                let fx = (ix as f64) + 0.12 + 0.76 * u64_to_unit(h0);
                let fy = (iy as f64) + 0.12 + 0.76 * u64_to_unit(h1);
                let fz = (iz as f64) + 0.12 + 0.76 * u64_to_unit(h2);
                let d = ((px - fx).powi(2) + (py - fy).powi(2) + (pz - fz).powi(2)).sqrt();
                if d < f1 {
                    f2 = f1;
                    f1 = d;
                } else if d < f2 {
                    f2 = d;
                }
            }
        }
    }

    let edge = (f2 - f1).max(0.0);
    let crack = 1.0 - smoothstep(0.0, 0.24, edge);
    let dome = (1.0 - f1.clamp(0.0, 1.0)) * 2.0 - 1.0;
    (0.38 * dome - 0.85 * crack).clamp(-1.0, 1.0)
}

/// Stratified / layered geological displacement in `[-1.0, 1.0]` along `strata_dir`
/// with undulating beds and recessed bedding-plane cracks.
pub fn layered_noise_3d(p: Vec3, scale: f64, seed: i64, strata_dir: Vec3) -> f64 {
    let warp_seed = seed.wrapping_add(0x51a7_a123_i64);
    let warp = value_noise_3d(p, scale * 2.4, warp_seed) * 0.28 * scale;
    let h = p.dot(strata_dir) + warp;
    let phase = h / scale;
    let li = phase.floor() as i64;
    let frac = phase - phase.floor();

    let s = seed as u64;
    let v_cur = u64_to_unit(splitmix64(s ^ (li as u64).wrapping_mul(0x9e37_79b1_85eb_ca87))) * 1.4 - 0.7;
    let v_prev = u64_to_unit(splitmix64(
        s ^ ((li - 1) as u64).wrapping_mul(0x9e37_79b1_85eb_ca87),
    )) * 1.4
        - 0.7;
    let step_blend = smoothstep(0.0, 0.14, frac);
    let terrace = v_prev + (v_cur - v_prev) * step_blend;

    let bed_dist = frac.min(1.0 - frac);
    let crack = 1.0 - smoothstep(0.0, 0.12, bed_dist);
    let micro = value_noise_3d(p, scale * 0.55, seed.wrapping_add(0x1357_9bdf)) * 0.16;
    (terrace - 0.58 * crack + micro).clamp(-1.0, 1.0)
}

// ---------------------------------------------------------------------------
// Quantization, watertightness, volume, and convexity helpers
// ---------------------------------------------------------------------------

#[inline]
pub(crate) fn quantize_pos(v: Vec3) -> (i64, i64, i64) {
    (
        (v.x * 100_000.0).round() as i64,
        (v.y * 100_000.0).round() as i64,
        (v.z * 100_000.0).round() as i64,
    )
}

#[inline]
fn derive_rock_seed(build_seed: i64, label: &str, salt: u64) -> i64 {
    let base = DetRng::derive_seed(build_seed, label) as u64;
    splitmix64(base ^ salt) as i64
}

fn accumulate_weld_normals(tris: &[Triangle], map: &mut HashMap<(i64, i64, i64), Vec3>) {
    for tri in tris {
        let e1 = tri.v[1].sub(tri.v[0]);
        let e2 = tri.v[2].sub(tri.v[0]);
        let weighted = e1.cross(e2);
        for &v in &tri.v {
            let key = quantize_pos(v);
            map.entry(key)
                .and_modify(|acc| *acc = acc.add(weighted))
                .or_insert(weighted);
        }
    }
}

/// Signed volume of a closed triangle mesh (`> 0` for outward CCW winding).
pub fn mesh_signed_volume(tris: &[Triangle]) -> f64 {
    let mut sum = 0.0_f64;
    for tri in tris {
        sum += tri.v[0].dot(tri.v[1].cross(tri.v[2]));
    }
    sum / 6.0
}

/// Returns `true` if every directed quantized edge has an exact opposite twin (closed 2-manifold).
pub fn is_mesh_watertight(tris: &[Triangle]) -> bool {
    if tris.len() < 4 {
        return false;
    }
    let mut half_edges: HashMap<((i64, i64, i64), (i64, i64, i64)), i32> =
        HashMap::with_capacity(tris.len() * 3);
    for tri in tris {
        for e in 0..3 {
            let a = quantize_pos(tri.v[e]);
            let b = quantize_pos(tri.v[(e + 1) % 3]);
            if a == b {
                continue;
            }
            if a < b {
                *half_edges.entry((a, b)).or_insert(0) += 1;
            } else {
                *half_edges.entry((b, a)).or_insert(0) -= 1;
            }
        }
    }
    !half_edges.is_empty() && half_edges.values().all(|&c| c == 0)
}

/// Returns `true` if every vertex of `tris` lies on or behind every face plane within `eps`.
pub fn is_mesh_convex(tris: &[Triangle], eps: f64) -> bool {
    if tris.len() < 4 {
        return false;
    }
    let mut verts: Vec<Vec3> = Vec::new();
    let mut seen: HashSet<(i64, i64, i64)> = HashSet::new();
    for tri in tris {
        for &v in &tri.v {
            if seen.insert(quantize_pos(v)) {
                verts.push(v);
            }
        }
    }
    for tri in tris {
        let n = tri.normal;
        let d = tri.v[0].dot(n);
        for &v in &verts {
            if v.dot(n) - d > eps {
                return false;
            }
        }
    }
    true
}

/// Ray-cast point-in-closed-mesh test using a slightly skewed `+X` ray to avoid edge hits.
fn point_in_closed_mesh(p: Vec3, tris: &[Triangle]) -> bool {
    let dir = Vec3::new(1.0, 0.137_419, 0.291_873).normalize();
    let mut hits = 0_usize;
    for tri in tris {
        let e1 = tri.v[1].sub(tri.v[0]);
        let e2 = tri.v[2].sub(tri.v[0]);
        let pvec = dir.cross(e2);
        let det = e1.dot(pvec);
        if det.abs() < 1e-12 {
            continue;
        }
        let inv_det = 1.0 / det;
        let tvec = p.sub(tri.v[0]);
        let u = tvec.dot(pvec) * inv_det;
        if !(0.0..=1.0).contains(&u) {
            continue;
        }
        let qvec = tvec.cross(e1);
        let v = dir.dot(qvec) * inv_det;
        if v < 0.0 || u + v > 1.0 {
            continue;
        }
        let t = e2.dot(qvec) * inv_det;
        if t > 1e-9 {
            hits += 1;
        }
    }
    hits % 2 == 1
}

// ---------------------------------------------------------------------------
// Watertight edge-length subdivision (`shape.subdivide(edge=...)`)
// ---------------------------------------------------------------------------

const MAX_SUBDIVIDE_TRIANGLES: usize = 160_000;
const MIN_SUBDIVIDE_EDGE_M: f64 = 1e-4;

#[inline]
fn mid_uv(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])]
}

#[inline]
fn mid_vc(vc: Option<[[f32; 3]; 3]>, i: usize, j: usize) -> Option<[f32; 3]> {
    let c = vc?;
    Some([
        0.5 * (c[i][0] + c[j][0]),
        0.5 * (c[i][1] + c[j][1]),
        0.5 * (c[i][2] + c[j][2]),
    ])
}

/// Refine a triangle mesh by splitting every edge longer than `max_edge_m` using consistent
/// 1-2-3-4 canonical edge-midpoint subdivision (strictly watertight, zero T-junctions, preserves
/// exact UVs, vertex colours, colours, textures, and per-triangle materials).
pub fn subdivide_triangles(
    tris: &[Triangle],
    tri_mats: &[Option<usize>],
    max_edge_m: f64,
) -> Result<(Vec<Triangle>, Vec<Option<usize>>), String> {
    validate_positive_finite("edge", max_edge_m)?;
    if max_edge_m < MIN_SUBDIVIDE_EDGE_M {
        return Err(format!(
            "edge: invalid value {max_edge_m}; must be >= {MIN_SUBDIVIDE_EDGE_M} m"
        ));
    }
    if tris.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }

    let has_mats = !tri_mats.is_empty();
    let max_edge_sq = max_edge_m * max_edge_m;
    let mut cur_tris = tris.to_vec();
    let mut cur_mats = tri_mats.to_vec();

    for _pass in 0..10 {
        // 1. Mark every canonical edge longer than `max_edge_m` and cache its exact midpoint.
        let mut split_mids: HashMap<CutVertId, Vec3> = HashMap::new();
        for tri in &cur_tris {
            for e in 0..3 {
                let va = tri.v[e];
                let vb = tri.v[(e + 1) % 3];
                if vb.sub(va).length_sq() > max_edge_sq {
                    let qa = quantize_pos(va);
                    let qb = quantize_pos(vb);
                    if qa != qb {
                        let key = canonical_edge_key(qa, qb);
                        split_mids.entry(key).or_insert_with(|| va.add(vb).scale(0.5));
                    }
                }
            }
        }
        if split_mids.is_empty() {
            break;
        }

        // Estimate next triangle count to avoid pathological memory blowup on tiny `edge`.
        if cur_tris.len() >= MAX_SUBDIVIDE_TRIANGLES {
            break;
        }

        let mut next_tris = Vec::with_capacity(cur_tris.len() * 2);
        let mut next_mats = if has_mats {
            Vec::with_capacity(cur_tris.len() * 2)
        } else {
            Vec::new()
        };

        for (ti, tri) in cur_tris.iter().enumerate() {
            let tmat = if has_mats {
                cur_mats.get(ti).copied().flatten()
            } else {
                None
            };
            let qs = [quantize_pos(tri.v[0]), quantize_pos(tri.v[1]), quantize_pos(tri.v[2])];
            let m01 = split_mids.get(&canonical_edge_key(qs[0], qs[1])).copied();
            let m12 = split_mids.get(&canonical_edge_key(qs[1], qs[2])).copied();
            let m20 = split_mids.get(&canonical_edge_key(qs[2], qs[0])).copied();

            let count = (m01.is_some() as u8) + (m12.is_some() as u8) + (m20.is_some() as u8);
            match count {
                0 => {
                    next_tris.push(*tri);
                    if has_mats {
                        next_mats.push(tmat);
                    }
                }
                3 => {
                    let p01 = m01.unwrap();
                    let p12 = m12.unwrap();
                    let p20 = m20.unwrap();
                    let uv01 = mid_uv(tri.uv[0], tri.uv[1]);
                    let uv12 = mid_uv(tri.uv[1], tri.uv[2]);
                    let uv20 = mid_uv(tri.uv[2], tri.uv[0]);
                    let vc01 = mid_vc(tri.vertex_colors, 0, 1);
                    let vc12 = mid_vc(tri.vertex_colors, 1, 2);
                    let vc20 = mid_vc(tri.vertex_colors, 2, 0);
                    let vc_sub = |a: Option<[f32; 3]>, b: Option<[f32; 3]>, c: Option<[f32; 3]>| {
                        Some([a?, b?, c?])
                    };
                    let vc_orig = |k: usize| tri.vertex_colors.map(|v| v[k]);

                    let quads = [
                        ([tri.v[0], p01, p20], [tri.uv[0], uv01, uv20], vc_sub(vc_orig(0), vc01, vc20)),
                        ([p01, tri.v[1], p12], [uv01, tri.uv[1], uv12], vc_sub(vc01, vc_orig(1), vc12)),
                        ([p20, p12, tri.v[2]], [uv20, uv12, tri.uv[2]], vc_sub(vc20, vc12, vc_orig(2))),
                        ([p01, p12, p20], [uv01, uv12, uv20], vc_sub(vc01, vc12, vc20)),
                    ];
                    for (v, uv, vc) in quads {
                        next_tris.push(make_clipped_tri(
                            v,
                            tri.normal,
                            tri.color_idx,
                            vc,
                            uv,
                            tri.texture_idx,
                            tri.chip_role,
                        ));
                        if has_mats {
                            next_mats.push(tmat);
                        }
                    }
                }
                2 => {
                    // Rotate so unsplit edge is (r1, r2), split edges are (r0, r1) and (r2, r0).
                    let r0 = if m12.is_none() {
                        0
                    } else if m20.is_none() {
                        1
                    } else {
                        2
                    };
                    let r1 = (r0 + 1) % 3;
                    let r2 = (r0 + 2) % 3;
                    let p01 = split_mids[&canonical_edge_key(qs[r0], qs[r1])];
                    let p20 = split_mids[&canonical_edge_key(qs[r2], qs[r0])];
                    let uv01 = mid_uv(tri.uv[r0], tri.uv[r1]);
                    let uv20 = mid_uv(tri.uv[r2], tri.uv[r0]);
                    let vc01 = mid_vc(tri.vertex_colors, r0, r1);
                    let vc20 = mid_vc(tri.vertex_colors, r2, r0);
                    let vc_orig = |k: usize| tri.vertex_colors.map(|v| v[k]);
                    let vc_sub = |a: Option<[f32; 3]>, b: Option<[f32; 3]>, c: Option<[f32; 3]>| {
                        Some([a?, b?, c?])
                    };

                    // Top corner triangle (r0, p01, p20)
                    next_tris.push(make_clipped_tri(
                        [tri.v[r0], p01, p20],
                        tri.normal,
                        tri.color_idx,
                        vc_sub(vc_orig(r0), vc01, vc20),
                        [tri.uv[r0], uv01, uv20],
                        tri.texture_idx,
                        tri.chip_role,
                    ));
                    if has_mats {
                        next_mats.push(tmat);
                    }
                    // Split quad (p01, r1, r2, p20) along shorter diagonal for better triangle quality.
                    if p01.sub(tri.v[r2]).length_sq() <= p20.sub(tri.v[r1]).length_sq() {
                        next_tris.push(make_clipped_tri(
                            [p01, tri.v[r1], tri.v[r2]],
                            tri.normal,
                            tri.color_idx,
                            vc_sub(vc01, vc_orig(r1), vc_orig(r2)),
                            [uv01, tri.uv[r1], tri.uv[r2]],
                            tri.texture_idx,
                            tri.chip_role,
                        ));
                        next_tris.push(make_clipped_tri(
                            [p01, tri.v[r2], p20],
                            tri.normal,
                            tri.color_idx,
                            vc_sub(vc01, vc_orig(r2), vc20),
                            [uv01, tri.uv[r2], uv20],
                            tri.texture_idx,
                            tri.chip_role,
                        ));
                    } else {
                        next_tris.push(make_clipped_tri(
                            [p01, tri.v[r1], p20],
                            tri.normal,
                            tri.color_idx,
                            vc_sub(vc01, vc_orig(r1), vc20),
                            [uv01, tri.uv[r1], uv20],
                            tri.texture_idx,
                            tri.chip_role,
                        ));
                        next_tris.push(make_clipped_tri(
                            [tri.v[r1], tri.v[r2], p20],
                            tri.normal,
                            tri.color_idx,
                            vc_sub(vc_orig(r1), vc_orig(r2), vc20),
                            [tri.uv[r1], tri.uv[r2], uv20],
                            tri.texture_idx,
                            tri.chip_role,
                        ));
                    }
                    if has_mats {
                        next_mats.push(tmat);
                        next_mats.push(tmat);
                    }
                }
                1 => {
                    // Rotate so the single split edge is (r0, r1).
                    let r0 = if m01.is_some() {
                        0
                    } else if m12.is_some() {
                        1
                    } else {
                        2
                    };
                    let r1 = (r0 + 1) % 3;
                    let r2 = (r0 + 2) % 3;
                    let p01 = split_mids[&canonical_edge_key(qs[r0], qs[r1])];
                    let uv01 = mid_uv(tri.uv[r0], tri.uv[r1]);
                    let vc01 = mid_vc(tri.vertex_colors, r0, r1);
                    let vc_orig = |k: usize| tri.vertex_colors.map(|v| v[k]);
                    let vc_sub = |a: Option<[f32; 3]>, b: Option<[f32; 3]>, c: Option<[f32; 3]>| {
                        Some([a?, b?, c?])
                    };

                    next_tris.push(make_clipped_tri(
                        [tri.v[r0], p01, tri.v[r2]],
                        tri.normal,
                        tri.color_idx,
                        vc_sub(vc_orig(r0), vc01, vc_orig(r2)),
                        [tri.uv[r0], uv01, tri.uv[r2]],
                        tri.texture_idx,
                        tri.chip_role,
                    ));
                    next_tris.push(make_clipped_tri(
                        [p01, tri.v[r1], tri.v[r2]],
                        tri.normal,
                        tri.color_idx,
                        vc_sub(vc01, vc_orig(r1), vc_orig(r2)),
                        [uv01, tri.uv[r1], tri.uv[r2]],
                        tri.texture_idx,
                        tri.chip_role,
                    ));
                    if has_mats {
                        next_mats.push(tmat);
                        next_mats.push(tmat);
                    }
                }
                _ => unreachable!(),
            }
        }

        cur_tris = next_tris;
        cur_mats = next_mats;
    }

    Ok((cur_tris, cur_mats))
}

pub fn subdivide_part(part: &Part, max_edge_m: f64) -> Result<Part, String> {
    validate_positive_finite("edge", max_edge_m)?;
    if max_edge_m < MIN_SUBDIVIDE_EDGE_M {
        return Err(format!(
            "edge: invalid value {max_edge_m}; must be >= {MIN_SUBDIVIDE_EDGE_M} m"
        ));
    }
    let label = part.name.as_deref().unwrap_or_else(|| part.kind.prefix());
    let pm = part.build_mesh(label.to_string(), String::new());
    subdivide_part_from_mesh(part, pm, max_edge_m)
}

pub(crate) fn subdivide_triangles_pub(
    triangles: &[Triangle],
    tri_mats: &[Option<usize>],
    max_edge_m: f64,
) -> Result<(Vec<Triangle>, Vec<Option<usize>>), String> {
    subdivide_triangles(triangles, tri_mats, max_edge_m)
}

pub(crate) fn extract_baked_materials_pub(
    pm: &PartMesh,
    part: &Part,
) -> (Vec<MaterialSpec>, Vec<Option<usize>>) {
    extract_baked_materials(pm, part)
}

pub(crate) fn subdivide_part_from_mesh(
    part: &Part,
    pm: PartMesh,
    max_edge_m: f64,
) -> Result<Part, String> {
    let (baked_materials, orig_tri_mats) = extract_baked_materials(&pm, part);
    let (mut out_tris, out_mats) = subdivide_triangles(&pm.triangles, &orig_tri_mats, max_edge_m)?;
    if out_tris.len() == pm.triangles.len() {
        return Ok(part.clone());
    }
    if let Some(crease) = part.smooth_crease {
        compute_smooth_normals(&mut out_tris, crease);
    }
    Ok(Part {
        name: part.name.clone(),
        kind: part.kind,
        primitive: Primitive::Baked {
            triangles: out_tris,
            colors: pm.colors,
            palette_colors: pm.palette_colors,
            textures: pm.textures,
            has_baked_smooth: part.smooth_crease.is_some(),
            pinch_points: pm.pinch_points,
            curved_info: pm.curved_info,
        },
        color: part.color.clone(),
        transform: RigidTransform::IDENTITY,
        joint: part.joint.clone(),
        texture: part.texture.clone(),
        material: part.material.clone(),
        baked_materials,
        baked_tri_materials: out_mats,
        from_copy_op: part.from_copy_op,
        is_mirrored_copy: part.is_mirrored_copy,
        deforms: Vec::new(),
        smooth_crease: part.smooth_crease,
        skin_binding: part.skin_binding.clone(),
        detail_tag: part.detail_tag,
        outline: part.outline,
        glow: part.glow.clone(),
        needs_general_unwrap: part.needs_general_unwrap,
        is_displaced: part.is_displaced,
        split_volume_ratio: part.split_volume_ratio,
        bake_source: part.bake_source.clone(),
        soft_covers: part.soft_covers.clone(),
        cover_shell: part.cover_shell.clone(),
        baked_meta: Some(Arc::new(BakedMeta {
            lathe_band_source: part.capture_lathe_band_source(),
            detail_replay: Some(DetailReplay::Subdivide {
                source: Box::new(part.clone()),
                max_edge_m,
            }),
            gradient_spec: part.capture_gradient_spec(),
            cover_sets: None,
        })),
        decals: part.decals.clone(),
        stains: part.stains.clone(),
        auto_far_budget: part.auto_far_budget,
        game: crate::scene::PartGameMeta {
            source_id: crate::instancing::next_part_source_id(),
            library_tag: 0,
            collision: part.game.collision,
            shade: part.game.shade,
            morphs: Vec::new(),
            shape_post: None,
            texels: part.game.texels,
            follow_skin: None,
            apparel_over: None,
        },
    })
}

pub fn subdivide_group(group: &Group, max_edge_m: f64) -> Result<Group, String> {
    validate_positive_finite("edge", max_edge_m)?;
    if max_edge_m < MIN_SUBDIVIDE_EDGE_M {
        return Err(format!(
            "edge: invalid value {max_edge_m}; must be >= {MIN_SUBDIVIDE_EDGE_M} m"
        ));
    }
    let mut children = Vec::with_capacity(group.children.len());
    for child in &group.children {
        match child {
            SceneNode::Part(p) => children.push(SceneNode::Part(subdivide_part(p, max_edge_m)?)),
            SceneNode::Group(g) => children.push(SceneNode::Group(subdivide_group(g, max_edge_m)?)),
            SceneNode::Socket(s) => children.push(SceneNode::Socket(s.clone())),
            SceneNode::Skeleton(sk) => children.push(SceneNode::Skeleton(sk.clone())),
            SceneNode::Collider(c) => children.push(SceneNode::Collider(c.clone())),
        }
    }
    Ok(Group {
        name: group.name.clone(),
        children,
        joint: group.joint.clone(),
        ridge_line: group.ridge_line,
    })
}

// ---------------------------------------------------------------------------
// Displace with kind (smooth | ridged | cellular | layered) and optional detail
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub fn displace_part_with_kind(
    part: &Part,
    amount: f64,
    scale: f64,
    seed: Option<i64>,
    build_seed: i64,
    along: Option<Direction>,
    kind: DisplaceKind,
    detail: Option<f64>,
) -> Result<Part, String> {
    let base_owned;
    let src_part = if let Some(edge) = detail {
        base_owned = subdivide_part(part, edge)?;
        &base_owned
    } else {
        part
    };
    if kind == DisplaceKind::Smooth {
        return src_part.displace(amount, scale, seed, build_seed, along);
    }
    validate_non_negative_finite("amount", amount)?;
    validate_positive_finite("scale", scale)?;
    if amount == 0.0 {
        return Ok(src_part.clone());
    }
    let label = src_part.name.as_deref().unwrap_or_else(|| src_part.kind.prefix());
    let eff_seed = seed.unwrap_or_else(|| derive_rock_seed(build_seed, label, 0xD15A_1ACE_u64));
    let pm = src_part.build_mesh(label.to_string(), String::new());
    let mut weld_normals: HashMap<(i64, i64, i64), Vec3> = HashMap::new();
    if kind == DisplaceKind::Layered || along.is_none() {
        accumulate_weld_normals(&pm.triangles, &mut weld_normals);
    }
    Ok(apply_displace_kind(
        src_part,
        pm,
        amount,
        scale,
        eff_seed,
        along,
        kind,
        &weld_normals,
    ))
}

#[allow(clippy::too_many_arguments)]
pub fn displace_group_with_kind(
    group: &Group,
    amount: f64,
    scale: f64,
    seed: Option<i64>,
    build_seed: i64,
    along: Option<Direction>,
    kind: DisplaceKind,
    detail: Option<f64>,
) -> Result<Group, String> {
    let base_owned;
    let src_group = if let Some(edge) = detail {
        base_owned = subdivide_group(group, edge)?;
        &base_owned
    } else {
        group
    };
    if kind == DisplaceKind::Smooth {
        return src_group.displace(amount, scale, seed, build_seed, along);
    }
    validate_non_negative_finite("amount", amount)?;
    validate_positive_finite("scale", scale)?;
    if amount == 0.0 {
        return Ok(src_group.clone());
    }
    let eff_seed = seed.unwrap_or_else(|| derive_rock_seed(build_seed, &src_group.name, 0xD15A_1ACE_u64));
    let mut weld_normals: HashMap<(i64, i64, i64), Vec3> = HashMap::new();
    if kind == DisplaceKind::Layered || along.is_none() {
        collect_group_weld_normals(&src_group.children, &mut weld_normals);
    }
    let children = displace_nodes_kind(
        &src_group.children,
        amount,
        scale,
        eff_seed,
        along,
        kind,
        &weld_normals,
    );
    Ok(Group {
        name: src_group.name.clone(),
        children,
        joint: src_group.joint.clone(),
        ridge_line: src_group.ridge_line,
    })
}

fn collect_group_weld_normals(
    nodes: &[SceneNode],
    weld_normals: &mut HashMap<(i64, i64, i64), Vec3>,
) {
    for node in nodes {
        match node {
            SceneNode::Part(p) => {
                let label = p.name.as_deref().unwrap_or_else(|| p.kind.prefix());
                let pm = p.build_mesh(label.to_string(), String::new());
                accumulate_weld_normals(&pm.triangles, weld_normals);
            }
            SceneNode::Group(g) => collect_group_weld_normals(&g.children, weld_normals),
            SceneNode::Socket(_) | SceneNode::Skeleton(_) | SceneNode::Collider(_) => {}
        }
    }
}

fn displace_nodes_kind(
    nodes: &[SceneNode],
    amount: f64,
    scale: f64,
    eff_seed: i64,
    along: Option<Direction>,
    kind: DisplaceKind,
    weld_normals: &HashMap<(i64, i64, i64), Vec3>,
) -> Vec<SceneNode> {
    nodes
        .iter()
        .map(|node| match node {
            SceneNode::Part(p) => {
                let label = p.name.as_deref().unwrap_or_else(|| p.kind.prefix());
                let pm = p.build_mesh(label.to_string(), String::new());
                SceneNode::Part(apply_displace_kind(
                    p,
                    pm,
                    amount,
                    scale,
                    eff_seed,
                    along,
                    kind,
                    weld_normals,
                ))
            }
            SceneNode::Group(g) => SceneNode::Group(Group {
                name: g.name.clone(),
                children: displace_nodes_kind(
                    &g.children,
                    amount,
                    scale,
                    eff_seed,
                    along,
                    kind,
                    weld_normals,
                ),
                joint: g.joint.clone(),
                ridge_line: g.ridge_line,
            }),
            SceneNode::Socket(s) => SceneNode::Socket(s.clone()),
            SceneNode::Skeleton(sk) => SceneNode::Skeleton(sk.clone()),
            SceneNode::Collider(c) => SceneNode::Collider(c.clone()),
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_displace_kind_pub(
    part: &Part,
    pm: PartMesh,
    amount: f64,
    scale: f64,
    eff_seed: i64,
    along: Option<Direction>,
    kind: DisplaceKind,
    weld_normals: &HashMap<(i64, i64, i64), Vec3>,
) -> Part {
    apply_displace_kind(part, pm, amount, scale, eff_seed, along, kind, weld_normals)
}

#[allow(clippy::too_many_arguments)]
fn apply_displace_kind(
    part: &Part,
    mut pm: PartMesh,
    amount: f64,
    scale: f64,
    eff_seed: i64,
    along: Option<Direction>,
    kind: DisplaceKind,
    weld_normals: &HashMap<(i64, i64, i64), Vec3>,
) -> Part {
    let fixed_dir = if kind == DisplaceKind::Layered {
        None
    } else {
        along.map(Direction::unit_vec)
    };
    let strata_dir = along.unwrap_or(Direction::Up).unit_vec();
    let mut offset_cache: HashMap<(i64, i64, i64), Vec3> = HashMap::new();

    for tri in &mut pm.triangles {
        for v in &mut tri.v {
            let key = quantize_pos(*v);
            let offset = *offset_cache.entry(key).or_insert_with(|| {
                let dir = match fixed_dir {
                    Some(d) => d,
                    None => {
                        let acc = weld_normals.get(&key).copied().unwrap_or(tri.normal);
                        let len = acc.length();
                        if len > 1e-12 {
                            acc.scale(1.0 / len)
                        } else {
                            tri.normal
                        }
                    }
                };
                let n = match kind {
                    DisplaceKind::Smooth => value_noise_3d(*v, scale, eff_seed),
                    DisplaceKind::Ridged => ridged_noise_3d(*v, scale, eff_seed),
                    DisplaceKind::Cellular => cellular_noise_3d(*v, scale, eff_seed),
                    DisplaceKind::Layered => layered_noise_3d(*v, scale, eff_seed, strata_dir),
                };
                dir.scale(n * amount)
            });
            *v = v.add(offset);
        }
        let e1 = tri.v[1].sub(tri.v[0]);
        let e2 = tri.v[2].sub(tri.v[0]);
        let cross = e1.cross(e2);
        let clen = cross.length();
        if clen > 1e-12 {
            tri.normal = cross.scale(1.0 / clen);
        }
        tri.v_normals = [tri.normal, tri.normal, tri.normal];
    }

    if let Some(crease) = part.smooth_crease {
        compute_smooth_normals(&mut pm.triangles, crease);
    }

    let (baked_materials, baked_tri_materials) = extract_baked_materials(&pm, part);
    Part {
        name: part.name.clone(),
        kind: part.kind,
        primitive: Primitive::Baked {
            triangles: pm.triangles,
            colors: pm.colors,
            palette_colors: pm.palette_colors,
            textures: pm.textures,
            has_baked_smooth: part.smooth_crease.is_some(),
            pinch_points: pm.pinch_points,
            curved_info: pm.curved_info,
        },
        color: part.color.clone(),
        transform: RigidTransform::IDENTITY,
        joint: part.joint.clone(),
        texture: part.texture.clone(),
        material: part.material.clone(),
        baked_materials,
        baked_tri_materials,
        from_copy_op: part.from_copy_op,
        is_mirrored_copy: part.is_mirrored_copy,
        deforms: Vec::new(),
        smooth_crease: part.smooth_crease,
        skin_binding: part.skin_binding.clone(),
        detail_tag: part.detail_tag,
        outline: part.outline,
        glow: part.glow.clone(),
        needs_general_unwrap: part.needs_general_unwrap,
        is_displaced: true,
        split_volume_ratio: part.split_volume_ratio,
        bake_source: part.bake_source.clone(),
        soft_covers: part.soft_covers.clone(),
        cover_shell: part.cover_shell.clone(),
        baked_meta: Some(Arc::new(BakedMeta {
            lathe_band_source: part.capture_lathe_band_source(),
            detail_replay: Some(DetailReplay::Displace {
                source: Box::new(part.clone()),
                amount,
                scale,
                eff_seed,
                along,
                kind,
                edge_detail: None,
            }),
            gradient_spec: part.capture_gradient_spec(),
            cover_sets: None,
        })),
        decals: part.decals.clone(),
        stains: part.stains.clone(),
        auto_far_budget: part.auto_far_budget,
        game: crate::scene::PartGameMeta {
            source_id: crate::instancing::next_part_source_id(),
            library_tag: 0,
            collision: part.game.collision,
            shade: part.game.shade,
            morphs: Vec::new(),
            shape_post: None,
            texels: part.game.texels,
            follow_skin: None,
            apparel_over: None,
        },
    }
}

fn extract_baked_materials(pm: &PartMesh, part: &Part) -> (Vec<MaterialSpec>, Vec<Option<usize>>) {
    if !pm.materials.is_empty() && !pm.tri_material.is_empty() {
        (pm.materials.clone(), pm.tri_material.clone())
    } else if !part.baked_materials.is_empty() && !part.baked_tri_materials.is_empty() {
        (part.baked_materials.clone(), part.baked_tri_materials.clone())
    } else {
        (Vec::new(), Vec::new())
    }
}

// ---------------------------------------------------------------------------
// Watertight half-space plane clipper for closed meshes
// ---------------------------------------------------------------------------

type VertKey = (i64, i64, i64);
type CutVertId = (VertKey, VertKey);

#[inline]
fn canonical_edge_key(a: VertKey, b: VertKey) -> CutVertId {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

#[inline]
fn plane_basis(n: Vec3) -> (Vec3, Vec3) {
    let ref_v = if n.y.abs() < 0.9 {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        Vec3::new(1.0, 0.0, 0.0)
    };
    let u = ref_v.cross(n).normalize();
    let v = n.cross(u).normalize();
    (u, v)
}

#[inline]
fn lerp_uv(a: [f64; 2], b: [f64; 2], t: f64) -> [f64; 2] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

#[inline]
fn lerp_vc(a: Option<[[f32; 3]; 3]>, i: usize, j: usize, t: f64) -> Option<[f32; 3]> {
    let vc = a?;
    let tf = t as f32;
    Some([
        vc[i][0] + (vc[j][0] - vc[i][0]) * tf,
        vc[i][1] + (vc[j][1] - vc[i][1]) * tf,
        vc[i][2] + (vc[j][2] - vc[i][2]) * tf,
    ])
}

/// Clip a closed triangle mesh (plus parallel per-triangle material indices) against the half-space
/// `p · plane_n <= plane_d`, capping the cut cross-section so the result remains strictly watertight.
pub fn clip_closed_mesh_by_plane(
    tris: &[Triangle],
    tri_mats: &[Option<usize>],
    plane_n: Vec3,
    plane_d: f64,
) -> (Vec<Triangle>, Vec<Option<usize>>) {
    if tris.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let n = plane_n.normalize();

    let mut min_d = f64::INFINITY;
    let mut max_d = f64::NEG_INFINITY;
    for tri in tris {
        for &v in &tri.v {
            let d = v.dot(n) - plane_d;
            if d < min_d {
                min_d = d;
            }
            if d > max_d {
                max_d = d;
            }
        }
    }
    if max_d <= 1e-9 {
        return (tris.to_vec(), tri_mats.to_vec());
    }
    if min_d >= -1e-9 {
        return (Vec::new(), Vec::new());
    }

    // Perturb `plane_d` by a microscopic (~1e-6 m) offset if any vertex sits right on the plane,
    // eliminating coplanar and saddle-vertex degeneracies so every cut vertex comes cleanly from a
    // unique crossing edge.
    let mut eff_d = plane_d;
    const OFFSETS: [f64; 14] = [
        0.0, 1.37e-6, -1.73e-6, 2.91e-6, -3.53e-6, 5.17e-6, -6.29e-6, 8.71e-6, -9.83e-6, 1.31e-5,
        -1.57e-5, 2.11e-5, -2.63e-5, 3.79e-5,
    ];
    for &off in &OFFSETS {
        let cand = plane_d + off;
        let mut any_on = false;
        for tri in tris {
            for &v in &tri.v {
                if (v.dot(n) - cand).abs() < 1e-7 {
                    any_on = true;
                    break;
                }
            }
            if any_on {
                break;
            }
        }
        if !any_on {
            eff_d = cand;
            break;
        }
    }

    let mut out_tris: Vec<Triangle> = Vec::with_capacity(tris.len() + 16);
    let mut out_mats: Vec<Option<usize>> = if tri_mats.is_empty() {
        Vec::new()
    } else {
        Vec::with_capacity(tris.len() + 16)
    };
    let has_mats = !tri_mats.is_empty();

    let mut cut_verts: HashMap<CutVertId, Vec3> = HashMap::new();
    let mut cut_edges: Vec<(CutVertId, CutVertId)> = Vec::new();
    let mut cap_color_idx: Option<usize> = None;
    let mut cap_tex_idx: Option<Option<usize>> = None;
    let mut cap_mat_idx: Option<Option<usize>> = None;

    let mut intersect_edge = |va: Vec3, da: f64, vb: Vec3, db: f64| -> (CutVertId, Vec3, f64) {
        let qa = quantize_pos(va);
        let qb = quantize_pos(vb);
        let key = canonical_edge_key(qa, qb);
        let t = (da / (da - db)).clamp(0.0, 1.0);
        let pos = *cut_verts.entry(key).or_insert_with(|| {
            if qa <= qb {
                va.add(vb.sub(va).scale(t))
            } else {
                let tb = (db / (db - da)).clamp(0.0, 1.0);
                vb.add(va.sub(vb).scale(tb))
            }
        });
        (key, pos, t)
    };

    for (ti, tri) in tris.iter().enumerate() {
        let ds = [
            tri.v[0].dot(n) - eff_d,
            tri.v[1].dot(n) - eff_d,
            tri.v[2].dot(n) - eff_d,
        ];
        let ins = [ds[0] <= 0.0, ds[1] <= 0.0, ds[2] <= 0.0];
        let in_count = (ins[0] as usize) + (ins[1] as usize) + (ins[2] as usize);
        let tmat = if has_mats {
            tri_mats.get(ti).copied().flatten()
        } else {
            None
        };

        if in_count == 3 {
            out_tris.push(*tri);
            if has_mats {
                out_mats.push(tmat);
            }
            continue;
        }
        if in_count == 0 {
            continue;
        }

        if cap_color_idx.is_none() {
            cap_color_idx = Some(tri.color_idx);
            cap_tex_idx = Some(tri.texture_idx);
            cap_mat_idx = Some(tmat);
        }

        if in_count == 1 {
            // Rotate indices so `i0` is the single inside vertex (preserving CCW winding i0->i1->i2).
            let i0 = if ins[0] {
                0
            } else if ins[1] {
                1
            } else {
                2
            };
            let i1 = (i0 + 1) % 3;
            let i2 = (i0 + 2) % 3;

            let (k01, p01, t01) = intersect_edge(tri.v[i0], ds[i0], tri.v[i1], ds[i1]);
            let (k02, p02, t02) = intersect_edge(tri.v[i0], ds[i0], tri.v[i2], ds[i2]);

            let uv01 = lerp_uv(tri.uv[i0], tri.uv[i1], t01);
            let uv02 = lerp_uv(tri.uv[i0], tri.uv[i2], t02);
            let vc = tri.vertex_colors.map(|orig| {
                [
                    orig[i0],
                    lerp_vc(Some(orig), i0, i1, t01).unwrap(),
                    lerp_vc(Some(orig), i0, i2, t02).unwrap(),
                ]
            });

            out_tris.push(make_clipped_tri(
                [tri.v[i0], p01, p02],
                tri.normal,
                tri.color_idx,
                vc,
                [tri.uv[i0], uv01, uv02],
                tri.texture_idx,
                tri.chip_role,
            ));
            if has_mats {
                out_mats.push(tmat);
            }

            // Kept tri edge on cut plane is p01 -> p02; cap traverses opposite: p02 -> p01.
            if k02 != k01 {
                cut_edges.push((k02, k01));
            }
        } else {
            // in_count == 2: rotate so `i2` is the single outside vertex (`i0`, `i1` inside).
            let i2 = if !ins[0] {
                0
            } else if !ins[1] {
                1
            } else {
                2
            };
            let i0 = (i2 + 1) % 3;
            let i1 = (i2 + 2) % 3;

            let (k12, p12, t12) = intersect_edge(tri.v[i1], ds[i1], tri.v[i2], ds[i2]);
            let (k02, p02, t02) = intersect_edge(tri.v[i0], ds[i0], tri.v[i2], ds[i2]);

            let uv12 = lerp_uv(tri.uv[i1], tri.uv[i2], t12);
            let uv02 = lerp_uv(tri.uv[i0], tri.uv[i2], t02);
            let vc1 = tri.vertex_colors.map(|orig| {
                [
                    orig[i0],
                    orig[i1],
                    lerp_vc(Some(orig), i1, i2, t12).unwrap(),
                ]
            });
            let vc2 = tri.vertex_colors.map(|orig| {
                [
                    orig[i0],
                    lerp_vc(Some(orig), i1, i2, t12).unwrap(),
                    lerp_vc(Some(orig), i0, i2, t02).unwrap(),
                ]
            });

            out_tris.push(make_clipped_tri(
                [tri.v[i0], tri.v[i1], p12],
                tri.normal,
                tri.color_idx,
                vc1,
                [tri.uv[i0], tri.uv[i1], uv12],
                tri.texture_idx,
                tri.chip_role,
            ));
            out_tris.push(make_clipped_tri(
                [tri.v[i0], p12, p02],
                tri.normal,
                tri.color_idx,
                vc2,
                [tri.uv[i0], uv12, uv02],
                tri.texture_idx,
                tri.chip_role,
            ));
            if has_mats {
                out_mats.push(tmat);
                out_mats.push(tmat);
            }

            // Kept tri edge on cut plane is p12 -> p02; cap traverses opposite: p02 -> p12.
            if k02 != k12 {
                cut_edges.push((k02, k12));
            }
        }
    }

    if !cut_edges.is_empty() {
        let (bu, bv) = plane_basis(n);
        let loops = chain_cut_loops(&cut_edges, &cut_verts, bu, bv);
        let cap_polys = merge_cap_loops_with_holes(loops, &cut_verts, bu, bv);
        let c_idx = cap_color_idx.unwrap_or(0);
        let t_idx = cap_tex_idx.unwrap_or(None);
        let m_idx = cap_mat_idx.unwrap_or(None);

        for poly in cap_polys {
            let pts3: Vec<Vec3> = poly.iter().map(|k| cut_verts[k]).collect();
            let pts2: Vec<(f64, f64)> = pts3.iter().map(|p| (p.dot(bu), p.dot(bv))).collect();
            let cap_tris_idx = ear_clip_polygon_2d(&pts2);
            for [a, b, c] in cap_tris_idx {
                let va = pts3[a];
                let vb = pts3[b];
                let vc = pts3[c];
                let uva = [pts2[a].0, -pts2[a].1];
                let uvb = [pts2[b].0, -pts2[b].1];
                let uvc = [pts2[c].0, -pts2[c].1];
                out_tris.push(Triangle {
                    v: [va, vb, vc],
                    normal: n,
                    v_normals: [n, n, n],
                    color_idx: c_idx,
                    vertex_colors: None,
                    uv: [uva, uvb, uvc],
                    texture_idx: t_idx,
                    chip_role: ChipRole::None,
                });
                if has_mats {
                    out_mats.push(m_idx);
                }
            }
        }
    }

    (out_tris, out_mats)
}

#[inline]
fn make_clipped_tri(
    v: [Vec3; 3],
    fallback_n: Vec3,
    color_idx: usize,
    vertex_colors: Option<[[f32; 3]; 3]>,
    uv: [[f64; 2]; 3],
    texture_idx: Option<usize>,
    chip_role: ChipRole,
) -> Triangle {
    let cross = v[1].sub(v[0]).cross(v[2].sub(v[0]));
    let len = cross.length();
    let normal = if len > 1e-12 {
        cross.scale(1.0 / len)
    } else {
        fallback_n
    };
    Triangle {
        v,
        normal,
        v_normals: [normal, normal, normal],
        color_idx,
        vertex_colors,
        uv,
        texture_idx,
        chip_role,
    }
}

/// Chain directed boundary edges on the cut plane into simple closed loops.
fn chain_cut_loops(
    edges: &[(CutVertId, CutVertId)],
    verts: &HashMap<CutVertId, Vec3>,
    bu: Vec3,
    bv: Vec3,
) -> Vec<Vec<CutVertId>> {
    let mut adj: HashMap<CutVertId, Vec<usize>> = HashMap::with_capacity(edges.len());
    for (ei, &(a, _)) in edges.iter().enumerate() {
        adj.entry(a).or_default().push(ei);
    }

    let mut used = vec![false; edges.len()];
    let mut loops = Vec::new();

    for start_ei in 0..edges.len() {
        if used[start_ei] {
            continue;
        }
        used[start_ei] = true;
        let (start_v, mut cur_v) = edges[start_ei];
        let mut prev_v = start_v;
        let mut loop_ids = vec![start_v];

        for _ in 0..=edges.len() {
            if cur_v == start_v {
                break;
            }
            loop_ids.push(cur_v);
            let next_ei = if let Some(cands) = adj.get(&cur_v) {
                let mut avail: Vec<usize> =
                    cands.iter().copied().filter(|&ei| !used[ei]).collect();
                if avail.is_empty() {
                    None
                } else if avail.len() == 1 {
                    Some(avail[0])
                } else {
                    // Pick turn with smallest left-turn angle to stay on simple boundary loop.
                    let p_prev = verts[&prev_v];
                    let p_cur = verts[&cur_v];
                    let in_dir = (
                        p_cur.sub(p_prev).dot(bu),
                        p_cur.sub(p_prev).dot(bv),
                    );
                    let in_ang = in_dir.1.atan2(in_dir.0);
                    avail.sort_by(|&ea, &eb| {
                        let pa = verts[&edges[ea].1];
                        let pb = verts[&edges[eb].1];
                        let da = (pa.sub(p_cur).dot(bu), pa.sub(p_cur).dot(bv));
                        let db = (pb.sub(p_cur).dot(bu), pb.sub(p_cur).dot(bv));
                        let mut ta = da.1.atan2(da.0) - in_ang;
                        let mut tb = db.1.atan2(db.0) - in_ang;
                        if ta <= -PI {
                            ta += 2.0 * PI;
                        }
                        if ta > PI {
                            ta -= 2.0 * PI;
                        }
                        if tb <= -PI {
                            tb += 2.0 * PI;
                        }
                        if tb > PI {
                            tb -= 2.0 * PI;
                        }
                        tb.total_cmp(&ta)
                    });
                    Some(avail[0])
                }
            } else {
                None
            };

            let Some(ei) = next_ei else {
                break;
            };
            used[ei] = true;
            prev_v = cur_v;
            cur_v = edges[ei].1;
        }

        if loop_ids.len() >= 3 {
            loops.push(loop_ids);
        }
    }
    loops
}

fn polygon_signed_area_2d(pts: &[(f64, f64)]) -> f64 {
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..n {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[(i + 1) % n];
        sum += x0 * y1 - x1 * y0;
    }
    0.5 * sum
}

fn point_in_poly_2d(p: (f64, f64), poly: &[(f64, f64)]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        if ((yi > p.1) != (yj > p.1))
            && (p.0 < (xj - xi) * (p.1 - yi) / ((yj - yi) + 1e-30) + xi)
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Bridge any CW hole loops into their enclosing CCW outer loop so ear-clipping handles non-convex
/// hollow cuts (such as a hollow lathe or vessel) without losing a single boundary vertex.
fn merge_cap_loops_with_holes(
    loops: Vec<Vec<CutVertId>>,
    verts: &HashMap<CutVertId, Vec3>,
    bu: Vec3,
    bv: Vec3,
) -> Vec<Vec<CutVertId>> {
    let mut outers: Vec<(Vec<CutVertId>, Vec<(f64, f64)>, f64)> = Vec::new();
    let mut holes: Vec<(Vec<CutVertId>, Vec<(f64, f64)>)> = Vec::new();

    for lp in loops {
        let pts2: Vec<(f64, f64)> = lp
            .iter()
            .map(|k| {
                let p = verts[k];
                (p.dot(bu), p.dot(bv))
            })
            .collect();
        let area = polygon_signed_area_2d(&pts2);
        if area >= 0.0 {
            outers.push((lp, pts2, area));
        } else {
            holes.push((lp, pts2));
        }
    }

    if holes.is_empty() || outers.is_empty() {
        return outers.into_iter().map(|(lp, _, _)| lp).collect();
    }

    // Sort holes by rightmost X descending (standard bridge ordering).
    holes.sort_by(|a, b| {
        let max_xa = a.1.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
        let max_xb = b.1.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
        max_xb.total_cmp(&max_xa)
    });

    for (hole_ids, hole_pts) in holes {
        // Find rightmost vertex of hole.
        let (h_idx, h_pt) = hole_pts
            .iter()
            .enumerate()
            .max_by(|a, b| a.1 .0.total_cmp(&b.1 .0))
            .map(|(i, &p)| (i, p))
            .unwrap();

        // Find smallest-area outer polygon enclosing `h_pt`.
        let mut best_outer: Option<usize> = None;
        let mut best_area = f64::INFINITY;
        for (oi, (_, opts, oarea)) in outers.iter().enumerate() {
            if *oarea < best_area && point_in_poly_2d(h_pt, opts) {
                best_area = *oarea;
                best_outer = Some(oi);
            }
        }
        let Some(oi) = best_outer else {
            continue;
        };

        let (outer_ids, outer_pts, _) = &mut outers[oi];
        // Pick closest visible outer vertex to `h_pt` (preferring x >= h_pt.0).
        let mut best_o_idx = 0_usize;
        let mut best_dist = f64::INFINITY;
        for (j, &op) in outer_pts.iter().enumerate() {
            let d = (op.0 - h_pt.0).hypot(op.1 - h_pt.1);
            let penalty = if op.0 >= h_pt.0 - 1e-9 { 0.0 } else { 100.0 };
            if d + penalty < best_dist {
                best_dist = d + penalty;
                best_o_idx = j;
            }
        }

        // Splice bridge: outer[..=best_o_idx] + hole[h_idx..] + hole[..=h_idx] + outer[best_o_idx..]
        let mut merged_ids = Vec::with_capacity(outer_ids.len() + hole_ids.len() + 2);
        let mut merged_pts = Vec::with_capacity(outer_pts.len() + hole_pts.len() + 2);

        merged_ids.extend_from_slice(&outer_ids[..=best_o_idx]);
        merged_pts.extend_from_slice(&outer_pts[..=best_o_idx]);

        for k in 0..=hole_ids.len() {
            let idx = (h_idx + k) % hole_ids.len();
            merged_ids.push(hole_ids[idx]);
            merged_pts.push(hole_pts[idx]);
        }

        merged_ids.extend_from_slice(&outer_ids[best_o_idx..]);
        merged_pts.extend_from_slice(&outer_pts[best_o_idx..]);

        *outer_ids = merged_ids;
        *outer_pts = merged_pts;
    }

    outers.into_iter().map(|(lp, _, _)| lp).collect()
}

#[inline]
fn cross2(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> f64 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

#[inline]
fn point_in_tri_2d_strict(p: (f64, f64), a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> bool {
    let c0 = cross2(a, b, p);
    let c1 = cross2(b, c, p);
    let c2 = cross2(c, a, p);
    c0 >= -1e-12 && c1 >= -1e-12 && c2 >= -1e-12
}

/// Ear-clip a CCW 2D polygon while keeping every boundary vertex (preserving exact edge-to-edge
/// watertightness even when collinear vertices exist along subdivided faces).
fn ear_clip_polygon_2d(pts: &[(f64, f64)]) -> Vec<[usize; 3]> {
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }
    if n == 3 {
        return vec![[0, 1, 2]];
    }

    let mut idx: Vec<usize> = (0..n).collect();
    let mut out = Vec::with_capacity(n - 2);

    while idx.len() > 3 {
        let m = idx.len();
        let mut best_ear: Option<(usize, f64)> = None;

        for i in 0..m {
            let prev = idx[(i + m - 1) % m];
            let curr = idx[i];
            let next = idx[(i + 1) % m];
            let a = pts[prev];
            let b = pts[curr];
            let c = pts[next];
            let area2 = cross2(a, b, c);
            if area2 <= 1e-13 {
                continue;
            }
            let mut contains = false;
            for &other in &idx {
                if other == prev || other == curr || other == next {
                    continue;
                }
                let op = pts[other];
                if (op.0 - a.0).abs() < 1e-10 && (op.1 - a.1).abs() < 1e-10
                    || (op.0 - b.0).abs() < 1e-10 && (op.1 - b.1).abs() < 1e-10
                    || (op.0 - c.0).abs() < 1e-10 && (op.1 - c.1).abs() < 1e-10
                {
                    continue;
                }
                if point_in_tri_2d_strict(op, a, b, c) {
                    contains = true;
                    break;
                }
            }
            if !contains {
                // Prefer well-shaped ears (higher compactness = area2 / perimeter^2).
                let l0 = (b.0 - a.0).hypot(b.1 - a.1);
                let l1 = (c.0 - b.0).hypot(c.1 - b.1);
                let l2 = (a.0 - c.0).hypot(a.1 - c.1);
                let score = area2 / ((l0 + l1 + l2).powi(2) + 1e-12);
                if best_ear.is_none_or(|(_, s)| score > s) {
                    best_ear = Some((i, score));
                }
            }
        }

        if let Some((ear_i, _)) = best_ear {
            let prev = idx[(ear_i + m - 1) % m];
            let curr = idx[ear_i];
            let next = idx[(ear_i + 1) % m];
            out.push([prev, curr, next]);
            idx.remove(ear_i);
        } else {
            // Fallback for degenerate / collinear chain: clip the largest non-negative corner.
            let mut fallback = 0_usize;
            let mut best_a = f64::NEG_INFINITY;
            for i in 0..m {
                let a = cross2(
                    pts[idx[(i + m - 1) % m]],
                    pts[idx[i]],
                    pts[idx[(i + 1) % m]],
                );
                if a > best_a {
                    best_a = a;
                    fallback = i;
                }
            }
            let prev = idx[(fallback + m - 1) % m];
            let curr = idx[fallback];
            let next = idx[(fallback + 1) % m];
            out.push([prev, curr, next]);
            idx.remove(fallback);
        }
    }

    if idx.len() == 3 {
        out.push([idx[0], idx[1], idx[2]]);
    }
    out
}

// ---------------------------------------------------------------------------
// Connected component extraction for single-block kit operations (`block=i`)
// ---------------------------------------------------------------------------

/// Split a `PartMesh`'s triangles into disconnected closed components ordered deterministically
/// along the part's longest horizontal axis (left-to-right / start-to-end for `blocks()` courses).
pub(crate) fn extract_ordered_block_components(pm: &PartMesh) -> Vec<Vec<usize>> {
    let n = pm.triangles.len();
    if n == 0 {
        return Vec::new();
    }
    let mut vert_to_tris: HashMap<VertKey, Vec<usize>> = HashMap::with_capacity(n);
    for (ti, tri) in pm.triangles.iter().enumerate() {
        for &v in &tri.v {
            vert_to_tris.entry(quantize_pos(v)).or_default().push(ti);
        }
    }

    let mut visited = vec![false; n];
    let mut comps: Vec<(Vec<usize>, Vec3)> = Vec::new();
    let mut queue = VecDeque::new();

    for start in 0..n {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        queue.clear();
        queue.push_back(start);
        let mut comp = Vec::new();
        let mut csum = Vec3::ZERO;
        while let Some(cur) = queue.pop_front() {
            comp.push(cur);
            let t = &pm.triangles[cur];
            csum = csum.add(t.v[0].add(t.v[1]).add(t.v[2]).scale(1.0 / 3.0));
            for &v in &t.v {
                if let Some(nbrs) = vert_to_tris.get(&quantize_pos(v)) {
                    for &nb in nbrs {
                        if !visited[nb] {
                            visited[nb] = true;
                            queue.push_back(nb);
                        }
                    }
                }
            }
        }
        let centroid = csum.scale(1.0 / (comp.len() as f64));
        comp.sort_unstable();
        comps.push((comp, centroid));
    }

    // Order along the longest horizontal axis (X if width >= depth, else Z) ascending.
    let (w, _, d) = pm.bounds.size();
    let use_x = w >= d - 1e-6;
    comps.sort_by(|a, b| {
        if use_x {
            a.1.x
                .total_cmp(&b.1.x)
                .then_with(|| a.1.z.total_cmp(&b.1.z))
                .then_with(|| a.1.y.total_cmp(&b.1.y))
        } else {
            a.1.z
                .total_cmp(&b.1.z)
                .then_with(|| a.1.x.total_cmp(&b.1.x))
                .then_with(|| a.1.y.total_cmp(&b.1.y))
        }
    });

    comps.into_iter().map(|(c, _)| c).collect()
}

fn resolve_block_index(block_idx: isize, count: usize, part_label: &str) -> Result<usize, String> {
    if count == 0 {
        return Err(format!("block: part {part_label:?} contains no blocks"));
    }
    let resolved = if block_idx < 0 {
        (count as isize) + block_idx
    } else {
        block_idx
    };
    if resolved < 0 || (resolved as usize) >= count {
        return Err(format!(
            "block: index {block_idx} out of range for part {part_label:?} with {count} block(s)"
        ));
    }
    Ok(resolved as usize)
}

// ---------------------------------------------------------------------------
// `shape.facet(count, *, depth=0.15, seed=None, block=None)`
// ---------------------------------------------------------------------------

pub fn facet_part(
    part: &Part,
    count: usize,
    depth: f64,
    seed: Option<i64>,
    build_seed: i64,
    block_idx: Option<isize>,
) -> Result<Part, String> {
    validate_non_negative_finite("depth", depth)?;
    if depth >= 0.5 {
        return Err(format!(
            "depth: invalid value {depth}; must be in [0.0, 0.5)"
        ));
    }
    if count == 0 || depth == 0.0 {
        return Ok(part.clone());
    }

    let label = part.name.as_deref().unwrap_or_else(|| part.kind.prefix());
    let eff_seed = seed.unwrap_or_else(|| derive_rock_seed(build_seed, label, 0xFACE_7001_u64));
    let pm = part.build_mesh(label.to_string(), String::new());
    let (baked_materials, orig_tri_mats) = extract_baked_materials(&pm, part);

    let (final_tris, final_mats) = if let Some(b_raw) = block_idx {
        let comps = extract_ordered_block_components(&pm);
        let bi = resolve_block_index(b_raw, comps.len(), label)?;
        let target_set: HashSet<usize> = comps[bi].iter().copied().collect();

        let mut kept_tris = Vec::with_capacity(pm.triangles.len());
        let mut kept_mats = Vec::new();
        let mut blk_tris = Vec::with_capacity(comps[bi].len());
        let mut blk_mats = Vec::new();
        let has_mats = !orig_tri_mats.is_empty();

        for (ti, tri) in pm.triangles.iter().enumerate() {
            let tm = if has_mats {
                orig_tri_mats.get(ti).copied().flatten()
            } else {
                None
            };
            if target_set.contains(&ti) {
                blk_tris.push(*tri);
                if has_mats {
                    blk_mats.push(tm);
                }
            } else {
                kept_tris.push(*tri);
                if has_mats {
                    kept_mats.push(tm);
                }
            }
        }

        let (faceted_blk, faceted_mats) =
            facet_triangle_set(&blk_tris, &blk_mats, count, depth, eff_seed);
        kept_tris.extend(faceted_blk);
        if has_mats {
            kept_mats.extend(faceted_mats);
        }
        (kept_tris, kept_mats)
    } else {
        facet_triangle_set(&pm.triangles, &orig_tri_mats, count, depth, eff_seed)
    };

    let mut out_tris = final_tris;
    if let Some(crease) = part.smooth_crease {
        compute_smooth_normals(&mut out_tris, crease);
    }

    Ok(Part {
        name: part.name.clone(),
        kind: part.kind,
        primitive: Primitive::Baked {
            triangles: out_tris,
            colors: pm.colors,
            palette_colors: pm.palette_colors,
            textures: pm.textures,
            has_baked_smooth: part.smooth_crease.is_some(),
            pinch_points: Vec::new(),
            curved_info: Vec::new(),
        },
        color: part.color.clone(),
        transform: RigidTransform::IDENTITY,
        joint: part.joint.clone(),
        texture: part.texture.clone(),
        material: part.material.clone(),
        baked_materials,
        baked_tri_materials: final_mats,
        from_copy_op: false,
        is_mirrored_copy: part.is_mirrored_copy,
        deforms: Vec::new(),
        smooth_crease: part.smooth_crease,
        skin_binding: part.skin_binding.clone(),
        detail_tag: part.detail_tag,
        outline: part.outline,
        glow: part.glow.clone(),
        needs_general_unwrap: true,
        is_displaced: part.is_displaced,
        split_volume_ratio: part.split_volume_ratio,
        bake_source: None,
        soft_covers: part.soft_covers.clone(),
        cover_shell: part.cover_shell.clone(),
        baked_meta: part.capture_gradient_spec().map(|gs| {
            Arc::new(BakedMeta {
                lathe_band_source: None,
                detail_replay: None,
                gradient_spec: Some(gs),
                cover_sets: None,
            })
        }),
        decals: part.decals.clone(),
        stains: part.stains.clone(),
        auto_far_budget: part.auto_far_budget,
        game: crate::scene::PartGameMeta {
            source_id: crate::instancing::next_part_source_id(),
            library_tag: 0,
            collision: part.game.collision,
            shade: part.game.shade,
            morphs: Vec::new(),
            shape_post: None,
            texels: part.game.texels,
            follow_skin: None,
            apparel_over: None,
        },
    })
}

pub fn facet_group(
    group: &Group,
    count: usize,
    depth: f64,
    seed: Option<i64>,
    build_seed: i64,
) -> Result<Group, String> {
    validate_non_negative_finite("depth", depth)?;
    if depth >= 0.5 {
        return Err(format!(
            "depth: invalid value {depth}; must be in [0.0, 0.5)"
        ));
    }
    if count == 0 || depth == 0.0 {
        return Ok(group.clone());
    }
    let mut children = Vec::with_capacity(group.children.len());
    for (i, child) in group.children.iter().enumerate() {
        let child_seed = seed.map(|s| splitmix64((s as u64).wrapping_add(i as u64 * 0x9e37)) as i64);
        match child {
            SceneNode::Part(p) => {
                children.push(SceneNode::Part(facet_part(
                    p, count, depth, child_seed, build_seed, None,
                )?));
            }
            SceneNode::Group(g) => {
                children.push(SceneNode::Group(facet_group(
                    g, count, depth, child_seed, build_seed,
                )?));
            }
            SceneNode::Socket(s) => children.push(SceneNode::Socket(s.clone())),
            SceneNode::Skeleton(sk) => children.push(SceneNode::Skeleton(sk.clone())),
            SceneNode::Collider(c) => children.push(SceneNode::Collider(c.clone())),
        }
    }
    Ok(Group {
        name: group.name.clone(),
        children,
        joint: group.joint.clone(),
        ridge_line: group.ridge_line,
    })
}

fn facet_triangle_set(
    orig_tris: &[Triangle],
    orig_mats: &[Option<usize>],
    count: usize,
    depth: f64,
    seed: i64,
) -> (Vec<Triangle>, Vec<Option<usize>>) {
    if orig_tris.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut rng = DetRng::new(seed);
    let orig_vol = mesh_signed_volume(orig_tris).abs().max(1e-9);
    let orig_bounds = aabb_of_tris(orig_tris);
    let orig_center = orig_bounds.center();

    // Generate `count` quasi-uniform seeded normals via randomly rotated Fibonacci sphere + jitter.
    let rot_y = rng.uniform(0.0, 360.0);
    let rot_x = rng.uniform(-90.0, 90.0);
    let rot_z = rng.uniform(0.0, 360.0);
    let base_rot = Mat3::from_axis_angle_deg(Vec3::new(0.0, 1.0, 0.0), rot_y)
        .mul_mat(Mat3::from_axis_angle_deg(Vec3::new(1.0, 0.0, 0.0), rot_x))
        .mul_mat(Mat3::from_axis_angle_deg(Vec3::new(0.0, 0.0, 1.0), rot_z));

    let golden = PI * (3.0 - 5.0_f64.sqrt());
    let mut normals = Vec::with_capacity(count);
    for i in 0..count {
        let y = if count == 1 {
            rng.uniform(-0.7, 0.7)
        } else {
            1.0 - 2.0 * ((i as f64) + 0.5) / (count as f64)
        };
        let r = (1.0 - y * y).max(0.0).sqrt();
        let theta = golden * (i as f64);
        let base_n = Vec3::new(r * theta.cos(), y, r * theta.sin());
        let jitter = Vec3::new(
            rng.uniform(-0.18, 0.18),
            rng.uniform(-0.18, 0.18),
            rng.uniform(-0.18, 0.18),
        );
        let mut n = base_rot.mul_vec(base_n.add(jitter)).normalize();
        // Avoid slicing steep underside wedges when faceting multi-plane natural masses so the
        // seated base stays broad rather than pinching into an inverted crystal point.
        if count >= 4 && n.y < -0.45 {
            n = Vec3::new(n.x, -n.y * 0.35, n.z).normalize();
        }
        normals.push(n);
    }

    let mut cur_tris = orig_tris.to_vec();
    let mut cur_mats = orig_mats.to_vec();

    for n in normals {
        // Measure cut depth as a fraction of half-span (radius) from the original outer support
        // so `facet()` breaks up a rounded mass with planar cleavage faces instead of replacing
        // the entire shape with a polyhedral die.
        let (orig_min, orig_max) = support_range(orig_tris, n);
        let (_, cur_max) = support_range(&cur_tris, n);
        let orig_half = (0.5 * (orig_max - orig_min)).max(1e-6);
        let center_proj = orig_center.dot(n);

        let frac = rng.uniform(0.60, 1.40) * depth;
        let cut_amt = frac * orig_half;
        let min_safe_d = center_proj + 0.35 * orig_half;
        let plane_d = (orig_max - cut_amt).max(min_safe_d);
        if plane_d >= cur_max - 1e-5 {
            continue;
        }

        let (next_tris, next_mats) = clip_closed_mesh_by_plane(&cur_tris, &cur_mats, n, plane_d);
        if next_tris.len() >= 4 && mesh_signed_volume(&next_tris).abs() > orig_vol * 0.12 {
            cur_tris = next_tris;
            cur_mats = next_mats;
        }
    }

    (cur_tris, cur_mats)
}

fn support_range(tris: &[Triangle], dir: Vec3) -> (f64, f64) {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for tri in tris {
        for &v in &tri.v {
            let p = v.dot(dir);
            if p < lo {
                lo = p;
            }
            if p > hi {
                hi = p;
            }
        }
    }
    (lo, hi)
}

fn aabb_of_tris(tris: &[Triangle]) -> Aabb {
    let mut bmin = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut bmax = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for tri in tris {
        for &v in &tri.v {
            bmin.x = bmin.x.min(v.x);
            bmin.y = bmin.y.min(v.y);
            bmin.z = bmin.z.min(v.z);
            bmax.x = bmax.x.max(v.x);
            bmax.y = bmax.y.max(v.y);
            bmax.z = bmax.z.max(v.z);
        }
    }
    Aabb { min: bmin, max: bmax }
}

// ---------------------------------------------------------------------------
// `shape.split(pieces, *, seed=None, gap=0.0, name=None, block=None) -> Group`
// ---------------------------------------------------------------------------

pub fn split_part(
    part: &Part,
    pieces: usize,
    seed: Option<i64>,
    gap: f64,
    name: Option<String>,
    build_seed: i64,
    block_idx: Option<isize>,
) -> Result<Group, String> {
    if pieces == 0 {
        return Err("pieces: must be an integer >= 1".to_string());
    }
    validate_non_negative_finite("gap", gap)?;
    if let Some(ref n) = name {
        validate_name("name", n)?;
    }

    let base_label = part.name.as_deref().unwrap_or_else(|| part.kind.prefix());
    let group_name = name
        .clone()
        .unwrap_or_else(|| format!("{base_label}_split"));
    let piece_prefix = name.unwrap_or_else(|| base_label.to_string());
    let eff_seed = seed.unwrap_or_else(|| derive_rock_seed(build_seed, base_label, 0x5A17_F00D_u64));

    let pm = part.build_mesh(base_label.to_string(), String::new());
    let (baked_materials, orig_tri_mats) = extract_baked_materials(&pm, part);

    let (target_tris, target_mats, rest_tris, rest_mats) = if let Some(b_raw) = block_idx {
        let comps = extract_ordered_block_components(&pm);
        let bi = resolve_block_index(b_raw, comps.len(), base_label)?;
        let target_set: HashSet<usize> = comps[bi].iter().copied().collect();
        let has_mats = !orig_tri_mats.is_empty();

        let mut t_tris = Vec::with_capacity(comps[bi].len());
        let mut t_mats = Vec::new();
        let mut r_tris = Vec::with_capacity(pm.triangles.len());
        let mut r_mats = Vec::new();
        for (ti, tri) in pm.triangles.iter().enumerate() {
            let tm = if has_mats {
                orig_tri_mats.get(ti).copied().flatten()
            } else {
                None
            };
            if target_set.contains(&ti) {
                t_tris.push(*tri);
                if has_mats {
                    t_mats.push(tm);
                }
            } else {
                r_tris.push(*tri);
                if has_mats {
                    r_mats.push(tm);
                }
            }
        }
        (t_tris, t_mats, r_tris, r_mats)
    } else {
        (pm.triangles.clone(), orig_tri_mats, Vec::new(), Vec::new())
    };

    let chunks = voronoi_split_triangles(&target_tris, &target_mats, pieces, gap, eff_seed);
    let orig_vol = mesh_signed_volume(&target_tris).abs().max(1e-12);

    let mut children: Vec<SceneNode> = Vec::with_capacity(chunks.len() + 1);

    if !rest_tris.is_empty() {
        children.push(SceneNode::Part(Part {
            name: Some(format!("{piece_prefix}_rest")),
            kind: part.kind,
            primitive: Primitive::Baked {
                triangles: rest_tris,
                colors: pm.colors.clone(),
                palette_colors: pm.palette_colors.clone(),
                textures: pm.textures.clone(),
                has_baked_smooth: pm.is_smooth,
                pinch_points: Vec::new(),
                curved_info: Vec::new(),
            },
            color: part.color.clone(),
            transform: RigidTransform::IDENTITY,
            joint: None,
            texture: part.texture.clone(),
            material: part.material.clone(),
            baked_materials: baked_materials.clone(),
            baked_tri_materials: rest_mats,
            from_copy_op: false,
            is_mirrored_copy: part.is_mirrored_copy,
            deforms: Vec::new(),
            smooth_crease: part.smooth_crease,
            skin_binding: part.skin_binding.clone(),
            detail_tag: part.detail_tag,
            outline: part.outline,
            glow: part.glow.clone(),
            needs_general_unwrap: part.needs_general_unwrap,
            is_displaced: part.is_displaced,
            split_volume_ratio: None,
            bake_source: None,
            soft_covers: part.soft_covers.clone(),
            cover_shell: None,
            baked_meta: None,
            decals: Vec::new(),
            stains: part.stains.clone(),
            auto_far_budget: None,
            game: crate::scene::PartGameMeta::fresh(),
        }));
    }

    for (ci, (mut c_tris, c_mats)) in chunks.into_iter().enumerate() {
        if c_tris.len() < 4 {
            continue;
        }
        let vol = mesh_signed_volume(&c_tris).abs();
        let ratio = (vol / orig_vol).clamp(0.0, 1.0);
        if let Some(crease) = part.smooth_crease {
            compute_smooth_normals(&mut c_tris, crease);
        }
        children.push(SceneNode::Part(Part {
            name: Some(format!("{piece_prefix}_{}", ci + 1)),
            kind: part.kind,
            primitive: Primitive::Baked {
                triangles: c_tris,
                colors: pm.colors.clone(),
                palette_colors: pm.palette_colors.clone(),
                textures: pm.textures.clone(),
                has_baked_smooth: part.smooth_crease.is_some(),
                pinch_points: Vec::new(),
                curved_info: Vec::new(),
            },
            color: part.color.clone(),
            transform: RigidTransform::IDENTITY,
            joint: None,
            texture: part.texture.clone(),
            material: part.material.clone(),
            baked_materials: baked_materials.clone(),
            baked_tri_materials: c_mats,
            from_copy_op: false,
            is_mirrored_copy: part.is_mirrored_copy,
            deforms: Vec::new(),
            smooth_crease: part.smooth_crease,
            skin_binding: part.skin_binding.clone(),
            detail_tag: part.detail_tag,
            outline: part.outline,
            glow: part.glow.clone(),
            needs_general_unwrap: true,
            is_displaced: part.is_displaced,
            split_volume_ratio: Some(ratio),
            bake_source: None,
            soft_covers: part.soft_covers.clone(),
            cover_shell: None,
            baked_meta: None,
            decals: Vec::new(),
            stains: part.stains.clone(),
            auto_far_budget: None,
            game: crate::scene::PartGameMeta::fresh(),
        }));
    }

    if children.is_empty() {
        return Err(format!(
            "split: could not produce valid closed chunks for part {base_label:?}"
        ));
    }

    Group::new(group_name, children)
}

pub fn split_group(
    group: &Group,
    pieces: usize,
    seed: Option<i64>,
    gap: f64,
    name: Option<String>,
    build_seed: i64,
) -> Result<Group, String> {
    if pieces == 0 {
        return Err("pieces: must be an integer >= 1".to_string());
    }
    validate_non_negative_finite("gap", gap)?;
    if let Some(ref n) = name {
        validate_name("name", n)?;
    }
    let merged_name = name.clone().unwrap_or_else(|| group.name.clone());
    let merged = Part::merge(merged_name.clone(), group.children.clone())?;
    split_part(&merged, pieces, seed, gap, Some(merged_name), build_seed, None)
}

fn voronoi_split_triangles(
    tris: &[Triangle],
    tri_mats: &[Option<usize>],
    pieces: usize,
    gap: f64,
    seed: i64,
) -> Vec<(Vec<Triangle>, Vec<Option<usize>>)> {
    if tris.is_empty() || pieces == 1 {
        return vec![(tris.to_vec(), tri_mats.to_vec())];
    }

    let bounds = aabb_of_tris(tris);
    let mut rng = DetRng::new(seed);

    // 1. Sample interior points inside the closed mesh via deterministic ray-casting.
    let target_samples = (pieces * 16).max(64).min(2048);
    let mut samples: Vec<Vec3> = Vec::with_capacity(target_samples);
    let max_tries = target_samples * 10;
    for _ in 0..max_tries {
        if samples.len() >= target_samples {
            break;
        }
        let p = Vec3::new(
            rng.uniform(bounds.min.x, bounds.max.x),
            rng.uniform(bounds.min.y, bounds.max.y),
            rng.uniform(bounds.min.z, bounds.max.z),
        );
        if point_in_closed_mesh(p, tris) {
            samples.push(p);
        }
    }
    // Fallback for very thin shells: inset slightly from triangle centroids.
    if samples.len() < pieces {
        let diag = bounds.max.sub(bounds.min).length().max(1e-4);
        let eps = diag * 0.01;
        for tri in tris {
            let c = tri.v[0].add(tri.v[1]).add(tri.v[2]).scale(1.0 / 3.0);
            let p = c.sub(tri.normal.scale(eps));
            if point_in_closed_mesh(p, tris) {
                samples.push(p);
            }
            if samples.len() >= target_samples {
                break;
            }
        }
    }
    if samples.len() < pieces {
        // Last resort: jittered points inside AABB.
        while samples.len() < pieces {
            samples.push(Vec3::new(
                rng.uniform(bounds.min.x, bounds.max.x),
                rng.uniform(bounds.min.y, bounds.max.y),
                rng.uniform(bounds.min.z, bounds.max.z),
            ));
        }
    }

    // 2. Farthest-point seeding + 2 partial Lloyd iterations for organic, non-degenerate chunks.
    let mut sites: Vec<Vec3> = Vec::with_capacity(pieces);
    let first_idx = rng.next_usize(samples.len());
    sites.push(samples[first_idx]);
    while sites.len() < pieces {
        let mut best_i = 0;
        let mut best_d2 = -1.0_f64;
        for (i, &s) in samples.iter().enumerate() {
            let min_d2 = sites
                .iter()
                .map(|&site| s.sub(site).length_sq())
                .fold(f64::INFINITY, f64::min);
            // Small seeded modulation prevents overly regular grids while avoiding tiny slivers.
            let jitter = 0.85 + 0.30 * rng.next_f64();
            if min_d2 * jitter > best_d2 {
                best_d2 = min_d2 * jitter;
                best_i = i;
            }
        }
        sites.push(samples[best_i]);
    }

    for _ in 0..2 {
        let mut sums = vec![Vec3::ZERO; pieces];
        let mut counts = vec![0_usize; pieces];
        for &p in &samples {
            let mut best_k = 0;
            let mut best_d2 = f64::INFINITY;
            for (k, &s) in sites.iter().enumerate() {
                let d2 = p.sub(s).length_sq();
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_k = k;
                }
            }
            sums[best_k] = sums[best_k].add(p);
            counts[best_k] += 1;
        }
        for k in 0..pieces {
            if counts[k] > 0 {
                let mean = sums[k].scale(1.0 / counts[k] as f64);
                // Move 55% toward Voronoi centroid to keep chunks natural yet well-proportioned.
                sites[k] = sites[k].add(mean.sub(sites[k]).scale(0.55));
            }
        }
    }

    // 3. Clip original closed mesh against each Voronoi cell's bisecting half-spaces.
    let mut results = Vec::with_capacity(pieces);
    for i in 0..pieces {
        let si = sites[i];
        let mut neighbors: Vec<(usize, f64)> = (0..pieces)
            .filter(|&j| j != i)
            .map(|j| (j, sites[j].sub(si).length_sq()))
            .collect();
        neighbors.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));

        let mut chunk_tris = tris.to_vec();
        let mut chunk_mats = tri_mats.to_vec();

        for (j, d2) in neighbors {
            if chunk_tris.len() < 4 {
                break;
            }
            let dist = d2.sqrt();
            if dist <= 1e-9 {
                continue;
            }
            let n = sites[j].sub(si).scale(1.0 / dist);
            let mid = si.add(sites[j]).scale(0.5);
            let inset = (gap * 0.5).min(0.25 * dist);
            let plane_d = mid.dot(n) - inset;

            // Fast support reject if current chunk is already completely inside this half-space.
            let (_, hi) = support_range(&chunk_tris, n);
            if hi <= plane_d + 1e-9 {
                continue;
            }

            let (next_t, next_m) = clip_closed_mesh_by_plane(&chunk_tris, &chunk_mats, n, plane_d);
            chunk_tris = next_t;
            chunk_mats = next_m;
        }

        if chunk_tris.len() >= 4 {
            results.push((chunk_tris, chunk_mats));
        }
    }

    results
}
