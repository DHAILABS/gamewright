//! Localized proximity deposits (`mw.near(target, coating, *, radius, amount=1.0, above=0.0)`).
//!
//! Deposits gather a coating (soot, rust, verdigris, blacking, etc.) on surfaces within `radius`
//! metres of a chosen `Part`, `Group`, or `Socket`, fading organically with world-space noise and
//! optionally rising `above` metres higher (e.g. smoke plumes above a firebox door or pipe collar).
//! Works both in `realistic` style (baked per texel into albedo/ORM/normal) and in `flat` style
//! (via bounded local subdivision + per-vertex `COLOR_0` tinting).

use std::collections::HashMap;

use crate::material::{world_fbm_3d, CoatingKind, PbrSample};
use crate::math::{srgb_u8_to_linear, Aabb, Vec3};
use crate::scene::{Group, Part, PartMesh, SceneMesh, SceneNode, Socket, Triangle};

/// Geometric target captured by `mw.near(...)`.
#[derive(Debug, Clone, PartialEq)]
pub enum DepositTarget {
    /// Socket attachment point (plus its name for live lookup if moved with a parent group).
    Socket { name: String, position: Vec3 },
    /// Triangle surface from a `Part` or `Group` (plus collected part names for live lookup).
    Surface {
        label: String,
        part_names: Vec<String>,
        triangles: Vec<[Vec3; 3]>,
        bounds: Aabb,
    },
}

impl DepositTarget {
    pub fn from_socket(sock: &Socket) -> Self {
        Self::Socket {
            name: sock.name.clone(),
            position: sock.position,
        }
    }

    pub fn from_part(part: &Part) -> Self {
        let label = part.name.clone().unwrap_or_else(|| "part".to_string());
        let pm = part.build_mesh(label.clone(), label.clone());
        let tris: Vec<[Vec3; 3]> = pm.triangles.iter().map(|t| t.v).collect();
        let part_names = part.name.iter().cloned().collect();
        Self::Surface {
            label,
            part_names,
            triangles: tris,
            bounds: pm.bounds,
        }
    }

    pub fn from_group(group: &Group) -> Self {
        let mut tris = Vec::new();
        let mut part_names = Vec::new();
        let mut bounds_opt: Option<Aabb> = None;

        fn collect(
            node: &SceneNode,
            tris: &mut Vec<[Vec3; 3]>,
            names: &mut Vec<String>,
            bounds: &mut Option<Aabb>,
        ) {
            match node {
                SceneNode::Part(p) => {
                    let pname = p.name.clone().unwrap_or_else(|| "part".to_string());
                    if let Some(ref n) = p.name {
                        names.push(n.clone());
                    }
                    let pm = p.build_mesh(pname.clone(), pname);
                    for t in &pm.triangles {
                        tris.push(t.v);
                    }
                    *bounds = Some(match *bounds {
                        Some(b) => b.union(pm.bounds),
                        None => pm.bounds,
                    });
                }
                SceneNode::Group(g) => {
                    for ch in &g.children {
                        collect(ch, tris, names, bounds);
                    }
                }
                SceneNode::Socket(_) | SceneNode::Skeleton(_) | SceneNode::Collider(_) => {}
            }
        }

        for ch in &group.children {
            collect(ch, &mut tris, &mut part_names, &mut bounds_opt);
        }
        let bounds = bounds_opt.unwrap_or(Aabb {
            min: Vec3::ZERO,
            max: Vec3::ZERO,
        });
        Self::Surface {
            label: group.name.clone(),
            part_names,
            triangles: tris,
            bounds,
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Socket { name, .. } => name,
            Self::Surface { label, .. } => label,
        }
    }

    pub fn hash_into(&self, h: &mut u64) {
        fn mix(h: &mut u64, v: u64) {
            *h = (*h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            *h ^= *h >> 30;
        }
        fn mix_f(h: &mut u64, v: f64) {
            mix(h, (v * 100000.0).round() as i64 as u64);
        }
        match self {
            Self::Socket { name, position } => {
                mix(h, 1);
                for b in name.as_bytes() {
                    mix(h, *b as u64);
                }
                mix_f(h, position.x);
                mix_f(h, position.y);
                mix_f(h, position.z);
            }
            Self::Surface {
                label,
                part_names,
                triangles,
                bounds,
            } => {
                mix(h, 2);
                for b in label.as_bytes() {
                    mix(h, *b as u64);
                }
                mix(h, part_names.len() as u64);
                for n in part_names {
                    for b in n.as_bytes() {
                        mix(h, *b as u64);
                    }
                }
                mix(h, triangles.len() as u64);
                mix_f(h, bounds.min.x);
                mix_f(h, bounds.min.y);
                mix_f(h, bounds.min.z);
                mix_f(h, bounds.max.x);
                mix_f(h, bounds.max.y);
                mix_f(h, bounds.max.z);
                let step = (triangles.len() / 16).max(1);
                for tri in triangles.iter().step_by(step) {
                    for v in tri {
                        mix_f(h, v.x);
                        mix_f(h, v.y);
                        mix_f(h, v.z);
                    }
                }
            }
        }
    }
}

/// One localized deposit specification attached to a `MaterialSpec`.
#[derive(Debug, Clone, PartialEq)]
pub struct DepositSpec {
    pub target: DepositTarget,
    pub coating: CoatingKind,
    pub radius: f64,
    pub amount: f64,
    pub above: f64,
}

impl DepositSpec {
    pub fn new(
        target: DepositTarget,
        coating: CoatingKind,
        radius: f64,
        amount: f64,
        above: f64,
    ) -> Result<Self, String> {
        if !radius.is_finite() || radius <= 0.0 {
            return Err(format!(
                "radius: invalid value {radius}; must be a finite number > 0"
            ));
        }
        if !amount.is_finite() || !(0.0..=1.0).contains(&amount) {
            return Err(format!(
                "amount: invalid value {amount}; must be in [0.0, 1.0]"
            ));
        }
        if !above.is_finite() || above < 0.0 {
            return Err(format!(
                "above: invalid value {above}; must be a finite number >= 0"
            ));
        }
        Ok(Self {
            target,
            coating,
            radius,
            amount,
            above,
        })
    }

