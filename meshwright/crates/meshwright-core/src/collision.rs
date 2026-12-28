//! Slice 19: Collision shapes (`collision="auto"`, `part.collide(...)`, `mw.collider(...)`),
//! touching-part merging, `collision_missing` / `collision_loose` checks, `collision` sheet tile,
//! and Godot-native `OMI_physics_body` + `OMI_physics_shape` glTF export.

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::anim::Quat;
use crate::checks::ReportIssue;
use crate::math::{clean_zero_f32, round4, Aabb, Mat3, Vec3};
use crate::render::{
    draw_rect_border, draw_rect_fill, draw_text, draw_tile_label_scaled, render_front_left_tile,
    render_ortho_top_tile, RenderedImage, SceneFrame,
};
use crate::scene::{Part, PartKind, PartMesh, Primitive, SceneMesh, Triangle};
use crate::toon::DetailTag;

/// Default maximum number of auto-generated collision shapes when `collision="auto"`.
pub const DEFAULT_MAX_COLLIDERS: usize = 16;

/// Collision generation mode on `mw.asset(..., collision=...)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollisionMode {
    None,
    Auto { max_shapes: usize },
}

impl Default for CollisionMode {
    fn default() -> Self {
        Self::None
    }
}

/// Per-part collision override set via `part.collide("box" | "capsule" | "convex" | "mesh" | "none")`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartCollisionKind {
    Box,
    Capsule,
    Convex,
    Mesh,
    None,
}

impl PartCollisionKind {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "box" => Ok(Self::Box),
            "capsule" => Ok(Self::Capsule),
            "convex" => Ok(Self::Convex),
            "mesh" | "trimesh" => Ok(Self::Mesh),
            "none" | "off" => Ok(Self::None),
            _ => Err(format!(
                "collide: unknown collision kind {raw:?}; expected 'box', 'capsule', 'convex', 'mesh', or 'none'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Box => "box",
            Self::Capsule => "capsule",
            Self::Convex => "convex",
            Self::Mesh => "mesh",
            Self::None => "none",
        }
    }
}

/// Hand-made collision shape created via `mw.collider(shape, name=..., kind=...)`.
#[derive(Debug, Clone, PartialEq)]
pub struct ColliderSpec {
    pub name: Option<String>,
    pub shape: Part,
    pub explicit_kind: Option<PartCollisionKind>,
}

impl ColliderSpec {
    pub fn new(
        shape: Part,
        name: Option<String>,
        explicit_kind: Option<PartCollisionKind>,
    ) -> Result<Self, String> {
        if let Some(ref n) = name {
            crate::scene::validate_name("name", n)?;
        }
        if matches!(explicit_kind, Some(PartCollisionKind::None)) {
            return Err(
                "collider: explicit kind cannot be 'none'; use 'box', 'capsule', 'convex', or 'mesh'"
                    .to_string(),
            );
        }
        Ok(Self {
            name,
            shape,
            explicit_kind,
        })
    }

    pub fn bounds(&self) -> Aabb {
        self.shape.bounds()
    }

    pub fn translate(&self, delta: Vec3) -> Self {
        Self {
            name: self.name.clone(),
            shape: self.shape.translate(delta),
            explicit_kind: self.explicit_kind,
        }
    }

    pub fn rotate_around(&self, axis: Vec3, degrees: f64, pivot: Vec3) -> Self {
        Self {
            name: self.name.clone(),
            shape: self.shape.rotate_around(axis, degrees, pivot),
            explicit_kind: self.explicit_kind,
        }
    }

    pub fn reflect(&self, across: crate::math::Direction, at: Vec3, new_name: Option<String>) -> Self {
        Self {
            name: new_name.or_else(|| self.name.clone()),
            shape: self.shape.reflect(across, at, None),
            explicit_kind: self.explicit_kind,
        }
    }

    pub fn apply_rigid(&self, mat: Mat3, pivot: Vec3, translate: Vec3) -> Self {
        Self {
            name: self.name.clone(),
            shape: self.shape.apply_rigid(mat, pivot, translate),
            explicit_kind: self.explicit_kind,
        }
    }

    pub fn with_suffix(&self, idx: usize) -> Self {
        Self {
            name: self.name.as_ref().map(|n| format!("{n}_{idx}")),
            shape: self.shape.with_suffix(idx),
            explicit_kind: self.explicit_kind,
        }
    }

    pub fn named(&self, name: String) -> Result<Self, String> {
        crate::scene::validate_name("name", &name)?;
        let mut next = self.clone();
        next.name = Some(name);
        Ok(next)
    }
}

/// Geometry payload of a resolved collision shape in its own local frame (centered at `center`).
#[derive(Debug, Clone)]
pub enum ColliderGeometry {
    /// Oriented box of full extents `(sx, sy, sz)` in local space.
    Box { size: [f64; 3] },
    /// Capsule along local `+Y` with `radius` and `height` (Godot total height including caps).
    Capsule { radius: f64, height: f64 },
    /// Convex hull mesh in local space (`positions` and `indices` of outward triangles).
    Convex {
        positions: Vec<Vec3>,
        indices: Vec<u32>,
    },
    /// Concave triangle mesh in local space.
    Mesh {
        positions: Vec<Vec3>,
        indices: Vec<u32>,
    },
}

impl ColliderGeometry {
    pub fn kind_str(&self) -> &'static str {
        match self {
            Self::Box { .. } => "box",
            Self::Capsule { .. } => "capsule",
            Self::Convex { .. } => "convex",
            Self::Mesh { .. } => "mesh",
        }
    }

    pub fn volume(&self) -> f64 {
        match self {
            Self::Box { size } => (size[0] * size[1] * size[2]).max(0.0),
            Self::Capsule { radius, height } => {
                let r = radius.max(0.0);
                let cyl_h = (height - 2.0 * r).max(0.0);
                std::f64::consts::PI * r * r * cyl_h
                    + (4.0 / 3.0) * std::f64::consts::PI * r * r * r
            }
            Self::Convex { positions, indices } | Self::Mesh { positions, indices } => {
                mesh_signed_volume(positions, indices).abs()
            }
        }
    }
}

/// A resolved collision shape ready for checks, rendering, and glTF export.
#[derive(Debug, Clone)]
pub struct ResolvedCollider {
    pub name: String,
    pub center: Vec3,
    pub rotation: Quat,
    pub geometry: ColliderGeometry,
    pub world_aabb: Aabb,
    /// Sum of covered source parts' AABB volumes (used so iterative merges track true bloat).
    pub geom_volume: f64,
    /// Names of scene parts covered by this collider (empty if purely manual and standalone).
    pub source_parts: Vec<String>,
    /// True if explicitly authored via `mw.collider(...)` or `part.collide(...)`.
    pub is_explicit: bool,
}

/// Summary serialized into `report.json` under `"collision"`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollisionShapeReport {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub center_m: [f64; 3],
    pub size_m: [f64; 3],
    pub parts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollisionReport {
    pub mode: String,
    pub shapes: Vec<CollisionShapeReport>,
    /// Slice 39b (an addition): under `collision="auto"`, when the asset keeps more shapes than
    /// `max_colliders` because every merge left would make a loose box; absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub over_max: Option<String>,
}

impl ResolvedCollider {
    pub fn to_report(&self) -> CollisionShapeReport {
        let (sx, sy, sz) = self.world_aabb.size();
        CollisionShapeReport {
            name: self.name.clone(),
            kind: self.geometry.kind_str().to_string(),
            center_m: self.center.rounded4(),
            size_m: [round4(sx), round4(sy), round4(sz)],
            parts: self.source_parts.clone(),
        }
    }

