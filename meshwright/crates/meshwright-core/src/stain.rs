//! Ground-contact staining (`part.stain(color, from_ground=0.15, amount=0.6)`).
//!
//! Applies noise-broken soil, damp, or mud staining rising organically from `y = 0` in every
//! style:
//! - `realistic`: per-texel multi-tone soil/damp albedo, matte roughness, and granular micro-normal
//!   in `bake.rs`, boosted in cavities/hollows near the ground.
//! - `painted`: per-texel painterly earthy stain rising from `y = 0` in `painted.rs`.
//! - `flat` & `toon`: bounded watertight local subdivision across the stain height zone plus
//!   per-vertex `COLOR_0` tinting (crisp cel-friendly bands in `toon`).

use std::collections::HashMap;

use crate::material::{world_fbm_3d, PbrSample};
use crate::math::{linear_to_srgb, srgb_to_linear, Color, Vec3};
use crate::scene::{
    derive_seed, intern_color_vec, validate_finite, validate_positive_finite, Group, Part,
    PartMesh, SceneMesh, SceneNode, Triangle,
};

/// One ground-contact stain specification attached to a `Part` or `PartMesh`.
#[derive(Debug, Clone, PartialEq)]
pub struct StainOp {
    pub color: Color,
    pub from_ground: f64,
    pub amount: f64,
    pub eff_seed: i64,
}

#[inline]
fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    if (e1 - e0).abs() <= 1e-12 {
        return if x >= e1 { 1.0 } else { 0.0 };
    }
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[inline]
fn scale_rgb(c: [f32; 3], f: f32) -> [f32; 3] {
    [
        (c[0] * f).clamp(0.0, 1.0),
        (c[1] * f).clamp(0.0, 1.0),
        (c[2] * f).clamp(0.0, 1.0),
    ]
}

pub fn validate_stain_params(from_ground: f64, amount: f64) -> Result<(), String> {
    validate_positive_finite("from_ground", from_ground)?;
    validate_finite("amount", amount)?;
    if !(0.0..=1.0).contains(&amount) {
        return Err(format!(
            "amount: invalid value {amount}; must be between 0.0 and 1.0"
        ));
    }
    Ok(())
}

/// Attach `part.stain(color, from_ground=..., amount=..., seed=...)` to a `Part`.
pub fn part_stain(
    part: &Part,
    color: Color,
    from_ground: f64,
    amount: f64,
    seed: Option<i64>,
    build_seed: i64,
) -> Result<Part, String> {
    validate_stain_params(from_ground, amount)?;
    let label = part.name.as_deref().unwrap_or_else(|| part.kind.prefix());
    let eff_seed = seed.unwrap_or_else(|| derive_seed(build_seed, label, 0x57A1_4ED0_u64));
    let mut next = part.clone();
    next.stains.push(StainOp {
        color,
        from_ground,
        amount,
        eff_seed,
    });
    Ok(next)
}

/// Attach `group.stain(color, from_ground=..., amount=..., seed=...)` recursively to a `Group`.
pub fn group_stain(
    group: &Group,
    color: Color,
    from_ground: f64,
    amount: f64,
    seed: Option<i64>,
    build_seed: i64,
) -> Result<Group, String> {
    validate_stain_params(from_ground, amount)?;
    let eff_seed = seed.unwrap_or_else(|| derive_seed(build_seed, &group.name, 0x57A1_4ED0_u64));
    let op = StainOp {
        color,
        from_ground,
        amount,
        eff_seed,
    };
    Ok(apply_group_stain(group, &op))
}

fn apply_group_stain(group: &Group, op: &StainOp) -> Group {
    let children = group
        .children
        .iter()
        .map(|node| match node {
            SceneNode::Part(p) => {
                let mut next = p.clone();
                next.stains.push(op.clone());
                SceneNode::Part(next)
            }
            SceneNode::Group(g) => SceneNode::Group(apply_group_stain(g, op)),
            SceneNode::Socket(s) => SceneNode::Socket(s.clone()),
            SceneNode::Skeleton(sk) => SceneNode::Skeleton(sk.clone()),
            SceneNode::Collider(c) => SceneNode::Collider(c.clone()),
        })
        .collect();
    Group {
        name: group.name.clone(),
        children,
        joint: group.joint.clone(),
        ridge_line: group.ridge_line,
    }
}

