//! Isotropic and mostly-quad remeshing (`part.remesh(target=1200, quads=True)`).
//!
//! Runs deterministic Botsch-Kobbelt isotropic remeshing (edge split, collapse, valence flip,
//! tangential relaxation + exact closest-point BVH projection while preserving sharp feature
//! creases), followed when `quads=true` by quality-weighted triangle-to-quad pairing with
//! augmenting-path matching and quad tangential relaxation.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::math::{Aabb, RigidTransform, Vec3};
use crate::rock::quantize_pos;
use crate::scene::{
    validate_finite, Group, Part, PartGameMeta, PartKind, Primitive, SceneNode, Triangle,
};
use crate::subdiv::{
    triangulate_poly_mesh_with_indices, try_merge_tri_pair, PolyCage, PolyFace, PolyMesh,
};

const MIN_REMESH_TARGET: usize = 8;
const MAX_REMESH_TARGET: usize = 40_000;

#[inline]
fn canon_edge(a: usize, b: usize) -> (usize, usize) {
    if a < b {
        (a, b)
    } else {
        (b, a)
    }
}

// ---------------------------------------------------------------------------
// Fast Deterministic Closest-Point Surface BVH
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct BvhTri {
    v: [Vec3; 3],
    normal: Vec3,
    bounds: Aabb,
    centroid: Vec3,
}

enum BvhNode {
    Leaf {
        bounds: Aabb,
        start: usize,
        len: usize,
    },
    Internal {
        bounds: Aabb,
        left: usize,
        right: usize,
    },
}

struct SurfaceBvh {
    tris: Vec<BvhTri>,
    nodes: Vec<BvhNode>,
}

impl SurfaceBvh {
    fn build(triangles: &[Triangle]) -> Self {
        let mut tris: Vec<BvhTri> = triangles
            .iter()
            .filter_map(|t| {
                let cross = t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0]));
                let len = cross.length();
                if len <= 1e-15 {
                    return None;
                }
                let normal = cross.scale(1.0 / len);
                let bounds = Aabb::from_points(&t.v);
                let centroid = t.v[0].add(t.v[1]).add(t.v[2]).scale(1.0 / 3.0);
                Some(BvhTri {
                    v: t.v,
                    normal,
                    bounds,
                    centroid,
                })
            })
            .collect();
        let mut nodes = Vec::with_capacity(tris.len().max(1));
        if !tris.is_empty() {
            let n = tris.len();
            Self::build_node(&mut tris, &mut nodes, 0, n);
        }
        Self { tris, nodes }
    }

    fn build_node(tris: &mut [BvhTri], nodes: &mut Vec<BvhNode>, start: usize, len: usize) -> usize {
        let mut mn = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut mx = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        let mut cmn = mn;
        let mut cmx = mx;
        for t in &tris[start..(start + len)] {
            mn.x = mn.x.min(t.bounds.min.x);
            mn.y = mn.y.min(t.bounds.min.y);
            mn.z = mn.z.min(t.bounds.min.z);
            mx.x = mx.x.max(t.bounds.max.x);
            mx.y = mx.y.max(t.bounds.max.y);
            mx.z = mx.z.max(t.bounds.max.z);
            cmn.x = cmn.x.min(t.centroid.x);
            cmn.y = cmn.y.min(t.centroid.y);
            cmn.z = cmn.z.min(t.centroid.z);
            cmx.x = cmx.x.max(t.centroid.x);
            cmx.y = cmx.y.max(t.centroid.y);
            cmx.z = cmx.z.max(t.centroid.z);
        }
        let bounds = Aabb { min: mn, max: mx };
        if len <= 8 {
            let id = nodes.len();
            nodes.push(BvhNode::Leaf { bounds, start, len });
            return id;
        }
        let ext = cmx.sub(cmn);
        let axis = if ext.x >= ext.y && ext.x >= ext.z {
            0
        } else if ext.y >= ext.z {
            1
        } else {
            2
        };
        let mid = len / 2;
        tris[start..(start + len)].select_nth_unstable_by(mid, |a, b| {
            let ca = match axis {
                0 => a.centroid.x,
                1 => a.centroid.y,
                _ => a.centroid.z,
            };
            let cb = match axis {
                0 => b.centroid.x,
                1 => b.centroid.y,
                _ => b.centroid.z,
            };
            ca.total_cmp(&cb)
        });
        let id = nodes.len();
        nodes.push(BvhNode::Leaf {
            bounds,
            start: 0,
            len: 0,
        });
        let left = Self::build_node(tris, nodes, start, mid);
        let right = Self::build_node(tris, nodes, start + mid, len - mid);
        nodes[id] = BvhNode::Internal {
            bounds,
            left,
            right,
        };
        id
    }

    fn closest_point(&self, p: Vec3) -> (Vec3, Vec3) {
        if self.nodes.is_empty() {
            return (p, Vec3::new(0.0, 1.0, 0.0));
        }
        let mut best_d2 = f64::INFINITY;
        let mut best_pt = p;
        let mut best_n = Vec3::new(0.0, 1.0, 0.0);
        let mut stack = [0_usize; 64];
        let mut sp = 1_usize;
        stack[0] = 0;

        while sp > 0 {
            sp -= 1;
            let nid = stack[sp];
            match self.nodes[nid] {
                BvhNode::Leaf { bounds, start, len } => {
                    if aabb_dist_sq(bounds, p) > best_d2 {
                        continue;
                    }
                    for t in &self.tris[start..(start + len)] {
                        let q = closest_point_on_tri(p, t.v[0], t.v[1], t.v[2]);
                        let d2 = q.sub(p).length_sq();
                        if d2 < best_d2 {
                            best_d2 = d2;
                            best_pt = q;
                            best_n = t.normal;
                        }
                    }
                }
                BvhNode::Internal {
                    bounds,
                    left,
                    right,
                } => {
                    if aabb_dist_sq(bounds, p) > best_d2 {
                        continue;
                    }
                    let dl = aabb_dist_sq(self.node_bounds(left), p);
                    let dr = aabb_dist_sq(self.node_bounds(right), p);
                    if dl < dr {
                        if dr <= best_d2 && sp < 64 {
                            stack[sp] = right;
                            sp += 1;
                        }
                        if dl <= best_d2 && sp < 64 {
                            stack[sp] = left;
                            sp += 1;
                        }
                    } else {
                        if dl <= best_d2 && sp < 64 {
                            stack[sp] = left;
                            sp += 1;
                        }
                        if dr <= best_d2 && sp < 64 {
                            stack[sp] = right;
                            sp += 1;
                        }
                    }
                }
            }
        }
        (best_pt, best_n)
    }

    #[inline]
    fn node_bounds(&self, id: usize) -> Aabb {
        match self.nodes[id] {
            BvhNode::Leaf { bounds, .. } | BvhNode::Internal { bounds, .. } => bounds,
        }
    }
}