    /// Generate world-space wireframe line segments `(a, b)` representing this collider.
    pub fn wireframe_edges(&self) -> Vec<(Vec3, Vec3)> {
        let to_world = |p: Vec3| -> Vec3 { self.rotation.rotate_vec(p).add(self.center) };
        match &self.geometry {
            ColliderGeometry::Box { size } => {
                let hx = size[0] * 0.5;
                let hy = size[1] * 0.5;
                let hz = size[2] * 0.5;
                let c = [
                    to_world(Vec3::new(-hx, -hy, -hz)),
                    to_world(Vec3::new(hx, -hy, -hz)),
                    to_world(Vec3::new(hx, hy, -hz)),
                    to_world(Vec3::new(-hx, hy, -hz)),
                    to_world(Vec3::new(-hx, -hy, hz)),
                    to_world(Vec3::new(hx, -hy, hz)),
                    to_world(Vec3::new(hx, hy, hz)),
                    to_world(Vec3::new(-hx, hy, hz)),
                ];
                let pairs = [
                    (0, 1), (1, 2), (2, 3), (3, 0),
                    (4, 5), (5, 6), (6, 7), (7, 4),
                    (0, 4), (1, 5), (2, 6), (3, 7),
                ];
                pairs.into_iter().map(|(a, b)| (c[a], c[b])).collect()
            }
            ColliderGeometry::Capsule { radius, height } => {
                let r = *radius;
                let half_cyl = ((height * 0.5) - r).max(0.0);
                let mut edges = Vec::new();
                let segs = 12_usize;
                for &y in &[-half_cyl, half_cyl] {
                    for i in 0..segs {
                        let a0 = (i as f64) * std::f64::consts::TAU / (segs as f64);
                        let a1 = ((i + 1) as f64) * std::f64::consts::TAU / (segs as f64);
                        let p0 = to_world(Vec3::new(r * a0.cos(), y, r * a0.sin()));
                        let p1 = to_world(Vec3::new(r * a1.cos(), y, r * a1.sin()));
                        edges.push((p0, p1));
                    }
                }
                for k in 0..4 {
                    let ang = (k as f64) * std::f64::consts::FRAC_PI_2;
                    let cx = r * ang.cos();
                    let cz = r * ang.sin();
                    edges.push((
                        to_world(Vec3::new(cx, -half_cyl, cz)),
                        to_world(Vec3::new(cx, half_cyl, cz)),
                    ));
                    // Dome arcs
                    let arc_steps = 6_usize;
                    for s in 0..arc_steps {
                        let t0 = (s as f64 / arc_steps as f64) * std::f64::consts::FRAC_PI_2;
                        let t1 = ((s + 1) as f64 / arc_steps as f64) * std::f64::consts::FRAC_PI_2;
                        edges.push((
                            to_world(Vec3::new(cx * t0.cos(), half_cyl + r * t0.sin(), cz * t0.cos())),
                            to_world(Vec3::new(cx * t1.cos(), half_cyl + r * t1.sin(), cz * t1.cos())),
                        ));
                        edges.push((
                            to_world(Vec3::new(cx * t0.cos(), -half_cyl - r * t0.sin(), cz * t0.cos())),
                            to_world(Vec3::new(cx * t1.cos(), -half_cyl - r * t1.sin(), cz * t1.cos())),
                        ));
                    }
                }
                edges
            }
            ColliderGeometry::Convex { positions, indices }
            | ColliderGeometry::Mesh { positions, indices } => {
                let mut seen: BTreeSet<(usize, usize)> = BTreeSet::new();
                let mut edges = Vec::new();
                for tri in indices.chunks_exact(3) {
                    let idx = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
                    for e in 0..3 {
                        let a = idx[e];
                        let b = idx[(e + 1) % 3];
                        let key = if a < b { (a, b) } else { (b, a) };
                        if seen.insert(key) && a < positions.len() && b < positions.len() {
                            edges.push((to_world(positions[a]), to_world(positions[b])));
                        }
                    }
                }
                edges
            }
        }
    }

    /// Generate world-space preview triangles for semi-transparent fill in the `collision` tile.
    pub fn preview_triangles(&self) -> Vec<[Vec3; 3]> {
        let to_world = |p: Vec3| -> Vec3 { self.rotation.rotate_vec(p).add(self.center) };
        match &self.geometry {
            ColliderGeometry::Box { size } => {
                let hx = size[0] * 0.5;
                let hy = size[1] * 0.5;
                let hz = size[2] * 0.5;
                let c = [
                    to_world(Vec3::new(-hx, -hy, -hz)),
                    to_world(Vec3::new(hx, -hy, -hz)),
                    to_world(Vec3::new(hx, hy, -hz)),
                    to_world(Vec3::new(-hx, hy, -hz)),
                    to_world(Vec3::new(-hx, -hy, hz)),
                    to_world(Vec3::new(hx, -hy, hz)),
                    to_world(Vec3::new(hx, hy, hz)),
                    to_world(Vec3::new(-hx, hy, hz)),
                ];
                let quads = [
                    [4, 5, 6, 7],
                    [1, 0, 3, 2],
                    [5, 1, 2, 6],
                    [0, 4, 7, 3],
                    [7, 6, 2, 3],
                    [0, 1, 5, 4],
                ];
                let mut tris = Vec::with_capacity(12);
                for q in quads {
                    tris.push([c[q[0]], c[q[1]], c[q[2]]]);
                    tris.push([c[q[0]], c[q[2]], c[q[3]]]);
                }
                tris
            }
            ColliderGeometry::Capsule { radius, height } => {
                let r = *radius;
                let half_cyl = ((height * 0.5) - r).max(0.0);
                let segs = 12_usize;
                let rings = [
                    (-half_cyl - r, 0.0),
                    (-half_cyl - r * 0.707, r * 0.707),
                    (-half_cyl, r),
                    (half_cyl, r),
                    (half_cyl + r * 0.707, r * 0.707),
                    (half_cyl + r, 0.0),
                ];
                let mut tris = Vec::new();
                for rw in rings.windows(2) {
                    let (y0, r0) = rw[0];
                    let (y1, r1) = rw[1];
                    for i in 0..segs {
                        let a0 = (i as f64) * std::f64::consts::TAU / (segs as f64);
                        let a1 = ((i + 1) as f64) * std::f64::consts::TAU / (segs as f64);
                        let p00 = to_world(Vec3::new(r0 * a0.cos(), y0, r0 * a0.sin()));
                        let p10 = to_world(Vec3::new(r0 * a1.cos(), y0, r0 * a1.sin()));
                        let p11 = to_world(Vec3::new(r1 * a1.cos(), y1, r1 * a1.sin()));
                        let p01 = to_world(Vec3::new(r1 * a0.cos(), y1, r1 * a0.sin()));
                        if r0 > 1e-6 {
                            tris.push([p00, p10, p11]);
                        }
                        if r1 > 1e-6 {
                            tris.push([p00, p11, p01]);
                        }
                    }
                }
                tris
            }
            ColliderGeometry::Convex { positions, indices }
            | ColliderGeometry::Mesh { positions, indices } => {
                let mut tris = Vec::with_capacity(indices.len() / 3);
                for chunk in indices.chunks_exact(3) {
                    let a = chunk[0] as usize;
                    let b = chunk[1] as usize;
                    let c = chunk[2] as usize;
                    if a < positions.len() && b < positions.len() && c < positions.len() {
                        tris.push([
                            to_world(positions[a]),
                            to_world(positions[b]),
                            to_world(positions[c]),
                        ]);
                    }
                }
                tris
            }
        }
    }
}

/// Resolve all collision shapes for a built `SceneMesh` according to `scene.collision_mode`,
/// per-part `part.collision` overrides, and hand-authored `scene.manual_colliders`.
pub fn resolve_scene_colliders(scene: &SceneMesh) -> Vec<ResolvedCollider> {
    let mut manual_out: Vec<ResolvedCollider> = Vec::new();
    let mut used_names: BTreeSet<String> = BTreeSet::new();

    // 1. Hand-made `mw.collider(...)` shapes
    for (idx, spec) in scene.manual_colliders.iter().enumerate() {
        let base_name = spec
            .name
            .clone()
            .unwrap_or_else(|| format!("collider_{}", idx + 1));
        let name = unique_collider_name(&base_name, &mut used_names);
        let pm = spec
            .shape
            .build_mesh(name.clone(), name.clone());
        let kind = spec
            .explicit_kind
            .unwrap_or_else(|| auto_pick_kind_for_part(&spec.shape, &pm));
        if let Some(mut col) = build_collider_from_part_mesh(
            &name,
            &pm,
            Some(&spec.shape),
            kind,
            true,
        ) {
            // Find any visible scene parts whose AABB overlaps this manual collider
            col.source_parts = find_covered_parts(scene, col.world_aabb);
            manual_out.push(col);
        }
    }

    // 2. Per-part explicit `.collide(...)` overrides and `collision="auto"` shapes
    let mut explicit_part_cols: Vec<ResolvedCollider> = Vec::new();
    let mut auto_cols: Vec<ResolvedCollider> = Vec::new();
    let mut terrain_cols: Vec<ResolvedCollider> = Vec::new();

    let is_auto = matches!(scene.collision_mode, CollisionMode::Auto { .. });
    let max_shapes = match scene.collision_mode {
        CollisionMode::Auto { max_shapes } => max_shapes.max(1),
        CollisionMode::None => usize::MAX,
    };

    // Slice 39c: thin trim (hoops, bands, a lid in its rim) gets no auto shape of its own when it
    // sits inside the box of a larger, solid part that gets one.
    let trim = if is_auto { auto_trim_parts(scene) } else { BTreeSet::new() };
    let bounds_of: HashMap<String, Aabb> = scene.meshes.iter().map(|pm| (pm.name.clone(), pm.bounds)).collect();

    for pm in &scene.meshes {
        if pm.triangles.is_empty() {
            continue;
        }
        // Skip cover shells (thin snow/moss overlays)
        if pm.cover_shell_meta.is_some() {
            continue;
        }
        match pm.collision_override {
            Some(PartCollisionKind::None) => continue,
            Some(explicit_kind) => {
                let col_name = unique_collider_name(&format!("{}_col", pm.name), &mut used_names);
                if let Some(col) = build_collider_from_part_mesh(&col_name, pm, None, explicit_kind, true) {
                    explicit_part_cols.push(col);
                }
            }
            None => {
                if !is_auto {
                    continue;
                }
                // Small detail (`detail("fine")`) gets no auto collision
                if pm.detail_tag == DetailTag::Fine {
                    continue;
                }
                if trim.contains(&pm.name) {
                    continue;
                }
                // If already covered well by a manual collider, skip duplicate auto shape
                if manual_out.iter().any(|mc| aabb_contains_ratio(mc.world_aabb, pm.bounds) >= 0.85) {
                    continue;
                }
                let kind = auto_pick_kind_for_mesh(pm);
                let col_name = unique_collider_name(&format!("{}_col", pm.name), &mut used_names);
                if let Some(col) = build_collider_from_part_mesh(&col_name, pm, None, kind, false) {
                    // Slice 26: ground keeps its own mesh; merging would turn it into a box.
                    if matches!(pm.part_kind, PartKind::Terrain { .. }) {
                        terrain_cols.push(col);
                    } else {
                        auto_cols.push(col);
                    }
                }
            }
        }
    }

    // 3. Merge touching auto colliders (first tight touching clusters, then down to `max_shapes`).
    if is_auto && auto_cols.len() > 1 {
        let budget_for_auto = max_shapes
            .saturating_sub(manual_out.len() + explicit_part_cols.len() + terrain_cols.len())
            .max(1);
        auto_cols = merge_touching_colliders(auto_cols, budget_for_auto, &mut used_names, &bounds_of);
    }

    let mut all = manual_out;
    all.extend(explicit_part_cols);
    all.extend(terrain_cols);
    all.extend(auto_cols);
    all
}