/// Shared height/undulation evaluation for ground-contact stain:
/// returns `(base_w [0..1], damp [0..1], n_fine [0..1])`.
fn eval_stain_height_wave(
    op: &StainOp,
    pos: Vec3,
    normal: Vec3,
    cavity: f32,
    tile_x: Option<f64>,
) -> (f64, f64, f64) {
    if op.amount <= 1e-6 {
        return (0.0, 0.0, 0.5);
    }
    let fg = op.from_ground.max(0.01);
    if pos.y > fg * 1.85 {
        return (0.0, 0.0, 0.5);
    }

    let s = op.eff_seed as u64;
    let wp = [pos.x, pos.y, pos.z];
    let wave_freq = (1.0 / (fg * 1.45)).clamp(1.2, 16.0);
    let edge_freq = (1.0 / (fg * 0.48)).clamp(3.0, 38.0);

    // Strictly isotropic 3D noise (never elongated along Y -> zero vertical streaks,
    // and no isolated detached splash dots floating above the stain band).
    let n_wave = ((world_fbm_3d(wp, wave_freq, 3, tile_x, s ^ 0xA101) - 0.5) * 2.4 + 0.5).clamp(0.0, 1.0);
    let n_edge = ((world_fbm_3d(wp, edge_freq, 2, tile_x, s ^ 0xA102) - 0.5) * 2.2 + 0.5).clamp(0.0, 1.0);
    let n_fine = ((world_fbm_3d(wp, 34.0, 2, tile_x, s ^ 0xA103) - 0.5) * 2.0 + 0.5).clamp(0.0, 1.0);

    // Organic undulating damp height centred around `from_ground`, wicking slightly higher in hollows.
    let crev_boost = (cavity.clamp(0.0, 1.0) as f64) * 0.36;
    let ledge_boost = normal.y.clamp(0.0, 1.0) * 0.10;
    let eff_h = fg * (0.64 + 0.68 * n_wave + 0.24 * (n_edge - 0.5) + crev_boost + ledge_boost);

    let (base_w, damp) = if pos.y <= 0.0 {
        (0.96_f64, 0.90_f64)
    } else {
        let t = pos.y / eff_h.max(0.01);
        // Solid damp earth at the ground contact fading organically through `eff_h`.
        let main = 1.0 - smoothstep(0.16, 1.06, t);
        let d = (1.0 - smoothstep(0.0, eff_h * 0.72, pos.y)) * (0.70 + 0.30 * n_wave);
        (main.clamp(0.0, 1.0), d.clamp(0.0, 1.0))
    };
    (base_w, damp, n_fine)
}

/// Evaluate isotropic noise-broken ground stain weight `(alpha, damp, grit)` at world point `pos`.
/// Produces a darker, damp ground-contact zone fading smoothly upward with an irregular soft top
/// boundary (zero vertical streaks and zero isolated polka-dot blotches).
pub fn eval_stain_field(
    op: &StainOp,
    pos: Vec3,
    normal: Vec3,
    cavity: f32,
    tile_x: Option<f64>,
) -> (f32, f32, f32) {
    let (base_w, damp, n_fine) = eval_stain_height_wave(op, pos, normal, cavity, tile_x);
    if base_w <= 1e-6 {
        return (0.0, 0.0, 0.5);
    }
    let edge_grain = 0.88 + 0.24 * n_fine;
    let alpha = (base_w * edge_grain * op.amount).clamp(0.0, 0.94) as f32;
    (alpha, damp as f32, n_fine as f32)
}