#[inline]
fn aabb_dist_sq(b: Aabb, p: Vec3) -> f64 {
    let dx = (b.min.x - p.x).max(0.0).max(p.x - b.max.x);
    let dy = (b.min.y - p.y).max(0.0).max(p.y - b.max.y);
    let dz = (b.min.z - p.z).max(0.0).max(p.z - b.max.z);
    dx * dx + dy * dy + dz * dz
}

/// Exact closest point on triangle `(a, b, c)` to point `p` (Ericson, Real-Time Collision Detection).
fn closest_point_on_tri(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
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
        let v = d1 / (d1 - d3).max(1e-18);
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
        let w = d2 / (d2 - d6).max(1e-18);
        return a.add(ac.scale(w));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6)).max(1e-18);
        return b.add(c.sub(b).scale(w));
    }
    let denom = 1.0 / (va + vb + vc).max(1e-18);
    let v = vb * denom;
    let w = vc * denom;
    a.add(ab.scale(v)).add(ac.scale(w))
}

// ---------------------------------------------------------------------------
// Working Remesh Mesh & Botsch-Kobbelt Isotropic Passes
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum VertKind {
    Free,
    Crease,
    Corner,
}

#[derive(Clone)]
struct RTri {
    v: [usize; 3],
    alive: bool,
    color_idx: usize,
    texture_idx: Option<usize>,
    material_idx: Option<usize>,
}

struct RemeshWork {
    verts: Vec<Vec3>,
    v_kind: Vec<VertKind>,
    tris: Vec<RTri>,
    feature_edges: HashSet<(usize, usize)>,
}

impl RemeshWork {
    fn from_triangles(tris: &[Triangle], tri_mats: &[Option<usize>], feature_deg: f64) -> Self {
        let mut key_to_vid: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(tris.len());
        let mut verts: Vec<Vec3> = Vec::new();
        let mut rtris: Vec<RTri> = Vec::with_capacity(tris.len());

        for (ti, tri) in tris.iter().enumerate() {
            let mut vids = [0_usize; 3];
            for k in 0..3 {
                let key = quantize_pos(tri.v[k]);
                let id = *key_to_vid.entry(key).or_insert_with(|| {
                    let nid = verts.len();
                    verts.push(tri.v[k]);
                    nid
                });
                vids[k] = id;
            }
            if vids[0] == vids[1] || vids[1] == vids[2] || vids[2] == vids[0] {
                continue;
            }
            rtris.push(RTri {
                v: vids,
                alive: true,
                color_idx: tri.color_idx,
                texture_idx: tri.texture_idx,
                material_idx: tri_mats.get(ti).copied().flatten(),
            });
        }

        let mut work = Self {
            v_kind: vec![VertKind::Free; verts.len()],
            verts,
            tris: rtris,
            feature_edges: HashSet::new(),
        };
        work.detect_features(feature_deg);
        work
    }

    fn tri_normal(&self, ti: usize) -> Vec3 {
        let v = self.tris[ti].v;
        self.verts[v[1]]
            .sub(self.verts[v[0]])
            .cross(self.verts[v[2]].sub(self.verts[v[0]]))
            .normalize()
    }

    fn build_edge_map(&self) -> HashMap<(usize, usize), Vec<usize>> {
        let mut map: HashMap<(usize, usize), Vec<usize>> =
            HashMap::with_capacity(self.tris.len() * 2);
        for (ti, t) in self.tris.iter().enumerate() {
            if !t.alive {
                continue;
            }
            for e in 0..3 {
                let ek = canon_edge(t.v[e], t.v[(e + 1) % 3]);
                map.entry(ek).or_default().push(ti);
            }
        }
        map
    }

    fn build_vert_tris(&self) -> Vec<Vec<usize>> {
        let mut vt: Vec<Vec<usize>> = vec![Vec::new(); self.verts.len()];
        for (ti, t) in self.tris.iter().enumerate() {
            if !t.alive {
                continue;
            }
            for &vi in &t.v {
                vt[vi].push(ti);
            }
        }
        vt
    }

    fn detect_features(&mut self, feature_deg: f64) {
        self.feature_edges.clear();
        let cos_lim = feature_deg.clamp(0.0, 180.0).to_radians().cos();
        let emap = self.build_edge_map();
        let mut feat_count = vec![0_usize; self.verts.len()];

        for (&ek, fis) in &emap {
            let is_feat = if fis.len() != 2 {
                true
            } else {
                let t0 = &self.tris[fis[0]];
                let t1 = &self.tris[fis[1]];
                let attr_diff = t0.color_idx != t1.color_idx
                    || t0.texture_idx != t1.texture_idx
                    || t0.material_idx != t1.material_idx;
                let sharp = self.tri_normal(fis[0]).dot(self.tri_normal(fis[1])) <= cos_lim;
                attr_diff || sharp
            };
            if is_feat {
                self.feature_edges.insert(ek);
                feat_count[ek.0] += 1;
                feat_count[ek.1] += 1;
            }
        }

        for (vi, &cnt) in feat_count.iter().enumerate() {
            self.v_kind[vi] = match cnt {
                0 => VertKind::Free,
                2 => VertKind::Crease,
                _ => VertKind::Corner,
            };
        }
    }

