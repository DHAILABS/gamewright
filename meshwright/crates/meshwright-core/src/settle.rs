use std::f64::consts::PI;

use crate::checks::{ReportIssue, CheckOutput};
use crate::curves::{build_tube_local, CurvePath, CurvedSurfaceInfo, DetailLevel};
use crate::math::{round4, triangle_triangle_dist_sq, Aabb, DetRng, Vec3};
use crate::scene::{ChipRole, PartMesh, SceneMesh, Triangle};

/// Kind of soft-goods part for metadata, baking, rendering, and checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoftKind {
    Cloth,
    Stuffed,
    Rope,
}

/// Pin marker recorded in cloth flat-pattern coordinates `(u_m, v_m)`.
#[derive(Debug, Clone, PartialEq)]
pub struct PatternPin {
    /// Horizontal distance across pattern in metres (`[0, width]`).
    pub u_m: f64,
    /// Vertical distance down pattern in metres (`[0, height]`).
    pub v_m: f64,
    /// True if attached via `pin_to(part, ...)`.
    pub is_ring: bool,
}

/// Tear outline recorded in cloth flat-pattern coordinates `(u_m, v_m)`.
#[derive(Debug, Clone, PartialEq)]
pub struct PatternTear {
    pub center_u_m: f64,
    pub center_v_m: f64,
    pub size_m: f64,
    /// Closed 2D polygon `(u_m, v_m)` of the tear contour.
    pub contour: Vec<[f64; 2]>,
}

/// Seam line recorded in cloth flat-pattern coordinates `(u_m, v_m)`.
#[derive(Debug, Clone, PartialEq)]
pub struct PatternSeam {
    pub start: [f64; 2],
    pub end: [f64; 2],
    pub label: String,
}

/// Per-cell summary on the flat cloth pattern for rendering the `pattern` and `pattern: strain` tiles.
#[derive(Debug, Clone, PartialEq)]
pub struct PatternCell {
    /// 4 corner coordinates `[u_m, v_m]` in flat pattern metres.
    pub quad_uv: [[f64; 2]; 4],
    /// Maximum edge stretch ratio (`len_3d / rest_len`) on this cell (`1.0` = unstretched, `< 1.0` = gathered/folded, `> 1.1` = over-stretched).
    pub max_stretch: f64,
}

/// Flat-pattern diagnostic metadata stored on a cloth `PartMesh`.
#[derive(Debug, Clone, PartialEq)]
pub struct ClothPatternData {
    pub width_m: f64,
    pub height_m: f64,
    pub base_color_rgb: [u8; 3],
    pub cells: Vec<PatternCell>,
    pub boundary_edges: Vec<([f64; 2], [f64; 2])>,
    pub pins: Vec<PatternPin>,
    pub tears: Vec<PatternTear>,
    pub seams: Vec<PatternSeam>,
    pub fray_edges: Vec<String>,
    pub cut_edges: Vec<String>,
}

/// Metadata attached to cloth, stuffed, and rope `PartMesh`es for PBR normal detail,
/// `--quality final` rope strand modelling, pattern tiles, and soft-goods checks.
#[derive(Debug, Clone, PartialEq)]
pub struct SoftMeshMeta {
    pub kind: SoftKind,
    pub stiffness: f64,
    pub thickness: f64,
    pub seed: i64,
    /// Strength of fine micro-wrinkles baked into tangent-space normal maps (`0..1`).
    pub wrinkle_strength: f64,
    /// Number of twisted rope strands (`0.0` for non-twisted or non-rope).
    pub rope_twist: f64,
    /// Rope radius in metres (`0.0` for non-rope).
    pub rope_radius: f64,
    /// Settled rope centerline (retained for `--quality final` modelled strands & coil contact checks).
    pub rope_centerline: Vec<Vec3>,
    pub rope_caps: bool,
    pub rope_is_coil: bool,
    pub coil_turns: f64,
    /// True if the simulation came to rest within its step limit.
    pub settled: bool,
    pub steps_run: usize,
    pub final_max_move_m: f64,
    /// Maximum structural stretch ratio (`len_3d / rest_len`) across active edges.
    pub max_stretch_ratio: f64,
    /// True when the soft shape is expected to rest on the ground or another part.
    pub expects_rest: bool,
    pub pin_count: usize,
    pub collider_names: Vec<String>,
    /// Optional flat pattern data (present on cloth parts, drives the `pattern` sheet column).
    pub pattern: Option<ClothPatternData>,
    /// Optional active cloth grid topology for accurate non-adjacent self-intersection checks.
    /// Stores `(tri_front_count, grid_coord_per_tri_corner)` when available.
    pub cloth_front_tri_count: usize,
    pub cloth_tri_grid_uv: Vec<[[i32; 2]; 3]>,
}

impl Default for SoftMeshMeta {
    fn default() -> Self {
        Self {
            kind: SoftKind::Cloth,
            stiffness: 0.5,
            thickness: 0.004,
            seed: 0,
            wrinkle_strength: 0.0,
            rope_twist: 0.0,
            rope_radius: 0.0,
            rope_centerline: Vec::new(),
            rope_caps: true,
            rope_is_coil: false,
            coil_turns: 0.0,
            settled: true,
            steps_run: 0,
            final_max_move_m: 0.0,
            max_stretch_ratio: 1.0,
            expects_rest: false,
            pin_count: 0,
            collider_names: Vec::new(),
            pattern: None,
            cloth_front_tri_count: 0,
            cloth_tri_grid_uv: Vec::new(),
        }
    }
}

/// Static collider triangle extracted from a `Part`, `Group`, or `PartMesh`.
#[derive(Debug, Clone, PartialEq)]
pub struct ColliderTri {
    pub v: [Vec3; 3],
    pub normal: Vec3,
    pub aabb: Aabb,
    pub source_name: String,
}

impl ColliderTri {
    pub fn from_verts(v: [Vec3; 3], source_name: String) -> Option<Self> {
        let e1 = v[1].sub(v[0]);
        let e2 = v[2].sub(v[0]);
        let n = e1.cross(e2);
        let len = n.length();
        if len <= 1e-12 {
            return None;
        }
        let aabb = Aabb::from_points(&v);
        Some(Self {
            v,
            normal: n.scale(1.0 / len),
            aabb,
            source_name,
        })
    }
}

#[derive(Debug, Clone)]
struct BvhNode {
    aabb: Aabb,
    /// If `count > 0`, leaf spanning `tris[start..start+count]`.
    /// Otherwise internal node with children `left = start`, `right = start + 1` (stored in `left`/`right`).
    left: usize,
    right: usize,
    start: usize,
    count: usize,
}

/// Closest-point query hit against `ColliderBvh`.
#[derive(Debug, Clone)]
pub struct ClosestHit {
    pub point: Vec3,
    pub normal: Vec3,
    pub dist: f64,
    pub source_name: String,
}

/// Deterministic static BVH over triangle meshes for cloth, stuffed, and rope collisions.
#[derive(Debug, Clone)]
pub struct ColliderBvh {
    pub tris: Vec<ColliderTri>,
    nodes: Vec<BvhNode>,
}