/// Is this part thin trim: its smallest side at most 0.15 of its largest?
fn is_thin(b: Aabb) -> bool {
    let (sx, sy, sz) = b.size();
    let max_d = sx.max(sy).max(sz);
    let min_d = sx.min(sy).min(sz);
    max_d > 1e-6 && min_d <= 0.15 * max_d
}

/// The parts `collision="auto"` leaves to a larger part (slice 39c): thin parts (`is_thin`) with
/// 85% of their box inside the box of a larger part that is not thin and gets an auto shape,
/// grown by 5% of that part's size (at least 2 cm) to take in hoops and bands wrapped around it.
fn auto_trim_parts(scene: &SceneMesh) -> BTreeSet<String> {
    let auto: Vec<&PartMesh> = scene
        .meshes
        .iter()
        .filter(|pm| {
            !pm.triangles.is_empty()
                && pm.cover_shell_meta.is_none()
                && pm.collision_override.is_none()
                && pm.detail_tag != DetailTag::Fine
                && !matches!(pm.part_kind, PartKind::Terrain { .. })
        })
        .collect();
    let mut out = BTreeSet::new();
    for p in &auto {
        if !is_thin(p.bounds) {
            continue;
        }
        let pv = aabb_volume(p.bounds);
        let held = auto.iter().any(|q| {
            if q.name == p.name || is_thin(q.bounds) || aabb_volume(q.bounds) < 2.0 * pv {
                return false;
            }
            let (sx, sy, sz) = q.bounds.size();
            let m = (0.05 * sx.max(sy).max(sz)).max(0.02);
            let grown = Aabb {
                min: q.bounds.min.sub(Vec3::new(m, m, m)),
                max: q.bounds.max.add(Vec3::new(m, m, m)),
            };
            aabb_contains_ratio(grown, p.bounds) >= 0.85
        });
        if held {
            out.insert(p.name.clone());
        }
    }
    out
}

/// Would one box around these parts wrap open space (slice 39c)? Only for boxes of 4 m² footprint
/// or more (a yard, a room): true when, for a quarter of the box's height or more, the parts
/// cover less than a quarter of its footprint (the space under a mushroom cap or a roof).
fn merge_leaves_open_space(merged: Aabb, members: &[Aabb]) -> bool {
    let (sx, sy, sz) = merged.size();
    let foot = sx * sz;
    if foot < 4.0 || sy <= 1e-6 {
        return false;
    }
    let mut ys: Vec<f64> = vec![merged.min.y, merged.max.y];
    for b in members {
        ys.push(b.min.y.clamp(merged.min.y, merged.max.y));
        ys.push(b.max.y.clamp(merged.min.y, merged.max.y));
    }
    ys.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    ys.dedup();
    let mut open = 0.0;
    for w in ys.windows(2) {
        let (lo, hi) = (w[0], w[1]);
        if hi - lo <= 1e-9 {
            continue;
        }
        let mid = 0.5 * (lo + hi);
        let covered: f64 = members
            .iter()
            .filter(|b| b.min.y <= mid && b.max.y >= mid)
            .map(|b| {
                let (bx, _, bz) = b.size();
                bx * bz
            })
            .sum();
        if covered < 0.25 * foot {
            open += hi - lo;
        }
    }
    open >= 0.25 * sy
}

fn member_bounds(a: &ResolvedCollider, b: &ResolvedCollider, bounds_of: &HashMap<String, Aabb>) -> Vec<Aabb> {
    a.source_parts
        .iter()
        .chain(b.source_parts.iter())
        .filter_map(|n| bounds_of.get(n).copied())
        .collect()
}

fn unique_collider_name(base: &str, used: &mut BTreeSet<String>) -> String {
    if used.insert(base.to_string()) {
        return base.to_string();
    }
    let mut k = 2_usize;
    loop {
        let cand = format!("{base}_{k}");
        if used.insert(cand.clone()) {
            return cand;
        }
        k += 1;
    }
}

fn find_covered_parts(scene: &SceneMesh, col_aabb: Aabb) -> Vec<String> {
    let mut out = Vec::new();
    for pm in &scene.meshes {
        if pm.triangles.is_empty() || pm.detail_tag == DetailTag::Fine {
            continue;
        }
        if aabb_overlap_volume(col_aabb, pm.bounds) > 0.25 * aabb_volume(pm.bounds).max(1e-9) {
            out.push(pm.name.clone());
        }
    }
    out
}

fn auto_pick_kind_for_part(part: &Part, pm: &PartMesh) -> PartCollisionKind {
    match &part.primitive {
        Primitive::Box { taper, .. }
            if (taper.0 - 1.0).abs() < 1e-4 && (taper.1 - 1.0).abs() < 1e-4 && part.deforms.is_empty() =>
        {
            PartCollisionKind::Box
        }
        Primitive::Rod { length, radius, .. } => {
            if *length >= 2.0 * *radius {
                PartCollisionKind::Capsule
            } else {
                PartCollisionKind::Box
            }
        }
        Primitive::Lathe { profile, .. } if part.kind == PartKind::Cylinder && part.deforms.is_empty() => {
            let r = profile.first().map(|p| p.0).unwrap_or(0.1);
            let h = profile.last().map(|p| p.1).unwrap_or(0.0)
                - profile.first().map(|p| p.1).unwrap_or(0.0);
            if h >= 2.0 * r {
                PartCollisionKind::Capsule
            } else {
                PartCollisionKind::Convex
            }
        }
        _ => auto_pick_kind_for_mesh(pm),
    }
}

fn auto_pick_kind_for_mesh(pm: &PartMesh) -> PartCollisionKind {
    let (sx, sy, sz) = pm.bounds.size();
    let aabb_v = aabb_volume(pm.bounds).max(1e-9);
    match pm.part_kind {
        PartKind::Box | PartKind::Wall => {
            // Check if the box/wall has an actual doorway opening (void inside AABB)
            if pm.part_kind == PartKind::Wall {
                let mesh_v = part_mesh_volume(pm);
                if mesh_v > 1e-6 && mesh_v < 0.72 * aabb_v {
                    return PartCollisionKind::Mesh;
                }
            }
            PartCollisionKind::Box
        }
        PartKind::Cylinder | PartKind::Rod => {
            let dims = [sx, sy, sz];
            let max_d = dims[0].max(dims[1]).max(dims[2]);
            let min_d = dims[0].min(dims[1]).min(dims[2]);
            let mid_d = dims[0] + dims[1] + dims[2] - max_d - min_d;
            if max_d >= mid_d * 1.15 && mid_d > 1e-4 && (min_d / mid_d) > 0.75 {
                PartCollisionKind::Capsule
            } else {
                PartCollisionKind::Box
            }
        }
        PartKind::Cloth | PartKind::Rock | PartKind::Blob | PartKind::Cage => {
            PartCollisionKind::Convex
        }
        // Slice 26: ground is never convex.
        PartKind::Terrain { .. } => PartCollisionKind::Mesh,
        PartKind::Lathe
        | PartKind::Extrude
        | PartKind::Loft
        | PartKind::Sweep
        | PartKind::Tube
        | PartKind::Stuffed
        | PartKind::Band
        | PartKind::Merged
        | PartKind::Rope => {
            let mesh_v = part_mesh_volume(pm);
            if mesh_v > 1e-6 && mesh_v < 0.78 * aabb_v {
                PartCollisionKind::Convex
            } else {
                PartCollisionKind::Box
            }
        }
    }
}

