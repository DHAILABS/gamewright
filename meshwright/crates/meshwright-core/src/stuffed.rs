use std::collections::HashSet;
use std::f64::consts::PI;

use crate::math::{Aabb, DetRng, Vec3};
use crate::scene::{ChipRole, Triangle};
use crate::settle::{ColliderBvh, ColliderTri, SoftKind, SoftMeshMeta};

#[path = "stuffed_hold.rs"]
mod stuffed_hold;

/// Where a stuffed shape is gathered and tied into a neck.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StuffedTie {
    Top,
    Bottom,
    Left,
    Right,
    Front,
    Back,
}

impl StuffedTie {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "top" | "up" => Ok(Self::Top),
            "bottom" | "down" => Ok(Self::Bottom),
            "left" => Ok(Self::Left),
            "right" => Ok(Self::Right),
            "front" => Ok(Self::Front),
            "back" => Ok(Self::Back),
            _ => Err(format!(
                "tie: invalid value {raw:?}; expected 'top', 'bottom', 'left', 'right', 'front', 'back', or None"
            )),
        }
    }
}

/// Seam style along a stuffed shape's cloth skin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StuffedSeam {
    Side,
    Perimeter,
    None,
}

impl StuffedSeam {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "side" | "sides" => Ok(Self::Side),
            "perimeter" | "edge" | "rim" => Ok(Self::Perimeter),
            "none" => Ok(Self::None),
            _ => Err(format!(
                "seam: invalid value {raw:?}; expected 'side', 'perimeter', or 'none'"
            )),
        }
    }
}

/// Base input shape for `mw.stuffed(...)`.
#[derive(Debug, Clone)]
pub enum StuffedInput {
    /// Derived from a 3D `Part` (e.g. `mw.box(0.45, 0.7, 0.35)`).
    Box3D {
        bounds: Aabb,
    },
    /// Derived from a 2D outline (e.g. `mw.rect(0.5, 0.35)` or `mw.circle(0.25)`).
    Outline2D {
        points: Vec<(f64, f64)>,
        thickness: f64,
    },
}

/// Parameters for generating & settling a stuffed cloth shape.
#[derive(Debug, Clone)]
pub struct StuffedParams {
    pub input: StuffedInput,
    pub fill: f64,
    pub tie: Option<StuffedTie>,
    pub open: bool,
    pub seam: StuffedSeam,
    pub slump: f64,
    pub settle_on_ground: bool,
    pub colliders: Vec<ColliderTri>,
    pub collider_names: Vec<String>,
    pub steps: Option<usize>,
    pub seed: i64,
}

/// Compute signed volume of a closed triangle mesh (`> 0` for outward-facing CCW triangles).
pub fn mesh_signed_volume(pos: &[Vec3], tris: &[[usize; 3]]) -> f64 {
    let mut sum = 0.0_f64;
    for &[a, b, c] in tris {
        sum += pos[a].dot(pos[b].cross(pos[c]));
    }
    sum / 6.0
}