    fn total_area(&self) -> f64 {
        let mut area = 0.0;
        for t in &self.tris {
            if !t.alive {
                continue;
            }
            let a = self.verts[t.v[0]];
            let b = self.verts[t.v[1]];
            let c = self.verts[t.v[2]];
            area += 0.5 * b.sub(a).cross(c.sub(a)).length();
        }
        area
    }

    fn live_tri_count(&self) -> usize {
        self.tris.iter().filter(|t| t.alive).count()
    }

    /// Pass 1: split every edge longer than `max_len`.
    fn split_long_edges(&mut self, max_len: f64, max_tris: usize, bvh: &SurfaceBvh) {
        let max_len_sq = max_len * max_len;
        let emap = self.build_edge_map();
        let mut long_edges: Vec<(f64, (usize, usize))> = emap
            .keys()
            .filter_map(|&ek| {
                let d2 = self.verts[ek.1].sub(self.verts[ek.0]).length_sq();
                if d2 > max_len_sq {
                    Some((d2, ek))
                } else {
                    None
                }
            })
            .collect();
        long_edges.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

        let mut live_count = self.live_tri_count();
        // Rebuild local adjacency incrementally via edge_tris map.
        let mut edge_tris = emap;

        for (_, ek) in long_edges {
            if live_count >= max_tris {
                break;
            }
            let Some(inc) = edge_tris.remove(&ek) else {
                continue;
            };
            let alive_inc: Vec<usize> = inc
                .into_iter()
                .filter(|&ti| self.tris[ti].alive && tri_has_edge(self.tris[ti].v, ek))
                .collect();
            if alive_inc.is_empty() || alive_inc.len() > 2 {
                continue;
            }
            let (u, v) = ek;
            let raw_mid = self.verts[u].add(self.verts[v]).scale(0.5);
            let is_feat = self.feature_edges.remove(&ek);
            let mid_pos = if is_feat {
                // Keep midpoint closely aligned to sharp feature line while staying on surface.
                let (proj, _) = bvh.closest_point(raw_mid);
                if proj.sub(raw_mid).length() <= self.verts[v].sub(self.verts[u]).length() * 0.25 {
                    proj
                } else {
                    raw_mid
                }
            } else {
                bvh.closest_point(raw_mid).0
            };

            let mid_id = self.verts.len();
            self.verts.push(mid_pos);
            self.v_kind
                .push(if is_feat { VertKind::Crease } else { VertKind::Free });
            if is_feat {
                self.feature_edges.insert(canon_edge(u, mid_id));
                self.feature_edges.insert(canon_edge(v, mid_id));
            }

            for ti in alive_inc {
                let old = self.tris[ti].clone();
                let pos = (0..3).find(|&k| {
                    let a = old.v[k];
                    let b = old.v[(k + 1) % 3];
                    canon_edge(a, b) == ek
                });
                let Some(k) = pos else { continue };
                let a = old.v[k];
                let b = old.v[(k + 1) % 3];
                let c = old.v[(k + 2) % 3];

                self.tris[ti].alive = false;
                let t_left = RTri {
                    v: [a, mid_id, c],
                    alive: true,
                    color_idx: old.color_idx,
                    texture_idx: old.texture_idx,
                    material_idx: old.material_idx,
                };
                let t_right = RTri {
                    v: [mid_id, b, c],
                    alive: true,
                    color_idx: old.color_idx,
                    texture_idx: old.texture_idx,
                    material_idx: old.material_idx,
                };
                let id_l = self.tris.len();
                self.tris.push(t_left);
                let id_r = self.tris.len();
                self.tris.push(t_right);
                live_count += 1;

                for &nid in &[id_l, id_r] {
                    let tv = self.tris[nid].v;
                    for e in 0..3 {
                        edge_tris
                            .entry(canon_edge(tv[e], tv[(e + 1) % 3]))
                            .or_default()
                            .push(nid);
                    }
                }
            }
        }
    }