    pub fn hash_into(&self, h: &mut u64) {
        fn mix(h: &mut u64, v: u64) {
            *h = (*h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            *h ^= *h >> 30;
        }
        mix(h, self.coating as u64 + 101);
        mix(h, (self.radius * 100000.0).round() as i64 as u64);
        mix(h, (self.amount * 100000.0).round() as i64 as u64);
        mix(h, (self.above * 100000.0).round() as i64 as u64);
        self.target.hash_into(h);
    }
}

// ---------------------------------------------------------------------------
// Compact BVH for fast exact point-to-surface queries during baking & flat tinting
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct DepTri {
    v: [Vec3; 3],
    min: [f64; 3],
    max: [f64; 3],
    centroid: [f64; 3],
}

#[derive(Clone, Copy)]
struct DepBvhNode {
    min: [f64; 3],
    max: [f64; 3],
    first_or_left: u32,
    count: u32,
}

enum ResolvedGeom {
    Point(Vec3),
    Surface {
        tris: Vec<DepTri>,
        nodes: Vec<DepBvhNode>,
    },
}

pub struct ResolvedDeposit {
    geom: ResolvedGeom,
    exp_min: [f64; 3],
    exp_max: [f64; 3],
    pub coating: CoatingKind,
    pub radius: f64,
    pub amount: f64,
    pub above: f64,
    seed_salt: u64,
}

impl ResolvedDeposit {
    pub fn resolve(spec: &DepositSpec, scene: &SceneMesh, ordinal: usize) -> Self {
        let mut salt = 0x517c_c1b7_2722_0a95_u64 ^ ((ordinal as u64).wrapping_mul(0x9e37_79b9));
        spec.hash_into(&mut salt);

        match &spec.target {
            DepositTarget::Socket { name, position } => {
                let pos = scene
                    .sockets
                    .iter()
                    .find(|s| s.name == *name)
                    .map(|s| s.position)
                    .unwrap_or(*position);
                let exp_min = [
                    pos.x - spec.radius,
                    pos.y - spec.radius,
                    pos.z - spec.radius,
                ];
                let exp_max = [
                    pos.x + spec.radius,
                    pos.y + spec.radius + spec.above,
                    pos.z + spec.radius,
                ];
                Self {
                    geom: ResolvedGeom::Point(pos),
                    exp_min,
                    exp_max,
                    coating: spec.coating,
                    radius: spec.radius,
                    amount: spec.amount,
                    above: spec.above,
                    seed_salt: salt,
                }
            }
            DepositTarget::Surface {
                part_names,
                triangles,
                bounds,
                ..
            } => {
                // If all named parts exist in `scene`, use their final resolved triangles
                // (so grouping/moving the asset after calling `mw.near()` stays exact).
                let mut live_tris: Vec<[Vec3; 3]> = Vec::new();
                let mut live_bounds: Option<Aabb> = None;
                if !part_names.is_empty() {
                    let mut by_name: HashMap<&str, &PartMesh> =
                        HashMap::with_capacity(scene.meshes.len());
                    for pm in &scene.meshes {
                        by_name.insert(pm.name.as_str(), pm);
                    }
                    if part_names.iter().all(|n| by_name.contains_key(n.as_str())) {
                        for n in part_names {
                            let pm = by_name[n.as_str()];
                            for t in &pm.triangles {
                                live_tris.push(t.v);
                            }
                            live_bounds = Some(match live_bounds {
                                Some(b) => b.union(pm.bounds),
                                None => pm.bounds,
                            });
                        }
                    }
                }
                let (src_tris, b) = if !live_tris.is_empty() {
                    (live_tris.as_slice(), live_bounds.unwrap_or(*bounds))
                } else {
                    (triangles.as_slice(), *bounds)
                };

                let mut dep_tris: Vec<DepTri> = Vec::with_capacity(src_tris.len());
                for &v in src_tris {
                    let min = [
                        v[0].x.min(v[1].x).min(v[2].x),
                        v[0].y.min(v[1].y).min(v[2].y),
                        v[0].z.min(v[1].z).min(v[2].z),
                    ];
                    let max = [
                        v[0].x.max(v[1].x).max(v[2].x),
                        v[0].y.max(v[1].y).max(v[2].y),
                        v[0].z.max(v[1].z).max(v[2].z),
                    ];
                    let centroid = [
                        (v[0].x + v[1].x + v[2].x) / 3.0,
                        (v[0].y + v[1].y + v[2].y) / 3.0,
                        (v[0].z + v[1].z + v[2].z) / 3.0,
                    ];
                    dep_tris.push(DepTri {
                        v,
                        min,
                        max,
                        centroid,
                    });
                }

                let mut nodes = Vec::new();
                if !dep_tris.is_empty() {
                    let n = dep_tris.len();
                    nodes.reserve(n * 2);
                    nodes.push(DepBvhNode {
                        min: [0.0; 3],
                        max: [0.0; 3],
                        first_or_left: 0,
                        count: n as u32,
                    });
                    subdivide_dep_bvh(&mut dep_tris, &mut nodes, 0, 0, n);
                }

                let exp_min = [
                    b.min.x - spec.radius,
                    b.min.y - spec.radius,
                    b.min.z - spec.radius,
                ];
                let exp_max = [
                    b.max.x + spec.radius,
                    b.max.y + spec.radius + spec.above,
                    b.max.z + spec.radius,
                ];
                Self {
                    geom: ResolvedGeom::Surface {
                        tris: dep_tris,
                        nodes,
                    },
                    exp_min,
                    exp_max,
                    coating: spec.coating,
                    radius: spec.radius,
                    amount: spec.amount,
                    above: spec.above,
                    seed_salt: salt,
                }
            }
        }
    }