/// Build and settle a closed, watertight stuffed cloth mesh with volume-preserving inflation,
/// gravity slumping, optional tie gathering or open mouth, and contact flattening.
pub fn build_stuffed_mesh(
    params: &StuffedParams,
    color_idx: usize,
) -> Result<(Vec<Triangle>, SoftMeshMeta), String> {
    if !params.fill.is_finite() || params.fill < 0.1 || params.fill > 2.0 {
        return Err(format!(
            "fill: invalid value {}; must be in [0.1, 2.0]",
            params.fill
        ));
    }
    if !params.slump.is_finite() || !(0.0..=1.0).contains(&params.slump) {
        return Err(format!(
            "slump: invalid value {}; must be in [0.0, 1.0]",
            params.slump
        ));
    }
    if params.open && params.tie.is_some() {
        return Err("stuffed: cannot combine tie=... with open=True".to_string());
    }

    let (mut pos, uv_m, tri_idx, neck_ring_verts, seam_verts, is_2d_pillow, target_vol_base) =
        match &params.input {
            StuffedInput::Outline2D { points, thickness } => {
                if !thickness.is_finite() || *thickness <= 0.005 {
                    return Err(format!(
                        "thickness: invalid value {thickness}; must be > 0.005 m"
                    ));
                }
                build_pillow_topology(points, *thickness, params.fill, params.seed)?
            }
            StuffedInput::Box3D { bounds } => {
                build_volume_topology(*bounds, params.fill, params.tie, params.open, params.seam, params.seed)?
            }
        };

    let n_verts = pos.len();
    let v_init = mesh_signed_volume(&pos, &tri_idx).abs().max(1e-7);

    // Target volume strictly rises with `fill` relative to canonical neutral base volume!
    // For fill=0.5 -> ~0.78x, fill=0.8 -> ~1.00x, fill=1.0 -> ~1.16x, fill=1.2 -> ~1.32x.
    let fill_vol_factor = 0.42 + 0.76 * params.fill;
    let v_target = target_vol_base * fill_vol_factor;

    // Pre-seat above ground / colliders cleanly if requested
    let bvh = ColliderBvh::build(params.colliders.clone());
    let has_support = params.settle_on_ground || !bvh.is_empty();

    if params.settle_on_ground && bvh.is_empty() {
        // Seat bottom onto y = 0 if currently below y = 0 or centred at origin (like 2D pillow)
        let min_y = pos.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
        if min_y < 0.0 || is_2d_pillow {
            let dy = -min_y;
            for p in &mut pos {
                p.y += dy;
            }
        }
    } else if !bvh.is_empty() {
        // When an Outline2D pillow is settled directly onto a support Part/Group (like a hammock or bench)
        // without `"ground"`, start it centred just above the support's surface at its horizontal center.
        if is_2d_pillow && !params.settle_on_ground {
            let mut b_aabb = bvh.tris[0].aabb;
            for t in &bvh.tris[1..] {
                b_aabb = b_aabb.union(t.aabb);
            }
            let bc = b_aabb.center();
            let p_min_y = pos.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
            // Sample support height directly at (bc.x, bc.z) by casting a ray down from above
            let probe_top = Vec3::new(bc.x, b_aabb.max.y + 0.25, bc.z);
            let probe_bot = Vec3::new(bc.x, b_aabb.min.y - 0.25, bc.z);
            let target_y = if let Some((_, hit_pt, _, _)) = bvh.segment_first_hit(probe_top, probe_bot) {
                hit_pt.y + 0.015
            } else {
                b_aabb.max.y + 0.015
            };
            let shift = Vec3::new(bc.x, target_y - p_min_y, bc.z);
            for p in &mut pos {
                *p = p.add(shift);
            }
        } else if params.settle_on_ground {
            let min_y = pos.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
            if min_y < 0.0 {
                for p in &mut pos {
                    p.y -= min_y;
                }
            }
        }
    }

    // Build edge stretch constraints from triangle topology (deterministic sorted unique edges)
    let mut edge_set: HashSet<(usize, usize)> = HashSet::with_capacity(tri_idx.len() * 2);
    let mut edges: Vec<(usize, usize, f64, f64)> = Vec::with_capacity(tri_idx.len() * 2);
    let neck_set: HashSet<usize> = neck_ring_verts.iter().copied().collect();
    let seam_set: HashSet<usize> = seam_verts.iter().copied().collect();

    for &[a, b, c] in &tri_idx {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let (e0, e1) = if u < v { (u, v) } else { (v, u) };
            if edge_set.insert((e0, e1)) {
                let d = pos[e1].sub(pos[e0]).length();
                if d > 1e-9 {
                    // Allow slight controlled expansion when overfilled (`fill > 0.85`)
                    let rest_scale = if neck_set.contains(&e0) && neck_set.contains(&e1) {
                        0.96
                    } else if seam_set.contains(&e0) && seam_set.contains(&e1) {
                        0.985
                    } else {
                        (0.92 + 0.14 * params.fill).clamp(0.88, 1.18)
                    };
                    let k = if neck_set.contains(&e0) && neck_set.contains(&e1) {
                        0.95
                    } else {
                        0.72
                    };
                    edges.push((e0, e1, d * rest_scale, k));
                }
            }
        }
    }
    edges.sort_unstable_by_key(|&(a, b, _, _)| (a, b));
    let n_surface_edges = edges.len();

    // For 2D pillows, add internal quilting vertical struts (top <-> bottom) and cross-seam chords
    // so pillows stay plump and cushion-shaped inside curved cradles instead of creasing like a taco.
    if is_2d_pillow && !seam_verts.is_empty() {
        let p = seam_verts.len();
        let interior_each = (n_verts.saturating_sub(p)) / 2;
        if p + 2 * interior_each == n_verts && interior_each > 0 {
            for k in 0..interior_each {
                let top_i = p + k;
                let bot_i = p + interior_each + k;
                let d = pos[top_i].sub(pos[bot_i]).length();
                if d > 1e-6 {
                    edges.push((top_i, bot_i, d, 0.62));
                }
            }
            // Opposite perimeter seam chords resist folding a pillow in half across a hammock trough
            let half_p = p / 2;
            for k in 0..half_p {
                let a = seam_verts[k];
                let b = seam_verts[k + half_p];
                let d = pos[b].sub(pos[a]).length();
                if d > 1e-6 {
                    edges.push((a, b, d, 0.42));
                }
            }
        }
    }

    let braces = if !is_2d_pillow && params.tie.is_some() {
        stuffed_hold::tied_braces(&pos, params.slump)
    } else {
        Vec::new()
    };

    // Deterministic PBD inflation + gravity + contact-flattening relaxation
    // Slice 34: a given `steps` follows the auto schedule (crate::soft_schedule).
    let auto_len = crate::soft_schedule::auto_len(SoftKind::Stuffed);
    let max_steps = crate::soft_schedule::max_steps(params.steps, auto_len);
    let dt = 1.0 / 60.0_f64;
    let dt2 = dt * dt;
    let g_eff = if has_support {
        -9.81 * (0.28 + 1.05 * params.slump)
    } else {
        // Suspended / in-place inflation (settle_on=None): mild internal sag without falling away
        0.0
    };
    let g_vec = Vec3::new(0.0, g_eff, 0.0);
    let rest_thresh = 0.00060_f64;
    let collider_margin = 0.005;

    let mut prev = pos.clone();
    let mut grad = vec![Vec3::ZERO; n_verts];
    let mut contacted = vec![false; n_verts];
    let mut steps_run = 0_usize;
    let mut final_max_move = 0.0_f64;
    let mut came_to_rest = false;

    for step in 0..max_steps {
        steps_run = step + 1;
        let step_start = pos.clone();
        let phase = crate::soft_schedule::phase(step, params.steps, auto_len);
        // Slice 34: a 3D volume held up by its braces creeps a millimetre a step late on unless
        // damped harder (its shape has long settled by then).
        let damping = if phase > 100 && !is_2d_pillow && !braces.is_empty() {
            0.15
        } else if phase > 85 {
            0.50
        } else if phase > 45 {
            0.68
        } else {
            0.82
        };
        for c in &mut contacted {
            *c = false;
        }

        // 1. Verlet integration (capped step size prevents tunneling through thin cloth supports)
        for i in 0..n_verts {
            let vel = pos[i].sub(prev[i]).scale(damping);
            prev[i] = pos[i];
            let mut next = pos[i].add(vel).add(g_vec.scale(dt2));
            let mv = next.sub(pos[i]);
            let ml = mv.length();
            if ml > 0.012 {
                next = pos[i].add(mv.scale(0.012 / ml));
            }
            pos[i] = next;
        }

        // 2. Pressure-volume projection (exact global PBD overpressure constraint)
        let cur_vol = mesh_signed_volume(&pos, &tri_idx);
        let c_vol = cur_vol - v_target;
        let vol_gain = if phase > 90 {
            0.22
        } else if phase > 55 {
            0.38
        } else {
            0.55
        };
        if c_vol.abs() > v_target * 0.004 {
            for g in &mut grad {
                *g = Vec3::ZERO;
            }
            for &[a, b, c] in &tri_idx {
                let pa = pos[a];
                let pb = pos[b];
                let pc = pos[c];
                grad[a] = grad[a].add(pb.cross(pc).scale(1.0 / 6.0));
                grad[b] = grad[b].add(pc.cross(pa).scale(1.0 / 6.0));
                grad[c] = grad[c].add(pa.cross(pb).scale(1.0 / 6.0));
            }
            let mut denom = 0.0_f64;
            for i in 0..n_verts {
                // Keep neck ring and perimeter seam slightly less ballooned so silhouette stays crisp!
                let w = if neck_set.contains(&i) {
                    0.15
                } else if is_2d_pillow && seam_set.contains(&i) {
                    0.22
                } else {
                    1.0
                };
                denom += w * grad[i].length_sq();
            }
            if denom > 1e-14 {
                let lambda = (-c_vol / denom) * vol_gain;
                for i in 0..n_verts {
                    let w = if neck_set.contains(&i) {
                        0.15
                    } else if is_2d_pillow && seam_set.contains(&i) {
                        0.22
                    } else {
                        1.0
                    };
                    let delta = grad[i].scale(lambda * w);
                    let dl = delta.length();
                    let clamped = if dl > 0.012 {
                        delta.scale(0.012 / dl)
                    } else {
                        delta
                    };
                    pos[i] = pos[i].add(clamped);
                }
            }
        }

        // 3. Edge stretch constraints + floor/collider projection (symmetric sweeps per step; never mutate `prev` inside loop)
        for iter in 0..6 {
            let reverse = (iter & 1) == 1;
            let ne = edges.len();
            for k in 0..ne {
                let idx = if reverse { ne - 1 - k } else { k };
                let (a, b, rest, stiff) = edges[idx];
                let diff = pos[b].sub(pos[a]);
                let len = diff.length();
                if len <= 1e-12 {
                    continue;
                }
                let corr = ((len - rest) / len) * stiff * 0.5;
                let delta = diff.scale(corr);
                pos[a] = pos[a].add(delta);
                pos[b] = pos[b].sub(delta);
            }
            // A 3D stuffed volume re-projects its volume inside the sweeps: once a step alone, the edge
            // sweeps undo it and a standing sack loses a third of its volume and sinks (slice 34, 2.1).
            stuffed_hold::apply_braces(&mut pos, &braces);
            if !is_2d_pillow && (iter & 1) == 1 && phase <= 90 {
                stuffed_hold::hold_volume(&mut pos, &tri_idx, &mut grad, v_target, &neck_set, vol_gain / 0.55);
            }

            if iter == 3 && !bvh.is_empty() {
                for &(a, b, _, _) in &edges[..n_surface_edges] {
                    let mid = pos[a].add(pos[b]).scale(0.5);
                    if let Some(raw_push) = bvh.point_pushout_aligned(mid, collider_margin, Vec3::new(0.0, 1.0, 0.0)) {
                        let plen = raw_push.length();
                        let push = if plen > 0.010 {
                            raw_push.scale(0.010 / plen)
                        } else {
                            raw_push
                        };
                        let d = push.scale(0.50);
                        pos[a] = pos[a].add(d);
                        pos[b] = pos[b].add(d);
                        contacted[a] = true;
                        contacted[b] = true;
                    }
                }
            }

            // Floor & collider contact flattening (updates `pos` only)
            if iter == 2 || iter == 5 {
                for i in 0..n_verts {
                    if params.settle_on_ground && pos[i].y < 0.0 {
                        pos[i].y = 0.0;
                        contacted[i] = true;
                    }
                    if !bvh.is_empty() {
                        if let Some((resolved, _nrm)) = bvh.resolve_point(prev[i], pos[i], collider_margin) {
                            pos[i] = resolved;
                            contacted[i] = true;
                        }
                    }
                }
            }
        }
        // Apply contact friction ONCE per step after constraint convergence
        for i in 0..n_verts {
            if contacted[i] {
                prev[i] = prev[i].add(pos[i].sub(prev[i]).scale(0.78));
            }
        }

        // Check max movement
        let mut max_mv = 0.0_f64;
        for i in 0..n_verts {
            let mv = pos[i].sub(step_start[i]).length();
            if mv > max_mv {
                max_mv = mv;
            }
        }
        final_max_move = max_mv;

        if phase >= 35 && max_mv < rest_thresh {
            came_to_rest = true;
            break;
        }
    }

    if params.steps.is_some() && !came_to_rest {
        came_to_rest = final_max_move < rest_thresh * 3.0;
    }

    // Final hard guarantee: never dip below y = 0 when settled on ground, and push surface vertices & edges clear of colliders.
    for _pass in 0..3 {
        if !bvh.is_empty() {
            for &(a, b, _, _) in &edges[..n_surface_edges] {
                let mid = pos[a].add(pos[b]).scale(0.5);
                if let Some(push) = bvh.point_pushout_aligned(mid, collider_margin, Vec3::new(0.0, 1.0, 0.0)) {
                    pos[a] = pos[a].add(push.scale(0.55));
                    pos[b] = pos[b].add(push.scale(0.55));
                }
            }
        }
        for i in 0..n_verts {
            if params.settle_on_ground && pos[i].y < 0.0 {
                pos[i].y = 0.0;
            }
            if !bvh.is_empty() {
                if let Some(push) = bvh.point_pushout_aligned(pos[i], collider_margin, Vec3::new(0.0, 1.0, 0.0)) {
                    pos[i] = pos[i].add(push);
                }
            }
        }
    }

    // Build final `Triangle` list with clean normals and metre-scale UVs.
    // - 2D pillows: planar (x, z) on top/bottom panels (`|ny| >= 0.71`), and 12-sector
    //   vertical gusset projection on steep side rims (`|ny| < 0.71`), mathematically bounding
    //   UV stretch <= 1.47x (well below 1.50x) while keeping each panel & side seamless.
    // - 3D volumes: cap fans use planar (x, z) UVs so pole triangles never pinch.
    let top_pole_idx = n_verts.saturating_sub(1);
    let ring_uvs = if is_2d_pillow { None } else { stuffed_hold::RingUvs::new(&pos) };
    let mut tris = Vec::with_capacity(tri_idx.len());
    for &[a, b, c] in &tri_idx {
        let va = pos[a];
        let vb = pos[b];
        let vc = pos[c];
        let n = vb.sub(va).cross(vc.sub(va));
        let l = n.length();
        if l <= 1e-14 {
            continue;
        }
        let normal = n.scale(1.0 / l);
        let tri_uv = if is_2d_pillow {
            if normal.y.abs() >= 0.71 {
                [[va.x, va.z], [vb.x, vb.z], [vc.x, vc.z]]
            } else {
                // Snap horizontal normal to nearest of 12 compass sectors (30 deg) for seamless side gusset UVs
                let ang = normal.z.atan2(normal.x);
                let sector = (ang / (PI / 6.0)).round() * (PI / 6.0);
                let tx = -sector.sin();
                let tz = sector.cos();
                [
                    [va.x * tx + va.z * tz, va.y],
                    [vb.x * tx + vb.z * tz, vb.y],
                    [vc.x * tx + vc.z * tz, vc.y],
                ]
            }
        } else if a == 0 || b == 0 || c == 0 || a == top_pole_idx || b == top_pole_idx || c == top_pole_idx {
            let planar = [[va.x, va.z], [vb.x, vb.z], [vc.x, vc.z]];
            match &ring_uvs {
                Some(r) => r.cap_or([a, b, c], planar),
                None => planar,
            }
        } else {
            match &ring_uvs {
                Some(r) => r.side([a, b, c]),
                None => [uv_m[a], uv_m[b], uv_m[c]],
            }
        };
        tris.push(Triangle {
            v: [va, vb, vc],
            normal,
            v_normals: [normal, normal, normal],
            uv: tri_uv,
            color_idx,
            vertex_colors: None,
            texture_idx: None,
            chip_role: ChipRole::None,
        });
    }

    let _ = v_init;
    let meta = SoftMeshMeta {
        kind: SoftKind::Stuffed,
        stiffness: 0.65,
        thickness: 0.012,
        seed: params.seed,
        wrinkle_strength: 0.62,
        rope_twist: 0.0,
        rope_radius: 0.0,
        rope_centerline: Vec::new(),
        rope_caps: false,
        rope_is_coil: false,
        coil_turns: 0.0,
        settled: came_to_rest,
        steps_run,
        final_max_move_m: final_max_move,
        max_stretch_ratio: 1.0,
        expects_rest: has_support,
        pin_count: 0,
        collider_names: params.collider_names.clone(),
        pattern: None,
        cloth_front_tri_count: 0,
        cloth_tri_grid_uv: Vec::new(),
    };

    Ok((tris, meta))
}

