//! Slice 26: the cliff face of `mw.cliff(...)`, built inside `mw.terrain(..., cliffs=[...])`.
//!
//! A cliff is a closed rock body swept along a ground line: a front face from below the foot
//! (sunk by `sink`) to the top, a top cap sloping back into the ground, a buried back and
//! bottom. The front is sculpted with slice 12's stone fields (layered strata, ridged crags,
//! cellular joints, broad lumps), flat-topped ledges and an outward lean (`overhang`); the high
//! sculpt is reduced to `budget` with `bake_from(high)` attached, as `mw.rock` does. Fallen
//! rocks (`mw.rock`) lie at the foot, away from carved paths. The terrain is shaped to the
//! cliff (foot in front, top behind), so the face meets the ground with no gap.

use crate::material::{BaseMaterial, MaterialSpec};
use crate::math::{value_noise_3d, Color, DetRng, RigidTransform, Vec3};
use crate::outline::OutlineOverride;
use crate::reduce::simplify_triangles_qem;
use crate::rock::{cellular_noise_3d, layered_noise_3d, ridged_noise_3d};
use crate::rock_gen::{build_rock_part, RockKind, RockParams};
use crate::scene::{ChipRole, Part, PartKind, Primitive, SceneNode, Triangle};
use crate::smooth::compute_smooth_normals;
use crate::terrain::{smoothstep, ResolvedCliff, TerrainField};
use crate::toon::DetailTag;
use crate::uv::box_project_tri;

const STEP_U: f64 = 0.07;
const STEP_Y: f64 = 0.07;
/// Outward offset of the sculpted face, so it never sinks behind the ground's hidden step.
const FACE_OFFSET: f64 = 0.14;

struct Ledge {
    hrel: f64,
    depth: f64,
    seed: i64,
}

fn tri(v: [Vec3; 3]) -> Option<Triangle> {
    let raw = v[1].sub(v[0]).cross(v[2].sub(v[0]));
    let len = raw.length();
    if len < 1e-12 {
        return None;
    }
    let n = raw.scale(1.0 / len);
    Some(Triangle {
        v,
        normal: n,
        v_normals: [n, n, n],
        color_idx: 0,
        vertex_colors: None,
        uv: box_project_tri(v, n),
        texture_idx: None,
        chip_role: ChipRole::None,
    })
}

/// Outward displacement of a front-face point.
fn face_displacement(c: &ResolvedCliff, ledges: &[Ledge], p: Vec3, u: f64, foot: f64, top: f64) -> f64 {
    let seed = c.seed;
    let h = (top - foot).max(1e-3);
    let hrel = ((p.y - foot) / h).clamp(0.0, 1.0);
    let t = c.taper(u);
    let along = |scale: f64, salt: i64| value_noise_3d(Vec3::new(u, 0.0, 0.0), scale, seed.wrapping_add(salt));
    // Lean varies along the face; vertical ribs and gullies (joints weathered open).
    let lean = c.spec.overhang * (0.55 + 0.45 * along(1.6, 3));
    let mut d = lean * smoothstep(0.35, 1.0, hrel).powf(1.5);
    let rib_p = Vec3::new(u, p.y * 0.12, 0.0);
    d += 0.13 * value_noise_3d(rib_p, 0.85, seed.wrapping_add(61));
    d += 0.07 * value_noise_3d(rib_p, 0.33, seed.wrapping_add(67));
    d += c.spec.strata * 0.1 * layered_noise_3d(p, 0.3, seed, Vec3::new(0.0, 1.0, 0.0));
    for l in ledges {
        let yl = foot + l.hrel * h + 0.14 * value_noise_3d(Vec3::new(u, 0.0, 0.0), 1.3, l.seed.wrapping_add(5));
        let q = smoothstep(yl - 0.38, yl - 0.02, p.y) * (1.0 - smoothstep(yl, yl + 0.06, p.y));
        if q <= 0.0 {
            continue;
        }
        let along = smoothstep(-0.15, 0.35, value_noise_3d(Vec3::new(u, 0.0, 0.0), 1.4, l.seed));
        d += l.depth * along * q;
    }
    d += 0.055 * ridged_noise_3d(p, 0.55, seed.wrapping_add(11));
    let joint_p = Vec3::new(p.x, p.y * 0.35, p.z);
    d += 0.04 * cellular_noise_3d(joint_p, 0.75, seed.wrapping_add(23));
    d += 0.11 * value_noise_3d(p, 1.4, seed.wrapping_add(37));
    (FACE_OFFSET + d * t.max(0.25)).max(0.015)
}