    #[inline]
    pub fn overlaps_aabb(&self, bmin: [f64; 3], bmax: [f64; 3]) -> bool {
        bmax[0] >= self.exp_min[0]
            && bmin[0] <= self.exp_max[0]
            && bmax[1] >= self.exp_min[1]
            && bmin[1] <= self.exp_max[1]
            && bmax[2] >= self.exp_min[2]
            && bmin[2] <= self.exp_max[2]
    }

    /// Normalized distance in `[0, inf)` where `< 1.0` means strictly inside the deposit reach
    /// (radius spherically below/sideways, extending `above` metres higher upward).
    #[inline]
    pub fn normalized_distance(&self, p: Vec3) -> f64 {
        if p.x < self.exp_min[0]
            || p.x > self.exp_max[0]
            || p.y < self.exp_min[1]
            || p.y > self.exp_max[1]
            || p.z < self.exp_min[2]
            || p.z > self.exp_max[2]
        {
            return f64::INFINITY;
        }
        let r = self.radius;
        let r_up = r + self.above;
        match &self.geom {
            ResolvedGeom::Point(q) => point_plume_norm_dist(p, *q, r, r_up),
            ResolvedGeom::Surface { tris, nodes } => {
                if nodes.is_empty() {
                    return f64::INFINITY;
                }
                let mut best = 1.0_f64; // anything >= 1.0 is outside reach
                let mut stack = [0_usize; 64];
                let mut sp = 0_usize;
                stack[sp] = 0;
                sp += 1;

                while sp > 0 {
                    sp -= 1;
                    let node = &nodes[stack[sp]];
                    if aabb_plume_norm_dist_sq(p, node.min, node.max, r, r_up) >= best * best {
                        continue;
                    }
                    if node.count > 0 {
                        let s = node.first_or_left as usize;
                        let e = s + node.count as usize;
                        for tri in &tris[s..e] {
                            if aabb_plume_norm_dist_sq(p, tri.min, tri.max, r, r_up) >= best * best
                            {
                                continue;
                            }
                            let d = tri_plume_norm_dist(p, tri.v, r, r_up, self.above);
                            if d < best {
                                best = d;
                                if best <= 1e-6 {
                                    return 0.0;
                                }
                            }
                        }
                    } else {
                        let left = node.first_or_left as usize;
                        if sp + 2 <= 64 {
                            let dl = aabb_plume_norm_dist_sq(
                                p,
                                nodes[left].min,
                                nodes[left].max,
                                r,
                                r_up,
                            );
                            let dr = aabb_plume_norm_dist_sq(
                                p,
                                nodes[left + 1].min,
                                nodes[left + 1].max,
                                r,
                                r_up,
                            );
                            // Push farther child first so nearer child pops first
                            if dl <= dr {
                                if dr < best * best {
                                    stack[sp] = left + 1;
                                    sp += 1;
                                }
                                if dl < best * best {
                                    stack[sp] = left;
                                    sp += 1;
                                }
                            } else {
                                if dl < best * best {
                                    stack[sp] = left;
                                    sp += 1;
                                }
                                if dr < best * best {
                                    stack[sp] = left + 1;
                                    sp += 1;
                                }
                            }
                        }
                    }
                }
                if best < 1.0 {
                    best
                } else {
                    f64::INFINITY
                }
            }
        }
    }