    /// Pass 2: collapse edges shorter than `min_len` preserving manifold topology & feature creases.
    fn collapse_short_edges(&mut self, min_len: f64, max_len: f64, min_tris: usize, bvh: &SurfaceBvh) {
        let min_len_sq = min_len * min_len;
        let max_len_sq = (max_len * 1.15).powi(2);
        let mut vt = self.build_vert_tris();
        let emap = self.build_edge_map();

        let mut short_edges: Vec<(f64, (usize, usize))> = emap
            .keys()
            .filter_map(|&ek| {
                let d2 = self.verts[ek.1].sub(self.verts[ek.0]).length_sq();
                if d2 < min_len_sq {
                    Some((d2, ek))
                } else {
                    None
                }
            })
            .collect();
        short_edges.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

        let mut live_count = self.live_tri_count();
        let mut v_alive = vec![true; self.verts.len()];

        for (_, ek) in short_edges {
            if live_count <= min_tris {
                break;
            }
            let (u, v) = ek;
            if !v_alive[u] || !v_alive[v] {
                continue;
            }
            if self.verts[v].sub(self.verts[u]).length_sq() >= min_len_sq {
                continue;
            }

            // Feature-preservation rules:
            let ku = self.v_kind[u];
            let kv = self.v_kind[v];
            let is_feat = self.feature_edges.contains(&ek);
            let (keep, drop, new_pos) = match (ku, kv) {
                (VertKind::Corner, VertKind::Corner) => continue,
                (VertKind::Corner, _) => {
                    if kv == VertKind::Crease && !is_feat {
                        continue;
                    }
                    (u, v, self.verts[u])
                }
                (_, VertKind::Corner) => {
                    if ku == VertKind::Crease && !is_feat {
                        continue;
                    }
                    (v, u, self.verts[v])
                }
                (VertKind::Crease, VertKind::Crease) => {
                    if !is_feat {
                        continue;
                    }
                    let mid = self.verts[u].add(self.verts[v]).scale(0.5);
                    (u, v, bvh.closest_point(mid).0)
                }
                (VertKind::Crease, VertKind::Free) => (u, v, self.verts[u]),
                (VertKind::Free, VertKind::Crease) => (v, u, self.verts[v]),
                (VertKind::Free, VertKind::Free) => {
                    let mid = self.verts[u].add(self.verts[v]).scale(0.5);
                    (u, v, bvh.closest_point(mid).0)
                }
            };

            // Verify edge is still present and check exact 2-manifold link condition.
            let inc_keep: Vec<usize> = vt[keep]
                .iter()
                .copied()
                .filter(|&ti| self.tris[ti].alive)
                .collect();
            let inc_drop: Vec<usize> = vt[drop]
                .iter()
                .copied()
                .filter(|&ti| self.tris[ti].alive)
                .collect();
            if inc_keep.is_empty() || inc_drop.is_empty() {
                continue;
            }

            let shared_tris: Vec<usize> = inc_keep
                .iter()
                .copied()
                .filter(|&ti| self.tris[ti].v.contains(&drop))
                .collect();
            if shared_tris.is_empty() || shared_tris.len() > 2 {
                continue;
            }

            let mut nbs_keep: Vec<usize> = Vec::with_capacity(12);
            for &ti in &inc_keep {
                for &w in &self.tris[ti].v {
                    if w != keep && !nbs_keep.contains(&w) {
                        nbs_keep.push(w);
                    }
                }
            }
            let mut nbs_drop: Vec<usize> = Vec::with_capacity(12);
            for &ti in &inc_drop {
                for &w in &self.tris[ti].v {
                    if w != drop && !nbs_drop.contains(&w) {
                        nbs_drop.push(w);
                    }
                }
            }
            let common_nbs = nbs_keep
                .iter()
                .filter(|&&w| w != drop && nbs_drop.contains(&w))
                .count();
            if common_nbs != shared_tris.len() {
                continue;
            }

            // Ensure collapse neither flips normals nor creates an excessively long edge.
            let mut valid = true;
            for &ti in inc_keep.iter().chain(inc_drop.iter()) {
                if shared_tris.contains(&ti) {
                    continue;
                }
                let tv = self.tris[ti].v;
                let old_n = self.tri_normal(ti);
                let mut nv = tv;
                for w in &mut nv {
                    if *w == drop {
                        *w = keep;
                    }
                }
                if nv[0] == nv[1] || nv[1] == nv[2] || nv[2] == nv[0] {
                    valid = false;
                    break;
                }
                let p0 = if nv[0] == keep { new_pos } else { self.verts[nv[0]] };
                let p1 = if nv[1] == keep { new_pos } else { self.verts[nv[1]] };
                let p2 = if nv[2] == keep { new_pos } else { self.verts[nv[2]] };
                if p1.sub(p0).length_sq() > max_len_sq
                    || p2.sub(p1).length_sq() > max_len_sq
                    || p0.sub(p2).length_sq() > max_len_sq
                {
                    valid = false;
                    break;
                }
                let cross = p1.sub(p0).cross(p2.sub(p0));
                let len = cross.length();
                if len <= 1e-13 || cross.scale(1.0 / len).dot(old_n) < 0.25 {
                    valid = false;
                    break;
                }
            }
            if !valid {
                continue;
            }

            // Commit collapse: kill shared tris, redirect `drop -> keep`, transfer feature edges.
            for &ti in &shared_tris {
                self.tris[ti].alive = false;
                live_count -= 1;
            }
            self.verts[keep] = new_pos;
            v_alive[drop] = false;
            self.feature_edges.remove(&ek);

            for &nb in &nbs_drop {
                if nb != keep && self.feature_edges.remove(&canon_edge(drop, nb)) {
                    self.feature_edges.insert(canon_edge(keep, nb));
                }
            }
            for &ti in &inc_drop {
                if !self.tris[ti].alive {
                    continue;
                }
                for w in &mut self.tris[ti].v {
                    if *w == drop {
                        *w = keep;
                    }
                }
                if !vt[keep].contains(&ti) {
                    vt[keep].push(ti);
                }
            }
            vt[drop].clear();
        }
    }