/// Resample a closed 2D outline into `target_n` evenly spaced perimeter points while keeping corners crisp.
fn resample_closed_outline_2d(pts: &[(f64, f64)], target_n: usize) -> Result<Vec<(f64, f64)>, String> {
    if pts.len() < 3 {
        return Err("stuffed: 2D outline must have at least 3 points".to_string());
    }
    // Ensure CCW winding in 2D
    let mut area2 = 0.0_f64;
    for i in 0..pts.len() {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[(i + 1) % pts.len()];
        area2 += x0 * y1 - x1 * y0;
    }
    let ordered: Vec<(f64, f64)> = if area2 < 0.0 {
        pts.iter().rev().copied().collect()
    } else {
        pts.to_vec()
    };

    let mut perim = 0.0_f64;
    for i in 0..ordered.len() {
        let a = ordered[i];
        let b = ordered[(i + 1) % ordered.len()];
        perim += (b.0 - a.0).hypot(b.1 - a.1);
    }
    if perim <= 1e-6 {
        return Err("stuffed: 2D outline has degenerate perimeter".to_string());
    }

    let step = perim / (target_n.max(12) as f64);
    let mut out = Vec::with_capacity(target_n + ordered.len());
    for i in 0..ordered.len() {
        let a = ordered[i];
        let b = ordered[(i + 1) % ordered.len()];
        let seg_len = (b.0 - a.0).hypot(b.1 - a.1);
        let divs = (seg_len / step).round().max(1.0) as usize;
        for d in 0..divs {
            let t = (d as f64) / (divs as f64);
            out.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
        }
    }
    Ok(out)
}