    /// Evaluate deposit coverage alpha in `[0.0, 1.0]` at world position `p`.
    /// Strictly `0.0` outside `radius` / `above`.
    #[inline]
    pub fn eval_alpha(&self, p: Vec3, tile_x: Option<f64>, mat_seed: i64) -> f32 {
        if self.amount <= 1e-6 {
            return 0.0;
        }
        let rn = self.normalized_distance(p);
        if rn >= 1.0 {
            return 0.0;
        }
        let u = (1.0 - rn).clamp(0.0, 1.0);
        if u <= 1e-6 {
            return 0.0;
        }
        let wp = [p.x, p.y, p.z];
        let s = (mat_seed as u64) ^ self.seed_salt;
        let n1 = world_fbm_3d(wp, 16.0, 3, tile_x, s ^ 0x6d01);
        let n2 = world_fbm_3d(wp, 48.0, 2, tile_x, s ^ 0x6d02);
        // Smooth organic breakup that vanishes cleanly to 0 at u == 0 (never bleeds past radius).
        let raw = u * (0.48 + 1.02 * n1) + u * u * 0.30 * n2;
        let fade = smoothstep_f64(0.0, 0.82, raw);
        (fade * self.amount).clamp(0.0, 1.0) as f32
    }
}

fn subdivide_dep_bvh(
    tris: &mut [DepTri],
    nodes: &mut Vec<DepBvhNode>,
    node_idx: usize,
    start: usize,
    end: usize,
) {
    let mut bmin = [f64::INFINITY; 3];
    let mut bmax = [f64::NEG_INFINITY; 3];
    let mut cmin = [f64::INFINITY; 3];
    let mut cmax = [f64::NEG_INFINITY; 3];
    for t in &tris[start..end] {
        for a in 0..3 {
            bmin[a] = bmin[a].min(t.min[a]);
            bmax[a] = bmax[a].max(t.max[a]);
            cmin[a] = cmin[a].min(t.centroid[a]);
            cmax[a] = cmax[a].max(t.centroid[a]);
        }
    }
    nodes[node_idx].min = bmin;
    nodes[node_idx].max = bmax;

    let count = end - start;
    if count <= 4 {
        nodes[node_idx].first_or_left = start as u32;
        nodes[node_idx].count = count as u32;
        return;
    }

    let ext = [cmax[0] - cmin[0], cmax[1] - cmin[1], cmax[2] - cmin[2]];
    let axis = if ext[0] >= ext[1] && ext[0] >= ext[2] {
        0
    } else if ext[1] >= ext[2] {
        1
    } else {
        2
    };
    if ext[axis] <= 1e-8 {
        nodes[node_idx].first_or_left = start as u32;
        nodes[node_idx].count = count as u32;
        return;
    }

    let mid = start + count / 2;
    tris[start..end].select_nth_unstable_by(mid - start, |a, b| {
        a.centroid[axis].total_cmp(&b.centroid[axis])
    });

    let left_idx = nodes.len();
    nodes.push(DepBvhNode {
        min: [0.0; 3],
        max: [0.0; 3],
        first_or_left: 0,
        count: 0,
    });
    nodes.push(DepBvhNode {
        min: [0.0; 3],
        max: [0.0; 3],
        first_or_left: 0,
        count: 0,
    });
    nodes[node_idx].first_or_left = left_idx as u32;
    nodes[node_idx].count = 0;

    subdivide_dep_bvh(tris, nodes, left_idx, start, mid);
    subdivide_dep_bvh(tris, nodes, left_idx + 1, mid, end);
}

#[inline]
fn smoothstep_f64(edge0: f64, edge1: f64, x: f64) -> f64 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn point_plume_norm_dist(p: Vec3, q: Vec3, r: f64, r_up: f64) -> f64 {
    let dx = (p.x - q.x) / r;
    let dz = (p.z - q.z) / r;
    let dy_raw = p.y - q.y;
    let dy = if dy_raw > 0.0 {
        dy_raw / r_up
    } else {
        (-dy_raw) / r
    };
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// Lower bound on `point_plume_norm_dist(p, q)^2` for any `q` in `[bmin, bmax]`.
#[inline]
fn aabb_plume_norm_dist_sq(p: Vec3, bmin: [f64; 3], bmax: [f64; 3], r: f64, r_up: f64) -> f64 {
    let dx = if p.x < bmin[0] {
        (bmin[0] - p.x) / r
    } else if p.x > bmax[0] {
        (p.x - bmax[0]) / r
    } else {
        0.0
    };
    let dz = if p.z < bmin[2] {
        (bmin[2] - p.z) / r
    } else if p.z > bmax[2] {
        (p.z - bmax[2]) / r
    } else {
        0.0
    };
    let dy = if p.y < bmin[1] {
        // p is below the box -> standard radius r
        (bmin[1] - p.y) / r
    } else if p.y > bmax[1] {
        // p is above the box -> plume reach r_up
        (p.y - bmax[1]) / r_up
    } else {
        0.0
    };
    dx * dx + dy * dy + dz * dz
}

/// Closest point on triangle `(a, b, c)` to point `p` (Ericson, Real-Time Collision Detection).
#[inline]
fn closest_point_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let ab = b.sub(a);
    let ac = c.sub(a);
    let ap = p.sub(a);
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }

    let bp = p.sub(b);
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return a.add(ab.scale(v));
    }

    let cp = p.sub(c);
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return a.add(ac.scale(w));
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return b.add(c.sub(b).scale(w));
    }

    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    a.add(ab.scale(v)).add(ac.scale(w))
}

