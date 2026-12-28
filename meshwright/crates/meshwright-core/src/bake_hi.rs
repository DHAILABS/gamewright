use std::collections::HashMap;
use std::f64::consts::PI;

use crate::math::{point_triangle_dist_sq, Vec3};
use crate::rock::quantize_pos;
use crate::scene::PartMesh;

const HI_AO_RAYS: usize = 6;

#[derive(Clone, Copy)]
struct HiTri {
    v0: [f32; 3],
    e1: [f32; 3],
    e2: [f32; 3],
    n0: [f32; 3],
    n1: [f32; 3],
    n2: [f32; 3],
    face_n: [f32; 3],
    min: [f32; 3],
    max: [f32; 3],
    centroid: [f32; 3],
}

#[derive(Clone, Copy)]
struct HiNode {
    min: [f32; 3],
    max: [f32; 3],
    first_or_left: u32,
    count: u32,
}

/// Closest front-facing surface hit on a high-detail bake source mesh.
#[derive(Debug, Clone, Copy)]
pub struct HiHit {
    pub pos: Vec3,
    pub normal: Vec3,
    pub face_normal: Vec3,
}

/// Per-part exploded BVH built solely from one part's high-detail `PartMesh`,
/// guaranteeing neighboring scene parts never bleed into its baked normal or occlusion maps.
pub struct HiPartBvh {
    tris: Vec<HiTri>,
    nodes: Vec<HiNode>,
    is_smooth: bool,
    pub max_ray_dist: f32,
    /// Tight lateral search radius (1.8% of part diagonal) for grazing edge-tip texels.
    edge_snap_dist: f64,
    /// Continuous welded vertex normals on the low-poly mesh (eliminates corner blind wedges).
    low_cage_normals: Vec<[Vec3; 3]>,
}

impl HiPartBvh {
    pub fn build(low_pm: &PartMesh, hi_pm: &PartMesh) -> Self {
        let low_diag = low_pm
            .bounds
            .max
            .sub(low_pm.bounds.min)
            .length()
            .max(0.05);
        let max_ray_dist = (low_diag * 0.22).clamp(0.04, 0.48) as f32;
        let edge_snap_dist = (low_diag * 0.045).clamp(0.010, 0.075);

        // Precompute continuous welded cage normals on `low_pm`.
        let mut weld_n: HashMap<(i64, i64, i64), Vec3> =
            HashMap::with_capacity(low_pm.triangles.len());
        for tri in &low_pm.triangles {
            let w = tri.v[1].sub(tri.v[0]).cross(tri.v[2].sub(tri.v[0]));
            for &v in &tri.v {
                weld_n
                    .entry(quantize_pos(v))
                    .and_modify(|acc| *acc = acc.add(w))
                    .or_insert(w);
            }
        }
        let low_cage_normals: Vec<[Vec3; 3]> = low_pm
            .triangles
            .iter()
            .map(|tri| {
                tri.v.map(|v| {
                    let acc = weld_n.get(&quantize_pos(v)).copied().unwrap_or(tri.normal);
                    if acc.length_sq() > 1e-18 {
                        acc.normalize()
                    } else {
                        tri.normal
                    }
                })
            })
            .collect();

        let mut tris = Vec::with_capacity(hi_pm.triangles.len());
        for tri in &hi_pm.triangles {
            let v0 = [tri.v[0].x as f32, tri.v[0].y as f32, tri.v[0].z as f32];
            let v1 = [tri.v[1].x as f32, tri.v[1].y as f32, tri.v[1].z as f32];
            let v2 = [tri.v[2].x as f32, tri.v[2].y as f32, tri.v[2].z as f32];
            let e1 = [v1[0] - v0[0], v1[1] - v0[1], v1[2] - v0[2]];
            let e2 = [v2[0] - v0[0], v2[1] - v0[1], v2[2] - v0[2]];
            let face_n = [
                tri.normal.x as f32,
                tri.normal.y as f32,
                tri.normal.z as f32,
            ];
            let n0 = [
                tri.v_normals[0].x as f32,
                tri.v_normals[0].y as f32,
                tri.v_normals[0].z as f32,
            ];
            let n1 = [
                tri.v_normals[1].x as f32,
                tri.v_normals[1].y as f32,
                tri.v_normals[1].z as f32,
            ];
            let n2 = [
                tri.v_normals[2].x as f32,
                tri.v_normals[2].y as f32,
                tri.v_normals[2].z as f32,
            ];
            let min = [
                v0[0].min(v1[0]).min(v2[0]),
                v0[1].min(v1[1]).min(v2[1]),
                v0[2].min(v1[2]).min(v2[2]),
            ];
            let max = [
                v0[0].max(v1[0]).max(v2[0]),
                v0[1].max(v1[1]).max(v2[1]),
                v0[2].max(v1[2]).max(v2[2]),
            ];
            let centroid = [
                (v0[0] + v1[0] + v2[0]) * (1.0 / 3.0),
                (v0[1] + v1[1] + v2[1]) * (1.0 / 3.0),
                (v0[2] + v1[2] + v2[2]) * (1.0 / 3.0),
            ];
            tris.push(HiTri {
                v0,
                e1,
                e2,
                n0,
                n1,
                n2,
                face_n,
                min,
                max,
                centroid,
            });
        }

        let mut bvh = Self {
            tris,
            nodes: Vec::new(),
            is_smooth: hi_pm.is_smooth,
            max_ray_dist,
            edge_snap_dist,
            low_cage_normals,
        };
        if !bvh.tris.is_empty() {
            let n = bvh.tris.len();
            bvh.nodes.reserve(n * 2);
            bvh.nodes.push(HiNode {
                min: [0.0; 3],
                max: [0.0; 3],
                first_or_left: 0,
                count: n as u32,
            });
            bvh.subdivide(0, 0, n);
        }
        bvh
    }