/// Build a plump closed cushion/pillow skin from a 2D outline (`mw.rect`, `mw.circle`, etc.).
#[allow(clippy::type_complexity)]
fn build_pillow_topology(
    outline: &[(f64, f64)],
    thickness: f64,
    fill: f64,
    seed: i64,
) -> Result<(Vec<Vec3>, Vec<[f64; 2]>, Vec<[usize; 3]>, Vec<usize>, Vec<usize>, bool, f64), String> {
    let perim = resample_closed_outline_2d(outline, 28)?;
    let p = perim.len();
    let rings = 5_usize; // concentric interior rings between perimeter (0) and center (rings)

    let mut cx = 0.0;
    let mut cz = 0.0;
    for &(x, z) in &perim {
        cx += x;
        cz += z;
    }
    cx /= p as f64;
    cz /= p as f64;

    let mut rng = DetRng::new(seed ^ 0x1110_0055_i64);
    let half_t = thickness * 0.5;
    let init_inflate = (0.70 + 0.36 * fill).clamp(0.55, 1.35);

    let mut pos: Vec<Vec3> = Vec::new();
    let mut uv_m: Vec<[f64; 2]> = Vec::new();
    let mut seam_verts: Vec<usize> = Vec::with_capacity(p);

    // Ring 0: shared pinched perimeter seam at y = 0 (indices 0..p)
    for &(x, z) in &perim {
        let idx = pos.len();
        seam_verts.push(idx);
        let j = rng.uniform(-0.0015, 0.0015);
        pos.push(Vec3::new(x, j, z));
        uv_m.push([x - cx, z - cz]);
    }

    // Top interior rings: r = 1..rings (shrinking toward centroid), plus top center vertex
    let mut top_ring_starts = Vec::with_capacity(rings);
    for r in 1..rings {
        let start = pos.len();
        top_ring_starts.push(start);
        let t = (r as f64) / (rings as f64); // 0 at seam -> 1 at center
        let scale = 1.0 - t;
        let dome = (t * PI * 0.5).sin().powf(1.15);
        for &(x, z) in &perim {
            let px = cx + (x - cx) * scale;
            let pz = cz + (z - cz) * scale;
            let py = half_t * dome * init_inflate + rng.uniform(-0.001, 0.001);
            pos.push(Vec3::new(px, py, pz));
            uv_m.push([px - cx, pz - cz]);
        }
    }
    let top_center = pos.len();
    pos.push(Vec3::new(cx, half_t * init_inflate, cz));
    uv_m.push([0.0, 0.0]);

    // Bottom interior rings: r = 1..rings, plus bottom center vertex
    let mut bot_ring_starts = Vec::with_capacity(rings);
    for r in 1..rings {
        let start = pos.len();
        bot_ring_starts.push(start);
        let t = (r as f64) / (rings as f64);
        let scale = 1.0 - t;
        let dome = (t * PI * 0.5).sin().powf(1.15);
        for &(x, z) in &perim {
            let px = cx + (x - cx) * scale;
            let pz = cz + (z - cz) * scale;
            let py = -half_t * dome * init_inflate + rng.uniform(-0.001, 0.001);
            pos.push(Vec3::new(px, py, pz));
            uv_m.push([px - cx, pz - cz]);
        }
    }
    let bot_center = pos.len();
    pos.push(Vec3::new(cx, -half_t * init_inflate, cz));
    uv_m.push([0.0, 0.0]);

    let mut tris: Vec<[usize; 3]> = Vec::new();

    // Top surface triangles (outward +Y normal; since perim is CCW in (x, z), (a, b_next, inner) faces -Y,
    // so flip to (a, inner, b_next) for outward +Y!)
    let mut prev_start = 0_usize;
    for &cur_start in &top_ring_starts {
        for k in 0..p {
            let kn = (k + 1) % p;
            let a0 = prev_start + k;
            let a1 = prev_start + kn;
            let b0 = cur_start + k;
            let b1 = cur_start + kn;
            tris.push([a0, b0, a1]);
            tris.push([a1, b0, b1]);
        }
        prev_start = cur_start;
    }
    for k in 0..p {
        let kn = (k + 1) % p;
        tris.push([prev_start + k, top_center, prev_start + kn]);
    }

    // Bottom surface triangles (outward -Y normal)
    let mut prev_b = 0_usize;
    for &cur_start in &bot_ring_starts {
        for k in 0..p {
            let kn = (k + 1) % p;
            let a0 = prev_b + k;
            let a1 = prev_b + kn;
            let b0 = cur_start + k;
            let b1 = cur_start + kn;
            tris.push([a0, a1, b0]);
            tris.push([a1, b1, b0]);
        }
        prev_b = cur_start;
    }
    for k in 0..p {
        let kn = (k + 1) % p;
        tris.push([prev_b + k, prev_b + kn, bot_center]);
    }

    // Ensure positive outward signed volume (flip all windings if negative)
    if mesh_signed_volume(&pos, &tris) < 0.0 {
        for t in &mut tris {
            t.swap(1, 2);
        }
    }

    // Canonical base volume at neutral fill=1.0 (independent of current fill so volume scales monotonically with fill!)
    let mut poly_area = 0.0_f64;
    for i in 0..perim.len() {
        let (x0, z0) = perim[i];
        let (x1, z1) = perim[(i + 1) % perim.len()];
        poly_area += x0 * z1 - x1 * z0;
    }
    poly_area = 0.5 * poly_area.abs();
    let canonical_vol = (poly_area * thickness * 0.62).max(1e-6);

    Ok((pos, uv_m, tris, Vec::new(), seam_verts, true, canonical_vol))
}