#[inline]
fn tri_plume_norm_dist(p: Vec3, tri: [Vec3; 3], r: f64, r_up: f64, above: f64) -> f64 {
    let q0 = closest_point_on_triangle(p, tri[0], tri[1], tri[2]);
    let mut best = point_plume_norm_dist(p, q0, r, r_up);
    if above > 1e-6 {
        let tri_min_y = tri[0].y.min(tri[1].y).min(tri[2].y);
        if p.y > tri_min_y {
            // Solve exact closest point in Y-compressed space where upward rise scales by r / r_up.
            let sy = r / r_up;
            let a_s = Vec3::new(tri[0].x, (tri[0].y - p.y) * sy, tri[0].z);
            let b_s = Vec3::new(tri[1].x, (tri[1].y - p.y) * sy, tri[1].z);
            let c_s = Vec3::new(tri[2].x, (tri[2].y - p.y) * sy, tri[2].z);
            let p_s = Vec3::new(p.x, 0.0, p.z);
            let q_s = closest_point_on_triangle(p_s, a_s, b_s, c_s);
            let q_world = Vec3::new(q_s.x, p.y + q_s.y / sy, q_s.z);
            let d_s = point_plume_norm_dist(p, q_world, r, r_up);
            if d_s < best {
                best = d_s;
            }
        }
    }
    best
}

// ---------------------------------------------------------------------------
// Scene-wide resolved deposit index for Pass 3 PBR baking
// ---------------------------------------------------------------------------

pub struct SceneDepositIndex {
    /// `per_mesh_mat[mesh_idx][mat_idx]` -> list of resolved deposits for that material.
    per_mesh_mat: Vec<Vec<Vec<ResolvedDeposit>>>,
    has_any: bool,
}