fn build_collider_from_part_mesh(
    name: &str,
    pm: &PartMesh,
    source_part: Option<&Part>,
    kind: PartCollisionKind,
    is_explicit: bool,
) -> Option<ResolvedCollider> {
    if pm.triangles.is_empty() {
        return None;
    }
    let world_aabb = pm.bounds;
    let center = world_aabb.center();
    let (sx, sy, sz) = world_aabb.size();

    let (col_center, rotation, geometry) = match kind {
        PartCollisionKind::None => return None,
        PartCollisionKind::Box => {
            // If part has a clean rigid transform and is a pure Box, preserve its oriented box!
            let use_obb = match source_part {
                Some(p) => matches!(p.primitive, Primitive::Box { .. }) && p.deforms.is_empty(),
                None => pm.part_kind == PartKind::Box && !pm.is_displaced,
            };
            if use_obb && !pm.part_transform.is_reflected() {
                let inv = pm.part_transform.inverse();
                let mut lo = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
                let mut hi = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
                for tri in &pm.triangles {
                    for &v in &tri.v {
                        let lp = inv.transform_point(v);
                        lo.x = lo.x.min(lp.x);
                        lo.y = lo.y.min(lp.y);
                        lo.z = lo.z.min(lp.z);
                        hi.x = hi.x.max(lp.x);
                        hi.y = hi.y.max(lp.y);
                        hi.z = hi.z.max(lp.z);
                    }
                }
                let local_c = lo.add(hi).scale(0.5);
                let world_c = pm.part_transform.transform_point(local_c);
                let ext = [
                    (hi.x - lo.x).max(0.004),
                    (hi.y - lo.y).max(0.004),
                    (hi.z - lo.z).max(0.004),
                ];
                let q = Quat::from_mat3(pm.part_transform.rot);
                (world_c, q, ColliderGeometry::Box { size: ext })
            } else {
                (
                    center,
                    Quat::IDENTITY,
                    ColliderGeometry::Box {
                        size: [sx.max(0.004), sy.max(0.004), sz.max(0.004)],
                    },
                )
            }
        }
        PartCollisionKind::Capsule => {
            // Fit capsule along the longest local axis (or world axis).
            let (axis_w, length, radius, cap_center) = fit_capsule_to_mesh(pm);
            let q = quat_from_y_to_axis(axis_w);
            let eff_h = length.max(2.0 * radius + 0.002);
            (
                cap_center,
                q,
                ColliderGeometry::Capsule {
                    radius: radius.max(0.002),
                    height: eff_h,
                },
            )
        }
        PartCollisionKind::Convex => {
            let pts = unique_mesh_points(&pm.triangles, center);
            if let Some((hull_pos, hull_idx)) = compute_convex_hull_3d(&pts) {
                (
                    center,
                    Quat::IDENTITY,
                    ColliderGeometry::Convex {
                        positions: hull_pos,
                        indices: hull_idx,
                    },
                )
            } else {
                // Degenerate/flat shape fallback to tight box
                (
                    center,
                    Quat::IDENTITY,
                    ColliderGeometry::Box {
                        size: [sx.max(0.004), sy.max(0.004), sz.max(0.004)],
                    },
                )
            }
        }
        PartCollisionKind::Mesh => {
            let (positions, indices) = welded_indexed_mesh(&pm.triangles, center);
            (
                center,
                Quat::IDENTITY,
                ColliderGeometry::Mesh { positions, indices },
            )
        }
    };

    Some(ResolvedCollider {
        name: name.to_string(),
        center: col_center,
        rotation,
        geometry,
        world_aabb,
        geom_volume: aabb_volume(pm.bounds).max(1e-9),
        source_parts: vec![pm.name.clone()],
        is_explicit,
    })
}

fn fit_capsule_to_mesh(pm: &PartMesh) -> (Vec3, f64, f64, Vec3) {
    let t = pm.part_transform;
    if !t.is_reflected() && matches!(pm.part_kind, PartKind::Cylinder | PartKind::Rod) {
        let inv = t.inverse();
        let mut lo = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut hi = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        let mut max_r2 = 0.0_f64;
        for tri in &pm.triangles {
            for &v in &tri.v {
                let lp = inv.transform_point(v);
                lo.x = lo.x.min(lp.x);
                lo.y = lo.y.min(lp.y);
                lo.z = lo.z.min(lp.z);
                hi.x = hi.x.max(lp.x);
                hi.y = hi.y.max(lp.y);
                hi.z = hi.z.max(lp.z);
            }
        }
        let lc = lo.add(hi).scale(0.5);
        for tri in &pm.triangles {
            for &v in &tri.v {
                let lp = inv.transform_point(v).sub(lc);
                let r2 = lp.x * lp.x + lp.z * lp.z;
                if r2 > max_r2 {
                    max_r2 = r2;
                }
            }
        }
        let axis_w = t.rot.mul_vec(Vec3::new(0.0, 1.0, 0.0)).normalize();
        let len = (hi.y - lo.y).max(0.004);
        let rad = max_r2.sqrt().max(0.002);
        let wc = t.transform_point(lc);
        return (axis_w, len, rad, wc);
    }

    let (sx, sy, sz) = pm.bounds.size();
    let center = pm.bounds.center();
    if sy >= sx && sy >= sz {
        (Vec3::new(0.0, 1.0, 0.0), sy, 0.5 * sx.max(sz), center)
    } else if sx >= sz {
        (Vec3::new(1.0, 0.0, 0.0), sx, 0.5 * sy.max(sz), center)
    } else {
        (Vec3::new(0.0, 0.0, 1.0), sz, 0.5 * sx.max(sy), center)
    }
}

fn quat_from_y_to_axis(axis: Vec3) -> Quat {
    let up = Vec3::new(0.0, 1.0, 0.0);
    let a = axis.normalize();
    let dot = up.dot(a);
    if dot > 0.999_999 {
        return Quat::IDENTITY;
    }
    if dot < -0.999_999 {
        return Quat::from_axis_angle_deg(Vec3::new(1.0, 0.0, 0.0), 180.0);
    }
    let cross = up.cross(a);
    let deg = dot.clamp(-1.0, 1.0).acos().to_degrees();
    Quat::from_axis_angle_deg(cross, deg)
}

/// Merge touching auto colliders tightly first, then continue merging up to `max_shapes`.
fn merge_touching_colliders(
    mut cols: Vec<ResolvedCollider>,
    max_shapes: usize,
    used_names: &mut BTreeSet<String>,
    bounds_of: &HashMap<String, Aabb>,
) -> Vec<ResolvedCollider> {
    const TOUCH_GAP_M: f64 = 0.025;

    // Pass 1: Greedily merge any touching pair whose merged box volume is tight
    // relative to the real covered geometry (`merged_vol <= 1.35 * (geom_a + geom_b)`).
    loop {
        let mut best: Option<(f64, usize, usize)> = None;
        for i in 0..cols.len() {
            for j in (i + 1)..cols.len() {
                if !aabbs_touch(cols[i].world_aabb, cols[j].world_aabb, TOUCH_GAP_M) {
                    continue;
                }
                let merged = aabb_union(cols[i].world_aabb, cols[j].world_aabb);
                let mv = aabb_volume(merged);
                let geom_sum = (cols[i].geom_volume + cols[j].geom_volume).max(1e-9);
                let ratio = mv / geom_sum;
                if ratio <= 1.35 && !merge_leaves_open_space(merged, &member_bounds(&cols[i], &cols[j], bounds_of)) {
                    if best.is_none_or(|(br, _, _)| ratio < br) {
                        best = Some((ratio, i, j));
                    }
                }
            }
        }
        let Some((_, i, j)) = best else {
            break;
        };
        let b = cols.remove(j);
        let a = cols.remove(i);
        cols.push(merge_two_colliders(a, b, used_names));
    }

    // Pass 2: If still above `max_shapes`, merge touching pairs (or closest pairs if none touch)
    // with the lowest true bloat ratio against covered geometry (`merged_vol / (geom_a + geom_b)`),
    // breaking ties by smallest added empty volume, until `cols.len() <= max_shapes`.
    //
    // Slice 39b: a merge whose box would be loose by `collision_loose`'s own measure (a box over a
    // hollow crate and the counter it stands on, or two things far apart) is never made. When no
    // other merge is left, the asset keeps more shapes than `max_shapes` (report
    // `collision.over_max`), rather than a loose box the agent cannot fix (a library entry's parts).
    while cols.len() > max_shapes && cols.len() > 1 {
        let mut best_touch: Option<(f64, f64, usize, usize)> = None;
        let mut best_any: Option<(f64, f64, usize, usize)> = None;
        for i in 0..cols.len() {
            for j in (i + 1)..cols.len() {
                let merged = aabb_union(cols[i].world_aabb, cols[j].world_aabb);
                let mv = aabb_volume(merged);
                let geom_sum = (cols[i].geom_volume + cols[j].geom_volume).max(1e-9);
                if merged_box_would_be_loose(mv, geom_sum)
                    || merge_leaves_open_space(merged, &member_bounds(&cols[i], &cols[j], bounds_of))
                {
                    continue;
                }
                let ratio = mv / geom_sum;
                let waste = (mv - geom_sum).max(0.0);
                let better = |cur: Option<(f64, f64, usize, usize)>| -> bool {
                    match cur {
                        None => true,
                        Some((br, bw, _, _)) => ratio < br - 1e-6 || ((ratio - br).abs() <= 1e-6 && waste < bw),
                    }
                };
                if aabbs_touch(cols[i].world_aabb, cols[j].world_aabb, TOUCH_GAP_M * 2.0) {
                    if better(best_touch) {
                        best_touch = Some((ratio, waste, i, j));
                    }
                }
                if better(best_any) {
                    best_any = Some((ratio, waste, i, j));
                }
            }
        }
        let Some((_, _, i, j)) = best_touch.or(best_any) else {
            break;
        };
        let b = cols.remove(j);
        let a = cols.remove(i);
        cols.push(merge_two_colliders(a, b, used_names));
    }

    cols
}