/// Evaluate how strongly `stains` occupy `(pos, normal)` as a cover-exclusion mask in `[0, 1]`.
/// Returns `1.0` inside the stain zone (and underground `y <= 0`) and `0.0` cleanly above it,
/// so `part.stain(...)` keeps `cover(...)` out of its zone unless `over_stain=True` is set.
pub fn eval_stains_exclusion(
    stains: &[StainOp],
    pos: Vec3,
    normal: Vec3,
    cavity: f32,
    tile_x: Option<f64>,
) -> f32 {
    if stains.is_empty() {
        return 0.0;
    }
    let mut excl = 0.0_f64;
    for op in stains {
        if op.amount <= 1e-6 {
            continue;
        }
        if pos.y <= 0.0 {
            return 1.0;
        }
        let (base_w, _, _) = eval_stain_height_wave(op, pos, normal, cavity, tile_x);
        if base_w > 1e-4 {
            // Reach full exclusion well before the visible stain band starts so zero cover texels
            // sit inside the stained zone.
            let z = smoothstep(0.01, 0.14, base_w);
            excl = 1.0 - (1.0 - excl) * (1.0 - z);
        }
    }
    excl.clamp(0.0, 1.0) as f32
}

#[inline]
fn mute_stain_color(base_col: [f32; 3], damp: f32, grit: f32) -> [f32; 3] {
    // Keep earthy hue from `op.color`, never more saturated than `op.color`, darkened into a
    // realistic damp brown earth tone (never boosted into bright orange or crushed to grey/black).
    let luma = 0.2126 * base_col[0] + 0.7152 * base_col[1] + 0.0722 * base_col[2];
    let desat = (0.05 + 0.06 * damp).clamp(0.04, 0.14);
    let muted = [
        base_col[0] + (luma - base_col[0]) * desat,
        base_col[1] + (luma - base_col[1]) * desat,
        base_col[2] + (luma - base_col[2]) * desat,
    ];
    let shade = (0.58 + 0.24 * (1.0 - damp) + 0.10 * (grit - 0.5)).clamp(0.45, 0.86);
    scale_rgb(muted, shade)
}

/// Apply all `StainOp`s to a PBR texel (`bake.rs`).
#[allow(clippy::too_many_arguments)]
pub fn apply_stains_to_pbr_sample(
    stains: &[StainOp],
    pos: Vec3,
    normal: Vec3,
    t_mat: Vec3,
    b_mat: Vec3,
    cavity: f32,
    tile_x: Option<f64>,
    sample: &mut PbrSample,
) {
    for op in stains {
        let (alpha, damp, grit) = eval_stain_field(op, pos, normal, cavity, tile_x);
        if alpha <= 1e-4 {
            continue;
        }
        let base_col = op.color.to_linear_rgb();
        let stain_col = mute_stain_color(base_col, damp, grit);

        // Damp moisture subtly darkens the underlying stone slightly even at the soft top edge
        let stone_wick = scale_rgb(sample.base_color, 1.0 - 0.24 * damp * alpha);
        sample.base_color = lerp_rgb(stone_wick, stain_col, (alpha * 0.90).clamp(0.0, 0.94));
        // Damp earth at the ground contact has distinct damp-soil roughness (~0.44..0.56),
        // drying toward earthy clay (~0.64..0.70) at the upper edge — clearly distinct from
        // bare granite (~0.74) and chalky lichen (~0.94).
        let target_rough = (0.64 - 0.24 * damp + 0.05 * (1.0 - grit)).clamp(0.38, 0.72);
        let r_blend = alpha.powf(0.65).clamp(0.0, 1.0);
        sample.roughness =
            (sample.roughness + (target_rough - sample.roughness) * r_blend).clamp(0.04, 1.0);
        sample.metalness = (sample.metalness * (1.0 - alpha * 0.92)).clamp(0.0, 1.0);

        // Subtle granular soil micro-normal relief via 3-tap finite difference in world space
        if alpha > 0.06 {
            let eps = 0.004_f64;
            let s = op.eff_seed as u64 ^ 0xA109;
            let h0 = world_fbm_3d([pos.x, pos.y, pos.z], 36.0, 2, tile_x, s);
            let pu = pos.add(t_mat.scale(eps));
            let pv = pos.add(b_mat.scale(eps));
            let hu = world_fbm_3d([pu.x, pu.y, pu.z], 36.0, 2, tile_x, s);
            let hv = world_fbm_3d([pv.x, pv.y, pv.z], 36.0, 2, tile_x, s);
            let k = 0.24 * (alpha as f64) / eps * 0.004;
            let dx = (-(hu - h0) * k) as f32;
            let dy = (-(hv - h0) * k) as f32;
            let nx = sample.micro_normal[0] * (1.0 - 0.35 * alpha) + dx;
            let ny = sample.micro_normal[1] * (1.0 - 0.35 * alpha) + dy;
            let nz = sample.micro_normal[2].max(0.15);
            let nl = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
            sample.micro_normal = [nx / nl, ny / nl, nz / nl];
        }
    }
}