impl SceneDepositIndex {
    pub fn build(scene: &SceneMesh) -> Self {
        let mut per_mesh_mat = Vec::with_capacity(scene.meshes.len());
        let mut has_any = false;
        for pm in &scene.meshes {
            let mut mats = Vec::with_capacity(pm.materials.len());
            for mat in &pm.materials {
                if mat.deposits.is_empty() {
                    mats.push(Vec::new());
                } else {
                    has_any = true;
                    let resolved: Vec<ResolvedDeposit> = mat
                        .deposits
                        .iter()
                        .enumerate()
                        .map(|(di, dep)| ResolvedDeposit::resolve(dep, scene, di))
                        .collect();
                    mats.push(resolved);
                }
            }
            per_mesh_mat.push(mats);
        }
        Self {
            per_mesh_mat,
            has_any,
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        !self.has_any
    }

    #[inline]
    pub fn deposits_for(&self, mesh_idx: usize, pm: &PartMesh, tri_idx: usize) -> &[ResolvedDeposit] {
        if !self.has_any {
            return &[];
        }
        let mat_idx = if !pm.tri_material.is_empty() {
            match pm.tri_material.get(tri_idx).copied().flatten() {
                Some(idx) => idx,
                None => return &[],
            }
        } else if !pm.materials.is_empty() {
            0
        } else {
            return &[];
        };
        self.per_mesh_mat
            .get(mesh_idx)
            .and_then(|v| v.get(mat_idx))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

/// Representative deposit linear RGB colour (also used for flat-style vertex-colour tinting).
#[inline]
pub fn deposit_coating_color(coating: CoatingKind, fine_noise: f32) -> [f32; 3] {
    let hex_lin = |r: u8, g: u8, b: u8| {
        [
            srgb_u8_to_linear(r),
            srgb_u8_to_linear(g),
            srgb_u8_to_linear(b),
        ]
    };
    let lerp_rgb = |a: [f32; 3], b: [f32; 3], t: f32| {
        let t = t.clamp(0.0, 1.0);
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ]
    };
    match coating {
        CoatingKind::Soot => lerp_rgb(hex_lin(20, 18, 17), hex_lin(42, 38, 36), fine_noise),
        CoatingKind::Rust => lerp_rgb(
            hex_lin(78, 36, 18),
            hex_lin(154, 74, 34),
            (0.35 + 0.65 * fine_noise).clamp(0.0, 1.0),
        ),
        CoatingKind::Verdigris => lerp_rgb(hex_lin(58, 108, 94), hex_lin(116, 174, 152), fine_noise),
        CoatingKind::Blacking => lerp_rgb(hex_lin(38, 40, 44), hex_lin(54, 56, 60), fine_noise),
        CoatingKind::Paint => lerp_rgb(hex_lin(156, 54, 42), hex_lin(178, 66, 52), fine_noise),
        CoatingKind::Enamel => lerp_rgb(hex_lin(206, 202, 190), hex_lin(222, 218, 206), fine_noise),
        CoatingKind::Varnish => lerp_rgb(hex_lin(120, 88, 56), hex_lin(142, 106, 68), fine_noise),
        CoatingKind::Lacquer => lerp_rgb(hex_lin(136, 104, 70), hex_lin(160, 126, 88), fine_noise),
    }
}

/// Apply all localized deposits onto a baked PBR texel sample.
pub fn apply_deposits_to_pbr_sample(
    sample: &mut PbrSample,
    deposits: &[ResolvedDeposit],
    pos: Vec3,
    tile_x: Option<f64>,
    mat_seed: i64,
) {
    if deposits.is_empty() {
        return;
    }
    let wp = [pos.x, pos.y, pos.z];
    for dep in deposits {
        let alpha = dep.eval_alpha(pos, tile_x, mat_seed);
        if alpha <= 1e-4 {
            continue;
        }
        let s = (mat_seed as u64) ^ dep.seed_salt;
        let fine = world_fbm_3d(wp, 36.0, 2, tile_x, s ^ 0x3311) as f32;
        let coarse = world_fbm_3d(wp, 12.0, 2, tile_x, s ^ 0x3322) as f32;

        let dep_col = deposit_coating_color(dep.coating, fine);
        let (dep_rough, dep_metal, dep_bump) = match dep.coating {
            CoatingKind::Soot => ((0.93 + 0.05 * fine).clamp(0.88, 0.99), 0.0_f32, 0.16_f32),
            CoatingKind::Rust => ((0.86 + 0.10 * fine).clamp(0.78, 0.97), 0.0_f32, 0.36_f32),
            CoatingKind::Verdigris => ((0.82 + 0.10 * fine).clamp(0.74, 0.94), 0.0_f32, 0.26_f32),
            CoatingKind::Blacking => ((0.44 + 0.12 * fine).clamp(0.34, 0.62), 0.22_f32, 0.08_f32),
            CoatingKind::Paint => ((0.45 + 0.10 * fine).clamp(0.34, 0.62), 0.0_f32, 0.08_f32),
            CoatingKind::Enamel => ((0.18 + 0.06 * fine).clamp(0.10, 0.28), 0.0_f32, 0.04_f32),
            CoatingKind::Varnish => ((0.18 + 0.08 * fine).clamp(0.12, 0.30), 0.0_f32, 0.04_f32),
            CoatingKind::Lacquer => ((0.06 + 0.04 * fine).clamp(0.04, 0.14), 0.0_f32, 0.02_f32),
        };

        for ch in 0..3 {
            sample.base_color[ch] =
                (sample.base_color[ch] * (1.0 - alpha) + dep_col[ch] * alpha).clamp(0.0, 1.0);
        }
        sample.roughness = (sample.roughness + (dep_rough - sample.roughness) * alpha).clamp(0.04, 1.0);
        sample.metalness = (sample.metalness + (dep_metal - sample.metalness) * alpha).clamp(0.0, 1.0);

        if dep_bump > 0.01 && alpha > 0.01 {
            let bx = (coarse - 0.5) * dep_bump * alpha;
            let by = (fine - 0.5) * dep_bump * alpha;
            let nx = sample.micro_normal[0] + bx;
            let ny = sample.micro_normal[1] + by;
            let nz = sample.micro_normal[2];
            let nl = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
            sample.micro_normal = [nx / nl, ny / nl, nz / nl];
        }
    }
}

// ---------------------------------------------------------------------------
// Flat-style and Toon-style vertex-colour tinting for `mw.near` deposits
// ---------------------------------------------------------------------------

/// Apply localized deposits as per-vertex `COLOR_0` tints in `flat` style.
/// No-op (leaves `scene` untouched byte-for-byte) when no material in `scene` declares deposits.
pub fn apply_flat_deposits_to_scene(scene: &mut SceneMesh) {
    apply_deposits_to_scene_internal(scene, false);
}

/// Apply localized deposits as flat quantized cartoon colour bands (`COLOR_0`) in `toon` style.
/// No-op (leaves `scene` untouched byte-for-byte) when no material in `scene` declares deposits.
pub fn apply_toon_deposits_to_scene(scene: &mut SceneMesh) {
    apply_deposits_to_scene_internal(scene, true);
}

fn apply_deposits_to_scene_internal(scene: &mut SceneMesh, toon_banded: bool) {
    let has_any = scene
        .meshes
        .iter()
        .any(|pm| pm.materials.iter().any(|m| !m.deposits.is_empty()));
    if !has_any {
        return;
    }

    let index = SceneDepositIndex::build(scene);
    let tile_x = scene.tile;

    for mi in 0..scene.meshes.len() {
        let pm = &scene.meshes[mi];
        let mesh_has_deps = pm.materials.iter().any(|m| !m.deposits.is_empty());
        if !mesh_has_deps {
            continue;
        }

        let has_tri_mat = !pm.tri_material.is_empty();
        let has_cover_blend = pm.tri_cover_blend.len() == pm.triangles.len() && !pm.tri_cover_blend.is_empty();
        let is_skinned = pm.skin_data.is_some();
        let mut new_tris: Vec<Triangle> = Vec::with_capacity(pm.triangles.len());
        let mut new_tri_mat: Vec<Option<usize>> = if has_tri_mat {
            Vec::with_capacity(pm.tri_material.len())
        } else {
            Vec::new()
        };
        let mut new_tri_cover: Vec<([f32; 3], [[f32; 3]; 3])> = if has_cover_blend {
            Vec::with_capacity(pm.tri_cover_blend.len())
        } else {
            Vec::new()
        };

        for (ti, &tri) in pm.triangles.iter().enumerate() {
            let deps = index.deposits_for(mi, pm, ti);
            let mat_opt = pm.triangle_material(ti);
            let mat_idx_opt = if has_tri_mat {
                pm.tri_material.get(ti).copied().flatten()
            } else {
                None
            };
            let cover_opt = if has_cover_blend {
                pm.tri_cover_blend.get(ti).copied()
            } else {
                None
            };

            if deps.is_empty() {
                new_tris.push(tri);
                if has_tri_mat {
                    new_tri_mat.push(mat_idx_opt);
                }
                if let Some(cb) = cover_opt {
                    new_tri_cover.push(cb);
                }
                continue;
            }

            let tmin = [
                tri.v[0].x.min(tri.v[1].x).min(tri.v[2].x),
                tri.v[0].y.min(tri.v[1].y).min(tri.v[2].y),
                tri.v[0].z.min(tri.v[1].z).min(tri.v[2].z),
            ];
            let tmax = [
                tri.v[0].x.max(tri.v[1].x).max(tri.v[2].x),
                tri.v[0].y.max(tri.v[1].y).max(tri.v[2].y),
                tri.v[0].z.max(tri.v[1].z).max(tri.v[2].z),
            ];
            let overlaps = deps.iter().any(|d| d.overlaps_aabb(tmin, tmax));
            if !overlaps {
                new_tris.push(tri);
                if has_tri_mat {
                    new_tri_mat.push(mat_idx_opt);
                }
                if let Some(cb) = cover_opt {
                    new_tri_cover.push(cb);
                }
                continue;
            }

            let min_radius = deps
                .iter()
                .filter(|d| d.overlaps_aabb(tmin, tmax))
                .map(|d| d.radius)
                .fold(f64::INFINITY, f64::min);
            let max_edge = (min_radius * 0.45).clamp(0.025, 0.12);
            let mat_seed = mat_opt.map_or(0, |m| m.seed);
            let base_lin = if toon_banded {
                crate::toon::part_triangle_toon_base_linear(pm, ti)
            } else {
                pm.colors[tri.color_idx].to_linear_rgb()
            };

            let mut sub_tris: Vec<(Triangle, Option<([f32; 3], [[f32; 3]; 3])>)> = Vec::new();
            if is_skinned {
                // Keep skinned triangle indices 1:1 with `skin_data.tri_joints`.
                sub_tris.push((tri, cover_opt));
            } else {
                subdivide_tri_for_flat_deposit(tri, cover_opt, deps, max_edge, 0, &mut sub_tris);
            }

            if toon_banded && !is_skinned {
                // Slice 11b: cut every triangle along the bands' boundaries and give each piece its
                // band's flat strength, so deposits read as hard bands, not soft smudges (skinned
                // triangles stay whole, one for one with their joints).
                const LEVELS: [f32; 3] = [0.0, 0.45, 0.88];
                for (st, st_cover) in sub_tris {
                    let fields: Vec<[f64; 3]> = deps
                        .iter()
                        .map(|d| {
                            [
                                d.eval_alpha(st.v[0], tile_x, mat_seed) as f64,
                                d.eval_alpha(st.v[1], tile_x, mat_seed) as f64,
                                d.eval_alpha(st.v[2], tile_x, mat_seed) as f64,
                            ]
                        })
                        .collect();
                    for (piece, bands) in crate::toon_bands::band_pieces(&fields, &[0.18, 0.52]) {
                        for corners in crate::toon_bands::fan(&piece) {
                            let (mut pt, pc) = crate::toon_bands::sub_triangle(&st, st_cover, corners);
                            if bands.iter().any(|&b| b > 0) {
                                let mut vcs = pt.vertex_colors.unwrap_or([base_lin, base_lin, base_lin]);
                                for (dep, &b) in deps.iter().zip(&bands) {
                                    let a = LEVELS[b.min(2)];
                                    if a <= 1e-4 {
                                        continue;
                                    }
                                    let dc = deposit_coating_color(dep.coating, 0.5_f32);
                                    for vc in &mut vcs {
                                        for ch in 0..3 {
                                            vc[ch] = (vc[ch] * (1.0 - a) + dc[ch] * a).clamp(0.0, 1.0);
                                        }
                                    }
                                }
                                pt.vertex_colors = Some(vcs);
                            }
                            new_tris.push(pt);
                            if has_tri_mat {
                                new_tri_mat.push(mat_idx_opt);
                            }
                            if let Some(cb) = pc {
                                new_tri_cover.push(cb);
                            }
                        }
                    }
                }
                continue;
            }
            for (mut st, st_cover) in sub_tris {
                let mut vcs = st.vertex_colors.unwrap_or([base_lin, base_lin, base_lin]);
                let mut touched = st.vertex_colors.is_some();
                for k in 0..3 {
                    let vp = st.v[k];
                    for dep in deps {
                        let raw_a = dep.eval_alpha(vp, tile_x, mat_seed);
                        let a = if toon_banded {
                            if raw_a < 0.18 {
                                0.0
                            } else if raw_a < 0.52 {
                                0.45
                            } else {
                                0.88
                            }
                        } else {
                            raw_a
                        };
                        if a > 1e-4 {
                            let fine = if toon_banded {
                                0.5_f32
                            } else {
                                let s = (mat_seed as u64) ^ dep.seed_salt;
                                world_fbm_3d([vp.x, vp.y, vp.z], 36.0, 2, tile_x, s ^ 0x3311)
                                    as f32
                            };
                            let dc = deposit_coating_color(dep.coating, fine);
                            for ch in 0..3 {
                                vcs[k][ch] = (vcs[k][ch] * (1.0 - a) + dc[ch] * a).clamp(0.0, 1.0);
                            }
                            touched = true;
                        }
                    }
                }
                if touched {
                    st.vertex_colors = Some(vcs);
                }
                new_tris.push(st);
                if has_tri_mat {
                    new_tri_mat.push(mat_idx_opt);
                }
                if let Some(cb) = st_cover {
                    new_tri_cover.push(cb);
                }
            }
        }

        let pm_mut = &mut scene.meshes[mi];
        pm_mut.triangles = new_tris;
        if has_tri_mat {
            pm_mut.tri_material = new_tri_mat;
        }
        if has_cover_blend {
            pm_mut.tri_cover_blend = new_tri_cover;
        }
    }
}

fn subdivide_tri_for_flat_deposit(
    tri: Triangle,
    cover: Option<([f32; 3], [[f32; 3]; 3])>,
    deps: &[ResolvedDeposit],
    max_edge: f64,
    depth: u32,
    out: &mut Vec<(Triangle, Option<([f32; 3], [[f32; 3]; 3])>)>,
) {
    const MAX_DEPTH: u32 = 3;
    if depth >= MAX_DEPTH {
        out.push((tri, cover));
        return;
    }
    let tmin = [
        tri.v[0].x.min(tri.v[1].x).min(tri.v[2].x),
        tri.v[0].y.min(tri.v[1].y).min(tri.v[2].y),
        tri.v[0].z.min(tri.v[1].z).min(tri.v[2].z),
    ];
    let tmax = [
        tri.v[0].x.max(tri.v[1].x).max(tri.v[2].x),
        tri.v[0].y.max(tri.v[1].y).max(tri.v[2].y),
        tri.v[0].z.max(tri.v[1].z).max(tri.v[2].z),
    ];
    if !deps.iter().any(|d| d.overlaps_aabb(tmin, tmax)) {
        out.push((tri, cover));
        return;
    }

    let l01 = tri.v[1].sub(tri.v[0]).length();
    let l12 = tri.v[2].sub(tri.v[1]).length();
    let l20 = tri.v[0].sub(tri.v[2]).length();
    if l01.max(l12).max(l20) <= max_edge {
        out.push((tri, cover));
        return;
    }

    let mid_v = |a: Vec3, b: Vec3| a.add(b).scale(0.5);
    let mid_n = |a: Vec3, b: Vec3| a.add(b).normalize();
    let mid_uv = |a: [f64; 2], b: [f64; 2]| [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])];
    let mid_c = |a: [f32; 3], b: [f32; 3]| {
        [
            0.5 * (a[0] + b[0]),
            0.5 * (a[1] + b[1]),
            0.5 * (a[2] + b[2]),
        ]
    };