/// Would a merged box of volume `mv` over geometry of (summed AABB) volume `geom_sum` be reported
/// as `collision_loose`? The check's second rule, with a small margin (3.8 for 4.0) for rounding.
fn merged_box_would_be_loose(mv: f64, geom_sum: f64) -> bool {
    mv > 0.015 && mv > 3.8 * geom_sum && (mv - geom_sum) > 0.04
}

fn merge_two_colliders(
    a: ResolvedCollider,
    b: ResolvedCollider,
    used_names: &mut BTreeSet<String>,
) -> ResolvedCollider {
    let world_aabb = aabb_union(a.world_aabb, b.world_aabb);
    let (sx, sy, sz) = world_aabb.size();
    let mut parts = a.source_parts;
    parts.extend(b.source_parts);
    parts.sort();
    parts.dedup();
    let base = common_prefix_name(&parts).unwrap_or_else(|| a.name.clone());
    let name = if base.ends_with("_col") {
        unique_collider_name(&base, used_names)
    } else {
        unique_collider_name(&format!("{base}_col"), used_names)
    };
    ResolvedCollider {
        name,
        center: world_aabb.center(),
        rotation: Quat::IDENTITY,
        geometry: ColliderGeometry::Box {
            size: [sx.max(0.004), sy.max(0.004), sz.max(0.004)],
        },
        world_aabb,
        geom_volume: a.geom_volume + b.geom_volume,
        source_parts: parts,
        is_explicit: false,
    }
}

fn common_prefix_name(parts: &[String]) -> Option<String> {
    if parts.is_empty() {
        return None;
    }
    let first = &parts[0];
    let mut prefix = first.as_str();
    for p in &parts[1..] {
        let mut n = 0;
        for (ca, cb) in prefix.chars().zip(p.chars()) {
            if ca == cb {
                n += ca.len_utf8();
            } else {
                break;
            }
        }
        prefix = &prefix[..n];
    }
    let trimmed = prefix.trim_end_matches(|c: char| c == '_' || c.is_ascii_digit());
    if trimmed.len() >= 3 {
        Some(trimmed.to_string())
    } else {
        Some(first.clone())
    }
}

// ---------------------------------------------------------------------------
// Collision checks: `collision_missing` and `collision_loose`
// ---------------------------------------------------------------------------

/// Run `collision_missing` and `collision_loose` checks on `scene` and its `colliders`.
pub fn run_collision_checks(
    scene: &SceneMesh,
    colliders: &[ResolvedCollider],
    warnings: &mut Vec<ReportIssue>,
) {
    let collision_active =
        !matches!(scene.collision_mode, CollisionMode::None)
            || !scene.manual_colliders.is_empty()
            || scene.meshes.iter().any(|m| m.collision_override.is_some());
    if !collision_active {
        return;
    }

    // 1. `collision_missing`: check walkable horizontal tops (up-facing area >= 0.15 m^2)
    //    and solid walls/structures (height >= 0.40 m and area >= 0.25 m^2) on non-fine parts.
    for pm in &scene.meshes {
        if pm.triangles.is_empty()
            || pm.detail_tag == DetailTag::Fine
            || pm.cover_shell_meta.is_some()
        {
            continue;
        }
        let mut up_area = 0.0_f64;
        let mut vert_area = 0.0_f64;
        for tri in &pm.triangles {
            let area = 0.5 * tri.v[1].sub(tri.v[0]).cross(tri.v[2].sub(tri.v[0])).length();
            if tri.normal.y > 0.75 {
                up_area += area;
            } else if tri.normal.y.abs() < 0.35 {
                vert_area += area;
            }
        }
        let (_, sy, _) = pm.bounds.size();
        let is_walkable_top = up_area >= 0.15 && pm.bounds.max.y <= 1.6;
        let is_solid_wall = sy >= 0.40 && vert_area >= 0.25;
        if !is_walkable_top && !is_solid_wall {
            continue;
        }
        // Check if any collider overlaps a meaningful fraction of this part's AABB
        let pm_vol = aabb_volume(pm.bounds).max(1e-9);
        let covered = colliders.iter().any(|c| {
            c.source_parts.iter().any(|sp| sp == &pm.name)
                || aabb_overlap_volume(c.world_aabb, pm.bounds) / pm_vol >= 0.35
        });
        if !covered {
            let reason = if is_walkable_top {
                "walkable top surface"
            } else {
                "solid wall/structure"
            };
            let mut issue = ReportIssue::new(
                "collision_missing",
                format!(
                    "Part {:?} has a {reason} with no collision shape (remove .collide('none') or cover it with mw.collider/collision='auto')",
                    pm.name
                ),
            );
            issue.part = Some(pm.name.clone());
            warnings.push(issue);
        }
    }

    // 2. `collision_loose`: warn if any collider's volume is dramatically larger than its covered geometry.
    let part_by_name: HashMap<&str, &PartMesh> = scene
        .meshes
        .iter()
        .map(|pm| (pm.name.as_str(), pm))
        .collect();

    for col in colliders {
        let col_vol = col.geometry.volume();
        if col_vol <= 0.015 {
            // Very small shapes (< 15 liters) don't cause noticeable loose-collision gaps
            continue;
        }
        let mut parts_aabb_sum = 0.0_f64;
        let mut union_aabb: Option<Aabb> = None;
        for pname in &col.source_parts {
            if let Some(pm) = part_by_name.get(pname.as_str()) {
                parts_aabb_sum += aabb_volume(pm.bounds);
                union_aabb = Some(match union_aabb {
                    Some(u) => aabb_union(u, pm.bounds),
                    None => pm.bounds,
                });
            }
        }
        if parts_aabb_sum <= 1e-9 {
            // Manual collider covering nothing at all
            let mut issue = ReportIssue::new(
                "collision_loose",
                format!(
                    "Collision shape {:?} (volume {:.3} m^3) does not enclose any visible part",
                    col.name, col_vol
                ),
            );
            issue.part = Some(col.name.clone());
            warnings.push(issue);
            continue;
        }
        let ref_vol = union_aabb.map(aabb_volume).unwrap_or(parts_aabb_sum).max(parts_aabb_sum);
        // Loose if collider is > 2.5x larger than the union AABB of its parts (e.g. giant oversized manual box),
        // OR > 4.0x larger than the sum of its parts' AABBs (e.g. enclosing huge empty air gap).
        if col_vol > 2.5 * ref_vol && (col_vol - ref_vol) > 0.02
            || col_vol > 4.0 * parts_aabb_sum && (col_vol - parts_aabb_sum) > 0.04
        {
            let ratio = col_vol / parts_aabb_sum.max(1e-9);
            let mut issue = ReportIssue::new(
                "collision_loose",
                format!(
                    "Collision shape {:?} is {:.1}x larger than its geometry ({:.3} m^3 vs {:.3} m^3); tighten the collider or split into smaller shapes",
                    col.name, ratio, col_vol, parts_aabb_sum
                ),
            );
            issue.part = Some(col.name.clone());
            warnings.push(issue);
        }
    }
}

// ---------------------------------------------------------------------------
// Godot-native `OMI_physics_body` + `OMI_physics_shape` glTF serializer
// ---------------------------------------------------------------------------