/// Apply all `StainOp`s to a hand-painted texel (`painted.rs`, sRGB `[0, 1]`).
pub fn apply_stains_to_painted_srgb(
    stains: &[StainOp],
    pos: Vec3,
    normal: Vec3,
    cavity: f32,
    tile_x: Option<f64>,
    srgb: &mut [f32; 3],
) {
    for op in stains {
        let (alpha, damp, grit) = eval_stain_field(op, pos, normal, cavity, tile_x);
        if alpha <= 1e-4 {
            continue;
        }
        let base_col = op.color.to_linear_rgb();
        let stain_lin = mute_stain_color(base_col, damp, grit);
        let stain_srgb = [
            linear_to_srgb(stain_lin[0]),
            linear_to_srgb(stain_lin[1]),
            linear_to_srgb(stain_lin[2]),
        ];
        // Slight painterly crunch on the blend edge
        let a = (alpha * 0.92).clamp(0.0, 0.92);
        *srgb = lerp_rgb(*srgb, stain_srgb, a);
    }
}

/// Apply all `StainOp`s to a linear RGB colour during software rendering (e.g. 60 m `far` tiles).
pub fn apply_stains_to_linear_rgb(
    stains: &[StainOp],
    pos: Vec3,
    normal: Vec3,
    tile_x: Option<f64>,
    lin: &mut [f32; 3],
) {
    for op in stains {
        let (alpha, damp, grit) = eval_stain_field(op, pos, normal, 0.0, tile_x);
        if alpha <= 1e-4 {
            continue;
        }
        let base_col = op.color.to_linear_rgb();
        let stain_col = mute_stain_color(base_col, damp, grit);
        let stone_wick = scale_rgb(*lin, 1.0 - 0.24 * damp * alpha);
        *lin = lerp_rgb(stone_wick, stain_col, (alpha * 0.90).clamp(0.0, 0.94));
    }
}

// ---------------------------------------------------------------------------
// Flat & Toon style support: watertight local border subdivision + COLOR_0
// ---------------------------------------------------------------------------

#[inline]
fn qpos(v: Vec3) -> (i64, i64, i64) {
    (
        (v.x * 1e5).round() as i64,
        (v.y * 1e5).round() as i64,
        (v.z * 1e5).round() as i64,
    )
}

#[inline]
fn edge_key(a: (i64, i64, i64), b: (i64, i64, i64)) -> ((i64, i64, i64), (i64, i64, i64)) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

fn eval_mesh_vertex_stain(
    stains: &[StainOp],
    pos: Vec3,
    normal: Vec3,
    tile_x: Option<f64>,
    is_toon: bool,
    base_lin: [f32; 3],
) -> [f32; 3] {
    let mut col = base_lin;
    for op in stains {
        let (mut alpha, damp, grit) = eval_stain_field(op, pos, normal, 0.0, tile_x);
        if is_toon {
            // Crisp cel-friendly stepped ground stain band
            alpha = if alpha >= 0.42 {
                (op.amount as f32 * 0.92).clamp(0.0, 0.95)
            } else if alpha >= 0.22 {
                (op.amount as f32 * 0.45).clamp(0.0, 0.55)
            } else {
                0.0
            };
        }
        if alpha <= 1e-4 {
            continue;
        }
        let base_c = op.color.to_linear_rgb();
        let shade = if is_toon {
            1.0 - 0.16 * damp
        } else {
            (1.0 - 0.28 * damp) * (0.86 + 0.28 * grit)
        };
        col = lerp_rgb(col, scale_rgb(base_c, shade), alpha);
    }
    col
}

/// Apply `part.stain(...)` onto a `SceneMesh` in `flat` or `toon` style via bounded watertight
/// local edge subdivision across the stain height zone and per-vertex `COLOR_0`.
pub fn apply_flat_or_toon_stains_to_scene(scene: &mut SceneMesh, is_toon: bool) {
    let tile_x = scene.tile;
    for pm in &mut scene.meshes {
        if pm.stains.is_empty() || pm.triangles.is_empty() {
            continue;
        }
        for op in &pm.stains {
            intern_color_vec(&mut pm.palette_colors, &op.color);
        }
        apply_stain_to_part_mesh(pm, tile_x, is_toon);
    }
}