    let v01 = mid_v(tri.v[0], tri.v[1]);
    let v12 = mid_v(tri.v[1], tri.v[2]);
    let v20 = mid_v(tri.v[2], tri.v[0]);

    let n01 = mid_n(tri.v_normals[0], tri.v_normals[1]);
    let n12 = mid_n(tri.v_normals[1], tri.v_normals[2]);
    let n20 = mid_n(tri.v_normals[2], tri.v_normals[0]);

    let uv01 = mid_uv(tri.uv[0], tri.uv[1]);
    let uv12 = mid_uv(tri.uv[1], tri.uv[2]);
    let uv20 = mid_uv(tri.uv[2], tri.uv[0]);

    let vc = tri.vertex_colors;
    let c01 = vc.map(|c| mid_c(c[0], c[1]));
    let c12 = vc.map(|c| mid_c(c[1], c[2]));
    let c20 = vc.map(|c| mid_c(c[2], c[0]));

    let child_covers: [Option<([f32; 3], [[f32; 3]; 3])>; 4] = match cover {
        Some((cw, cc)) => {
            let w01 = 0.5 * (cw[0] + cw[1]);
            let w12 = 0.5 * (cw[1] + cw[2]);
            let w20 = 0.5 * (cw[2] + cw[0]);
            let cc01 = mid_c(cc[0], cc[1]);
            let cc12 = mid_c(cc[1], cc[2]);
            let cc20 = mid_c(cc[2], cc[0]);
            [
                Some(([cw[0], w01, w20], [cc[0], cc01, cc20])),
                Some(([w01, cw[1], w12], [cc01, cc[1], cc12])),
                Some(([w20, w12, cw[2]], [cc20, cc12, cc[2]])),
                Some(([w01, w12, w20], [cc01, cc12, cc20])),
            ]
        }
        None => [None, None, None, None],
    };