    /// Pass 3: flip interior non-feature edges to equalize vertex valences toward 6.
    fn equalize_valences(&mut self) {
        let mut vt = self.build_vert_tris();
        let mut valence = vec![0_isize; self.verts.len()];
        for (vi, inc) in vt.iter().enumerate() {
            let mut nbs: Vec<usize> = Vec::with_capacity(10);
            for &ti in inc {
                if !self.tris[ti].alive {
                    continue;
                }
                for &w in &self.tris[ti].v {
                    if w != vi && !nbs.contains(&w) {
                        nbs.push(w);
                    }
                }
            }
            valence[vi] = nbs.len() as isize;
        }

        let emap = self.build_edge_map();
        let mut edge_set: HashSet<(usize, usize)> = emap.keys().copied().collect();
        let mut cand_edges: Vec<(usize, usize)> = emap.keys().copied().collect();
        cand_edges.sort();

        for ek in cand_edges {
            if self.feature_edges.contains(&ek) {
                continue;
            }
            let Some(inc) = emap.get(&ek) else { continue };
            if inc.len() != 2 {
                continue;
            }
            let t0 = inc[0];
            let t1 = inc[1];
            if !self.tris[t0].alive || !self.tris[t1].alive {
                continue;
            }
            if !tri_has_edge(self.tris[t0].v, ek) || !tri_has_edge(self.tris[t1].v, ek) {
                continue;
            }
            if self.tris[t0].color_idx != self.tris[t1].color_idx
                || self.tris[t0].texture_idx != self.tris[t1].texture_idx
                || self.tris[t0].material_idx != self.tris[t1].material_idx
            {
                continue;
            }

            let v0 = self.tris[t0].v;
            let v1 = self.tris[t1].v;
            let Some(p0) = (0..3).find(|&k| canon_edge(v0[k], v0[(k + 1) % 3]) == ek) else {
                continue;
            };
            let a = v0[p0];
            let b = v0[(p0 + 1) % 3];
            let c = v0[(p0 + 2) % 3];
            let Some(p1) = (0..3).find(|&k| v1[k] == b && v1[(k + 1) % 3] == a) else {
                continue;
            };
            let d = v1[(p1 + 2) % 3];
            if c == d || edge_set.contains(&canon_edge(c, d)) {
                continue;
            }

            let target_val = |vi: usize| -> isize {
                if self.v_kind[vi] == VertKind::Free {
                    6
                } else {
                    4
                }
            };
            let err_before = (valence[a] - target_val(a)).pow(2)
                + (valence[b] - target_val(b)).pow(2)
                + (valence[c] - target_val(c)).pow(2)
                + (valence[d] - target_val(d)).pow(2);
            let err_after = (valence[a] - 1 - target_val(a)).pow(2)
                + (valence[b] - 1 - target_val(b)).pow(2)
                + (valence[c] + 1 - target_val(c)).pow(2)
                + (valence[d] + 1 - target_val(d)).pow(2);
            if err_after >= err_before {
                continue;
            }

            let old_n0 = self.tri_normal(t0);
            let old_n1 = self.tri_normal(t1);
            if old_n0.dot(old_n1) < 0.78 {
                continue;
            }
            let pa = self.verts[a];
            let pb = self.verts[b];
            let pc = self.verts[c];
            let pd = self.verts[d];
            // New tris: (a, d, c) and (b, c, d) preserve CCW orientation of (a, b, c) & (b, a, d).
            let cn0 = pd.sub(pa).cross(pc.sub(pa));
            let cn1 = pc.sub(pb).cross(pd.sub(pb));
            let l0 = cn0.length();
            let l1 = cn1.length();
            if l0 <= 1e-13 || l1 <= 1e-13 {
                continue;
            }
            let nn0 = cn0.scale(1.0 / l0);
            let nn1 = cn1.scale(1.0 / l1);
            if nn0.dot(old_n0) < 0.45
                || nn1.dot(old_n1) < 0.45
                || nn0.dot(nn1) < 0.65
            {
                continue;
            }

            // Apply flip.
            self.tris[t0].v = [a, d, c];
            self.tris[t1].v = [b, c, d];
            edge_set.remove(&ek);
            edge_set.insert(canon_edge(c, d));
            valence[a] -= 1;
            valence[b] -= 1;
            valence[c] += 1;
            valence[d] += 1;
            vt[c].push(t1);
            vt[d].push(t0);
        }
    }

    /// Pass 4: tangential Laplacian smoothing + exact surface BVH re-projection.
    fn tangential_relax(&mut self, bvh: &SurfaceBvh, weight: f64) {
        let nv = self.verts.len();
        let mut nbs: Vec<Vec<usize>> = vec![Vec::new(); nv];
        let mut v_normals = vec![Vec3::ZERO; nv];

        for t in &self.tris {
            if !t.alive {
                continue;
            }
            let p0 = self.verts[t.v[0]];
            let p1 = self.verts[t.v[1]];
            let p2 = self.verts[t.v[2]];
            let wn = p1.sub(p0).cross(p2.sub(p0));
            for e in 0..3 {
                let a = t.v[e];
                let b = t.v[(e + 1) % 3];
                v_normals[a] = v_normals[a].add(wn);
                if !nbs[a].contains(&b) {
                    nbs[a].push(b);
                }
                if !nbs[b].contains(&a) {
                    nbs[b].push(a);
                }
            }
        }

        let old_verts = self.verts.clone();
        for vi in 0..nv {
            if nbs[vi].is_empty() {
                continue;
            }
            match self.v_kind[vi] {
                VertKind::Corner => {}
                VertKind::Crease => {
                    let feat_nbs: Vec<usize> = nbs[vi]
                        .iter()
                        .copied()
                        .filter(|&nb| self.feature_edges.contains(&canon_edge(vi, nb)))
                        .collect();
                    if feat_nbs.len() == 2 {
                        let a = old_verts[feat_nbs[0]];
                        let b = old_verts[feat_nbs[1]];
                        let tang = b.sub(a);
                        let tlen = tang.length();
                        if tlen > 1e-9 {
                            let tu = tang.scale(1.0 / tlen);
                            let mid = a.add(b).scale(0.5);
                            let step = mid.sub(old_verts[vi]);
                            let cand = old_verts[vi].add(tu.scale(step.dot(tu) * weight * 0.7));
                            let (proj, _) = bvh.closest_point(cand);
                            if proj.sub(cand).length() <= tlen * 0.2 {
                                self.verts[vi] = proj;
                            } else {
                                self.verts[vi] = cand;
                            }
                        }
                    }
                }
                VertKind::Free => {
                    let mut avg = Vec3::ZERO;
                    for &nb in &nbs[vi] {
                        avg = avg.add(old_verts[nb]);
                    }
                    avg = avg.scale(1.0 / (nbs[vi].len() as f64));
                    let diff = avg.sub(old_verts[vi]);
                    let nlen = v_normals[vi].length();
                    let tang_diff = if nlen > 1e-12 {
                        let nu = v_normals[vi].scale(1.0 / nlen);
                        diff.sub(nu.scale(diff.dot(nu)))
                    } else {
                        diff
                    };
                    let cand = old_verts[vi].add(tang_diff.scale(weight));
                    self.verts[vi] = bvh.closest_point(cand).0;
                }
            }
        }
    }