fn apply_stain_to_part_mesh(pm: &mut PartMesh, tile_x: Option<f64>, is_toon: bool) {
    let max_fg = pm
        .stains
        .iter()
        .map(|s| s.from_ground)
        .fold(0.0_f64, f64::max);
    if max_fg <= 1e-6 {
        return;
    }
    let y_hi = max_fg * 1.65;
    let target_edge = (max_fg * 0.35).clamp(0.025, 0.10);
    let max_extra = (pm.triangles.len() * 2).min(2400);
    let orig_len = pm.triangles.len();

    let has_tri_mat = pm.tri_material.len() == pm.triangles.len();
    let has_cover = pm.tri_cover_blend.len() == pm.triangles.len();

    // Up to 3 watertight midpoint passes only on edges intersecting the ground stain zone.
    // Skinned triangles stay whole, one for one with `skin_data` (slice 24: a stained fox crashed).
    let passes = if pm.skin_data.is_some() { 0 } else { 3 };
    for _pass in 0..passes {
        if pm.triangles.len() >= orig_len + max_extra {
            break;
        }
        let mut split_mids: HashMap<((i64, i64, i64), (i64, i64, i64)), Vec3> = HashMap::new();
        for tri in &pm.triangles {
            let tri_min_y = tri.v[0].y.min(tri.v[1].y).min(tri.v[2].y);
            let tri_max_y = tri.v[0].y.max(tri.v[1].y).max(tri.v[2].y);
            if tri_min_y > y_hi || tri_max_y < -0.05 {
                continue;
            }
            for e in 0..3 {
                let a = tri.v[e];
                let b = tri.v[(e + 1) % 3];
                if a.y.min(b.y) <= y_hi
                    && a.y.max(b.y) >= -0.03
                    && b.sub(a).length() > target_edge
                {
                    let qa = qpos(a);
                    let qb = qpos(b);
                    if qa != qb {
                        split_mids
                            .entry(edge_key(qa, qb))
                            .or_insert_with(|| a.add(b).scale(0.5));
                    }
                }
            }
        }
        if split_mids.is_empty() {
            break;
        }

        let mut next_tris = Vec::with_capacity(pm.triangles.len() + split_mids.len());
        let mut next_mats = if has_tri_mat {
            Vec::with_capacity(pm.triangles.len() + split_mids.len())
        } else {
            Vec::new()
        };
        let mut next_cov = if has_cover {
            Vec::with_capacity(pm.triangles.len() + split_mids.len())
        } else {
            Vec::new()
        };

        let mid_uv = |a: [f64; 2], b: [f64; 2]| [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])];
        let mid_n = |a: Vec3, b: Vec3| {
            let s = a.add(b);
            if s.length_sq() > 1e-12 {
                s.normalize()
            } else {
                a
            }
        };
        let mid_vc = |vc: Option<[[f32; 3]; 3]>, i: usize, j: usize| -> Option<[f32; 3]> {
            let c = vc?;
            Some([
                0.5 * (c[i][0] + c[j][0]),
                0.5 * (c[i][1] + c[j][1]),
                0.5 * (c[i][2] + c[j][2]),
            ])
        };

        for (ti, tri) in pm.triangles.iter().enumerate() {
            let tmat = if has_tri_mat { pm.tri_material[ti] } else { None };
            let tcov = if has_cover {
                Some(pm.tri_cover_blend[ti])
            } else {
                None
            };
            let qs = [qpos(tri.v[0]), qpos(tri.v[1]), qpos(tri.v[2])];
            let m01 = split_mids.get(&edge_key(qs[0], qs[1])).copied();
            let m12 = split_mids.get(&edge_key(qs[1], qs[2])).copied();
            let m20 = split_mids.get(&edge_key(qs[2], qs[0])).copied();
            let count = (m01.is_some() as u8) + (m12.is_some() as u8) + (m20.is_some() as u8);

            let push_sub = |v: [Vec3; 3],
                            vn: [Vec3; 3],
                            uv: [[f64; 2]; 3],
                            vc: Option<[[f32; 3]; 3]>,
                            nt: &mut Vec<Triangle>,
                            nm: &mut Vec<Option<usize>>,
                            nc: &mut Vec<([f32; 3], [[f32; 3]; 3])>| {
                nt.push(Triangle {
                    v,
                    normal: tri.normal,
                    v_normals: vn,
                    color_idx: tri.color_idx,
                    vertex_colors: vc,
                    uv,
                    texture_idx: tri.texture_idx,
                    chip_role: tri.chip_role,
                });
                if has_tri_mat {
                    nm.push(tmat);
                }
                if let Some(cv) = tcov {
                    nc.push(cv);
                }
            };

            let vc_orig = |k: usize| tri.vertex_colors.map(|c| c[k]);
            let vc_tri = |a: Option<[f32; 3]>, b: Option<[f32; 3]>, c: Option<[f32; 3]>| {
                Some([a?, b?, c?])
            };

            match count {
                0 => {
                    next_tris.push(*tri);
                    if has_tri_mat {
                        next_mats.push(tmat);
                    }
                    if let Some(cv) = tcov {
                        next_cov.push(cv);
                    }
                }
                3 => {
                    let p01 = m01.unwrap();
                    let p12 = m12.unwrap();
                    let p20 = m20.unwrap();
                    let n01 = mid_n(tri.v_normals[0], tri.v_normals[1]);
                    let n12 = mid_n(tri.v_normals[1], tri.v_normals[2]);
                    let n20 = mid_n(tri.v_normals[2], tri.v_normals[0]);
                    let uv01 = mid_uv(tri.uv[0], tri.uv[1]);
                    let uv12 = mid_uv(tri.uv[1], tri.uv[2]);
                    let uv20 = mid_uv(tri.uv[2], tri.uv[0]);
                    let c01 = mid_vc(tri.vertex_colors, 0, 1);
                    let c12 = mid_vc(tri.vertex_colors, 1, 2);
                    let c20 = mid_vc(tri.vertex_colors, 2, 0);
                    push_sub(
                        [tri.v[0], p01, p20],
                        [tri.v_normals[0], n01, n20],
                        [tri.uv[0], uv01, uv20],
                        vc_tri(vc_orig(0), c01, c20),
                        &mut next_tris,
                        &mut next_mats,
                        &mut next_cov,
                    );
                    push_sub(
                        [p01, tri.v[1], p12],
                        [n01, tri.v_normals[1], n12],
                        [uv01, tri.uv[1], uv12],
                        vc_tri(c01, vc_orig(1), c12),
                        &mut next_tris,
                        &mut next_mats,
                        &mut next_cov,
                    );
                    push_sub(
                        [p20, p12, tri.v[2]],
                        [n20, n12, tri.v_normals[2]],
                        [uv20, uv12, tri.uv[2]],
                        vc_tri(c20, c12, vc_orig(2)),
                        &mut next_tris,
                        &mut next_mats,
                        &mut next_cov,
                    );
                    push_sub(
                        [p01, p12, p20],
                        [n01, n12, n20],
                        [uv01, uv12, uv20],
                        vc_tri(c01, c12, c20),
                        &mut next_tris,
                        &mut next_mats,
                        &mut next_cov,
                    );
                }
                2 => {
                    let r0 = if m12.is_none() {
                        0
                    } else if m20.is_none() {
                        1
                    } else {
                        2
                    };
                    let r1 = (r0 + 1) % 3;
                    let r2 = (r0 + 2) % 3;
                    let p01 = split_mids[&edge_key(qs[r0], qs[r1])];
                    let p20 = split_mids[&edge_key(qs[r2], qs[r0])];
                    let n01 = mid_n(tri.v_normals[r0], tri.v_normals[r1]);
                    let n20 = mid_n(tri.v_normals[r2], tri.v_normals[r0]);
                    let uv01 = mid_uv(tri.uv[r0], tri.uv[r1]);
                    let uv20 = mid_uv(tri.uv[r2], tri.uv[r0]);
                    let c01 = mid_vc(tri.vertex_colors, r0, r1);
                    let c20 = mid_vc(tri.vertex_colors, r2, r0);
                    push_sub(
                        [tri.v[r0], p01, p20],
                        [tri.v_normals[r0], n01, n20],
                        [tri.uv[r0], uv01, uv20],
                        vc_tri(vc_orig(r0), c01, c20),
                        &mut next_tris,
                        &mut next_mats,
                        &mut next_cov,
                    );
                    push_sub(
                        [p01, tri.v[r1], tri.v[r2]],
                        [n01, tri.v_normals[r1], tri.v_normals[r2]],
                        [uv01, tri.uv[r1], tri.uv[r2]],
                        vc_tri(c01, vc_orig(r1), vc_orig(r2)),
                        &mut next_tris,
                        &mut next_mats,
                        &mut next_cov,
                    );
                    push_sub(
                        [p01, tri.v[r2], p20],
                        [n01, tri.v_normals[r2], n20],
                        [uv01, tri.uv[r2], uv20],
                        vc_tri(c01, vc_orig(r2), c20),
                        &mut next_tris,
                        &mut next_mats,
                        &mut next_cov,
                    );
                }
                1 => {
                    let r0 = if m01.is_some() {
                        0
                    } else if m12.is_some() {
                        1
                    } else {
                        2
                    };
                    let r1 = (r0 + 1) % 3;
                    let r2 = (r0 + 2) % 3;
                    let p01 = split_mids[&edge_key(qs[r0], qs[r1])];
                    let n01 = mid_n(tri.v_normals[r0], tri.v_normals[r1]);
                    let uv01 = mid_uv(tri.uv[r0], tri.uv[r1]);
                    let c01 = mid_vc(tri.vertex_colors, r0, r1);
                    push_sub(
                        [tri.v[r0], p01, tri.v[r2]],
                        [tri.v_normals[r0], n01, tri.v_normals[r2]],
                        [tri.uv[r0], uv01, tri.uv[r2]],
                        vc_tri(vc_orig(r0), c01, vc_orig(r2)),
                        &mut next_tris,
                        &mut next_mats,
                        &mut next_cov,
                    );
                    push_sub(
                        [p01, tri.v[r1], tri.v[r2]],
                        [n01, tri.v_normals[r1], tri.v_normals[r2]],
                        [uv01, tri.uv[r1], tri.uv[r2]],
                        vc_tri(c01, vc_orig(r1), vc_orig(r2)),
                        &mut next_tris,
                        &mut next_mats,
                        &mut next_cov,
                    );
                }
                _ => unreachable!(),
            }
        }
        pm.triangles = next_tris;
        if has_tri_mat {
            pm.tri_material = next_mats;
        }
        if has_cover {
            pm.tri_cover_blend = next_cov;
        }
    }

    // Bake vertex colours across triangles touched by the stain.
    let mut any_stained = false;
    for tri in &mut pm.triangles {
        let base_c = tri
            .vertex_colors
            .unwrap_or_else(|| [pm.colors[tri.color_idx].to_linear_rgb(); 3]);
        let mut out_c = base_c;
        let mut tri_changed = false;
        for k in 0..3 {
            let n = if pm.is_smooth {
                tri.v_normals[k]
            } else {
                tri.normal
            };
            let next_c =
                eval_mesh_vertex_stain(&pm.stains, tri.v[k], n, tile_x, is_toon, base_c[k]);
            if (next_c[0] - base_c[k][0]).abs() > 1e-4
                || (next_c[1] - base_c[k][1]).abs() > 1e-4
                || (next_c[2] - base_c[k][2]).abs() > 1e-4
            {
                tri_changed = true;
            }
            out_c[k] = next_c;
        }
        if tri_changed {
            tri.vertex_colors = Some(out_c);
            any_stained = true;
        }
    }
    if any_stained {
        // Ensure every remaining triangle also carries explicit vertex_colors so GLB COLOR_0 is consistent.
        for tri in &mut pm.triangles {
            if tri.vertex_colors.is_none() {
                tri.vertex_colors = Some([pm.colors[tri.color_idx].to_linear_rgb(); 3]);
            }
        }
    }
}

#[allow(dead_code)]
fn _srgb_roundtrip(v: f32) -> f32 {
    srgb_to_linear(linear_to_srgb(v))
}