/// Build a closed watertight 3D stuffed skin (e.g. from `mw.box(w, h, d)`), supporting
/// `tie="top"` (with gathered neck pleats and top ears), `open=True` (rolled lip & hollow interior),
/// and `seam="side"`.
#[allow(clippy::type_complexity)]
fn build_volume_topology(
    bounds: Aabb,
    fill: f64,
    tie: Option<StuffedTie>,
    open: bool,
    seam: StuffedSeam,
    seed: i64,
) -> Result<(Vec<Vec3>, Vec<[f64; 2]>, Vec<[usize; 3]>, Vec<usize>, Vec<usize>, bool, f64), String> {
    let (w, h, d) = bounds.size();
    if w <= 0.01 || h <= 0.01 || d <= 0.01 {
        return Err("stuffed: input shape must have positive width, height, and depth > 0.01 m".to_string());
    }
    let center = bounds.center();

    // Map local tie axis into canonical +Y axis (so `tie="left"` or lying boxes tie cleanly along their axis!).
    let (axis_u, axis_v, axis_w, su, sv, sw) = match tie {
        Some(StuffedTie::Left) => (
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            d,
            w,
            h,
        ),
        Some(StuffedTie::Right) => (
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            d,
            w,
            h,
        ),
        Some(StuffedTie::Front) => (
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.0, 1.0, 0.0),
            w,
            d,
            h,
        ),
        Some(StuffedTie::Back) => (
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::new(0.0, 1.0, 0.0),
            w,
            d,
            h,
        ),
        Some(StuffedTie::Bottom) => (
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            w,
            h,
            d,
        ),
        _ => (
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            w,
            h,
            d,
        ),
    };

    let to_world = |lx: f64, ly: f64, lz: f64| -> Vec3 {
        center
            .add(axis_u.scale(lx))
            .add(axis_v.scale(ly))
            .add(axis_w.scale(lz))
    };

    let n_around = stuffed_hold::RING;
    let rx = su * 0.5;
    let rz = sw * 0.5;
    let circ_m = PI * (3.0 * (rx + rz) - ((3.0 * rx + rz) * (rx + 3.0 * rz)).sqrt()).max(0.05);

    let mut rng = DetRng::new(seed ^ 0x570F_F3D0_i64);
    let pleat_phase = rng.uniform(0.0, 2.0 * PI);
    let fold_phase = rng.uniform(0.0, 2.0 * PI);
    let init_bulge = (0.78 + 0.28 * fill).clamp(0.65, 1.25);

    // Superellipse cross-section helper (softly rounded rectangle that becomes rounder as fill rises)
    let super_exp = (0.82 + 0.14 * fill).clamp(0.75, 0.96);
    let cross_pt = |theta: f64, scale_r: f64, pleat_amp: f64| -> (f64, f64) {
        let ct = theta.cos();
        let st = theta.sin();
        let sx = ct.signum() * ct.abs().powf(super_exp);
        let sz = st.signum() * st.abs().powf(super_exp);
        let pleat = 1.0
            + pleat_amp * (7.0 * theta + pleat_phase).cos()
            + 0.35 * pleat_amp * (5.0 * theta - fold_phase).sin();
        (sx * rx * scale_r * pleat, sz * rz * scale_r * pleat)
    };

    // Build vertical profile rings: `(y_frac in [-0.5, 0.5], radial_scale, pleat_amp, is_neck)`
    let mut ring_specs: Vec<(f64, f64, f64, bool)> = Vec::new();
    // Bottom concentric cap rings
    ring_specs.push((-0.50, 0.38, 0.0, false));
    ring_specs.push((-0.495, 0.76, 0.01, false));

    if tie.is_some() {
        // Standing/lying tied soft volume: wide slumped lower belly -> pleated shoulder -> tight neck -> gathered collar!
        let profile = [
            (-0.46, 0.96 * init_bulge, 0.015, false),
            (-0.34, 1.06 * init_bulge, 0.025, false),
            (-0.18, 1.04 * init_bulge, 0.035, false),
            (-0.02, 0.96 * init_bulge, 0.045, false),
            (0.12, 0.80 * init_bulge, 0.075, false),
            (0.22, 0.52, 0.11, false),
            (0.28, 0.22, 0.12, true),  // constricted tie neck
            (0.32, 0.21, 0.12, true),  // neck band
            (0.39, 0.38, 0.15, false), // flared gathered top ruffle
            (0.47, 0.44, 0.16, false), // top rim
            (0.50, 0.24, 0.08, false), // top closure ring
        ];
        ring_specs.extend_from_slice(&profile);
    } else if open {
        // Open-topped volume: plump outer body -> rolled cloth lip -> hollow inner wall -> inner basin floor!
        let wall_in = 0.86;
        let profile = [
            (-0.46, 0.96 * init_bulge, 0.015, false),
            (-0.32, 1.05 * init_bulge, 0.025, false),
            (-0.14, 1.03 * init_bulge, 0.025, false),
            (0.06, 0.98 * init_bulge, 0.025, false),
            (0.26, 0.94 * init_bulge, 0.030, false),
            (0.42, 0.95 * init_bulge, 0.035, false),
            (0.48, 0.99 * init_bulge, 0.035, false), // rolled outer rim lip
            (0.50, 0.92 * init_bulge, 0.030, false), // top of rolled lip
            (0.46, wall_in * init_bulge, 0.020, false), // inside lip
            (0.26, wall_in * 0.95 * init_bulge, 0.015, false), // inner wall mid
            (0.04, wall_in * 0.90 * init_bulge, 0.010, false), // inner basin wall
            (-0.04, 0.45 * init_bulge, 0.0, false),  // inner basin floor closure ring
        ];
        ring_specs.extend_from_slice(&profile);
    } else {
        // Closed plump cushion / bolster / bean-bag body
        let profile = [
            (-0.46, 0.95 * init_bulge, 0.015, false),
            (-0.30, 1.05 * init_bulge, 0.020, false),
            (-0.10, 1.06 * init_bulge, 0.020, false),
            (0.10, 1.03 * init_bulge, 0.020, false),
            (0.30, 0.95 * init_bulge, 0.020, false),
            (0.44, 0.78 * init_bulge, 0.015, false),
            (0.495, 0.42, 0.0, false),
        ];
        ring_specs.extend_from_slice(&profile);
    }

    let n_rings = ring_specs.len();
    let mut pos: Vec<Vec3> = Vec::with_capacity(n_rings * n_around + 2);
    let mut uv_m: Vec<[f64; 2]> = Vec::with_capacity(n_rings * n_around + 2);
    let mut neck_verts: Vec<usize> = Vec::new();
    let mut seam_verts: Vec<usize> = Vec::new();

    // Index 0: bottom center vertex
    let bot_center = 0_usize;
    pos.push(to_world(0.0, -0.50 * sv, 0.0));
    uv_m.push([circ_m * 0.5, sv]);

    // Ring vertices
    let mut v_arc = 0.0_f64;
    let mut prev_yf = -0.50;
    for (ri, &(yf, r_sc, pleat_a, is_neck)) in ring_specs.iter().enumerate() {
        v_arc += (yf - prev_yf).abs() * sv;
        prev_yf = yf;
        let ly = yf * sv;
        for k in 0..n_around {
            let theta = 2.0 * PI * (k as f64) / (n_around as f64);
            let (mut lx, mut lz) = cross_pt(theta, r_sc, pleat_a);
            let is_side_seam = seam == StuffedSeam::Side && (k == 0 || k == n_around / 2);
            if is_side_seam && ri >= 2 && ri + 2 < n_rings {
                // Subtle sewn ridge/pinch along the two side seams
                lx *= 0.965;
                lz *= 0.965;
            }
            let vi = pos.len();
            if is_neck {
                neck_verts.push(vi);
            }
            if is_side_seam {
                seam_verts.push(vi);
            }
            pos.push(to_world(lx, ly, lz));
            let u = circ_m * (k as f64) / (n_around as f64);
            uv_m.push([u, v_arc]);
        }
    }

    // Final index: top (or inner basin) center vertex
    let top_center = pos.len();
    let top_y = if open { -0.05 * sv } else { 0.50 * sv };
    pos.push(to_world(0.0, top_y, 0.0));
    uv_m.push([circ_m * 0.5, 0.0]);

    let mut tris: Vec<[usize; 3]> = Vec::with_capacity(n_rings * n_around * 2);

    // Bottom cap fan
    let first_ring = 1_usize;
    for k in 0..n_around {
        let kn = (k + 1) % n_around;
        tris.push([bot_center, first_ring + k, first_ring + kn]);
    }

    // Ring-to-ring side quads
    for ri in 0..(n_rings - 1) {
        let r0 = 1 + ri * n_around;
        let r1 = 1 + (ri + 1) * n_around;
        for k in 0..n_around {
            let kn = (k + 1) % n_around;
            let a0 = r0 + k;
            let a1 = r0 + kn;
            let b0 = r1 + k;
            let b1 = r1 + kn;
            tris.push([a0, b0, a1]);
            tris.push([a1, b0, b1]);
        }
    }

    // Top cap fan
    let last_ring = 1 + (n_rings - 1) * n_around;
    for k in 0..n_around {
        let kn = (k + 1) % n_around;
        tris.push([top_center, last_ring + kn, last_ring + k]);
    }

    // Ensure positive outward signed volume!
    if mesh_signed_volume(&pos, &tris) < 0.0 {
        for t in &mut tris {
            t.swap(1, 2);
        }
    }

    // Canonical base volume independent of current `fill` (ellipsoid-like fraction of input box).
    let canonical_vol = if tie.is_some() {
        (w * h * d * 0.52).max(1e-6)
    } else if open {
        (w * h * d * 0.44).max(1e-6)
    } else {
        (w * h * d * 0.64).max(1e-6)
    };

    Ok((pos, uv_m, tris, neck_verts, seam_verts, false, canonical_vol))
}