    /// Compact alive vertices and triangles, returning compacted vertices, triangles, and feature edges.
    fn compact(&self) -> (Vec<Vec3>, Vec<VertKind>, Vec<RTri>, HashSet<(usize, usize)>) {
        let mut old_to_new: HashMap<usize, usize> = HashMap::new();
        let mut verts = Vec::new();
        let mut v_kind = Vec::new();
        let mut tris = Vec::new();
        for t in &self.tris {
            if !t.alive {
                continue;
            }
            let mut nv = [0_usize; 3];
            for k in 0..3 {
                let ov = t.v[k];
                let nid = *old_to_new.entry(ov).or_insert_with(|| {
                    let id = verts.len();
                    verts.push(self.verts[ov]);
                    v_kind.push(self.v_kind[ov]);
                    id
                });
                nv[k] = nid;
            }
            if nv[0] == nv[1] || nv[1] == nv[2] || nv[2] == nv[0] {
                continue;
            }
            tris.push(RTri {
                v: nv,
                alive: true,
                color_idx: t.color_idx,
                texture_idx: t.texture_idx,
                material_idx: t.material_idx,
            });
        }
        let mut feat = HashSet::new();
        for &(a, b) in &self.feature_edges {
            if let (Some(&na), Some(&nb)) = (old_to_new.get(&a), old_to_new.get(&b)) {
                if na != nb {
                    feat.insert(canon_edge(na, nb));
                }
            }
        }
        (verts, v_kind, tris, feat)
    }
}

#[inline]
fn tri_has_edge(v: [usize; 3], ek: (usize, usize)) -> bool {
    canon_edge(v[0], v[1]) == ek
        || canon_edge(v[1], v[2]) == ek
        || canon_edge(v[2], v[0]) == ek
}

// ---------------------------------------------------------------------------
// Quality-Weighted Augmenting-Path Quad Pairing + Quad Relaxation
// ---------------------------------------------------------------------------

fn score_quad_pair(
    verts: &[Vec3],
    t0: &RTri,
    t1: &RTri,
    ea: usize,
    eb: usize,
) -> Option<(f64, [usize; 4])> {
    if t0.color_idx != t1.color_idx
        || t0.texture_idx != t1.texture_idx
        || t0.material_idx != t1.material_idx
    {
        return None;
    }
    let quad = try_merge_tri_pair(verts, t0.v, t1.v, ea, eb)?;

    let n0 = verts[t0.v[1]]
        .sub(verts[t0.v[0]])
        .cross(verts[t0.v[2]].sub(verts[t0.v[0]]))
        .normalize();
    let n1 = verts[t1.v[1]]
        .sub(verts[t1.v[0]])
        .cross(verts[t1.v[2]].sub(verts[t1.v[0]]))
        .normalize();
    let dihedral_deg = n0.dot(n1).clamp(-1.0, 1.0).acos().to_degrees();
    if dihedral_deg > 48.0 {
        return None;
    }

    let mut max_ang_dev = 0.0_f64;
    let mut min_e = f64::INFINITY;
    let mut max_e = 0.0_f64;
    for k in 0..4 {
        let p_prev = verts[quad[(k + 3) % 4]];
        let p_cur = verts[quad[k]];
        let p_next = verts[quad[(k + 1) % 4]];
        let e1 = p_prev.sub(p_cur);
        let e2 = p_next.sub(p_cur);
        let l1 = e1.length();
        let l2 = e2.length();
        if l1 <= 1e-12 || l2 <= 1e-12 {
            return None;
        }
        min_e = min_e.min(l1);
        max_e = max_e.max(l1);
        let ang_deg = e1
            .dot(e2)
            .clamp(-l1 * l2, l1 * l2)
            .div_euclid(1.0)
            ;
        let _ = ang_deg;
        let cos_a = (e1.dot(e2) / (l1 * l2)).clamp(-1.0, 1.0);
        let deg = cos_a.acos().to_degrees();
        if !(28.0..=152.0).contains(&deg) {
            return None;
        }
        max_ang_dev = max_ang_dev.max((deg - 90.0).abs());
    }
    let aspect = (max_e / min_e.max(1e-12)).min(4.0);
    let score = 2.0 - (max_ang_dev / 62.0) - 0.65 * (dihedral_deg / 48.0) - 0.25 * (aspect - 1.0);
    Some((score, quad))
}