impl ColliderBvh {
    pub fn empty() -> Self {
        Self {
            tris: Vec::new(),
            nodes: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }

    pub fn root_aabb(&self) -> Option<Aabb> {
        self.nodes.first().map(|n| n.aabb)
    }

    pub fn build(mut tris: Vec<ColliderTri>) -> Self {
        if tris.is_empty() {
            return Self::empty();
        }
        let n = tris.len();
        let mut nodes = Vec::with_capacity(n * 2);
        build_bvh_recursive(&mut tris, &mut nodes, 0, n);
        Self { tris, nodes }
    }

    pub fn from_part_mesh(pm: &PartMesh) -> Self {
        let mut tris = Vec::with_capacity(pm.triangles.len());
        for t in &pm.triangles {
            if let Some(ct) = ColliderTri::from_verts(t.v, pm.name.clone()) {
                tris.push(ct);
            }
        }
        Self::build(tris)
    }

    /// Find the closest point on any collider triangle within `max_dist`.
    pub fn closest_point(&self, p: Vec3, max_dist: f64) -> Option<ClosestHit> {
        if self.nodes.is_empty() {
            return None;
        }
        let mut best_d2 = max_dist * max_dist;
        let mut best_pt = Vec3::ZERO;
        let mut best_tri_idx: Option<usize> = None;

        let mut stack = Vec::with_capacity(64);
        stack.push(0_usize);
        while let Some(ni) = stack.pop() {
            let node = &self.nodes[ni];
            if aabb_dist_sq(node.aabb, p) > best_d2 {
                continue;
            }
            if node.count > 0 {
                for ti in node.start..(node.start + node.count) {
                    let tri = &self.tris[ti];
                    if aabb_dist_sq(tri.aabb, p) > best_d2 {
                        continue;
                    }
                    let cp = closest_point_on_triangle(p, tri.v[0], tri.v[1], tri.v[2]);
                    let d2 = p.sub(cp).length_sq();
                    if d2 < best_d2 {
                        best_d2 = d2;
                        best_pt = cp;
                        best_tri_idx = Some(ti);
                    }
                }
            } else {
                let d_left = aabb_dist_sq(self.nodes[node.left].aabb, p);
                let d_right = aabb_dist_sq(self.nodes[node.right].aabb, p);
                if d_left < d_right {
                    if d_right <= best_d2 {
                        stack.push(node.right);
                    }
                    if d_left <= best_d2 {
                        stack.push(node.left);
                    }
                } else {
                    if d_left <= best_d2 {
                        stack.push(node.left);
                    }
                    if d_right <= best_d2 {
                        stack.push(node.right);
                    }
                }
            }
        }

        best_tri_idx.map(|ti| {
            let tri = &self.tris[ti];
            let dist = best_d2.sqrt();
            let diff = p.sub(best_pt);
            // Prefer outward face normal, or push away from triangle surface along diff when strictly outside.
            let normal = if dist > 1e-8 && diff.dot(tri.normal) >= 0.0 {
                diff.scale(1.0 / dist)
            } else {
                tri.normal
            };
            ClosestHit {
                point: best_pt,
                normal,
                dist,
                source_name: tri.source_name.clone(),
            }
        })
    }

    /// Raycast from `origin` along unit `dir` for `t in (1e-6, max_t]`, returning all hit distances.
    fn ray_hit_count(&self, origin: Vec3, dir: Vec3) -> usize {
        if self.nodes.is_empty() {
            return 0;
        }
        let inv_dir = Vec3::new(
            if dir.x.abs() > 1e-12 { 1.0 / dir.x } else { f64::INFINITY },
            if dir.y.abs() > 1e-12 { 1.0 / dir.y } else { f64::INFINITY },
            if dir.z.abs() > 1e-12 { 1.0 / dir.z } else { f64::INFINITY },
        );
        let mut hits = 0_usize;
        let mut stack = Vec::with_capacity(64);
        stack.push(0_usize);
        while let Some(ni) = stack.pop() {
            let node = &self.nodes[ni];
            if !ray_aabb_intersects(origin, inv_dir, node.aabb, 1e-6, 1e6) {
                continue;
            }
            if node.count > 0 {
                for ti in node.start..(node.start + node.count) {
                    let tri = &self.tris[ti];
                    if let Some(t) = ray_triangle_intersect(origin, dir, tri.v[0], tri.v[1], tri.v[2]) {
                        if t > 1e-6 {
                            hits += 1;
                        }
                    }
                }
            } else {
                stack.push(node.left);
                stack.push(node.right);
            }
        }
        hits
    }

    /// Deterministic 3-ray majority parity test: returns true if `p` lies strictly inside a closed mesh in this BVH.
    pub fn is_point_inside(&self, p: Vec3) -> bool {
        if self.nodes.is_empty() {
            return false;
        }
        let root_aabb = self.nodes[0].aabb;
        if p.x < root_aabb.min.x
            || p.x > root_aabb.max.x
            || p.y < root_aabb.min.y
            || p.y > root_aabb.max.y
            || p.z < root_aabb.min.z
            || p.z > root_aabb.max.z
        {
            return false;
        }
        // Three irrational-tilt rays avoid coplanar edge hits on axis-aligned boxes/tables.
        let dirs = [
            Vec3::new(0.91731, 0.27193, 0.29084).normalize(),
            Vec3::new(-0.31415, 0.89231, 0.32419).normalize(),
            Vec3::new(0.24192, -0.35128, 0.90441).normalize(),
        ];
        let mut odd_votes = 0;
        for d in dirs {
            if (self.ray_hit_count(p, d) & 1) == 1 {
                odd_votes += 1;
            }
        }
        odd_votes >= 2
    }

    /// Swept segment intersection from `p0` to `p1`. Returns earliest `(t in [0,1], hit_pt, tri_normal, source_name)`.
    pub fn segment_first_hit(&self, p0: Vec3, p1: Vec3) -> Option<(f64, Vec3, Vec3, String)> {
        if self.nodes.is_empty() {
            return None;
        }
        let delta = p1.sub(p0);
        let len = delta.length();
        if len <= 1e-10 {
            return None;
        }
        let dir = delta.scale(1.0 / len);
        let inv_dir = Vec3::new(
            if dir.x.abs() > 1e-12 { 1.0 / dir.x } else { f64::INFINITY },
            if dir.y.abs() > 1e-12 { 1.0 / dir.y } else { f64::INFINITY },
            if dir.z.abs() > 1e-12 { 1.0 / dir.z } else { f64::INFINITY },
        );
        let mut best_t = len;
        let mut best_idx: Option<usize> = None;

        let mut stack = Vec::with_capacity(64);
        stack.push(0_usize);
        while let Some(ni) = stack.pop() {
            let node = &self.nodes[ni];
            if !ray_aabb_intersects(p0, inv_dir, node.aabb, 0.0, best_t) {
                continue;
            }
            if node.count > 0 {
                for ti in node.start..(node.start + node.count) {
                    let tri = &self.tris[ti];
                    if let Some(t) = ray_triangle_intersect(p0, dir, tri.v[0], tri.v[1], tri.v[2]) {
                        if t >= 0.0 && t <= best_t {
                            best_t = t;
                            best_idx = Some(ti);
                        }
                    }
                }
            } else {
                stack.push(node.left);
                stack.push(node.right);
            }
        }

        best_idx.map(|ti| {
            let tri = &self.tris[ti];
            let frac = (best_t / len).clamp(0.0, 1.0);
            let hit_pt = p0.add(dir.scale(best_t));
            (frac, hit_pt, tri.normal, tri.source_name.clone())
        })
    }

    /// Resolve a moving vertex from `prev` to `cur` against all colliders with clearance `margin`.
    /// Returns `Some((resolved_pos, contact_normal))` if collision occurred.
    pub fn resolve_point(&self, prev: Vec3, cur: Vec3, margin: f64) -> Option<(Vec3, Vec3)> {
        if self.nodes.is_empty() {
            return None;
        }
        // Quick root AABB reject expanded by margin.
        let root = self.nodes[0].aabb;
        let pad = margin + 0.02;
        let min_x = cur.x.min(prev.x);
        let max_x = cur.x.max(prev.x);
        let min_y = cur.y.min(prev.y);
        let max_y = cur.y.max(prev.y);
        let min_z = cur.z.min(prev.z);
        let max_z = cur.z.max(prev.z);
        if max_x < root.min.x - pad
            || min_x > root.max.x + pad
            || max_y < root.min.y - pad
            || min_y > root.max.y + pad
            || max_z < root.min.z - pad
            || min_z > root.max.z + pad
        {
            return None;
        }

        // 1. Check swept tunneling FIRST (prev -> cur crossed a collider face from outside).
        // Checking swept entry before `is_point_inside` guarantees thin slabs (tabletops,
        // rails, 6 mm hammock cloths) ALWAYS stop vertices on the entry side and never teleport
        // them out the opposite underside!
        if let Some((_frac, hit_pt, tri_n, _name)) = self.segment_first_hit(prev, cur) {
            if prev.sub(hit_pt).dot(tri_n) >= -1e-6 {
                let rem = cur.sub(hit_pt);
                let tang = rem.sub(tri_n.scale(rem.dot(tri_n)));
                let resolved = hit_pt.add(tang.scale(0.30)).add(tri_n.scale(margin));
                return Some((resolved, tri_n));
            }
        }

        // 2. Check if current point is strictly inside a closed collider (escape outward).
        if self.is_point_inside(cur) {
            let prefer = prev.sub(cur);
            let hit_opt = if prefer.length() > 1e-8 {
                self.closest_point_aligned(cur, 1e3, prefer.normalize())
            } else {
                self.closest_point(cur, 1e3)
            };
            if let Some(hit) = hit_opt {
                let resolved = hit.point.add(hit.normal.scale(margin));
                return Some((resolved, hit.normal));
            }
        }

        // 3. Closest-point margin check outside the surface.
        if let Some(hit) = self.closest_point(cur, margin) {
            if hit.dist < margin {
                let resolved = hit.point.add(hit.normal.scale(margin));
                return Some((resolved, hit.normal));
            }
        }

        None
    }

    /// Find the closest point on a collider triangle whose outward normal agrees with `prefer_n`
    /// (`tri.normal.dot(prefer_n) > -0.15`), preventing thin slabs from sucking cloth through their underside.
    pub fn closest_point_aligned(&self, p: Vec3, max_dist: f64, prefer_n: Vec3) -> Option<ClosestHit> {
        if self.nodes.is_empty() {
            return None;
        }
        let mut best_d2 = max_dist * max_dist;
        let mut best_pt = Vec3::ZERO;
        let mut best_tri_idx: Option<usize> = None;

        let mut stack = Vec::with_capacity(64);
        stack.push(0_usize);
        while let Some(ni) = stack.pop() {
            let node = &self.nodes[ni];
            if aabb_dist_sq(node.aabb, p) > best_d2 {
                continue;
            }
            if node.count > 0 {
                for ti in node.start..(node.start + node.count) {
                    let tri = &self.tris[ti];
                    if tri.normal.dot(prefer_n) < -0.15 {
                        continue;
                    }
                    if aabb_dist_sq(tri.aabb, p) > best_d2 {
                        continue;
                    }
                    let cp = closest_point_on_triangle(p, tri.v[0], tri.v[1], tri.v[2]);
                    let d2 = p.sub(cp).length_sq();
                    if d2 < best_d2 {
                        best_d2 = d2;
                        best_pt = cp;
                        best_tri_idx = Some(ti);
                    }
                }
            } else {
                let d_left = aabb_dist_sq(self.nodes[node.left].aabb, p);
                let d_right = aabb_dist_sq(self.nodes[node.right].aabb, p);
                if d_left < d_right {
                    if d_right <= best_d2 {
                        stack.push(node.right);
                    }
                    if d_left <= best_d2 {
                        stack.push(node.left);
                    }
                } else {
                    if d_left <= best_d2 {
                        stack.push(node.left);
                    }
                    if d_right <= best_d2 {
                        stack.push(node.right);
                    }
                }
            }
        }

        best_tri_idx
            .map(|ti| {
                let tri = &self.tris[ti];
                let dist = best_d2.sqrt();
                ClosestHit {
                    point: best_pt,
                    normal: tri.normal,
                    dist,
                    source_name: tri.source_name.clone(),
                }
            })
            .or_else(|| self.closest_point(p, max_dist))
    }

    /// Outward push vector for a point `pt` with preferred cloth/surface outward normal `prefer_n`.
    pub fn point_pushout_aligned(&self, pt: Vec3, margin: f64, prefer_n: Vec3) -> Option<Vec3> {
        if self.nodes.is_empty() {
            return None;
        }
        let root = self.nodes[0].aabb;
        let pad = margin + 0.01;
        if pt.x < root.min.x - pad
            || pt.x > root.max.x + pad
            || pt.y < root.min.y - pad
            || pt.y > root.max.y + pad
            || pt.z < root.min.z - pad
            || pt.z > root.max.z + pad
        {
            return None;
        }
        if self.is_point_inside(pt) {
            if let Some(hit) = self.closest_point_aligned(pt, 1e3, prefer_n) {
                let target = hit.point.add(hit.normal.scale(margin));
                return Some(target.sub(pt));
            }
        } else if let Some(hit) = self.closest_point_aligned(pt, margin, prefer_n) {
            if hit.dist < margin {
                let target = hit.point.add(hit.normal.scale(margin));
                return Some(target.sub(pt));
            }
        }
        None
    }

    /// Check if an arbitrary sample point `pt` (such as an edge midpoint or triangle centroid)
    /// penetrates or lies inside this collider; returns an outward push vector.
    pub fn point_pushout(&self, pt: Vec3, margin: f64) -> Option<Vec3> {
        if self.nodes.is_empty() {
            return None;
        }
        let root = self.nodes[0].aabb;
        let pad = margin + 0.01;
        if pt.x < root.min.x - pad
            || pt.x > root.max.x + pad
            || pt.y < root.min.y - pad
            || pt.y > root.max.y + pad
            || pt.z < root.min.z - pad
            || pt.z > root.max.z + pad
        {
            return None;
        }
        if self.is_point_inside(pt) {
            if let Some(hit) = self.closest_point(pt, 1e3) {
                let target = hit.point.add(hit.normal.scale(margin));
                return Some(target.sub(pt));
            }
        } else if let Some(hit) = self.closest_point(pt, margin) {
            if hit.dist < margin {
                let target = hit.point.add(hit.normal.scale(margin));
                return Some(target.sub(pt));
            }
        }
        None
    }

    /// Check if an edge midpoint `(a + b) * 0.5` penetrates or lies inside this collider;
    /// returns an outward push vector to lift the edge cleanly over sharp corners/curves.
    pub fn edge_midpoint_pushout(&self, a: Vec3, b: Vec3, margin: f64) -> Option<Vec3> {
        self.point_pushout(a.add(b).scale(0.5), margin)
    }
}

fn build_bvh_recursive(tris: &mut [ColliderTri], nodes: &mut Vec<BvhNode>, start: usize, end: usize) -> usize {
    let count = end - start;
    let mut aabb = tris[start].aabb;
    for t in &tris[(start + 1)..end] {
        aabb = aabb.union(t.aabb);
    }
    let node_idx = nodes.len();
    nodes.push(BvhNode {
        aabb,
        left: 0,
        right: 0,
        start,
        count,
    });
    if count <= 4 {
        return node_idx;
    }

    let (sx, sy, sz) = aabb.size();
    let axis = if sx >= sy && sx >= sz {
        0
    } else if sy >= sz {
        1
    } else {
        2
    };
    let slice = &mut tris[start..end];
    slice.sort_by(|a, b| {
        let ca = match axis {
            0 => a.aabb.min.x + a.aabb.max.x,
            1 => a.aabb.min.y + a.aabb.max.y,
            _ => a.aabb.min.z + a.aabb.max.z,
        };
        let cb = match axis {
            0 => b.aabb.min.x + b.aabb.max.x,
            1 => b.aabb.min.y + b.aabb.max.y,
            _ => b.aabb.min.z + b.aabb.max.z,
        };
        ca.total_cmp(&cb)
    });

    let mid = start + count / 2;
    let left = build_bvh_recursive(tris, nodes, start, mid);
    let right = build_bvh_recursive(tris, nodes, mid, end);
    nodes[node_idx].left = left;
    nodes[node_idx].right = right;
    nodes[node_idx].count = 0;
    node_idx
}

#[inline]
pub fn aabb_dist_sq(aabb: Aabb, p: Vec3) -> f64 {
    let dx = if p.x < aabb.min.x {
        aabb.min.x - p.x
    } else if p.x > aabb.max.x {
        p.x - aabb.max.x
    } else {
        0.0
    };
    let dy = if p.y < aabb.min.y {
        aabb.min.y - p.y
    } else if p.y > aabb.max.y {
        p.y - aabb.max.y
    } else {
        0.0
    };
    let dz = if p.z < aabb.min.z {
        aabb.min.z - p.z
    } else if p.z > aabb.max.z {
        p.z - aabb.max.z
    } else {
        0.0
    };
    dx * dx + dy * dy + dz * dz
}

/// Exact closest point on triangle `(a, b, c)` to point `p` (Real-Time Collision Detection, Ericson 5.1.5).
pub fn closest_point_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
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

#[inline]
fn ray_aabb_intersects(origin: Vec3, inv_dir: Vec3, aabb: Aabb, t_min: f64, t_max: f64) -> bool {
    let mut lo = t_min;
    let mut hi = t_max;
    for axis in 0..3 {
        let (o, inv, mn, mx) = match axis {
            0 => (origin.x, inv_dir.x, aabb.min.x, aabb.max.x),
            1 => (origin.y, inv_dir.y, aabb.min.y, aabb.max.y),
            _ => (origin.z, inv_dir.z, aabb.min.z, aabb.max.z),
        };
        if inv.is_infinite() {
            if o < mn || o > mx {
                return false;
            }
        } else {
            let mut t1 = (mn - o) * inv;
            let mut t2 = (mx - o) * inv;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            lo = lo.max(t1);
            hi = hi.min(t2);
            if lo > hi {
                return false;
            }
        }
    }
    true
}

/// Möller-Trumbore ray-triangle intersection (double-sided).
fn ray_triangle_intersect(origin: Vec3, dir: Vec3, v0: Vec3, v1: Vec3, v2: Vec3) -> Option<f64> {
    let e1 = v1.sub(v0);
    let e2 = v2.sub(v0);
    let pvec = dir.cross(e2);
    let det = e1.dot(pvec);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv_det = 1.0 / det;
    let tvec = origin.sub(v0);
    let u = tvec.dot(pvec) * inv_det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let qvec = tvec.cross(e1);
    let v = dir.dot(qvec) * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(qvec) * inv_det;
    if t >= 0.0 {
        Some(t)
    } else {
        None
    }
}

/// Strict interior 3D triangle-triangle intersection test (used for cloth self-intersection detection).
/// Returns `Some(midpoint)` if an edge of either triangle strictly pierces the interior of the other.
pub fn triangles_strictly_intersect(a: [Vec3; 3], b: [Vec3; 3]) -> Option<Vec3> {
    let eps = 1e-4;
    let mut hits = Vec::new();
    for i in 0..3 {
        let p0 = a[i];
        let p1 = a[(i + 1) % 3];
        if let Some(pt) = segment_pierces_triangle_interior(p0, p1, b, eps) {
            hits.push(pt);
        }
        let q0 = b[i];
        let q1 = b[(i + 1) % 3];
        if let Some(pt) = segment_pierces_triangle_interior(q0, q1, a, eps) {
            hits.push(pt);
        }
    }
    if hits.is_empty() {
        None
    } else {
        let mut sum = Vec3::ZERO;
        for h in &hits {
            sum = sum.add(*h);
        }
        Some(sum.scale(1.0 / (hits.len() as f64)))
    }
}

fn segment_pierces_triangle_interior(p0: Vec3, p1: Vec3, tri: [Vec3; 3], margin: f64) -> Option<Vec3> {
    let d = p1.sub(p0);
    let len = d.length();
    if len <= 1e-9 {
        return None;
    }
    let dir = d.scale(1.0 / len);
    let e1 = tri[1].sub(tri[0]);
    let e2 = tri[2].sub(tri[0]);
    let pvec = dir.cross(e2);
    let det = e1.dot(pvec);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv_det = 1.0 / det;
    let tvec = p0.sub(tri[0]);
    let u = tvec.dot(pvec) * inv_det;
    let qvec = tvec.cross(e1);
    let v = dir.dot(qvec) * inv_det;
    let w = 1.0 - u - v;
    if u <= margin || v <= margin || w <= margin {
        return None;
    }
    let t = e2.dot(qvec) * inv_det;
    let frac = t / len;
    if frac > margin && frac < 1.0 - margin {
        Some(p0.add(d.scale(frac)))
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Deterministic spatial-hash self-collision for cloth / particle clouds
// ---------------------------------------------------------------------------

/// Push pairs of non-adjacent particles apart when closer than `min_dist`, deterministically.
/// `grid_coords` (optional): if provided, skips pairs with Chebyshev grid distance <= 1 (immediate neighbors).
pub fn resolve_self_collision_particles(
    pos: &mut [Vec3],
    inv_mass: &[f64],
    active: &[bool],
    grid_coords: Option<&[(i32, i32)]>,
    min_dist: f64,
    stiffness: f64,
) {
    let n = pos.len();
    if n < 4 || min_dist <= 1e-6 {
        return;
    }
    let cell_size = (min_dist * 1.25).max(0.008);
    let inv_cell = 1.0 / cell_size;

    // Build deterministic sorted `(cell_key, particle_idx)` list (zero HashMap iteration order!).
    let mut entries: Vec<((i32, i32, i32), usize)> = Vec::with_capacity(n);
    for i in 0..n {
        if !active[i] {
            continue;
        }
        let p = pos[i];
        let cx = (p.x * inv_cell).floor() as i32;
        let cy = (p.y * inv_cell).floor() as i32;
        let cz = (p.z * inv_cell).floor() as i32;
        entries.push(((cx, cy, cz), i));
    }
    entries.sort_unstable();

    // Build cell range index via binary search / linear scan.
    let mut cell_starts: Vec<((i32, i32, i32), usize, usize)> = Vec::with_capacity(entries.len() / 2 + 1);
    let mut idx = 0;
    while idx < entries.len() {
        let key = entries[idx].0;
        let start = idx;
        while idx < entries.len() && entries[idx].0 == key {
            idx += 1;
        }
        cell_starts.push((key, start, idx));
    }

    let min_d2 = min_dist * min_dist;
    // Check each cell against itself and the 13 forward neighbor cells (deterministic order).
    const OFFSETS: [(i32, i32, i32); 14] = [
        (0, 0, 0),
        (1, 0, 0),
        (-1, 1, 0),
        (0, 1, 0),
        (1, 1, 0),
        (-1, -1, 1),
        (0, -1, 1),
        (1, -1, 1),
        (-1, 0, 1),
        (0, 0, 1),
        (1, 0, 1),
        (-1, 1, 1),
        (0, 1, 1),
        (1, 1, 1),
    ];

    for ci in 0..cell_starts.len() {
        let (key, s_a, e_a) = cell_starts[ci];
        for &(ox, oy, oz) in &OFFSETS {
            let nk = (key.0 + ox, key.1 + oy, key.2 + oz);
            let same_cell = ox == 0 && oy == 0 && oz == 0;
            let (s_b, e_b) = if same_cell {
                (s_a, e_a)
            } else if let Ok(bi) = cell_starts.binary_search_by_key(&nk, |&(k, _, _)| k) {
                (cell_starts[bi].1, cell_starts[bi].2)
            } else {
                continue;
            };

            for ia in s_a..e_a {
                let a = entries[ia].1;
                let b_start = if same_cell { ia + 1 } else { s_b };
                for ib in b_start..e_b {
                    let b = entries[ib].1;
                    let w_sum = inv_mass[a] + inv_mass[b];
                    if w_sum <= 0.0 {
                        continue;
                    }
                    if let Some(gc) = grid_coords {
                        let du = (gc[a].0 - gc[b].0).abs();
                        let dv = (gc[a].1 - gc[b].1).abs();
                        if du <= 2 && dv <= 2 {
                            continue;
                        }
                    } else if a.abs_diff(b) <= 2 {
                        continue;
                    }
                    let diff = pos[b].sub(pos[a]);
                    let d2 = diff.length_sq();
                    if d2 >= min_d2 || d2 <= 1e-16 {
                        continue;
                    }
                    let d = d2.sqrt();
                    let corr = ((min_dist - d) / d) * stiffness;
                    let delta = diff.scale(corr / w_sum);
                    if inv_mass[a] > 0.0 {
                        pos[a] = pos[a].sub(delta.scale(inv_mass[a]));
                    }
                    if inv_mass[b] > 0.0 {
                        pos[b] = pos[b].add(delta.scale(inv_mass[b]));
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Coil path specification & geometry (`mw.path.coil(...)`)
// ---------------------------------------------------------------------------

/// Specification for a coiled rope/hose path lying flat, stacked on a surface, or hung on a hook.
#[derive(Debug, Clone, PartialEq)]
pub struct CoilSpec {
    pub turns: f64,
    pub outer_radius: f64,
    /// Vertical rise over the coil (`0.0` = flat spiral on surface; `> 0.0` = stacked turns).
    pub rise: f64,
    /// Height of the supporting surface in metres (`0.0` for `"ground"`).
    pub base_y: f64,
    /// Center `(x, z)` in metres.
    pub center_xz: [f64; 2],
    /// Optional explicit rope radius hint (overridden by `mw.rope(..., radius=r)` when swept).
    pub rope_radius_hint: f64,
    /// Optional hook top-center `[x, top_y, z]` when loops hang vertically on a hook/peg.
    pub hung_on: Option<[f64; 3]>,
    /// Stacking axis for `hung_on` vertical loops (default `[0, 0, 1]` = front).
    pub hang_axis: [f64; 3],
    pub seed: i64,
}

impl CoilSpec {
    pub fn validate(&self) -> Result<(), String> {
        if !self.turns.is_finite() || self.turns <= 0.25 {
            return Err(format!(
                "turns: invalid value {}; must be a finite number > 0.25",
                self.turns
            ));
        }
        if !self.outer_radius.is_finite() || self.outer_radius <= 0.005 {
            return Err(format!(
                "radius: invalid value {}; must be a finite number > 0.005",
                self.outer_radius
            ));
        }
        if !self.rise.is_finite() || self.rise < 0.0 {
            return Err(format!(
                "rise: invalid value {}; must be a finite number >= 0",
                self.rise
            ));
        }
        if !self.base_y.is_finite() {
            return Err("lying_on: invalid surface height".to_string());
        }
        Ok(())
    }
}

/// Build a dense centerline polyline for a coil with exact rope radius `rope_r`.
/// - When `rise == 0.0`: flat Archimedean spiral lying flush at `y = base_y + rope_r`,
///   each turn touching its neighbor (`dr = 2 * rope_r * 0.985`), automatically stacking
///   a second/third layer cleanly in the hexagonal groove (`dy = 1.72 * rope_r`) if `turns`
///   exceed available radial room!
/// - When `rise > 0.0`: stacked helical coil starting flush at `y = base_y + rope_r`,
///   with per-turn vertical step clamped to `<= 2 * rope_r * 0.98` so turns physically rest
///   on each other rather than floating like a spring.
pub fn build_coil_centerline(spec: &CoilSpec, rope_r: f64, samples_per_turn: usize) -> Vec<Vec3> {
    let r_tube = rope_r.max(0.002);
    let total_samples = ((spec.turns * (samples_per_turn as f64)).ceil() as usize).max(16);
    let radial_step = 2.0 * r_tube * 0.985;
    let min_inner_r = (r_tube * 2.4).min(spec.outer_radius * 0.45);
    let usable_radial = (spec.outer_radius - min_inner_r).max(radial_step * 0.5);
    let turns_per_layer = (usable_radial / radial_step).floor().max(1.0);

    let mut rng = DetRng::new(spec.seed ^ 0x2011_5EED_i64);
    let phase_a = rng.uniform(0.0, 2.0 * PI);
    let phase_b = rng.uniform(0.0, 2.0 * PI);

    // Vertical hanging coil wrapped over a hook/peg (`hung_on = Some([hx, top_y, hz])`).
    if let Some([hx, h_top_y, hz]) = spec.hung_on {
        let mut w_axis = Vec3::new(spec.hang_axis[0], 0.0, spec.hang_axis[2]);
        if w_axis.length() < 1e-6 {
            w_axis = Vec3::new(0.0, 0.0, 1.0);
        } else {
            w_axis = w_axis.normalize();
        }
        let u_axis = Vec3::new(w_axis.z, 0.0, -w_axis.x).normalize();
        let axial_step = 2.0 * r_tube * 0.99;
        // Start on lower-left hanging tail (-0.72 * pi) so `turns` passes over the hook cleanly and ends on a lower tail.
        let theta0 = -0.72 * PI;
        let mut pts = Vec::with_capacity(total_samples + 1);
        for i in 0..=total_samples {
            let t = (i as f64) / (total_samples as f64);
            let turn_pos = t * spec.turns;
            let theta = theta0 + turn_pos * 2.0 * PI;
            let sin_t = theta.sin();
            let cos_t = theta.cos();
            let wobble = (0.03 * spec.outer_radius)
                * ((turn_pos * 1.9 + phase_a).sin() * 0.6 + (theta * 2.0 + phase_b).cos() * 0.4);
            // Natural teardrop loop silhouette: narrow over the hook saddle (sin_t = +1), fuller at the bottom (sin_t = -1).
            let bottom_frac = (1.0 - sin_t) * 0.5; // 0 at top of hook, 1 at bottom of loop
            let rx = (spec.outer_radius * (0.52 + 0.28 * bottom_frac) + wobble * 0.4).max(r_tube * 2.5);
            let ry = spec.outer_radius * 1.18 + wobble * 0.35;
            let u_val = rx * cos_t;
            let y_val = (h_top_y + r_tube + 0.004) - ry * (1.0 - sin_t);
            let w_val = (turn_pos - 0.5 * spec.turns) * axial_step;
            let p = Vec3::new(hx, y_val, hz)
                .add(u_axis.scale(u_val))
                .add(w_axis.scale(w_val));
            pts.push(p);
        }
        return pts;
    }

    let mut pts = Vec::with_capacity(total_samples + 1);
    for i in 0..=total_samples {
        let t = (i as f64) / (total_samples as f64);
        let turn_pos = t * spec.turns;
        let theta = turn_pos * 2.0 * PI;

        // Subtle organic variation (< 6% of tube radius) so turns feel hand-coiled while staying touching.
        let wobble = (0.04 * r_tube)
            * ((theta * 2.0 + phase_a).sin() * 0.6 + (theta * 3.0 + phase_b).cos() * 0.4);

        let (rad, y) = if spec.rise <= 1e-6 {
            // Flat coil lying on surface; if turns exceed one layer, climb smoothly into groove above.
            let layer_idx = (turn_pos / turns_per_layer).floor();
            let in_layer = turn_pos - layer_idx * turns_per_layer;
            let li = layer_idx as usize;
            let base_rad = if (li & 1) == 0 {
                // Spiral inward from outer_radius
                spec.outer_radius - in_layer * radial_step
            } else {
                // Spiral outward nested in the groove (+0.5 * radial_step offset)
                min_inner_r + 0.5 * radial_step + in_layer * radial_step
            };
            let clamped_r = base_rad.clamp(min_inner_r, spec.outer_radius);
            let layer_y = spec.base_y + r_tube + layer_idx * (r_tube * 1.72);
            // Smooth transition ramp over the first 0.20 turn of each new layer
            let y_smooth = if li > 0 && in_layer < 0.20 {
                let f = in_layer / 0.20;
                let s = f * f * (3.0 - 2.0 * f);
                let prev_y = spec.base_y + r_tube + (layer_idx - 1.0) * (r_tube * 1.72);
                prev_y + (layer_y - prev_y) * s
            } else {
                layer_y
            };
            (clamped_r + wobble, y_smooth)
        } else {
            // Stacked coil: climb monotonically while clamping per-turn step <= 1.96 * r_tube so turns touch!
            let max_step = 2.0 * r_tube * 0.98;
            let step_per_turn = (spec.rise / spec.turns.max(1.0)).min(max_step);
            let y_val = spec.base_y + r_tube + turn_pos * step_per_turn;
            // Gentle inward taper as the stack rises so upper turns nestle slightly inward.
            let taper = 1.0 - 0.06 * t;
            let r_val = (spec.outer_radius * taper + wobble).max(min_inner_r);
            (r_val, y_val)
        };

        let x = spec.center_xz[0] + rad * theta.cos();
        let z = spec.center_xz[1] + rad * theta.sin();
        pts.push(Vec3::new(x, y, z));
    }
    pts
}

// ---------------------------------------------------------------------------
// 1D Deterministic Rope / Cable Settling Solver
// ---------------------------------------------------------------------------

/// Specification for settling a rope or tube under gravity and collisions.
#[derive(Debug, Clone, PartialEq)]
pub struct RopeSettleSpec {
    pub raw_points: Vec<Vec3>,
    pub radius: f64,
    pub slack: f64,
    pub gravity: f64,
    /// `None` = `"auto"` (up to 240 steps with early rest detection); `Some(n)` = fixed `n` steps.
    pub steps: Option<usize>,
    pub pin_start: bool,
    pub pin_end: bool,
    pub floor_y: Option<f64>,
    pub explicit_colliders: Vec<ColliderTri>,
    pub collider_names: Vec<String>,
    /// When true, also collide with all other static parts in the `Asset` at build time.
    pub auto_scene_collide: bool,
    pub twist: f64,
    pub sides: Option<usize>,
    pub caps: bool,
    pub seed: i64,
}

/// Stored inside `Primitive::Rope(Box<RopePrimitive>)` in `scene.rs`.
#[derive(Debug, Clone, PartialEq)]
pub struct RopePrimitive {
    pub centerline: Vec<Vec3>,
    pub radius: f64,
    pub twist: f64,
    pub sides: Option<usize>,
    pub caps: bool,
    pub settled: bool,
    pub steps_run: usize,
    pub final_max_move_m: f64,
    pub is_coil: bool,
    pub coil_turns: f64,
    pub seed: i64,
    pub settle_spec: Option<RopeSettleSpec>,
}

/// Resolve any `settle=True` ropes with `auto_scene_collide` against all other parts in the asset.
pub fn resolve_scene_ropes(
    meshes: &mut [PartMesh],
    specs: &[Option<(RopeSettleSpec, crate::math::RigidTransform)>],
    detail: DetailLevel,
) {
    if !specs.iter().any(Option::is_some) {
        return;
    }
    for (mi, spec_opt) in specs.iter().enumerate() {
        let Some((spec, xform)) = spec_opt else {
            continue;
        };
        if !spec.auto_scene_collide {
            continue;
        }
        // Build combined BVH of explicit colliders + all other non-rope meshes in the asset
        let mut all_tris = spec.explicit_colliders.clone();
        for (oi, other) in meshes.iter().enumerate() {
            if oi == mi || other.triangles.is_empty() {
                continue;
            }
            if other.soft_meta.as_ref().is_some_and(|sm| sm.kind == SoftKind::Rope) {
                continue;
            }
            for t in &other.triangles {
                if let Some(ct) = ColliderTri::from_verts(t.v, other.name.clone()) {
                    all_tris.push(ct);
                }
            }
        }
        if all_tris.is_empty() {
            continue;
        }
        let bvh = ColliderBvh::build(all_tris);
        let world_raw: Vec<Vec3> = spec
            .raw_points
            .iter()
            .map(|p| xform.transform_point(*p))
            .collect();
        let res = settle_rope_polyline(
            &world_raw,
            spec.radius,
            spec.slack,
            spec.gravity,
            spec.steps,
            spec.pin_start,
            spec.pin_end,
            spec.floor_y,
            &bvh,
            spec.seed,
        );
        let sides = spec.sides.unwrap_or_else(|| detail.circle_sides().min(16));
        if let Ok((mut tris, pinches, curved)) = build_rope_mesh_triangles(
            &res.points,
            spec.radius,
            sides,
            spec.twist,
            false,
            spec.caps,
            detail,
            0,
        ) {
            if !tris.is_empty() {
                let pm = &mut meshes[mi];
                if pm.is_smooth {
                    crate::smooth::compute_smooth_normals(&mut tris, pm.crease_deg);
                }
                let mut aabb = Aabb::from_points(&tris[0].v);
                for t in &tris[1..] {
                    aabb = aabb.union(Aabb::from_points(&t.v));
                }
                pm.triangles = tris;
                pm.bounds = aabb;
                pm.pinch_points = pinches;
                pm.curved_info = curved;
                if let Some(ref mut meta) = pm.soft_meta {
                    meta.rope_centerline = res.points;
                    meta.settled = res.settled;
                    meta.steps_run = res.steps_run;
                    meta.final_max_move_m = res.final_max_move_m;
                }
            }
        }
    }
}

/// Result of settling a 1D rope polyline.
#[derive(Debug, Clone)]
pub struct RopeSettleResult {
    pub points: Vec<Vec3>,
    pub settled: bool,
    pub steps_run: usize,
    pub final_max_move_m: f64,
}

/// Resample a polyline to `num_nodes` evenly spaced points along arc length.
pub fn resample_polyline(points: &[Vec3], num_nodes: usize) -> Vec<Vec3> {
    let n = points.len();
    if n < 2 || num_nodes < 2 {
        return points.to_vec();
    }
    let mut cum = Vec::with_capacity(n);
    cum.push(0.0_f64);
    let mut total = 0.0_f64;
    for w in points.windows(2) {
        total += w[1].sub(w[0]).length();
        cum.push(total);
    }
    if total <= 1e-12 {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity(num_nodes);
    let mut seg = 0_usize;
    for i in 0..num_nodes {
        let target = total * (i as f64) / ((num_nodes - 1) as f64);
        while seg + 1 < n - 1 && cum[seg + 1] < target {
            seg += 1;
        }
        let s0 = cum[seg];
        let s1 = cum[seg + 1];
        let frac = if s1 - s0 > 1e-12 {
            ((target - s0) / (s1 - s0)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        out.push(points[seg].add(points[seg + 1].sub(points[seg]).scale(frac)));
    }
    out
}

/// Deterministic PBD relaxation of a 1D rope/cable under gravity, slack, ground, and collider BVH.
pub fn settle_rope_polyline(
    raw_points: &[Vec3],
    radius: f64,
    slack: f64,
    gravity: f64,
    steps_opt: Option<usize>,
    pin_start: bool,
    pin_end: bool,
    floor_y: Option<f64>,
    bvh: &ColliderBvh,
    seed: i64,
) -> RopeSettleResult {
    let mut raw_len = 0.0_f64;
    for w in raw_points.windows(2) {
        raw_len += w[1].sub(w[0]).length();
    }
    let desired_spacing = (radius * 2.4).clamp(0.016, 0.05);
    let num_nodes = ((raw_len / desired_spacing).ceil() as usize).clamp(16, 160);
    let mut pos = resample_polyline(raw_points, num_nodes);
    let n = pos.len();
    if n < 2 {
        return RopeSettleResult {
            points: pos,
            settled: true,
            steps_run: 0,
            final_max_move_m: 0.0,
        };
    }

    let rest_seg = (raw_len * (1.0 + slack.max(0.0))) / ((n - 1) as f64);
    let mut inv_mass = vec![1.0_f64; n];
    if pin_start {
        inv_mass[0] = 0.0;
    }
    if pin_end {
        inv_mass[n - 1] = 0.0;
    }

    // Small deterministic symmetry-breaking sag/offset when slack > 0 and no collider is present
    // (when colliders are present, gravity itself sags the rope cleanly around hooks/rails without tunneling!).
    let mut rng = DetRng::new(seed ^ 0x109E_5E77_i64);
    if slack > 1e-4 && bvh.is_empty() {
        let sag_init = (raw_len * slack.sqrt() * 0.22).min(raw_len * 0.35);
        for i in 1..(n - 1) {
            let f = (i as f64) / ((n - 1) as f64);
            let arch = (f * PI).sin();
            pos[i].y -= sag_init * arch * 0.35;
            pos[i].x += rng.uniform(-0.0005, 0.0005);
            pos[i].z += rng.uniform(-0.0005, 0.0005);
        }
    }

    let mut prev = pos.clone();
    let pinned_pos = pos.clone();

    // Detect looped/coiled ropes (total path length >> end-to-end chord) so coiled hoses hung on a hook
    // retain realistic elastic hose stiffness and sag into open, plump teardrop loops instead of collapsing flat.
    let end_chord = pos[n - 1].sub(pos[0]).length();
    let is_looped = n >= 40 && raw_len > (end_chord * 2.4).max(0.9);
    let init_4hop: Vec<f64> = if is_looped {
        (0..n.saturating_sub(4))
            .map(|i| pos[i + 4].sub(pos[i]).length() * 0.96)
            .collect()
    } else {
        Vec::new()
    };
    let init_7hop: Vec<f64> = if is_looped {
        (0..n.saturating_sub(7))
            .map(|i| pos[i + 7].sub(pos[i]).length() * 0.92)
            .collect()
    } else {
        Vec::new()
    };
    // Approximate half-turn stride (~16..22 nodes) to keep coiled loops plump and open under gravity
    let half_turn_hop = if is_looped { (n / 7).clamp(12, 22) } else { 0 };
    let init_diam: Vec<f64> = if is_looped && half_turn_hop > 0 {
        (0..n.saturating_sub(half_turn_hop))
            .map(|i| pos[i + half_turn_hop].sub(pos[i]).length() * 0.80)
            .collect()
    } else {
        Vec::new()
    };

    // Slice 34: a given `steps` follows the auto schedule (crate::soft_schedule).
    let auto_len = crate::soft_schedule::auto_len(SoftKind::Rope);
    let max_steps = crate::soft_schedule::max_steps(steps_opt, auto_len);
    let dt = 1.0 / 60.0_f64;
    let dt2 = dt * dt;
    let g_vec = Vec3::new(0.0, -9.81 * gravity, 0.0);
    let rest_thresh = 0.00055_f64; // 0.55 mm/step
    let margin = radius + 0.0006;

    let mut top_contact = vec![false; n];
    let mut side_contact = vec![false; n];
    let mut steps_run = 0_usize;
    let mut final_max_move = 0.0_f64;
    let mut came_to_rest = false;
    let pin_clear_r = (radius * 3.0).max(0.03);

    for step in 0..max_steps {
        steps_run = step + 1;
        let step_start_pos = pos.clone();
        let phase = crate::soft_schedule::phase(step, steps_opt, auto_len);
        // Progressive air damping so swinging ropes/hoses settle cleanly to rest without bouncing forever
        let damping = if phase > 120 {
            0.50
        } else if phase > 60 {
            0.70
        } else {
            0.86
        };
        for c in &mut top_contact {
            *c = false;
        }
        for c in &mut side_contact {
            *c = false;
        }

        // 1. Verlet integration (capped step size prevents tunneling through hooks/rails)
        for i in 0..n {
            if inv_mass[i] == 0.0 {
                pos[i] = pinned_pos[i];
                prev[i] = pinned_pos[i];
                continue;
            }
            let vel = pos[i].sub(prev[i]).scale(damping);
            prev[i] = pos[i];
            let mut next = pos[i].add(vel).add(g_vec.scale(dt2));
            let d = next.sub(pos[i]);
            let dl = d.length();
            if dl > 0.015 {
                next = pos[i].add(d.scale(0.015 / dl));
            }
            pos[i] = next;
        }

        // 2. Distance + smooth hose/rope bending constraints (symmetric sweeps per step; never mutate `prev` inside loop)
        for iter in 0..20 {
            let reverse = (iter & 1) == 1;
            for k in 0..(n - 1) {
                let i = if reverse { (n - 2) - k } else { k };
                let j = i + 1;
                let w_sum = inv_mass[i] + inv_mass[j];
                if w_sum <= 0.0 {
                    continue;
                }
                let diff = pos[j].sub(pos[i]);
                let len = diff.length();
                if len <= 1e-12 {
                    continue;
                }
                let corr = (len - rest_seg) / len;
                let delta = diff.scale(corr / w_sum);
                if inv_mass[i] > 0.0 {
                    pos[i] = pos[i].add(delta.scale(inv_mass[i]));
                }
                if inv_mass[j] > 0.0 {
                    pos[j] = pos[j].sub(delta.scale(inv_mass[j]));
                }
            }
            // Smooth 2-hop & 3-hop bend stiffness (gives hanging hoses/ropes natural plump U-loops without sharp kinks)
            if iter % 4 == 0 {
                let min_2hop = rest_seg * 1.78;
                for i in 0..(n - 2) {
                    let j = i + 2;
                    let w_sum = inv_mass[i] + inv_mass[j];
                    if w_sum <= 0.0 {
                        continue;
                    }
                    let diff = pos[j].sub(pos[i]);
                    let len = diff.length();
                    if len > 1e-12 && len < min_2hop {
                        let corr = ((len - min_2hop) / len) * 0.28;
                        let delta = diff.scale(corr / w_sum);
                        if inv_mass[i] > 0.0 {
                            pos[i] = pos[i].add(delta.scale(inv_mass[i]));
                        }
                        if inv_mass[j] > 0.0 {
                            pos[j] = pos[j].sub(delta.scale(inv_mass[j]));
                        }
                    }
                }
                let min_3hop = rest_seg * 2.48;
                for i in 0..n.saturating_sub(3) {
                    let j = i + 3;
                    let w_sum = inv_mass[i] + inv_mass[j];
                    if w_sum <= 0.0 {
                        continue;
                    }
                    let diff = pos[j].sub(pos[i]);
                    let len = diff.length();
                    if len > 1e-12 && len < min_3hop {
                        let corr = ((len - min_3hop) / len) * 0.14;
                        let delta = diff.scale(corr / w_sum);
                        if inv_mass[i] > 0.0 {
                            pos[i] = pos[i].add(delta.scale(inv_mass[i]));
                        }
                        if inv_mass[j] > 0.0 {
                            pos[j] = pos[j].sub(delta.scale(inv_mass[j]));
                        }
                    }
                }
                // Elastic hose/coil hoop-memory constraints on looped ropes so hung coils sag into plump open loops
                if is_looped {
                    for (i, &min_c4) in init_4hop.iter().enumerate() {
                        let j = i + 4;
                        let w_sum = inv_mass[i] + inv_mass[j];
                        if w_sum <= 0.0 {
                            continue;
                        }
                        let diff = pos[j].sub(pos[i]);
                        let len = diff.length();
                        if len > 1e-12 && len < min_c4 {
                            let corr = ((len - min_c4) / len) * 0.26;
                            let delta = diff.scale(corr / w_sum);
                            if inv_mass[i] > 0.0 {
                                pos[i] = pos[i].add(delta.scale(inv_mass[i]));
                            }
                            if inv_mass[j] > 0.0 {
                                pos[j] = pos[j].sub(delta.scale(inv_mass[j]));
                            }
                        }
                    }
                    for (i, &min_c7) in init_7hop.iter().enumerate() {
                        let j = i + 7;
                        let w_sum = inv_mass[i] + inv_mass[j];
                        if w_sum <= 0.0 {
                            continue;
                        }
                        let diff = pos[j].sub(pos[i]);
                        let len = diff.length();
                        if len > 1e-12 && len < min_c7 {
                            let corr = ((len - min_c7) / len) * 0.22;
                            let delta = diff.scale(corr / w_sum);
                            if inv_mass[i] > 0.0 {
                                pos[i] = pos[i].add(delta.scale(inv_mass[i]));
                            }
                            if inv_mass[j] > 0.0 {
                                pos[j] = pos[j].sub(delta.scale(inv_mass[j]));
                            }
                        }
                    }
                    for (i, &min_d) in init_diam.iter().enumerate() {
                        let j = i + half_turn_hop;
                        let w_sum = inv_mass[i] + inv_mass[j];
                        if w_sum <= 0.0 {
                            continue;
                        }
                        let diff = pos[j].sub(pos[i]);
                        let len = diff.length();
                        if len > 1e-12 && len < min_d {
                            let corr = ((len - min_d) / len) * 0.28;
                            let delta = diff.scale(corr / w_sum);
                            if inv_mass[i] > 0.0 {
                                pos[i] = pos[i].add(delta.scale(inv_mass[i]));
                            }
                            if inv_mass[j] > 0.0 {
                                pos[j] = pos[j].sub(delta.scale(inv_mass[j]));
                            }
                        }
                    }
                }
            }

            // 3. Floor & BVH collider projections (every 5th iter + final iter, updates `pos` only)
            if iter % 5 == 4 || iter == 19 {
                for i in 0..n {
                    if inv_mass[i] == 0.0 {
                        pos[i] = pinned_pos[i];
                        continue;
                    }
                    if let Some(fy) = floor_y {
                        let min_y = fy + radius;
                        if pos[i].y < min_y {
                            pos[i].y = min_y;
                            side_contact[i] = true;
                        }
                    }
                    if !bvh.is_empty() {
                        // Skip collider pushout right inside a pinned anchor knot (ring/post attachment)
                        let near_pin = (pin_start && pos[i].sub(pinned_pos[0]).length() < pin_clear_r)
                            || (pin_end && pos[i].sub(pinned_pos[n - 1]).length() < pin_clear_r);
                        if !near_pin {
                            if let Some((resolved, nrm)) = bvh.resolve_point(prev[i], pos[i], margin) {
                                pos[i] = resolved;
                                if nrm.y > 0.40 {
                                    top_contact[i] = true;
                                } else {
                                    side_contact[i] = true;
                                }
                            }
                        }
                    }
                }
            }
        }

        // Apply contact friction ONCE per step after constraints converge:
        // strong capstan friction over hooks/rails (`top_contact`) prevents coiled loops from sliding off!
        for i in 0..n {
            if inv_mass[i] <= 0.0 {
                continue;
            }
            if top_contact[i] {
                prev[i] = prev[i].add(pos[i].sub(prev[i]).scale(0.96));
            } else if side_contact[i] {
                prev[i] = prev[i].add(pos[i].sub(prev[i]).scale(0.78));
            }
        }

        // 4. Non-adjacent rope self-collision (keeps coiled/hanging turns touching cleanly without interpenetrating)
        let min_sep = 2.0 * radius;
        let min_sep_sq = min_sep * min_sep;
        for i in 0..n {
            for j in (i + 3)..n {
                let w_sum = inv_mass[i] + inv_mass[j];
                if w_sum <= 0.0 {
                    continue;
                }
                let diff = pos[j].sub(pos[i]);
                let d2 = diff.length_sq();
                if d2 < min_sep_sq && d2 > 1e-14 {
                    let d = d2.sqrt();
                    let delta = diff.scale(((min_sep - d) / d) * 0.55 / w_sum);
                    if inv_mass[i] > 0.0 {
                        pos[i] = pos[i].sub(delta.scale(inv_mass[i]));
                    }
                    if inv_mass[j] > 0.0 {
                        pos[j] = pos[j].add(delta.scale(inv_mass[j]));
                    }
                }
            }
        }
        // Re-project colliders once after self-collision so adjacent loops never push into the board/hook
        if !bvh.is_empty() || floor_y.is_some() {
            for i in 0..n {
                if inv_mass[i] == 0.0 {
                    pos[i] = pinned_pos[i];
                    continue;
                }
                if let Some(fy) = floor_y {
                    let min_y = fy + radius;
                    if pos[i].y < min_y {
                        pos[i].y = min_y;
                    }
                }
                if !bvh.is_empty() {
                    let near_pin = (pin_start && pos[i].sub(pinned_pos[0]).length() < pin_clear_r)
                        || (pin_end && pos[i].sub(pinned_pos[n - 1]).length() < pin_clear_r);
                    if !near_pin {
                        if let Some((resolved, _)) = bvh.resolve_point(prev[i], pos[i], margin) {
                            pos[i] = resolved;
                        }
                    }
                }
            }
        }

        // Measure max movement this step
        let mut max_mv = 0.0_f64;
        for i in 0..n {
            let mv = pos[i].sub(step_start_pos[i]).length();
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

    if steps_opt.is_some() && !came_to_rest {
        came_to_rest = final_max_move < rest_thresh * 3.0;
    }

    RopeSettleResult {
        points: pos,
        settled: came_to_rest,
        steps_run,
        final_max_move_m: final_max_move,
    }
}

// ---------------------------------------------------------------------------
// Twisted Rope Mesh Builder (smooth tube + `--quality final` modelled strands)
// ---------------------------------------------------------------------------

/// Build rope triangles from a centerline polyline.
/// When `modelled_strands` is true and `twist_strands > 0.0`, generates a closed watertight
/// multi-lobe helical laid-rope geometry (for `--quality final`).
pub fn build_rope_mesh_triangles(
    centerline: &[Vec3],
    radius: f64,
    sides: usize,
    twist_strands: f64,
    modelled_strands: bool,
    caps: bool,
    detail: DetailLevel,
    color_idx: usize,
) -> Result<(Vec<Triangle>, Vec<Vec3>, Vec<CurvedSurfaceInfo>), String> {
    if !modelled_strands || twist_strands <= 0.0 {
        let cp = CurvePath::from_points(centerline.to_vec(), false, false)?;
        let (tris, pinches, curved) =
            build_tube_local(&cp, &[radius], Some(sides), caps, detail);
        return Ok((tris, pinches, curved));
    }

    // Modelled helical multi-strand rope cross-section along parallel-transport frames.
    let n_strands = twist_strands.round().clamp(2.0, 6.0) as usize;
    let ring_sides = (n_strands * 4).max(12);
    let lay_pitch = (radius * 10.0).max(0.045);

    // Subdivide centerline densely enough that twist rotates <= 40 deg per ring while staying budget-friendly.
    let mut total_len = 0.0_f64;
    for w in centerline.windows(2) {
        total_len += w[1].sub(w[0]).length();
    }
    let min_steps_for_twist = ((total_len / lay_pitch) * 9.0).ceil() as usize;
    let num_rings = centerline.len().max(min_steps_for_twist).clamp(16, 180);
    let pts = resample_polyline(centerline, num_rings);

    let m = pts.len();
    let mut tangents = Vec::with_capacity(m);
    for i in 0..m {
        let t = if i == 0 {
            pts[1].sub(pts[0])
        } else if i + 1 == m {
            pts[m - 1].sub(pts[m - 2])
        } else {
            pts[i + 1].sub(pts[i - 1])
        };
        let l = t.length();
        tangents.push(if l > 1e-12 {
            t.scale(1.0 / l)
        } else {
            Vec3::new(0.0, 1.0, 0.0)
        });
    }

    // Parallel-transport (Bishop) frame along polyline
    let t0 = tangents[0];
    let up_ref = if t0.y.abs() < 0.9 {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        Vec3::new(1.0, 0.0, 0.0)
    };
    let mut n_cur = up_ref.sub(t0.scale(up_ref.dot(t0))).normalize();
    let mut b_cur = t0.cross(n_cur).normalize();

    let mut rings: Vec<Vec<Vec3>> = Vec::with_capacity(m);
    let mut arc_s: Vec<f64> = Vec::with_capacity(m);
    let mut s_acc = 0.0_f64;

    for i in 0..m {
        if i > 0 {
            s_acc += pts[i].sub(pts[i - 1]).length();
            let ti = tangents[i];
            let axis = tangents[i - 1].cross(ti);
            let axis_len = axis.length();
            if axis_len > 1e-9 {
                let cos_a = tangents[i - 1].dot(ti).clamp(-1.0, 1.0);
                let sin_a = axis_len;
                let k = axis.scale(1.0 / axis_len);
                // Rodrigues rotation of n_cur
                n_cur = n_cur
                    .scale(cos_a)
                    .add(k.cross(n_cur).scale(sin_a))
                    .add(k.scale(k.dot(n_cur) * (1.0 - cos_a)))
                    .normalize();
            }
            n_cur = n_cur.sub(ti.scale(n_cur.dot(ti))).normalize();
            b_cur = ti.cross(n_cur).normalize();
        }
        arc_s.push(s_acc);

        let twist_angle = 2.0 * PI * (s_acc / lay_pitch);
        let mut ring = Vec::with_capacity(ring_sides);
        for k in 0..ring_sides {
            let theta = 2.0 * PI * (k as f64) / (ring_sides as f64);
            let lobe_phase = 0.5 * (n_strands as f64) * (theta + twist_angle);
            let lobe = lobe_phase.cos().abs().powf(0.70);
            let r_local = radius * (0.82 + 0.24 * lobe);
            let offset = n_cur
                .scale(r_local * theta.cos())
                .add(b_cur.scale(r_local * theta.sin()));
            ring.push(pts[i].add(offset));
        }
        rings.push(ring);
    }

    let circ_m = 2.0 * PI * radius;
    let mut tris = Vec::with_capacity((m - 1) * ring_sides * 2 + if caps { ring_sides * 2 } else { 0 });

    for i in 0..(m - 1) {
        let v0 = arc_s[i];
        let v1 = arc_s[i + 1];
        for k in 0..ring_sides {
            let kn = (k + 1) % ring_sides;
            let u0 = circ_m * (k as f64) / (ring_sides as f64);
            let u1 = circ_m * ((k + 1) as f64) / (ring_sides as f64);
            let p00 = rings[i][k];
            let p10 = rings[i][kn];
            let p01 = rings[i + 1][k];
            let p11 = rings[i + 1][kn];

            push_rope_tri(&mut tris, [p00, p10, p11], [[u0, v0], [u1, v0], [u1, v1]], color_idx);
            push_rope_tri(&mut tris, [p00, p11, p01], [[u0, v0], [u1, v1], [u0, v1]], color_idx);
        }
    }

    if caps {
        let c0 = pts[0];
        let cm = pts[m - 1];
        for k in 0..ring_sides {
            let kn = (k + 1) % ring_sides;
            let a0 = 2.0 * PI * (k as f64) / (ring_sides as f64);
            let a1 = 2.0 * PI * ((k + 1) as f64) / (ring_sides as f64);
            // Start cap (faces -t0)
            push_rope_tri(
                &mut tris,
                [c0, rings[0][kn], rings[0][k]],
                [
                    [0.0, 0.0],
                    [radius * a1.cos(), radius * a1.sin()],
                    [radius * a0.cos(), radius * a0.sin()],
                ],
                color_idx,
            );
            // End cap (faces +tm)
            push_rope_tri(
                &mut tris,
                [cm, rings[m - 1][k], rings[m - 1][kn]],
                [
                    [0.0, 0.0],
                    [radius * a0.cos(), radius * a0.sin()],
                    [radius * a1.cos(), radius * a1.sin()],
                ],
                color_idx,
            );
        }
    }

    let curved = vec![CurvedSurfaceInfo {
        turn_deg: 360.0 / (ring_sides as f64),
        radius,
    }];
    Ok((tris, Vec::new(), curved))
}

fn push_rope_tri(tris: &mut Vec<Triangle>, v: [Vec3; 3], uv: [[f64; 2]; 3], color_idx: usize) {
    let n = v[1].sub(v[0]).cross(v[2].sub(v[0]));
    let len = n.length();
    if len <= 1e-14 {
        return;
    }
    let normal = n.scale(1.0 / len);
    tris.push(Triangle {
        v,
        normal,
        v_normals: [normal, normal, normal],
        uv,
        color_idx,
        vertex_colors: None,
        texture_idx: None,
        chip_role: ChipRole::None,
    });
}

/// Upgrade any twisted rope meshes in `scene` to modelled multi-strand geometry at `--quality final`.
pub fn upgrade_final_quality_ropes(scene: &mut SceneMesh) {
    let mut updated_any = false;
    for pm in &mut scene.meshes {
        let Some(ref meta) = pm.soft_meta else {
            continue;
        };
        if meta.kind != SoftKind::Rope || meta.rope_twist <= 0.0 || meta.rope_centerline.len() < 2 {
            continue;
        }
        if let Ok((mut tris, _, curved)) = build_rope_mesh_triangles(
            &meta.rope_centerline,
            meta.rope_radius,
            16,
            meta.rope_twist,
            true,
            meta.rope_caps,
            DetailLevel::High,
            0,
        ) {
            if !tris.is_empty() {
                if pm.is_smooth {
                    crate::smooth::compute_smooth_normals(&mut tris, pm.crease_deg);
                }
                let mut aabb = Aabb::from_points(&tris[0].v);
                for t in &tris[1..] {
                    aabb = aabb.union(Aabb::from_points(&t.v));
                }
                pm.triangles = tris;
                pm.bounds = aabb;
                pm.curved_info = curved;
                updated_any = true;
            }
        }
    }
    if updated_any && !scene.meshes.is_empty() {
        let mut sb = scene.meshes[0].bounds;
        for m in &scene.meshes[1..] {
            sb = sb.union(m.bounds);
        }
        scene.bounds = sb;
    }
}

// ---------------------------------------------------------------------------
// PBR Micro-Normal Helpers for Cloth Wrinkles & Twisted Rope Strands
// ---------------------------------------------------------------------------

#[inline]
fn hash2_soft(ix: i32, iy: i32, seed: u64) -> f64 {
    let mut x = ((ix as u32 as u64) << 32) ^ (iy as u32 as u64) ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    ((x >> 11) as f64) * (1.0 / ((1_u64 << 53) as f64))
}

#[inline]
fn smooth_noise_2d(x: f64, y: f64, seed: u64) -> f64 {
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let fx = x - (x0 as f64);
    let fy = y - (y0 as f64);
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let v00 = hash2_soft(x0, y0, seed);
    let v10 = hash2_soft(x0 + 1, y0, seed);
    let v01 = hash2_soft(x0, y0 + 1, seed);
    let v11 = hash2_soft(x0 + 1, y0 + 1, seed);
    let a = v00 + (v10 - v00) * sx;
    let b = v01 + (v11 - v01) * sx;
    a + (b - a) * sy
}

/// Deterministic cloth fine-wrinkle height & tangent-space normal perturbation for `bake.rs`
/// (and ready for Slice 9 `painted.rs` at merge).
pub fn sample_cloth_wrinkle_normal(
    u_m: f64,
    v_m: f64,
    stiffness: f64,
    wrinkle_strength: f64,
    seed: i64,
) -> [f32; 3] {
    if wrinkle_strength <= 1e-4 {
        return [0.0, 0.0, 1.0];
    }
    let s = (seed as u64) ^ 0xF01D_1515;
    // Supple fabrics (low stiffness) get finer, sharper vertical drape wrinkles; stiffer fabrics get broader creases.
    let freq_u = 18.0 - 9.0 * stiffness.clamp(0.0, 1.0);
    let freq_v = 5.5 - 2.0 * stiffness.clamp(0.0, 1.0);
    let eval_h = |u: f64, v: f64| -> f64 {
        let w1 = smooth_noise_2d(u * freq_u, v * freq_v, s);
        let w2 = smooth_noise_2d(u * freq_u * 2.1 + 3.7, v * freq_v * 2.4 - 1.9, s ^ 0x55AA);
        // Subtle fold ridges aligned primarily along drape direction v with diagonal tension ripples
        let ridge = ((w1 * 2.0 - 1.0).abs() * 0.65) + (w2 - 0.5) * 0.35;
        ridge
    };
    let eps = 0.0025;
    let h0 = eval_h(u_m, v_m);
    let hu = eval_h(u_m + eps, v_m);
    let hv = eval_h(u_m, v_m + eps);
    let amp = wrinkle_strength * (0.34 - 0.14 * stiffness.clamp(0.0, 1.0));
    let nx = -(hu - h0) / eps * amp * 0.015;
    let ny = -(hv - h0) / eps * amp * 0.015;
    let nz = 1.0_f64;
    let inv = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt();
    [(nx * inv) as f32, (ny * inv) as f32, (nz * inv) as f32]
}

/// Deterministic laid-rope helical strand detail in tangent space `(albedo_mul, rough_add, normal)`.
pub fn sample_rope_twist_detail(
    u_m: f64,
    v_m: f64,
    rope_radius: f64,
    twist_strands: f64,
    seed: i64,
) -> (f32, f32, [f32; 3]) {
    if twist_strands <= 0.0 || rope_radius <= 1e-5 {
        return (1.0, 0.0, [0.0, 0.0, 1.0]);
    }
    let n_strands = twist_strands.clamp(1.0, 8.0);
    let lay_pitch = (rope_radius * 9.0).max(0.035);
    let k_u = n_strands / rope_radius;
    let k_v = (2.0 * PI * n_strands) / lay_pitch;
    let s = (seed as u64) ^ 0x209E_7157;

    let eval_h = |u: f64, v: f64| -> f64 {
        let phi = u * k_u + v * k_v;
        // Rounded helical strands with sharp deep valleys between them
        let strand = (0.5 * phi).cos().abs().powf(0.65);
        // Fine twisted hemp fibres running obliquely along each strand
        let fibre_phi = u * k_u * 5.0 - v * k_v * 1.4;
        let fibre = 0.5 + 0.5 * fibre_phi.sin();
        let grain = smooth_noise_2d(u * 60.0, v * 40.0, s);
        0.78 * strand + 0.14 * fibre + 0.08 * grain
    };

    let eps = (rope_radius * 0.08).clamp(0.0005, 0.002);
    let h0 = eval_h(u_m, v_m);
    let hu = eval_h(u_m + eps, v_m);
    let hv = eval_h(u_m, v_m + eps);

    let k = 0.009 / eps;
    let nx = -(hu - h0) * k;
    let ny = -(hv - h0) * k;
    let nz = 1.0_f64;
    let inv = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt();

    let albedo_mul = (0.74 + 0.34 * h0).clamp(0.68, 1.08) as f32;
    let rough_add = ((1.0 - h0) * 0.14) as f32;
    (albedo_mul, rough_add, [(nx * inv) as f32, (ny * inv) as f32, (nz * inv) as f32])
}

// ---------------------------------------------------------------------------
// Rope & Settle Checks (`rope_floating`, `settle_incomplete`)
// ---------------------------------------------------------------------------

pub const SOFT_CONTACT_TOL_M: f64 = 0.006;

/// Run `rope_floating` and `settle_incomplete` checks across all soft parts in `scene`.
pub fn apply_rope_and_settle_checks(check: &mut CheckOutput, scene: &SceneMesh) {
    for (mi, pm) in scene.meshes.iter().enumerate() {
        let Some(ref meta) = pm.soft_meta else {
            continue;
        };

        // 1. Settling did not come to rest within its steps
        if !meta.settled {
            let mut issue = ReportIssue::new(
                "settle_incomplete",
                format!(
                    "Soft part '{}' did not come to rest within {} step(s) (final movement {:.4} m/step); {}.",
                    pm.name,
                    meta.steps_run,
                    meta.final_max_move_m,
                    crate::soft_schedule::advice(meta.steps_run, crate::soft_schedule::auto_len(meta.kind))
                ),
            );
            issue.part = Some(pm.name.clone());
            issue.distance_m = Some(round4(meta.final_max_move_m));
            check.warnings.push(issue);
        }

        // 2. Rope floating check
        if meta.kind == SoftKind::Rope {
            let grounded = pm.bounds.min.y <= SOFT_CONTACT_TOL_M;
            let mut min_other_dist = f64::INFINITY;
            if !grounded {
                for (oi, other) in scene.meshes.iter().enumerate() {
                    if oi == mi || other.triangles.is_empty() {
                        continue;
                    }
                    let d = min_mesh_distance_bounded(pm, other, SOFT_CONTACT_TOL_M * 4.0);
                    if d < min_other_dist {
                        min_other_dist = d;
                    }
                    if min_other_dist <= SOFT_CONTACT_TOL_M {
                        break;
                    }
                }
            }
            if !grounded && min_other_dist > SOFT_CONTACT_TOL_M {
                let mut issue = ReportIssue::new(
                    "rope_floating",
                    format!(
                        "Rope '{}' floats {:.4} m above the ground and touches no supporting part; use lying_on='ground', settle=True, or anchor its ends to supports.",
                        pm.name,
                        pm.bounds.min.y.max(0.0)
                    ),
                );
                issue.part = Some(pm.name.clone());
                issue.distance_m = Some(round4(pm.bounds.min.y.max(0.0)));
                check.warnings.push(issue);
            } else if meta.rope_is_coil && meta.coil_turns >= 1.5 && meta.rope_centerline.len() >= 16 {
                // Verify coil turns actually rest on the surface / adjacent turns (not floating like a spring).
                let max_gap = measure_coil_turn_gap(&meta.rope_centerline, meta.coil_turns, meta.rope_radius);
                let gap_tol = if meta.steps_run > 0 {
                    (meta.rope_radius * 1.6).max(SOFT_CONTACT_TOL_M)
                } else {
                    SOFT_CONTACT_TOL_M
                };
                if max_gap > gap_tol {
                    let mut issue = ReportIssue::new(
                        "rope_floating",
                        format!(
                            "Coiled rope '{}' has turns separated by a {:.4} m gap instead of resting on each other.",
                            pm.name, max_gap
                        ),
                    );
                    issue.part = Some(pm.name.clone());
                    issue.distance_m = Some(round4(max_gap));
                    check.warnings.push(issue);
                }
            }
        }
    }
}

/// Measure maximum gap between consecutive coil turns (`0.0` when turns touch).
fn measure_coil_turn_gap(pts: &[Vec3], turns: f64, radius: f64) -> f64 {
    let n = pts.len();
    let per_turn = ((n as f64) / turns.max(1.0)).round() as usize;
    if per_turn < 4 || per_turn >= n {
        return 0.0;
    }
    let tail_trim = (per_turn / 6).min(n.saturating_sub(per_turn + 1));
    let end_idx = n.saturating_sub(tail_trim);
    let mut gaps = Vec::with_capacity(end_idx.saturating_sub(per_turn));
    for i in per_turn..end_idx {
        let p = pts[i];
        // Find minimum distance to any earlier point at least half a turn earlier
        let search_end = i.saturating_sub(per_turn / 2);
        let mut best_d = f64::INFINITY;
        for &q in &pts[..search_end] {
            let d = p.sub(q).length();
            if d < best_d {
                best_d = d;
            }
        }
        gaps.push((best_d - 2.0 * radius).max(0.0));
    }
    if gaps.is_empty() {
        return 0.0;
    }
    gaps.sort_by(|a, b| a.total_cmp(b));
    // Use 85th percentile so a settled hanging coil's natural soft lower loop sway doesn't false-flag
    // while a floating spring coil (where every turn is separated!) still triggers cleanly.
    gaps[(gaps.len() * 85 / 100).min(gaps.len() - 1)]
}

/// Compute minimum distance between two meshes, early-exiting once <= `cutoff`.
pub fn min_mesh_distance_bounded(a: &PartMesh, b: &PartMesh, cutoff: f64) -> f64 {
    // Fast AABB lower bound
    let dx = (a.bounds.min.x - b.bounds.max.x).max(b.bounds.min.x - a.bounds.max.x).max(0.0);
    let dy = (a.bounds.min.y - b.bounds.max.y).max(b.bounds.min.y - a.bounds.max.y).max(0.0);
    let dz = (a.bounds.min.z - b.bounds.max.z).max(b.bounds.min.z - a.bounds.max.z).max(0.0);
    let aabb_d = (dx * dx + dy * dy + dz * dz).sqrt();
    if aabb_d > cutoff {
        return aabb_d;
    }
    let b_bvh = ColliderBvh::from_part_mesh(b);
    let mut best = cutoff + 1.0;
    for ta in &a.triangles {
        // Check triangle vertices and centroid quickly against BVH
        for &v in &ta.v {
            if let Some(hit) = b_bvh.closest_point(v, best) {
                if hit.dist < best {
                    best = hit.dist;
                    if best <= 1e-4 {
                        return 0.0;
                    }
                }
            }
        }
        let c = ta.v[0].add(ta.v[1]).add(ta.v[2]).scale(1.0 / 3.0);
        if let Some(hit) = b_bvh.closest_point(c, best) {
            if hit.dist < best {
                best = hit.dist;
            }
        }
    }
    // Also check a small exact tri-tri pass for crossing edges if still above tolerance
    if best > SOFT_CONTACT_TOL_M && a.triangles.len() * b.triangles.len() <= 200_000 {
        let mut best_sq = best * best;
        for ta in &a.triangles {
            for tb in &b.triangles {
                let d2 = triangle_triangle_dist_sq(ta.v, tb.v);
                if d2 < best_sq {
                    best_sq = d2;
                }
            }
        }
        return best_sq.sqrt();
    }
    best
}