/// Append `OMI_physics_body` static body + `CollisionShape3D` nodes and `OMI_physics_shape` shapes
/// to a glTF document being assembled in `gltf.rs`.
#[allow(clippy::too_many_arguments)]
pub fn write_omi_physics_to_gltf(
    asset_name: &str,
    colliders: &[ResolvedCollider],
    bin: &mut Vec<u8>,
    buffer_views: &mut Vec<Value>,
    accessors: &mut Vec<Value>,
    meshes: &mut Vec<Value>,
    nodes: &mut Vec<Value>,
    root_child_indices: &mut Vec<usize>,
    extensions_used: &mut BTreeSet<&'static str>,
) -> Option<Value> {
    if colliders.is_empty() {
        return None;
    }
    extensions_used.insert("OMI_physics_body");
    extensions_used.insert("OMI_physics_shape");

    let mut shapes_json: Vec<Value> = Vec::with_capacity(colliders.len());
    let mut child_node_indices: Vec<usize> = Vec::with_capacity(colliders.len());

    for col in colliders {
        let shape_idx = shapes_json.len();
        match &col.geometry {
            ColliderGeometry::Box { size } => {
                shapes_json.push(json!({
                    "type": "box",
                    "box": {
                        "size": [
                            clean_zero_f32(size[0] as f32),
                            clean_zero_f32(size[1] as f32),
                            clean_zero_f32(size[2] as f32),
                        ]
                    }
                }));
            }
            ColliderGeometry::Capsule { radius, height } => {
                shapes_json.push(json!({
                    "type": "capsule",
                    "capsule": {
                        "height": clean_zero_f32(*height as f32),
                        "radius": clean_zero_f32(*radius as f32),
                    }
                }));
            }
            ColliderGeometry::Convex { positions, indices } => {
                let mesh_idx = write_collider_mesh(
                    &col.name,
                    positions,
                    indices,
                    bin,
                    buffer_views,
                    accessors,
                    meshes,
                );
                shapes_json.push(json!({
                    "type": "convex",
                    "convex": { "mesh": mesh_idx }
                }));
            }
            ColliderGeometry::Mesh { positions, indices } => {
                let mesh_idx = write_collider_mesh(
                    &col.name,
                    positions,
                    indices,
                    bin,
                    buffer_views,
                    accessors,
                    meshes,
                );
                shapes_json.push(json!({
                    "type": "trimesh",
                    "trimesh": { "mesh": mesh_idx }
                }));
            }
        }

        let node_idx = nodes.len();
        let mut node_obj = serde_json::Map::new();
        node_obj.insert("name".to_string(), json!(col.name));
        let t = col.center.to_f32_array();
        if t[0] != 0.0 || t[1] != 0.0 || t[2] != 0.0 {
            node_obj.insert("translation".to_string(), json!([t[0], t[1], t[2]]));
        }
        let q = col.rotation.to_f32_xyzw();
        if q[0].abs() > 1e-6 || q[1].abs() > 1e-6 || q[2].abs() > 1e-6 || (q[3] - 1.0).abs() > 1e-6
        {
            node_obj.insert("rotation".to_string(), json!([q[0], q[1], q[2], q[3]]));
        }
        node_obj.insert(
            "extensions".to_string(),
            json!({
                "OMI_physics_body": {
                    "collider": { "shape": shape_idx }
                }
            }),
        );
        nodes.push(Value::Object(node_obj));
        child_node_indices.push(node_idx);
    }

    let body_node_idx = nodes.len();
    nodes.push(json!({
        "name": format!("{asset_name}_collision"),
        "children": child_node_indices,
        "extensions": {
            "OMI_physics_body": {
                "motion": { "type": "static" }
            }
        }
    }));
    root_child_indices.push(body_node_idx);

    Some(json!({ "shapes": shapes_json }))
}

fn write_collider_mesh(
    name: &str,
    positions: &[Vec3],
    indices: &[u32],
    bin: &mut Vec<u8>,
    buffer_views: &mut Vec<Value>,
    accessors: &mut Vec<Value>,
    meshes: &mut Vec<Value>,
) -> usize {
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let pos_offset = bin.len();
    let mut pos_min = [f32::INFINITY; 3];
    let mut pos_max = [f32::NEG_INFINITY; 3];
    for p in positions {
        let a = p.to_f32_array();
        for k in 0..3 {
            pos_min[k] = pos_min[k].min(a[k]);
            pos_max[k] = pos_max[k].max(a[k]);
            bin.extend_from_slice(&a[k].to_le_bytes());
        }
    }
    let pos_len = bin.len() - pos_offset;
    let pos_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": pos_offset,
        "byteLength": pos_len,
        "target": 34962_u32
    }));
    let pos_acc = accessors.len();
    accessors.push(json!({
        "bufferView": pos_bv,
        "componentType": 5126_u32,
        "count": positions.len(),
        "type": "VEC3",
        "min": pos_min,
        "max": pos_max
    }));

    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let idx_offset = bin.len();
    for &i in indices {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    let idx_len = bin.len() - idx_offset;
    let idx_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": idx_offset,
        "byteLength": idx_len,
        "target": 34963_u32
    }));
    let idx_acc = accessors.len();
    accessors.push(json!({
        "bufferView": idx_bv,
        "componentType": 5125_u32,
        "count": indices.len(),
        "type": "SCALAR"
    }));

    let mesh_idx = meshes.len();
    meshes.push(json!({
        "name": format!("{name}_shape"),
        "primitives": [{
            "attributes": { "POSITION": pos_acc },
            "indices": idx_acc,
            "mode": 4_u32
        }]
    }));
    mesh_idx
}

// ---------------------------------------------------------------------------
// Collision diagnostic tile renderer (`collision` and `collision: top`)
// ---------------------------------------------------------------------------

/// Render a diagnostic collision tile: faded asset under semi-transparent + wireframe colliders.
pub fn render_collision_tile(
    scene: &SceneMesh,
    colliders: &[ResolvedCollider],
    size: u32,
    top_view: bool,
) -> RenderedImage {
    let frame = SceneFrame::from_scene(scene, 30.0, 1.12);
    let mut img = if top_view {
        render_ortho_top_tile(scene, frame, size, None)
    } else {
        render_front_left_tile(scene, frame, size, None)
    };

    // Fade/desaturate the underlying asset so collision shapes pop cleanly
    let bg = [228.0_f64, 230.0, 234.0];
    for px in img.rgb.chunks_exact_mut(3) {
        let luma = 0.299 * px[0] as f64 + 0.587 * px[1] as f64 + 0.114 * px[2] as f64;
        for c in 0..3 {
            let v = luma * 0.42 + bg[c] * 0.58;
            px[c] = v.round().clamp(0.0, 255.0) as u8;
        }
    }

    // Build camera projection matching `render_front_left_tile` or `render_top_tile`
    let cam = if top_view {
        OverlayCamera::ortho_top(&frame, size)
    } else {
        OverlayCamera::perspective_front_left(&frame, size)
    };

    // Rasterize translucent tinted collider faces + crisp wireframe edges
    for col in colliders {
        let (fill_rgb, line_rgb) = match col.geometry {
            ColliderGeometry::Box { .. } => ([40_u8, 175, 220], [12_u8, 110, 155]),
            ColliderGeometry::Capsule { .. } => ([52_u8, 185, 95], [18_u8, 120, 48]),
            ColliderGeometry::Convex { .. } => ([232_u8, 142, 42], [168_u8, 86, 12]),
            ColliderGeometry::Mesh { .. } => ([195_u8, 72, 200], [128_u8, 28, 134]),
        };
        for tri in col.preview_triangles() {
            let p0 = cam.project(tri[0]);
            let p1 = cam.project(tri[1]);
            let p2 = cam.project(tri[2]);
            blend_tri(&mut img, p0, p1, p2, fill_rgb, 0.16);
        }
        for (a, b) in col.wireframe_edges() {
            let pa = cam.project(a);
            let pb = cam.project(b);
            draw_line_aa(&mut img, pa.0, pa.1, pb.0, pb.1, line_rgb, if size >= 1024 { 2 } else { 1 });
        }
    }

    let scale = if size >= 1024 { 2 } else { 1 };
    let label = if top_view {
        format!("collision: top ({})", colliders.len())
    } else {
        format!("collision ({} shapes)", colliders.len())
    };
    draw_tile_label_scaled(
        &mut img.rgb,
        size as usize,
        size as usize,
        0,
        0,
        &label,
        scale,
    );

    // Compact legend at bottom-left
    let legend_y = (size as usize).saturating_sub(20 * scale);
    let mut lx = 10 * scale;
    let items: &[(&str, [u8; 3])] = &[
        ("box", [12, 110, 155]),
        ("cap", [18, 120, 48]),
        ("hull", [168, 86, 12]),
        ("mesh", [128, 28, 134]),
    ];
    draw_rect_fill(
        &mut img.rgb,
        size as usize,
        size as usize,
        6 * scale,
        legend_y.saturating_sub(3 * scale),
        220 * scale,
        16 * scale,
        [244, 246, 249],
    );
    draw_rect_border(
        &mut img.rgb,
        size as usize,
        size as usize,
        6 * scale,
        legend_y.saturating_sub(3 * scale),
        220 * scale,
        16 * scale,
        [185, 190, 198],
    );
    for &(lbl, col) in items {
        draw_rect_fill(
            &mut img.rgb,
            size as usize,
            size as usize,
            lx,
            legend_y,
            9 * scale,
            9 * scale,
            col,
        );
        lx += 12 * scale;
        draw_text(
            &mut img.rgb,
            size as usize,
            size as usize,
            lx,
            legend_y + scale,
            lbl,
            scale,
            [35, 38, 44],
        );
        lx += (lbl.len() * 8 + 10) * scale;
    }

    img
}