fn pair_triangles_to_quads(
    verts: &mut [Vec3],
    v_kind: &[VertKind],
    tris: &[RTri],
    feature_edges: &HashSet<(usize, usize)>,
    bvh: &SurfaceBvh,
) -> PolyMesh {
    let nt = tris.len();
    // Build dual adjacency of valid convex non-feature pairs.
    let mut edge_tris: HashMap<(usize, usize), Vec<usize>> = HashMap::with_capacity(nt * 2);
    for (ti, t) in tris.iter().enumerate() {
        for e in 0..3 {
            edge_tris
                .entry(canon_edge(t.v[e], t.v[(e + 1) % 3]))
                .or_default()
                .push(ti);
        }
    }

    let mut dual_adj: Vec<Vec<(usize, f64, [usize; 4])>> = vec![Vec::new(); nt];
    let mut all_pairs: Vec<(f64, usize, usize, [usize; 4])> = Vec::new();
    for (&ek, list) in &edge_tris {
        if list.len() != 2 || feature_edges.contains(&ek) {
            continue;
        }
        let i0 = list[0].min(list[1]);
        let i1 = list[0].max(list[1]);
        if let Some((score, quad)) = score_quad_pair(verts, &tris[i0], &tris[i1], ek.0, ek.1) {
            dual_adj[i0].push((i1, score, quad));
            dual_adj[i1].push((i0, score, quad));
            all_pairs.push((score, i0, i1, quad));
        }
    }
    for adj in &mut dual_adj {
        adj.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    }
    all_pairs.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });

    // Pass 1: Greedy maximum-quality matching.
    let mut mate: Vec<Option<usize>> = vec![None; nt];
    for &(_, i0, i1, _) in &all_pairs {
        if mate[i0].is_none() && mate[i1].is_none() {
            mate[i0] = Some(i1);
            mate[i1] = Some(i0);
        }
    }

    // Pass 2: Deterministic BFS augmenting-path matching (depth <= 14) to pair remaining tris.
    for start in 0..nt {
        if mate[start].is_some() {
            continue;
        }
        let mut parent: Vec<Option<usize>> = vec![None; nt];
        let mut visited = vec![false; nt];
        let mut queue: VecDeque<(usize, usize)> = VecDeque::new();
        visited[start] = true;
        queue.push_back((start, 0));
        let mut found_end: Option<usize> = None;

        'bfs: while let Some((u, depth)) = queue.pop_front() {
            if depth >= 14 {
                continue;
            }
            for &(nb, _, _) in &dual_adj[u] {
                if visited[nb] {
                    continue;
                }
                if mate[nb].is_none() {
                    // Found augmenting path from `start` to `nb`!
                    parent[nb] = Some(u);
                    found_end = Some(nb);
                    break 'bfs;
                }
                let next_u = mate[nb].unwrap();
                if !visited[next_u] {
                    visited[nb] = true;
                    visited[next_u] = true;
                    parent[nb] = Some(u);
                    parent[next_u] = Some(nb);
                    queue.push_back((next_u, depth + 2));
                }
            }
        }

        if let Some(mut cur) = found_end {
            // Flip matching along alternating path back to `start`.
            while let Some(prev) = parent[cur] {
                let prev_prev = parent[prev];
                mate[cur] = Some(prev);
                mate[prev] = Some(cur);
                match prev_prev {
                    Some(pp) if prev != start => cur = pp,
                    _ => break,
                }
            }
        }
    }

    // Build PolyFace list from matched quads + any remaining single triangles.
    let mut faces: Vec<PolyFace> = Vec::with_capacity(nt / 2 + 16);
    for i in 0..nt {
        match mate[i] {
            Some(j) if i < j => {
                if let Some(&(_, _, quad)) = dual_adj[i].iter().find(|&&(nb, _, _)| nb == j) {
                    faces.push(PolyFace {
                        verts: quad.to_vec(),
                        color_idx: tris[i].color_idx,
                        texture_idx: tris[i].texture_idx,
                        material_idx: tris[i].material_idx,
                        uvs: Vec::new(),
                        vertex_colors: None,
                    });
                } else {
                    faces.push(PolyFace {
                        verts: tris[i].v.to_vec(),
                        color_idx: tris[i].color_idx,
                        texture_idx: tris[i].texture_idx,
                        material_idx: tris[i].material_idx,
                        uvs: Vec::new(),
                        vertex_colors: None,
                    });
                    faces.push(PolyFace {
                        verts: tris[j].v.to_vec(),
                        color_idx: tris[j].color_idx,
                        texture_idx: tris[j].texture_idx,
                        material_idx: tris[j].material_idx,
                        uvs: Vec::new(),
                        vertex_colors: None,
                    });
                }
            }
            Some(_) => {}
            None => {
                faces.push(PolyFace {
                    verts: tris[i].v.to_vec(),
                    color_idx: tris[i].color_idx,
                    texture_idx: tris[i].texture_idx,
                    material_idx: tris[i].material_idx,
                    uvs: Vec::new(),
                    vertex_colors: None,
                });
            }
        }
    }

    // Pass 3: Quad-aware tangential relaxation + BVH re-projection (3 iterations).
    let nv = verts.len();
    let mut q_nbs: Vec<Vec<usize>> = vec![Vec::new(); nv];
    for f in &faces {
        let m = f.verts.len();
        for k in 0..m {
            let a = f.verts[k];
            let b = f.verts[(k + 1) % m];
            if !q_nbs[a].contains(&b) {
                q_nbs[a].push(b);
            }
            if !q_nbs[b].contains(&a) {
                q_nbs[b].push(a);
            }
        }
    }
    for _ in 0..3 {
        let old = verts.to_vec();
        for vi in 0..nv {
            if v_kind[vi] != VertKind::Free || q_nbs[vi].is_empty() {
                continue;
            }
            let mut avg = Vec3::ZERO;
            for &nb in &q_nbs[vi] {
                avg = avg.add(old[nb]);
            }
            avg = avg.scale(1.0 / (q_nbs[vi].len() as f64));
            let (_, surf_n) = bvh.closest_point(old[vi]);
            let diff = avg.sub(old[vi]);
            let tang = diff.sub(surf_n.scale(diff.dot(surf_n)));
            let cand = old[vi].add(tang.scale(0.35));
            verts[vi] = bvh.closest_point(cand).0;
        }
    }

    let mut creases: Vec<((usize, usize), f64)> = feature_edges
        .iter()
        .map(|&ek| (ek, f64::INFINITY))
        .collect();
    creases.sort_by_key(|&(ek, _)| ek);

    PolyMesh {
        verts: verts.to_vec(),
        faces,
        creases,
    }
}