    fn subdivide(&mut self, node_idx: usize, start: usize, end: usize) {
        let mut bmin = [f32::INFINITY; 3];
        let mut bmax = [f32::NEG_INFINITY; 3];
        let mut cmin = [f32::INFINITY; 3];
        let mut cmax = [f32::NEG_INFINITY; 3];
        for t in &self.tris[start..end] {
            for a in 0..3 {
                bmin[a] = bmin[a].min(t.min[a]);
                bmax[a] = bmax[a].max(t.max[a]);
                cmin[a] = cmin[a].min(t.centroid[a]);
                cmax[a] = cmax[a].max(t.centroid[a]);
            }
        }
        self.nodes[node_idx].min = bmin;
        self.nodes[node_idx].max = bmax;

        let count = end - start;
        if count <= 4 {
            self.nodes[node_idx].first_or_left = start as u32;
            self.nodes[node_idx].count = count as u32;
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
        if ext[axis] <= 1e-6 {
            self.nodes[node_idx].first_or_left = start as u32;
            self.nodes[node_idx].count = count as u32;
            return;
        }

        let mid = start + count / 2;
        self.tris[start..end].select_nth_unstable_by(mid - start, |a, b| {
            a.centroid[axis].total_cmp(&b.centroid[axis])
        });

        let left_idx = self.nodes.len();
        self.nodes.push(HiNode {
            min: [0.0; 3],
            max: [0.0; 3],
            first_or_left: 0,
            count: 0,
        });
        self.nodes.push(HiNode {
            min: [0.0; 3],
            max: [0.0; 3],
            first_or_left: 0,
            count: 0,
        });
        self.nodes[node_idx].first_or_left = left_idx as u32;
        self.nodes[node_idx].count = 0;

        self.subdivide(left_idx, start, mid);
        self.subdivide(left_idx + 1, mid, end);
    }

    /// Cast a bi-directional cage ray from a low-poly texel `(pos, n_shade, n_face)` onto this
    /// part's exploded high-detail mesh, falling back to the continuous welded cage normal at
    /// sharp corners so edges have no blind wedges, returning `None` on genuine miss.
    pub fn cast_surface(
        &self,
        pos: Vec3,
        n_shade: Vec3,
        n_face: Vec3,
        tri_idx: usize,
        bary: [f32; 3],
    ) -> Option<HiHit> {
        if let Some(hit) = self.cast_along(pos, n_shade) {
            return Some(hit);
        }
        if n_shade.dot(n_face) < 0.999 {
            if let Some(hit) = self.cast_along(pos, n_face) {
                return Some(hit);
            }
        }
        let mut best_dir = n_shade;
        if let Some(cn) = self.low_cage_normals.get(tri_idx) {
            let cage_raw = cn[0]
                .scale(bary[0] as f64)
                .add(cn[1].scale(bary[1] as f64))
                .add(cn[2].scale(bary[2] as f64));
            if cage_raw.length_sq() > 1e-12 {
                let n_cage = cage_raw.normalize();
                best_dir = n_cage;
                if let Some(hit) = self.cast_along(pos, n_cage) {
                    if hit.normal.dot(n_face) > 0.15 {
                        return Some(hit);
                    }
                }
            }
        }
        // Tight local closest-surface fallback for boundary texels at serrated ridge tips where
        // simplification shifted a corner by ~1-2 mm laterally past `high`. Genuine misalignments
        // or holes exceed `edge_snap_dist` and still report `bake_miss`.
        self.closest_surface_within(pos, best_dir, n_face, self.edge_snap_dist)
    }

    fn closest_surface_within(
        &self,
        pos: Vec3,
        ref_n: Vec3,
        face_n: Vec3,
        max_dist: f64,
    ) -> Option<HiHit> {
        if self.nodes.is_empty() {
            return None;
        }
        let px = pos.x as f32;
        let py = pos.y as f32;
        let pz = pos.z as f32;
        let mut best_d2 = max_dist * max_dist;
        let mut best_hit: Option<HiHit> = None;
        let mut fallback_d2 = max_dist * max_dist;
        let mut fallback_hit: Option<HiHit> = None;

        let mut stack = [0_usize; 64];
        let mut sp = 0_usize;
        stack[sp] = 0;
        sp += 1;

        while sp > 0 {
            sp -= 1;
            let node = &self.nodes[stack[sp]];
            let dx = if px < node.min[0] {
                node.min[0] - px
            } else if px > node.max[0] {
                px - node.max[0]
            } else {
                0.0
            };
            let dy = if py < node.min[1] {
                node.min[1] - py
            } else if py > node.max[1] {
                py - node.max[1]
            } else {
                0.0
            };
            let dz = if pz < node.min[2] {
                node.min[2] - pz
            } else if pz > node.max[2] {
                pz - node.max[2]
            } else {
                0.0
            };
            let prune_d2 = if best_hit.is_some() { best_d2 } else { fallback_d2 };
            if ((dx * dx + dy * dy + dz * dz) as f64) > prune_d2 {
                continue;
            }
            if node.count > 0 {
                let s = node.first_or_left as usize;
                let e = s + node.count as usize;
                for tri in &self.tris[s..e] {
                    let a = Vec3::new(tri.v0[0] as f64, tri.v0[1] as f64, tri.v0[2] as f64);
                    let b = Vec3::new(
                        (tri.v0[0] + tri.e1[0]) as f64,
                        (tri.v0[1] + tri.e1[1]) as f64,
                        (tri.v0[2] + tri.e1[2]) as f64,
                    );
                    let c = Vec3::new(
                        (tri.v0[0] + tri.e2[0]) as f64,
                        (tri.v0[1] + tri.e2[1]) as f64,
                        (tri.v0[2] + tri.e2[2]) as f64,
                    );
                    let d2 = point_triangle_dist_sq(pos, a, b, c);
                    if d2 < prune_d2 {
                        let (cp, bw, bu, bv) = closest_point_on_tri_bary(pos, a, b, c);
                        let fn_vec = Vec3::new(
                            tri.face_n[0] as f64,
                            tri.face_n[1] as f64,
                            tri.face_n[2] as f64,
                        )
                        .normalize();
                        let hn = if self.is_smooth {
                            Vec3::new(
                                tri.n0[0] as f64 * bw + tri.n1[0] as f64 * bu + tri.n2[0] as f64 * bv,
                                tri.n0[1] as f64 * bw + tri.n1[1] as f64 * bu + tri.n2[1] as f64 * bv,
                                tri.n0[2] as f64 * bw + tri.n1[2] as f64 * bu + tri.n2[2] as f64 * bv,
                            )
                            .normalize()
                        } else {
                            fn_vec
                        };
                        let dot_ref = hn.dot(ref_n);
                        if d2 < best_d2 && dot_ref > 0.10 && hn.dot(face_n) > -0.15 {
                            best_d2 = d2;
                            best_hit = Some(HiHit {
                                pos: cp,
                                normal: hn,
                                face_normal: fn_vec,
                            });
                        } else if best_hit.is_none() && d2 < fallback_d2 && dot_ref > -0.35 {
                            fallback_d2 = d2;
                            fallback_hit = Some(HiHit {
                                pos: cp,
                                normal: hn,
                                face_normal: fn_vec,
                            });
                        }
                    }
                }
            } else {
                let left = node.first_or_left as usize;
                if sp + 2 <= 64 {
                    stack[sp] = left;
                    stack[sp + 1] = left + 1;
                    sp += 2;
                }
            }
        }
        best_hit.or(fallback_hit)
    }

    fn cast_along(&self, pos: Vec3, ray_n: Vec3) -> Option<HiHit> {
        if self.nodes.is_empty() {
            return None;
        }
        let max_d = self.max_ray_dist;
        let orig = [
            (pos.x as f32) + (ray_n.x as f32) * max_d,
            (pos.y as f32) + (ray_n.y as f32) * max_d,
            (pos.z as f32) + (ray_n.z as f32) * max_d,
        ];
        let dir = [-(ray_n.x as f32), -(ray_n.y as f32), -(ray_n.z as f32)];
        let rn = [ray_n.x as f32, ray_n.y as f32, ray_n.z as f32];
        let t_limit = 2.0 * max_d;

        let inv_dir = [
            if dir[0].abs() > 1e-12 { 1.0 / dir[0] } else { 1e12 },
            if dir[1].abs() > 1e-12 { 1.0 / dir[1] } else { 1e12 },
            if dir[2].abs() > 1e-12 { 1.0 / dir[2] } else { 1e12 },
        ];

        let mut best_dist = f32::INFINITY;
        let mut best_facing = -1.0_f32;
        let mut best_hit: Option<HiHit> = None;

        let mut stack = [0_usize; 64];
        let mut sp = 0_usize;
        stack[sp] = 0;
        sp += 1;

        while sp > 0 {
            sp -= 1;
            let node = &self.nodes[stack[sp]];
            if !ray_aabb_hit(orig, inv_dir, node.min, node.max, 0.0, t_limit) {
                continue;
            }
            if node.count > 0 {
                let s = node.first_or_left as usize;
                let e = s + node.count as usize;
                for tri in &self.tris[s..e] {
                    if let Some((t, u, v)) = ray_tri_hit_uv(orig, dir, tri, 0.0, t_limit) {
                        let dist_from_p = (t - max_d).abs();
                        if dist_from_p > best_dist + 2e-4 {
                            continue;
                        }
                        let w = 1.0 - u - v;
                        let hn = if self.is_smooth {
                            let nx = tri.n0[0] * w + tri.n1[0] * u + tri.n2[0] * v;
                            let ny = tri.n0[1] * w + tri.n1[1] * u + tri.n2[1] * v;
                            let nz = tri.n0[2] * w + tri.n1[2] * u + tri.n2[2] * v;
                            let l = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
                            [nx / l, ny / l, nz / l]
                        } else {
                            tri.face_n
                        };
                        let facing = hn[0] * rn[0] + hn[1] * rn[1] + hn[2] * rn[2];
                        if facing <= 0.25 {
                            continue;
                        }
                        // Prefer strictly closer hit; break coincident-edge ties (< 0.2 mm) by
                        // best normal alignment so an adjacent tilted facet never steals the hit.
                        let is_better = if (dist_from_p - best_dist).abs() <= 2e-4 {
                            facing > best_facing
                        } else {
                            dist_from_p < best_dist
                        };
                        if !is_better {
                            continue;
                        }
                        best_dist = dist_from_p;
                        best_facing = facing;
                        let hp = Vec3::new(
                            (orig[0] + dir[0] * t) as f64,
                            (orig[1] + dir[1] * t) as f64,
                            (orig[2] + dir[2] * t) as f64,
                        );
                        best_hit = Some(HiHit {
                            pos: hp,
                            normal: Vec3::new(hn[0] as f64, hn[1] as f64, hn[2] as f64).normalize(),
                            face_normal: Vec3::new(
                                tri.face_n[0] as f64,
                                tri.face_n[1] as f64,
                                tri.face_n[2] as f64,
                            )
                            .normalize(),
                        });
                    }
                }
            } else {
                let left = node.first_or_left as usize;
                if sp + 2 <= 64 {
                    stack[sp] = left;
                    stack[sp + 1] = left + 1;
                    sp += 2;
                }
            }
        }

        best_hit
    }

    /// Trace 6 cosine-weighted hemisphere rays against this part's high-detail BVH for fine
    /// self-occlusion in crevices, flutes, and cracks, offsetting safely along `face_normal` so
    /// smooth/flat facets never self-shadow along triangle edges.
    pub fn compute_ao(
        &self,
        pos: Vec3,
        normal: Vec3,
        face_normal: Vec3,
        ao_radius: f32,
        rot_angle: f64,
    ) -> f32 {
        let up = if normal.y.abs() < 0.9 {
            Vec3::new(0.0, 1.0, 0.0)
        } else {
            Vec3::new(1.0, 0.0, 0.0)
        };
        let t = up.cross(normal).normalize();
        let b = normal.cross(t).normalize();
        let orig = [
            (pos.x + face_normal.x * 0.003) as f32,
            (pos.y + face_normal.y * 0.003) as f32,
            (pos.z + face_normal.z * 0.003) as f32,
        ];

        let mut occ = 0.0_f32;
        for i in 0..HI_AO_RAYS {
            // Keep hemisphere rays cleanly above the grazing plane (u1 in [0.06, 0.84]) so
            // flat or shallowly bent faces never self-intersect adjacent triangles along edges.
            let u1 = 0.06 + 0.78 * (((i as f64) + 0.5) / (HI_AO_RAYS as f64));
            let r = u1.sqrt();
            let phi = rot_angle + (i as f64) * 2.399_963_229_728_653;
            let lx = r * phi.cos();
            let ly = r * phi.sin();
            let lz = (1.0 - u1).max(0.0).sqrt();

            let mut d = t
                .scale(lx)
                .add(b.scale(ly))
                .add(normal.scale(lz))
                .normalize();
            let fn_dot = d.dot(face_normal);
            if fn_dot < 0.14 {
                d = d.add(face_normal.scale(0.14 - fn_dot)).normalize();
            }
            let dir = [d.x as f32, d.y as f32, d.z as f32];
            let mut hit_t = self.trace_closest(orig, dir, 0.004, ao_radius);
            if dir[1] < -1e-4 && orig[1] > 0.0 {
                let floor_t = -orig[1] / dir[1];
                if floor_t >= 0.004 && floor_t <= ao_radius {
                    hit_t = Some(match hit_t {
                        Some(prev) => prev.min(floor_t),
                        None => floor_t,
                    });
                }
            }
            if let Some(ht) = hit_t {
                let w = 1.0 - (ht / ao_radius).clamp(0.0, 1.0);
                occ += 0.35 + 0.65 * w;
            }
        }
        (1.0 - (occ / (HI_AO_RAYS as f32)) * 0.85).clamp(0.18, 1.0)
    }

    /// Short-range grazing crevice line trace against `high` for `style="painted"` cracks,
    /// ridged valleys, cellular fissures, and fractured flutes.
    pub fn compute_crevice_line(
        &self,
        pos: Vec3,
        normal: Vec3,
        face_normal: Vec3,
        crevice_radius: f32,
        rot_angle: f64,
    ) -> f32 {
        let up = if normal.y.abs() < 0.9 {
            Vec3::new(0.0, 1.0, 0.0)
        } else {
            Vec3::new(1.0, 0.0, 0.0)
        };
        let t = up.cross(normal).normalize();
        let b = normal.cross(t).normalize();
        let orig = [
            (pos.x + face_normal.x * 0.0035) as f32,
            (pos.y + face_normal.y * 0.0035) as f32,
            (pos.z + face_normal.z * 0.0035) as f32,
        ];
        let hi_radius = (crevice_radius * 1.8).clamp(0.024, 0.048);

        // Trace 4 low-angle (14 deg) and 4 mid-angle (24 deg) grazing rays so both shallow
        // ridged stone valleys and deeper cellular/flute cracks catch crisp painted crevice lines
        // without grazing adjacent coplanar/convex triangles.
        const RINGS: [(f64, f64, f64); 2] = [
            (0.9703, 0.2419, 0.0),
            (0.9135, 0.4067, PI * 0.25),
        ];
        let mut best = 0.0_f32;
        for &(cos_el, sin_el, phase) in &RINGS {
            for i in 0..4 {
                let phi = rot_angle + phase + (i as f64) * (0.5 * PI);
                let lx = cos_el * phi.cos();
                let ly = cos_el * phi.sin();
                let lz = sin_el;
                let mut d = t
                    .scale(lx)
                    .add(b.scale(ly))
                    .add(normal.scale(lz))
                    .normalize();
                let fn_dot = d.dot(face_normal);
                if fn_dot < 0.16 {
                    d = d.add(face_normal.scale(0.16 - fn_dot)).normalize();
                }
                let dir = [d.x as f32, d.y as f32, d.z as f32];
                if let Some(t_hit) = self.trace_closest(orig, dir, 0.005, hi_radius) {
                    let prox = ((1.0 - t_hit / hi_radius).clamp(0.0, 1.0)).powf(1.25);
                    if prox > best {
                        best = prox;
                    }
                }
            }
        }
        best
    }

    fn trace_closest(&self, origin: [f32; 3], dir: [f32; 3], t_min: f32, t_max: f32) -> Option<f32> {
        if self.nodes.is_empty() {
            return None;
        }
        let inv_dir = [
            if dir[0].abs() > 1e-12 { 1.0 / dir[0] } else { 1e12 },
            if dir[1].abs() > 1e-12 { 1.0 / dir[1] } else { 1e12 },
            if dir[2].abs() > 1e-12 { 1.0 / dir[2] } else { 1e12 },
        ];
        let mut best_t = t_max;
        let mut hit = false;
        let mut stack = [0_usize; 64];
        let mut sp = 0_usize;
        stack[sp] = 0;
        sp += 1;

        while sp > 0 {
            sp -= 1;
            let node = &self.nodes[stack[sp]];
            if !ray_aabb_hit(origin, inv_dir, node.min, node.max, t_min, best_t) {
                continue;
            }
            if node.count > 0 {
                let s = node.first_or_left as usize;
                let e = s + node.count as usize;
                for tri in &self.tris[s..e] {
                    if let Some((t, _, _)) = ray_tri_hit_uv(origin, dir, tri, t_min, best_t) {
                        best_t = t;
                        hit = true;
                    }
                }
            } else {
                let left = node.first_or_left as usize;
                if sp + 2 <= 64 {
                    stack[sp] = left;
                    stack[sp + 1] = left + 1;
                    sp += 2;
                }
            }
        }
        if hit { Some(best_t) } else { None }
    }
}

#[inline]
fn ray_aabb_hit(
    orig: [f32; 3],
    inv_dir: [f32; 3],
    bmin: [f32; 3],
    bmax: [f32; 3],
    mut tmin: f32,
    mut tmax: f32,
) -> bool {
    for a in 0..3 {
        let t0 = (bmin[a] - orig[a]) * inv_dir[a];
        let t1 = (bmax[a] - orig[a]) * inv_dir[a];
        let lo = t0.min(t1);
        let hi = t0.max(t1);
        tmin = tmin.max(lo);
        tmax = tmax.min(hi);
        if tmax < tmin {
            return false;
        }
    }
    true
}

#[inline]
fn ray_tri_hit_uv(
    orig: [f32; 3],
    dir: [f32; 3],
    tri: &HiTri,
    t_min: f32,
    t_max: f32,
) -> Option<(f32, f32, f32)> {
    let pvec = [
        dir[1] * tri.e2[2] - dir[2] * tri.e2[1],
        dir[2] * tri.e2[0] - dir[0] * tri.e2[2],
        dir[0] * tri.e2[1] - dir[1] * tri.e2[0],
    ];
    let det = tri.e1[0] * pvec[0] + tri.e1[1] * pvec[1] + tri.e1[2] * pvec[2];
    if det.abs() < 1e-8 {
        return None;
    }
    let inv_det = 1.0 / det;
    let tvec = [orig[0] - tri.v0[0], orig[1] - tri.v0[1], orig[2] - tri.v0[2]];
    let u = (tvec[0] * pvec[0] + tvec[1] * pvec[1] + tvec[2] * pvec[2]) * inv_det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let qvec = [
        tvec[1] * tri.e1[2] - tvec[2] * tri.e1[1],
        tvec[2] * tri.e1[0] - tvec[0] * tri.e1[2],
        tvec[0] * tri.e1[1] - tvec[1] * tri.e1[0],
    ];
    let v = (dir[0] * qvec[0] + dir[1] * qvec[1] + dir[2] * qvec[2]) * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = (tri.e2[0] * qvec[0] + tri.e2[1] * qvec[1] + tri.e2[2] * qvec[2]) * inv_det;
    if t >= t_min && t <= t_max {
        Some((t, u, v))
    } else {
        None
    }
}

/// Compute the exact closest point on triangle `(a, b, c)` to `p` and its barycentrics `(w, u, v)`.
fn closest_point_on_tri_bary(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, f64, f64, f64) {
    let ab = b.sub(a);
    let ac = c.sub(a);
    let ap = p.sub(a);
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, 1.0, 0.0, 0.0);
    }
    let bp = p.sub(b);
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, 0.0, 1.0, 0.0);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3).max(1e-18);
        return (a.add(ab.scale(v)), 1.0 - v, v, 0.0);
    }
    let cp = p.sub(c);
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, 0.0, 0.0, 1.0);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6).max(1e-18);
        return (a.add(ac.scale(w)), 1.0 - w, 0.0, w);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6)).max(1e-18);
        return (b.add(c.sub(b).scale(w)), 0.0, 1.0 - w, w);
    }
    let denom = 1.0 / (va + vb + vc).max(1e-18);
    let u = vb * denom;
    let v = vc * denom;
    let w = (1.0 - u - v).max(0.0);
    (a.scale(w).add(b.scale(u)).add(c.scale(v)), w, u, v)
}

/// Convenience helper for verifying `HiPartBvh` angle between `rot_angle` and normal in tests.
pub fn normal_map_world_from_tangent(
    ts_rgb: [u8; 3],
    t_a: Vec3,
    b_a: Vec3,
    n_interp: Vec3,
) -> Vec3 {
    let nx = (ts_rgb[0] as f64) / 255.0 * 2.0 - 1.0;
    let ny = (ts_rgb[1] as f64) / 255.0 * 2.0 - 1.0;
    let nz = (ts_rgb[2] as f64) / 255.0 * 2.0 - 1.0;
    let _ = PI;
    t_a.scale(nx)
        .add(b_a.scale(ny))
        .add(n_interp.scale(nz))
        .normalize()
}