// Camera projection matching `render_front_left_tile` (perspective 35/30 deg) & `render_ortho_top_tile`
struct OverlayCamera {
    origin: Vec3,
    target: Vec3,
    right: Vec3,
    up: Vec3,
    forward: Vec3,
    tan_half_fov: f64,
    ortho_half_extent: f64,
    is_ortho: bool,
    size: f64,
}

impl OverlayCamera {
    fn perspective_front_left(frame: &SceneFrame, size: u32) -> Self {
        let az = 35.0_f64.to_radians();
        let el = 30.0_f64.to_radians();
        let dir = Vec3::new(az.sin() * el.cos(), el.sin(), az.cos() * el.cos()).normalize();
        let origin = frame.target.add(dir.scale(frame.distance));
        let forward = frame.target.sub(origin).normalize();
        let world_up = Vec3::new(0.0, 1.0, 0.0);
        let right = forward.cross(world_up).normalize();
        let up = right.cross(forward).normalize();
        Self {
            origin,
            target: frame.target,
            right,
            up,
            forward,
            tan_half_fov: frame.tan_half_fov,
            ortho_half_extent: frame.ortho_half_extent,
            is_ortho: false,
            size: size as f64,
        }
    }

    fn ortho_top(frame: &SceneFrame, size: u32) -> Self {
        Self {
            origin: frame.target.add(Vec3::new(0.0, frame.distance, 0.0)),
            target: frame.target,
            right: Vec3::new(1.0, 0.0, 0.0),
            up: Vec3::new(0.0, 0.0, -1.0),
            forward: Vec3::new(0.0, -1.0, 0.0),
            tan_half_fov: frame.tan_half_fov,
            ortho_half_extent: frame.ortho_half_extent,
            is_ortho: true,
            size: size as f64,
        }
    }

    fn project(&self, p: Vec3) -> (f64, f64) {
        if self.is_ortho {
            let d = p.sub(self.target);
            let nx = d.dot(self.right) / self.ortho_half_extent;
            let ny = d.dot(self.up) / self.ortho_half_extent;
            ((nx * 0.5 + 0.5) * self.size, (0.5 - ny * 0.5) * self.size)
        } else {
            let rel = p.sub(self.origin);
            let z = rel.dot(self.forward).max(1e-4);
            let half = z * self.tan_half_fov;
            let nx = rel.dot(self.right) / half;
            let ny = rel.dot(self.up) / half;
            ((nx * 0.5 + 0.5) * self.size, (0.5 - ny * 0.5) * self.size)
        }
    }
}