/// Remesh any `Part` into an even isotropic triangle or mostly-quad mesh following the original
/// shape (`part.remesh(target=1200, quads=True)`).
pub fn remesh_part(
    part: &Part,
    target: usize,
    quads: bool,
    feature_deg: f64,
) -> Result<Part, String> {
    if !(MIN_REMESH_TARGET..=MAX_REMESH_TARGET).contains(&target) {
        return Err(format!(
            "target: invalid value {target}; must be between {MIN_REMESH_TARGET} and {MAX_REMESH_TARGET}"
        ));
    }
    validate_finite("feature_deg", feature_deg)?;
    if !(0.0..=180.0).contains(&feature_deg) {
        return Err(format!(
            "feature_deg: invalid value {feature_deg}; must be in [0, 180]"
        ));
    }

    let label = part
        .name
        .clone()
        .unwrap_or_else(|| part.kind.prefix().to_string());
    let pm = part.build_mesh(label.clone(), label);
    if pm.triangles.len() < 4 {
        return Err("remesh: part has fewer than 4 triangles".to_string());
    }

    let bvh = SurfaceBvh::build(&pm.triangles);
    let mut work = RemeshWork::from_triangles(&pm.triangles, &pm.tri_material, feature_deg);
    let area = work.total_area();
    if area <= 1e-12 {
        return Err("remesh: part has zero surface area".to_string());
    }

    // Target triangle count before optional quad pairing:
    // ~2 triangles per quad when `quads=true`, else ~`target` triangles.
    let tri_target = if quads { target * 2 } else { target };
    let target_len = (4.0 * area / (3.0_f64.sqrt() * (tri_target as f64)))
        .sqrt()
        .max(1e-5);
    let split_hi = target_len * (4.0 / 3.0);
    let collapse_lo = target_len * (4.0 / 5.0);
    let max_tris = (tri_target * 4).clamp(2000, 120_000);
    let min_tris = (tri_target / 2).max(8);

    // 5 iterations of Botsch-Kobbelt isotropic remeshing.
    for iter in 0..5 {
        work.split_long_edges(split_hi, max_tris, &bvh);
        work.collapse_short_edges(collapse_lo, split_hi, min_tris, &bvh);
        work.equalize_valences();
        let relax_w = if iter < 3 { 0.45 } else { 0.30 };
        work.tangential_relax(&bvh, relax_w);
    }

    let (mut verts, v_kind, tris, feat) = work.compact();
    if tris.len() < 4 {
        return Err("remesh: resulted in degenerate mesh; increase target".to_string());
    }

    let poly = if quads {
        pair_triangles_to_quads(&mut verts, &v_kind, &tris, &feat, &bvh)
    } else {
        let faces: Vec<PolyFace> = tris
            .iter()
            .map(|t| PolyFace {
                verts: t.v.to_vec(),
                color_idx: t.color_idx,
                texture_idx: t.texture_idx,
                material_idx: t.material_idx,
                uvs: Vec::new(),
                vertex_colors: None,
            })
            .collect();
        let mut creases: Vec<((usize, usize), f64)> =
            feat.iter().map(|&ek| (ek, f64::INFINITY)).collect();
        creases.sort_by_key(|&(ek, _)| ek);
        PolyMesh {
            verts,
            faces,
            creases,
        }
    };

    let smooth = part.smooth_crease.is_some() || pm.is_smooth;
    let crease_deg = part.smooth_crease.unwrap_or(feature_deg);
    let (triangles, tri_mats, tri_verts) = triangulate_poly_mesh_with_indices(&poly, smooth, crease_deg);
    let primary_color = pm
        .colors
        .first()
        .cloned()
        .unwrap_or_else(|| part.color.clone());

    let mut out = Part {
        name: part.name.clone(),
        kind: PartKind::Cage,
        primitive: Primitive::Cage(Box::new(PolyCage {
            poly,
            triangles,
            tri_verts,
            colors: pm.colors,
            palette_colors: pm.palette_colors,
            textures: pm.textures,
            has_baked_smooth: smooth,
            edit: None,
            cage_skin: None,
            person_meta: None,
            body_point_ids: Vec::new(),
            head_tri_mask: Vec::new(),
        })),
        color: primary_color,
        transform: RigidTransform::IDENTITY,
        joint: part.joint.clone(),
        texture: part.texture.clone(),
        material: part.material.clone(),
        baked_materials: if !tri_mats.is_empty() {
            pm.materials
        } else {
            Vec::new()
        },
        baked_tri_materials: tri_mats,
        from_copy_op: false,
        is_mirrored_copy: false,
        deforms: Vec::new(),
        smooth_crease: if smooth { Some(crease_deg) } else { None },
        skin_binding: part.skin_binding.clone(),
        detail_tag: part.detail_tag,
        outline: part.outline,
        glow: part.glow.clone(),
        needs_general_unwrap: true,
        is_displaced: part.is_displaced,
        split_volume_ratio: None,
        bake_source: part.bake_source.clone(),
        soft_covers: part.soft_covers.clone(),
        cover_shell: part.cover_shell.clone(),
        baked_meta: None,
        decals: part.decals.clone(),
        stains: part.stains.clone(),
        auto_far_budget: part.auto_far_budget,
        game: PartGameMeta::fresh(),
    };
    out.game.collision = part.game.collision;
    Ok(out)
}

/// Remesh every `Part` inside a `Group`.
pub fn remesh_group(
    group: &Group,
    target: usize,
    quads: bool,
    feature_deg: f64,
) -> Result<Group, String> {
    let mut children = Vec::with_capacity(group.children.len());
    for child in &group.children {
        match child {
            SceneNode::Part(p) => {
                children.push(SceneNode::Part(remesh_part(p, target, quads, feature_deg)?));
            }
            SceneNode::Group(g) => {
                children.push(SceneNode::Group(remesh_group(g, target, quads, feature_deg)?));
            }
            other => children.push(other.clone()),
        }
    }
    Ok(Group {
        name: group.name.clone(),
        children,
        joint: group.joint.clone(),
        ridge_line: group.ridge_line,
    })
}