    let children = [
        Triangle {
            v: [tri.v[0], v01, v20],
            v_normals: [tri.v_normals[0], n01, n20],
            uv: [tri.uv[0], uv01, uv20],
            vertex_colors: vc.map(|c| [c[0], c01.unwrap(), c20.unwrap()]),
            ..tri
        },
        Triangle {
            v: [v01, tri.v[1], v12],
            v_normals: [n01, tri.v_normals[1], n12],
            uv: [uv01, tri.uv[1], uv12],
            vertex_colors: vc.map(|c| [c01.unwrap(), c[1], c12.unwrap()]),
            ..tri
        },
        Triangle {
            v: [v20, v12, tri.v[2]],
            v_normals: [n20, n12, tri.v_normals[2]],
            uv: [uv20, uv12, tri.uv[2]],
            vertex_colors: vc.map(|c| [c20.unwrap(), c12.unwrap(), c[2]]),
            ..tri
        },
        Triangle {
            v: [v01, v12, v20],
            v_normals: [n01, n12, n20],
            uv: [uv01, uv12, uv20],
            vertex_colors: vc.map(|_| [c01.unwrap(), c12.unwrap(), c20.unwrap()]),
            ..tri
        },
    ];

    for (ch, cb) in children.into_iter().zip(child_covers) {
        subdivide_tri_for_flat_deposit(ch, cb, deps, max_edge, depth + 1, out);
    }
}