fn blend_tri(
    img: &mut RenderedImage,
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    rgb: [u8; 3],
    alpha: f64,
) {
    let w = img.width as i32;
    let h = img.height as i32;
    let min_x = p0.0.min(p1.0).min(p2.0).floor().max(0.0) as i32;
    let max_x = p0.0.max(p1.0).max(p2.0).ceil().min((w - 1) as f64) as i32;
    let min_y = p0.1.min(p1.1).min(p2.1).floor().max(0.0) as i32;
    let max_y = p0.1.max(p1.1).max(p2.1).ceil().min((h - 1) as f64) as i32;
    let area = (p1.0 - p0.0) * (p2.1 - p0.1) - (p2.0 - p0.0) * (p1.1 - p0.1);
    if area.abs() < 1e-4 {
        return;
    }
    let inv = 1.0 / area;
    let ia = 1.0 - alpha;
    for y in min_y..=max_y {
        let py = y as f64 + 0.5;
        for x in min_x..=max_x {
            let px = x as f64 + 0.5;
            let w0 = ((p1.0 - px) * (p2.1 - py) - (p2.0 - px) * (p1.1 - py)) * inv;
            let w1 = ((p2.0 - px) * (p0.1 - py) - (p0.0 - px) * (p2.1 - py)) * inv;
            let w2 = 1.0 - w0 - w1;
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                let idx = ((y as usize) * (img.width as usize) + (x as usize)) * 3;
                for c in 0..3 {
                    let v = img.rgb[idx + c] as f64 * ia + rgb[c] as f64 * alpha;
                    img.rgb[idx + c] = v.round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

fn draw_line_aa(
    img: &mut RenderedImage,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    rgb: [u8; 3],
    thickness: usize,
) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as usize;
    let w = img.width as i32;
    let h = img.height as i32;
    let r = (thickness as i32) / 2;
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        let cx = (x0 + dx * t).round() as i32;
        let cy = (y0 + dy * t).round() as i32;
        for oy in -r..=r {
            for ox in -r..=r {
                let px = cx + ox;
                let py = cy + oy;
                if px >= 0 && px < w && py >= 0 && py < h {
                    let idx = ((py as usize) * (img.width as usize) + (px as usize)) * 3;
                    img.rgb[idx] = rgb[0];
                    img.rgb[idx + 1] = rgb[1];
                    img.rgb[idx + 2] = rgb[2];
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Deterministic geometry helpers (volumes, AABB ops, 3D convex hull)
// ---------------------------------------------------------------------------

pub(crate) fn aabb_volume(b: Aabb) -> f64 {
    let (sx, sy, sz) = b.size();
    (sx.max(0.0) * sy.max(0.0) * sz.max(0.0)).max(0.0)
}

fn aabb_union(a: Aabb, b: Aabb) -> Aabb {
    Aabb {
        min: Vec3::new(a.min.x.min(b.min.x), a.min.y.min(b.min.y), a.min.z.min(b.min.z)),
        max: Vec3::new(a.max.x.max(b.max.x), a.max.y.max(b.max.y), a.max.z.max(b.max.z)),
    }
}

fn aabbs_touch(a: Aabb, b: Aabb, gap: f64) -> bool {
    a.min.x <= b.max.x + gap
        && a.max.x + gap >= b.min.x
        && a.min.y <= b.max.y + gap
        && a.max.y + gap >= b.min.y
        && a.min.z <= b.max.z + gap
        && a.max.z + gap >= b.min.z
}

fn aabb_overlap_volume(a: Aabb, b: Aabb) -> f64 {
    let dx = (a.max.x.min(b.max.x) - a.min.x.max(b.min.x)).max(0.0);
    let dy = (a.max.y.min(b.max.y) - a.min.y.max(b.min.y)).max(0.0);
    let dz = (a.max.z.min(b.max.z) - a.min.z.max(b.min.z)).max(0.0);
    dx * dy * dz
}

fn aabb_contains_ratio(outer: Aabb, inner: Aabb) -> f64 {
    let iv = aabb_volume(inner);
    if iv <= 1e-9 {
        return 0.0;
    }
    aabb_overlap_volume(outer, inner) / iv
}

fn part_mesh_volume(pm: &PartMesh) -> f64 {
    let mut vol6 = 0.0_f64;
    for tri in &pm.triangles {
        vol6 += tri.v[0].dot(tri.v[1].cross(tri.v[2]));
    }
    (vol6 / 6.0).abs()
}

fn mesh_signed_volume(positions: &[Vec3], indices: &[u32]) -> f64 {
    if positions.is_empty() {
        return 0.0;
    }
    let mut c = Vec3::ZERO;
    for p in positions {
        c = c.add(*p);
    }
    c = c.scale(1.0 / (positions.len() as f64));
    let mut vol6 = 0.0_f64;
    for tri in indices.chunks_exact(3) {
        let a = positions[tri[0] as usize].sub(c);
        let b = positions[tri[1] as usize].sub(c);
        let d = positions[tri[2] as usize].sub(c);
        vol6 += a.dot(b.cross(d));
    }
    vol6 / 6.0
}

fn unique_mesh_points(tris: &[Triangle], center: Vec3) -> Vec<Vec3> {
    let mut seen: BTreeSet<(i64, i64, i64)> = BTreeSet::new();
    let mut pts = Vec::new();
    for tri in tris {
        for &v in &tri.v {
            let lp = v.sub(center);
            let k = (
                (lp.x * 10000.0).round() as i64,
                (lp.y * 10000.0).round() as i64,
                (lp.z * 10000.0).round() as i64,
            );
            if seen.insert(k) {
                pts.push(lp);
            }
        }
    }
    pts
}

fn welded_indexed_mesh(tris: &[Triangle], center: Vec3) -> (Vec<Vec3>, Vec<u32>) {
    let mut map: HashMap<(i64, i64, i64), u32> = HashMap::new();
    let mut positions = Vec::new();
    let mut indices = Vec::with_capacity(tris.len() * 3);
    for tri in tris {
        for &v in &tri.v {
            let lp = v.sub(center);
            let k = (
                (lp.x * 10000.0).round() as i64,
                (lp.y * 10000.0).round() as i64,
                (lp.z * 10000.0).round() as i64,
            );
            let idx = *map.entry(k).or_insert_with(|| {
                let id = positions.len() as u32;
                positions.push(lp);
                id
            });
            indices.push(idx);
        }
    }
    (positions, indices)
}

#[derive(Clone, Copy)]
struct HullFace {
    v: [usize; 3],
    normal: Vec3,
}

fn make_hull_face(pts: &[Vec3], a: usize, b: usize, c: usize, interior: Vec3) -> Option<HullFace> {
    let pa = pts[a];
    let pb = pts[b];
    let pc = pts[c];
    let cross = pb.sub(pa).cross(pc.sub(pa));
    let len = cross.length();
    if len <= 1e-12 {
        return None;
    }
    let n = cross.scale(1.0 / len);
    if n.dot(pa.sub(interior)) >= 0.0 {
        Some(HullFace { v: [a, b, c], normal: n })
    } else {
        Some(HullFace {
            v: [a, c, b],
            normal: n.scale(-1.0),
        })
    }
}

/// Select a deterministic compact subset of extreme points along cardinal + Fibonacci sphere
/// directions so convex hulls stay manifold, fast, and ideal for Godot `ConvexPolygonShape3D`.
fn select_hull_support_points(pts: &[Vec3]) -> Vec<Vec3> {
    if pts.len() <= 64 {
        return pts.to_vec();
    }
    let mut dirs: Vec<Vec3> = Vec::with_capacity(122);
    for sx in [-1.0_f64, 0.0, 1.0] {
        for sy in [-1.0_f64, 0.0, 1.0] {
            for sz in [-1.0_f64, 0.0, 1.0] {
                if sx != 0.0 || sy != 0.0 || sz != 0.0 {
                    dirs.push(Vec3::new(sx, sy, sz).normalize());
                }
            }
        }
    }
    let n_fib = 96_usize;
    let golden = std::f64::consts::PI * (3.0 - 5.0_f64.sqrt());
    for i in 0..n_fib {
        let y = 1.0 - (2.0 * (i as f64) + 1.0) / (n_fib as f64);
        let r = (1.0 - y * y).max(0.0).sqrt();
        let theta = golden * (i as f64);
        dirs.push(Vec3::new(theta.cos() * r, y, theta.sin() * r));
    }
    let mut chosen_idx: BTreeSet<usize> = BTreeSet::new();
    for d in &dirs {
        let mut best_i = 0_usize;
        let mut best_v = f64::NEG_INFINITY;
        for (i, p) in pts.iter().enumerate() {
            let v = p.dot(*d);
            if v > best_v {
                best_v = v;
                best_i = i;
            }
        }
        chosen_idx.insert(best_i);
    }
    chosen_idx.into_iter().map(|i| pts[i]).collect()
}

fn make_hull_face_strict(
    pts: &[Vec3],
    a: usize,
    b: usize,
    c: usize,
    interior: Vec3,
) -> Option<HullFace> {
    let pa = pts[a];
    let pb = pts[b];
    let pc = pts[c];
    let cross = pb.sub(pa).cross(pc.sub(pa));
    let len = cross.length();
    if len <= 1e-12 {
        return None;
    }
    let n = cross.scale(1.0 / len);
    if n.dot(pa.sub(interior)) > 1e-10 {
        Some(HullFace { v: [a, b, c], normal: n })
    } else {
        None
    }
}

/// Deterministic incremental 3D convex hull returning compacted `(positions, indices)`.
pub fn compute_convex_hull_3d(raw_pts: &[Vec3]) -> Option<(Vec<Vec3>, Vec<u32>)> {
    let sampled = select_hull_support_points(raw_pts);
    let pts = sampled.as_slice();
    let n = pts.len();
    if n < 4 {
        return None;
    }
    let aabb = Aabb::from_points(pts);
    let (dx, dy, dz) = aabb.size();
    let diag: f64 = (dx * dx + dy * dy + dz * dz).sqrt();
    if diag <= 1e-6 {
        return None;
    }

    // 1. Build initial non-degenerate tetrahedron deterministically
    let mut i0 = 0_usize;
    for i in 1..n {
        if pts[i].x < pts[i0].x
            || (pts[i].x == pts[i0].x && pts[i].y < pts[i0].y)
            || (pts[i].x == pts[i0].x && pts[i].y == pts[i0].y && pts[i].z < pts[i0].z)
        {
            i0 = i;
        }
    }
    let mut i1 = i0;
    let mut best_d2 = -1.0_f64;
    for i in 0..n {
        let d2 = pts[i].sub(pts[i0]).length_sq();
        if d2 > best_d2 {
            best_d2 = d2;
            i1 = i;
        }
    }
    if best_d2 <= (1e-5 * diag).powi(2) {
        return None;
    }
    let e01 = pts[i1].sub(pts[i0]);
    let mut i2 = i0;
    let mut best_a2 = -1.0_f64;
    for i in 0..n {
        if i == i0 || i == i1 {
            continue;
        }
        let a2 = e01.cross(pts[i].sub(pts[i0])).length_sq();
        if a2 > best_a2 {
            best_a2 = a2;
            i2 = i;
        }
    }
    if best_a2 <= (1e-5 * diag * diag).powi(2) {
        return None;
    }
    let plane_n = e01.cross(pts[i2].sub(pts[i0])).normalize();
    let mut i3 = i0;
    let mut best_h = -1.0_f64;
    for i in 0..n {
        if i == i0 || i == i1 || i == i2 {
            continue;
        }
        let h = pts[i].sub(pts[i0]).dot(plane_n).abs();
        if h > best_h {
            best_h = h;
            i3 = i;
        }
    }
    if best_h <= 1e-5 * diag {
        return None;
    }

    let interior = pts[i0].add(pts[i1]).add(pts[i2]).add(pts[i3]).scale(0.25);
    let mut faces = vec![
        make_hull_face(pts, i0, i1, i2, interior)?,
        make_hull_face(pts, i0, i1, i3, interior)?,
        make_hull_face(pts, i1, i2, i3, interior)?,
        make_hull_face(pts, i2, i0, i3, interior)?,
    ];

    let eps = 1e-4 * diag;
    for p_idx in 0..n {
        if p_idx == i0 || p_idx == i1 || p_idx == i2 || p_idx == i3 {
            continue;
        }
        let p = pts[p_idx];
        let mut vis = vec![false; faces.len()];
        let mut any_vis = false;
        for (fi, f) in faces.iter().enumerate() {
            if p.sub(pts[f.v[0]]).dot(f.normal) > eps {
                vis[fi] = true;
                any_vis = true;
            }
        }
        if !any_vis {
            continue;
        }
        let mut vis_edges: HashMap<(usize, usize), usize> = HashMap::new();
        for (fi, f) in faces.iter().enumerate() {
            if vis[fi] {
                for k in 0..3 {
                    *vis_edges.entry((f.v[k], f.v[(k + 1) % 3])).or_insert(0) += 1;
                }
            }
        }
        let mut horizon: Vec<(usize, usize)> = vis_edges
            .iter()
            .filter_map(|(&(a, b), &cnt)| {
                if cnt == 1 && !vis_edges.contains_key(&(b, a)) {
                    Some((a, b))
                } else {
                    None
                }
            })
            .collect();
        if horizon.len() < 3 {
            continue;
        }
        // Verify horizon is a valid simple closed loop (every vertex has in-degree 1 & out-degree 1)
        let mut out_deg: HashMap<usize, usize> = HashMap::new();
        let mut in_deg: HashMap<usize, usize> = HashMap::new();
        for &(a, b) in &horizon {
            *out_deg.entry(a).or_insert(0) += 1;
            *in_deg.entry(b).or_insert(0) += 1;
        }
        if out_deg.len() != horizon.len()
            || in_deg.len() != horizon.len()
            || out_deg.values().any(|&d| d != 1)
            || in_deg.values().any(|&d| d != 1)
        {
            continue;
        }
        horizon.sort_unstable();
        let mut new_faces = Vec::with_capacity(horizon.len());
        let mut ok = true;
        for (a, b) in horizon {
            match make_hull_face_strict(pts, a, b, p_idx, interior) {
                Some(nf) => new_faces.push(nf),
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            continue;
        }
        let mut kept = Vec::with_capacity(faces.len() + new_faces.len());
        for (fi, f) in faces.into_iter().enumerate() {
            if !vis[fi] {
                kept.push(f);
            }
        }
        kept.extend(new_faces);
        faces = kept;
    }

    if faces.len() < 4 {
        return None;
    }

    // Compact vertex list to only hull vertices
    let mut remap: HashMap<usize, u32> = HashMap::new();
    let mut out_pos: Vec<Vec3> = Vec::new();
    let mut out_idx: Vec<u32> = Vec::with_capacity(faces.len() * 3);
    for f in &faces {
        for &vid in &f.v {
            let mapped = *remap.entry(vid).or_insert_with(|| {
                let id = out_pos.len() as u32;
                out_pos.push(pts[vid]);
                id
            });
            out_idx.push(mapped);
        }
    }
    Some((out_pos, out_idx))
}