fn cliff_material(c: &ResolvedCliff, rock_mat: Option<MaterialSpec>) -> Result<MaterialSpec, String> {
    if let Some(m) = c.spec.material.clone() {
        return Ok(m);
    }
    if let Some(m) = rock_mat {
        return Ok(m);
    }
    MaterialSpec::new(
        BaseMaterial::Granite,
        Some(Color::parse("#58544d")?),
        None,
        None,
        0.2,
        0.2,
        1.0,
        c.seed,
    )
}

/// Build the cliff part (with its high sculpt attached) and its fallen rocks.
pub fn build_cliff_parts(
    c: &ResolvedCliff,
    field: &TerrainField,
    name: &str,
    rock_mat: Option<MaterialSpec>,
) -> Result<(Part, Option<Part>), String> {
    let hf = &field.hf;
    let spec = &c.spec;
    let len = c.line.length();
    let nu = ((len / STEP_U).ceil() as usize).max(2);
    let sink = spec.sink;
    let kf = (((spec.height + sink + 0.4) / STEP_Y).ceil() as usize).max(4);
    let kc = ((spec.depth / 0.1).ceil() as usize).max(3);
    let kb = 3_usize;
    let kbt = 2_usize;

    let mut rng = DetRng::new(c.seed ^ 0x1ed6_e5);
    let mut ledges = Vec::new();
    for li in 0..spec.ledges {
        let band = (li as f64 + 0.5) / spec.ledges as f64;
        ledges.push(Ledge {
            hrel: (0.2 + 0.65 * band + rng.uniform(-0.06, 0.06)).clamp(0.15, 0.9),
            depth: rng.uniform(0.12, 0.24),
            seed: c.seed.wrapping_add(101 + li as i64 * 7),
        });
    }

    // Rings of the swept body.
    let mut rings: Vec<Vec<Vec3>> = Vec::with_capacity(nu + 1);
    let mut tangents = Vec::with_capacity(nu + 1);
    for iu in 0..=nu {
        let u = len * iu as f64 / nu as f64;
        let ((px, pz), (tx, tz), _) = c.line.at(u);
        let nrm = (-tz * c.side, tx * c.side);
        let foot = c.foot_at(u);
        let yb = foot - sink;
        let top = c.top_at(u).max(yb + 0.08);
        let back_top = (top - 0.3).max(yb + 0.04);
        let at = |s: f64, y: f64| Vec3::new(px + nrm.0 * s, y, pz + nrm.1 * s);
        let mut ring = Vec::with_capacity(kf + kc + kb + kbt + 1);
        // Front face, bottom to top.
        let mut rim_d = FACE_OFFSET;
        for k in 0..=kf {
            let y = yb + (top - yb) * k as f64 / kf as f64;
            let p0 = at(0.0, y);
            let d = face_displacement(c, &ledges, p0, u, foot, top);
            if k == kf {
                rim_d = d;
            }
            ring.push(at(d, y));
        }
        // Top cap, front rim to back.
        for k in 1..=kc {
            let f = k as f64 / kc as f64;
            let s = -spec.depth * f;
            let y = top + (back_top - top) * f;
            let jitter = 0.05 * value_noise_3d(at(s, y), 0.5, c.seed.wrapping_add(53));
            ring.push(at(s + rim_d * (1.0 - f), y + jitter * (1.0 - f)));
        }
        // Back, top to bottom (buried).
        for k in 1..=kb {
            let y = back_top + (yb - back_top) * k as f64 / kb as f64;
            ring.push(at(-spec.depth, y));
        }
        // Bottom, back to front (excluding the front-bottom start).
        for k in 1..=kbt {
            let s = -spec.depth + spec.depth * k as f64 / (kbt + 1) as f64;
            ring.push(at(s, yb));
        }
        rings.push(ring);
        tangents.push(Vec3::new(tx, 0.0, tz));
    }

    let m = rings[0].len();
    let mut high: Vec<Triangle> = Vec::new();
    let flip = c.side < 0.0;
    for iu in 0..nu {
        let r0 = &rings[iu];
        let r1 = &rings[iu + 1];
        for k in 0..m {
            let k1 = (k + 1) % m;
            let (a, b, cc, d) = (r0[k], r1[k], r0[k1], r1[k1]);
            let quads = if flip { [[a, cc, b], [cc, d, b]] } else { [[a, b, cc], [cc, b, d]] };
            for q in quads {
                if let Some(t) = tri(q) {
                    high.push(t);
                }
            }
        }
    }
    // End caps (fan from the ring centroid).
    for (ri, outward_first) in [(0_usize, true), (nu, false)] {
        let r = &rings[ri];
        let mut cen = Vec3::ZERO;
        for p in r {
            cen = cen.add(*p);
        }
        cen = cen.scale(1.0 / r.len() as f64);
        // The loop's own normal is -tangent for side > 0.
        let loop_is_minus_t = !flip;
        let keep_order = outward_first == loop_is_minus_t;
        for k in 0..m {
            let k1 = (k + 1) % m;
            let q = if keep_order { [cen, r[k], r[k1]] } else { [cen, r[k1], r[k]] };
            if let Some(t) = tri(q) {
                high.push(t);
            }
        }
    }

    // Slice 23c: a cliff ends at its tile's walls, flush with the slab (cliff_clip.rs).
    let (half_w, half_d) = (-hf.x0, -hf.z0);
    let clipped = crate::cliff_clip::outside_tile(&high, half_w, half_d);
    let crease = 48.0;
    // The game mesh is simplified from the whole body and cut once afterwards: cutting a body
    // already cut lays a second cap over the first, and moving corners back folds the cap.
    let mut uncut = if clipped { Some(high.clone()) } else { None };
    if let Some(u) = uncut.as_mut() {
        compute_smooth_normals(u, crease);
        high = crate::cliff_clip::clip_to_tile(high, half_w, half_d);
    }
    compute_smooth_normals(&mut high, crease);
    let mat = cliff_material(c, rock_mat)?;
    let color = mat.preview_color();
    let mk = |pname: String, tris: Vec<Triangle>, bake: Option<Box<Part>>| Part {
        name: Some(pname),
        kind: PartKind::Terrain { tile: 0 },
        primitive: Primitive::Baked {
            triangles: tris,
            colors: vec![color.clone()],
            palette_colors: vec![color.clone()],
            textures: Vec::new(),
            has_baked_smooth: true,
            pinch_points: Vec::new(),
            curved_info: Vec::new(),
        },
        color: color.clone(),
        transform: RigidTransform::IDENTITY,
        joint: None,
        texture: None,
        material: Some(mat.clone()),
        baked_materials: Vec::new(),
        baked_tri_materials: Vec::new(),
        from_copy_op: false,
        is_mirrored_copy: false,
        deforms: Vec::new(),
        smooth_crease: Some(crease),
        skin_binding: None,
        detail_tag: DetailTag::Main,
        outline: OutlineOverride::Inherit,
        glow: None,
        needs_general_unwrap: true,
        is_displaced: true,
        split_volume_ratio: None,
        bake_source: bake,
        soft_covers: Vec::new(),
        cover_shell: None,
        baked_meta: None,
        decals: Vec::new(),
        stains: Vec::new(),
        auto_far_budget: None,
        game: crate::scene::PartGameMeta::fresh(),
    };
    let high_part = mk(format!("{name}_high"), high.clone(), None);
    let (mut low, _) = match uncut {
        Some(u) => {
            let low = if u.len() > spec.budget { simplify_triangles_qem(&u, &[], spec.budget).0 } else { u };
            (crate::cliff_clip::clip_to_tile(low, half_w, half_d), Vec::new())
        }
        None if high.len() > spec.budget => simplify_triangles_qem(&high, &[], spec.budget),
        None => (high, Vec::new()),
    };
    compute_smooth_normals(&mut low, crease);
    // Terrain kind (with no tiled axes): collides as a mesh under `collision="auto"`.
    let cliff = mk(name.to_string(), low, Some(Box::new(high_part)));

    // Fallen rocks at the foot, off carved paths.
    let mut rocks: Vec<SceneNode> = Vec::new();
    let mut tries = 0;
    let mut placed: Vec<(f64, f64, f64)> = Vec::new();
    while rocks.len() < spec.rocks && tries < spec.rocks * 30 {
        tries += 1;
        let u = len * rng.uniform(0.1, 0.9);
        if c.taper(u) < 0.45 {
            continue;
        }
        let ((px, pz), (tx, tz), _) = c.line.at(u);
        let nrm = (-tz * c.side, tx * c.side);
        // Most rocks lie close under the face; a few roll further.
        let near = rng.next_f64().powi(2);
        // Slice 23b: sizes that read at tile scale (a tenth to a third of the cliff's height),
        // the biggest lying closest; the talus reaches further out below gullies.
        let size = crate::cliff_plan::fallen_rock_size(&mut rng, spec.height) * (1.0 - 0.35 * near);
        let fan = crate::cliff_plan::talus_reach_scale(u, len, c.seed, px, pz);
        let s = FACE_OFFSET + spec.overhang * 0.3 + 0.12 + size * 0.5 + near * fan * (1.0 + 0.6 * spec.height);
        let x = px + nrm.0 * s;
        let z = pz + nrm.1 * s;
        if x.abs() > -hf.x0 - size || z.abs() > -hf.z0 - size {
            continue;
        }
        // Keep the whole footprint off carved paths and stream beds.
        let r_off = size * 0.6 + hf.dx;
        let on_path = [(0.0, 0.0), (r_off, 0.0), (-r_off, 0.0), (0.0, r_off), (0.0, -r_off)].iter().any(|&(ox, oz)| {
            let i = (((x + ox - hf.x0) / hf.dx).round().max(0.0) as usize).min(hf.nx);
            let j = (((z + oz - hf.z0) / hf.dz).round().max(0.0) as usize).min(hf.nz);
            let k = hf.idx(i, j);
            field.path_weight[k] > 0.02 || field.stream_weight[k] > 0.02
        });
        if on_path {
            continue;
        }
        if placed.iter().any(|&(qx, qz, r)| ((qx - x).powi(2) + (qz - z).powi(2)).sqrt() < (r + size) * 0.55) {
            continue;
        }
        let kind = match rng.next_usize(3) {
            0 => RockKind::Boulder,
            1 => RockKind::Cobble,
            _ => RockKind::Slab,
        };
        let height = size * rng.uniform(0.45, 0.7);
        let sink_r = height * 0.15;
        let rp = RockParams {
            width: size,
            height,
            depth: Some(size * rng.uniform(0.7, 0.95)),
            seed: Some(c.seed.wrapping_add(1000 + rocks.len() as i64 * 17)),
            kind,
            sink: sink_r,
            budget: 120,
            roundness: None,
            facets: None,
            crags: None,
            color: None,
            material: Some(mat.clone()),
            name: Some(format!("{name}_rock_{}", rocks.len())),
            far_budget: Some(0),
        };
        let rock = build_rock_part(rp, c.seed)?;
        // Rest on the lowest ground under the rock so it never floats.
        let r = size * 0.45;
        let mut ground = f64::INFINITY;
        for (ox, oz) in [(0.0, 0.0), (r, 0.0), (-r, 0.0), (0.0, r), (0.0, -r)] {
            ground = ground.min(hf.sample(x + ox, z + oz));
        }
        let turned = rock.rotate_around(Vec3::new(0.0, 1.0, 0.0), rng.uniform(0.0, 360.0), Vec3::ZERO);
        let moved = turned.translate(Vec3::new(x, ground, z));
        placed.push((x, z, size * 0.5));
        rocks.push(SceneNode::Part(moved));
    }
    let rocks_part = if rocks.is_empty() {
        None
    } else {
        let mut merged = Part::merge(format!("{name}_rocks"), rocks)?;
        merged.detail_tag = DetailTag::Mid;
        merged.kind = PartKind::Terrain { tile: 0 };
        Some(merged)
    };
    Ok((cliff, rocks_part))
}
