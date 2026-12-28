//! Slice 19: Morph targets (`part.morph(...)`), morph animation tracks in `mw.clip(..., morphs=...)`,
//! morph evaluation for filmstrips and the `morphs` diagnostic tile, and glTF blend-shape export.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::math::{round4, Anchor, Mat3, Vec3};
use crate::render::{
    blit_tile, draw_rect_border, draw_rect_fill, draw_tile_label_scaled, render_front_left_tile,
    render_ortho_left_tile, RenderedImage, SceneFrame,
};
use crate::scene::{Part, PartMesh, SceneMesh, Triangle};
use crate::smooth::compute_smooth_normals;
use crate::subdiv::PolyMesh;

/// Authoring-time specification of one named morph target attached to a `Part`.
#[derive(Debug, Clone, PartialEq)]
pub enum MorphSource {
    /// Target mesh produced by transforming/deforming a copy of this part (e.g. `bend`, `settle(..., wind=...)`).
    TargetPart(Box<Part>),
    /// Compact same-topology vertex positions for a `PolyCage` morph target (e.g. `mw.person`
    /// stepped keys: ~0.6 MB per L2 key, O(1) clone via `Arc`, vs ~28 MB for a full `TargetPart`).
    CageVerts(Arc<Vec<Vec3>>),
    /// World-space per-triangle vertex positions 1-to-1 with `Part::build_mesh` triangles
    /// (used for `follow_skin=True` apparel morph targets across any primitive type).
    TriVerts(Arc<Vec<[Vec3; 3]>>),
    /// Non-uniform scale `(sx, sy, sz)` relative to `anchor` on the part's bounds,
    /// optionally localized with smooth spherical falloff around world-space `at` within `radius`.
    Scale {
        scale: [f64; 3],
        anchor: Anchor,
        at: Option<Vec3>,
        radius: Option<f64>,
    },
}

/// Named morph target specification attached to a `Part`.
#[derive(Debug, Clone, PartialEq)]
pub struct MorphSpec {
    pub name: String,
    pub source: MorphSource,
}

impl MorphSpec {
    pub fn translate(&self, delta: Vec3) -> Self {
        Self {
            name: self.name.clone(),
            source: match &self.source {
                MorphSource::TargetPart(p) => MorphSource::TargetPart(Box::new(p.translate(delta))),
                MorphSource::CageVerts(vs) => {
                    MorphSource::CageVerts(Arc::new(vs.iter().map(|v| v.add(delta)).collect()))
                }
                MorphSource::TriVerts(ts) => MorphSource::TriVerts(Arc::new(
                    ts.iter()
                        .map(|t| [t[0].add(delta), t[1].add(delta), t[2].add(delta)])
                        .collect(),
                )),
                MorphSource::Scale {
                    scale,
                    anchor,
                    at,
                    radius,
                } => MorphSource::Scale {
                    scale: *scale,
                    anchor: *anchor,
                    at: at.map(|p| p.add(delta)),
                    radius: *radius,
                },
            },
        }
    }

    pub fn rotate_around(&self, axis: Vec3, degrees: f64, pivot: Vec3) -> Self {
        Self {
            name: self.name.clone(),
            source: match &self.source {
                MorphSource::TargetPart(p) => {
                    MorphSource::TargetPart(Box::new(p.rotate_around(axis, degrees, pivot)))
                }
                MorphSource::CageVerts(vs) => {
                    let r = Mat3::from_axis_angle_deg(axis, degrees);
                    MorphSource::CageVerts(Arc::new(
                        vs.iter().map(|v| r.mul_vec(v.sub(pivot)).add(pivot)).collect(),
                    ))
                }
                MorphSource::TriVerts(ts) => {
                    let r = Mat3::from_axis_angle_deg(axis, degrees);
                    let xf = |v: Vec3| r.mul_vec(v.sub(pivot)).add(pivot);
                    MorphSource::TriVerts(Arc::new(
                        ts.iter().map(|t| [xf(t[0]), xf(t[1]), xf(t[2])]).collect(),
                    ))
                }
                MorphSource::Scale {
                    scale,
                    anchor,
                    at,
                    radius,
                } => {
                    let r = Mat3::from_axis_angle_deg(axis, degrees);
                    MorphSource::Scale {
                        scale: *scale,
                        anchor: *anchor,
                        at: at.map(|p| r.mul_vec(p.sub(pivot)).add(pivot)),
                        radius: *radius,
                    }
                }
            },
        }
    }

    pub fn apply_rigid(&self, mat: Mat3, pivot: Vec3, translate: Vec3) -> Self {
        Self {
            name: self.name.clone(),
            source: match &self.source {
                MorphSource::TargetPart(p) => {
                    MorphSource::TargetPart(Box::new(p.apply_rigid(mat, pivot, translate)))
                }
                MorphSource::CageVerts(vs) => MorphSource::CageVerts(Arc::new(
                    vs.iter()
                        .map(|v| mat.mul_vec(v.sub(pivot)).add(pivot).add(translate))
                        .collect(),
                )),
                MorphSource::TriVerts(ts) => {
                    let xf = |v: Vec3| mat.mul_vec(v.sub(pivot)).add(pivot).add(translate);
                    MorphSource::TriVerts(Arc::new(
                        ts.iter().map(|t| [xf(t[0]), xf(t[1]), xf(t[2])]).collect(),
                    ))
                }
                MorphSource::Scale {
                    scale,
                    anchor,
                    at,
                    radius,
                } => MorphSource::Scale {
                    scale: *scale,
                    anchor: *anchor,
                    at: at.map(|p| mat.mul_vec(p.sub(pivot)).add(pivot).add(translate)),
                    radius: *radius,
                },
            },
        }
    }

    pub fn apply_world_transform(&self, world: crate::math::RigidTransform) -> Self {
        Self {
            name: self.name.clone(),
            source: match &self.source {
                MorphSource::TargetPart(p) => {
                    MorphSource::TargetPart(Box::new(p.apply_world_transform(world)))
                }
                MorphSource::CageVerts(vs) => MorphSource::CageVerts(Arc::new(
                    vs.iter().map(|v| world.transform_point(*v)).collect(),
                )),
                MorphSource::TriVerts(ts) => MorphSource::TriVerts(Arc::new(
                    ts.iter()
                        .map(|t| {
                            [
                                world.transform_point(t[0]),
                                world.transform_point(t[1]),
                                world.transform_point(t[2]),
                            ]
                        })
                        .collect(),
                )),
                MorphSource::Scale {
                    scale,
                    anchor,
                    at,
                    radius,
                } => MorphSource::Scale {
                    scale: *scale,
                    anchor: *anchor,
                    at: at.map(|p| world.transform_point(p)),
                    radius: *radius,
                },
            },
        }
    }

    pub fn reflect(&self, across: crate::math::Direction, at: Vec3) -> Self {
        Self {
            name: self.name.clone(),
            source: match &self.source {
                MorphSource::TargetPart(p) => {
                    MorphSource::TargetPart(Box::new(p.reflect(across, at, None)))
                }
                MorphSource::CageVerts(vs) => {
                    let r = Mat3::reflection(across.unit_vec());
                    MorphSource::CageVerts(Arc::new(
                        vs.iter().map(|v| r.mul_vec(v.sub(at)).add(at)).collect(),
                    ))
                }
                MorphSource::TriVerts(ts) => {
                    let r = Mat3::reflection(across.unit_vec());
                    let xf = |v: Vec3| r.mul_vec(v.sub(at)).add(at);
                    MorphSource::TriVerts(Arc::new(
                        ts.iter().map(|t| [xf(t[0]), xf(t[2]), xf(t[1])]).collect(),
                    ))
                }
                MorphSource::Scale {
                    scale,
                    anchor,
                    at: local_at,
                    radius,
                } => {
                    let r = Mat3::reflection(across.unit_vec());
                    MorphSource::Scale {
                        scale: *scale,
                        anchor: *anchor,
                        at: local_at.map(|p| r.mul_vec(p.sub(at)).add(at)),
                        radius: *radius,
                    }
                }
            },
        }
    }
}

/// Resolved per-triangle position & normal deltas stored on `PartMesh` in world space
/// (1-to-1 with `PartMesh::triangles`).
#[derive(Debug, Clone)]
pub struct ResolvedMorphTarget {
    pub name: String,
    /// Per-triangle vertex position deltas `[d0, d1, d2]` in asset/world space.
    pub tri_pos_deltas: Arc<Vec<[Vec3; 3]>>,
    /// Per-triangle vertex normal deltas `[dn0, dn1, dn2]` in asset/world space.
    pub tri_norm_deltas: Arc<Vec<[Vec3; 3]>>,
    /// Maximum Euclidean vertex displacement in metres (for reporting).
    pub max_displacement_m: f64,
}

/// Summary serialized into `report.json` under `"morphs"` (and per-part inside `report["person"]["keys"]`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MorphTargetReport {
    pub part: String,
    pub target: String,
    pub max_displacement_m: f64,
    /// Vertices moving more than 0.1 mm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_vertices: Option<usize>,
    /// Largest vertex displacement in millimetres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_move_mm: Option<f64>,
    /// Bytes this key adds to the exported GLB (binary + JSON metadata).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<usize>,
    /// True when written as glTF 2.0 sparse accessors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sparse: Option<bool>,
    /// Largest position delta dropped by the sparse 0.05 mm threshold (mm; 0.0 when dense).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_dropped_mm: Option<f64>,
    /// Largest mirror gap (mm) between a point's move and its mirror partner's mirrored move.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asymmetry_mm: Option<f64>,
    /// Largest rig bone head offset (mm) at weight 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_joint_offset_mm: Option<f64>,
}

/// Entry in `report["person"]["keys"][key_name]`: the body's own report fields flattened at top
/// level, plus `"parts"` holding one `MorphTargetReport` per bound wearable part carrying the key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PersonKeyReportEntry {
    #[serde(flatten)]
    pub report: MorphTargetReport,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parts: BTreeMap<String, MorphTargetReport>,
}

/// Evaluate linear morph weight for a sorted keyframe list `[(time_s, weight), ...]` at `time_s`.
pub fn sample_morph_track(keys: &[(f64, f64)], time_s: f64) -> f64 {
    if keys.is_empty() {
        return 0.0;
    }
    if keys.len() == 1 || time_s <= keys[0].0 {
        return keys[0].1;
    }
    if time_s >= keys[keys.len() - 1].0 {
        return keys[keys.len() - 1].1;
    }
    for win in keys.windows(2) {
        let (t0, w0) = win[0];
        let (t1, w1) = win[1];
        if time_s <= t1 {
            let span = (t1 - t0).max(1e-9);
            let u = ((time_s - t0) / span).clamp(0.0, 1.0);
            return w0 + (w1 - w0) * u;
        }
    }
    keys[keys.len() - 1].1
}

/// Check if any mesh in `scene` carries morph targets.
pub fn scene_has_morphs(scene: &SceneMesh) -> bool {
    scene.meshes.iter().any(|m| !m.morph_targets.is_empty())
}

/// Collect sorted unique morph target names present across the scene.
pub fn scene_morph_target_names(scene: &SceneMesh) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for pm in &scene.meshes {
        for mt in &pm.morph_targets {
            if seen.insert(mt.name.clone()) {
                out.push(mt.name.clone());
            }
        }
    }
    out
}

/// Collect report entries for all morph targets in `scene` (initial pre-GLB counts; updated with
/// exact GLB `bytes`, `sparse`, and welded `moved_vertices` by `morph_sparse::populate_glb_morph_reports`).
pub fn collect_morph_reports(scene: &SceneMesh) -> Vec<MorphTargetReport> {
    let mut out = Vec::new();
    for pm in &scene.meshes {
        for mt in &pm.morph_targets {
            out.push(MorphTargetReport {
                part: pm.name.clone(),
                target: mt.name.clone(),
                max_displacement_m: round4(mt.max_displacement_m),
                moved_vertices: None,
                max_move_mm: None,
                bytes: None,
                sparse: None,
                max_dropped_mm: None,
                asymmetry_mm: None,
                max_joint_offset_mm: None,
            });
        }
    }
    out
}

/// Build a `ResolvedMorphTarget` by scaling `base_pm`'s vertices around `anchor`
/// (or with smooth spherical falloff around `at` within `radius` when provided).
pub fn resolve_scale_morph(
    name: &str,
    base_pm: &PartMesh,
    scale: [f64; 3],
    anchor: Anchor,
    at: Option<Vec3>,
    radius: Option<f64>,
) -> ResolvedMorphTarget {
    let pivot = at.unwrap_or_else(|| base_pm.bounds.at(anchor));
    let mut target_tris = base_pm.triangles.clone();
    let mut max_disp = 0.0_f64;
    let mut tri_pos_deltas = Vec::with_capacity(base_pm.triangles.len());

    for (ti, tri) in target_tris.iter_mut().enumerate() {
        let base_t = &base_pm.triangles[ti];
        let mut dp = [Vec3::ZERO; 3];
        for k in 0..3 {
            let rel = base_t.v[k].sub(pivot);
            let falloff = match radius {
                Some(r) if r > 1e-9 => {
                    let t = (1.0 - rel.length() / r).clamp(0.0, 1.0);
                    t * t * (3.0 - 2.0 * t)
                }
                _ => 1.0,
            };
            let scaled_p = Vec3::new(
                pivot.x + rel.x * scale[0],
                pivot.y + rel.y * scale[1],
                pivot.z + rel.z * scale[2],
            );
            let d = scaled_p.sub(base_t.v[k]).scale(falloff);
            let new_p = base_t.v[k].add(d);
            max_disp = max_disp.max(d.length());
            dp[k] = d;
            tri.v[k] = new_p;
        }
        let cross = tri.v[1].sub(tri.v[0]).cross(tri.v[2].sub(tri.v[0]));
        let n = if cross.length() > 1e-12 {
            cross.normalize()
        } else {
            base_t.normal
        };
        tri.normal = n;
        tri.v_normals = [n, n, n];
        tri_pos_deltas.push(dp);
    }

    if base_pm.is_smooth {
        compute_smooth_normals(&mut target_tris, base_pm.crease_deg);
    }

    let mut tri_norm_deltas = Vec::with_capacity(base_pm.triangles.len());
    for (ti, base_t) in base_pm.triangles.iter().enumerate() {
        let tgt_t = &target_tris[ti];
        let mut dn = [Vec3::ZERO; 3];
        for k in 0..3 {
            let bn = if base_pm.is_smooth {
                base_t.v_normals[k]
            } else {
                base_t.normal
            };
            let tn = if base_pm.is_smooth {
                tgt_t.v_normals[k]
            } else {
                tgt_t.normal
            };
            dn[k] = tn.sub(bn);
        }
        tri_norm_deltas.push(dn);
    }

    ResolvedMorphTarget {
        name: name.to_string(),
        tri_pos_deltas: Arc::new(tri_pos_deltas),
        tri_norm_deltas: Arc::new(tri_norm_deltas),
        max_displacement_m: max_disp,
    }
}

/// Build a `ResolvedMorphTarget` by diffing `target_pm` against `base_pm` (exact same triangle count).
pub fn resolve_target_mesh_morph(
    name: &str,
    base_pm: &PartMesh,
    target_pm: &PartMesh,
) -> Result<ResolvedMorphTarget, String> {
    if target_pm.triangles.len() != base_pm.triangles.len() {
        return Err(format!(
            "morph {name:?} on part {:?}: target mesh has {} triangles, expected {} (morph targets must keep the same vertices/topology; build the target from the same faces or parameters with only vertex positions changed, or deform a copy of the base part)",
            base_pm.name,
            target_pm.triangles.len(),
            base_pm.triangles.len()
        ));
    }
    let mut tri_pos_deltas = Vec::with_capacity(base_pm.triangles.len());
    let mut tri_norm_deltas = Vec::with_capacity(base_pm.triangles.len());
    let mut max_disp = 0.0_f64;

    for (base_t, tgt_t) in base_pm.triangles.iter().zip(target_pm.triangles.iter()) {
        let mut dp = [Vec3::ZERO; 3];
        let mut dn = [Vec3::ZERO; 3];
        for k in 0..3 {
            let d = tgt_t.v[k].sub(base_t.v[k]);
            max_disp = max_disp.max(d.length());
            dp[k] = d;
            let bn = if base_pm.is_smooth {
                base_t.v_normals[k]
            } else {
                base_t.normal
            };
            let tn = if base_pm.is_smooth {
                tgt_t.v_normals[k]
            } else {
                tgt_t.normal
            };
            dn[k] = tn.sub(bn);
        }
        tri_pos_deltas.push(dp);
        tri_norm_deltas.push(dn);
    }

    Ok(ResolvedMorphTarget {
        name: name.to_string(),
        tri_pos_deltas: Arc::new(tri_pos_deltas),
        tri_norm_deltas: Arc::new(tri_norm_deltas),
        max_displacement_m: max_disp,
    })
}

/// Check whether two world-space `PolyMesh`es have the exact same polygon layout (same vertex
/// count and identical faces vertex-for-vertex).
pub fn poly_layouts_match(base_poly: &PolyMesh, target_poly: &PolyMesh) -> bool {
    base_poly.verts.len() == target_poly.verts.len()
        && base_poly.faces.len() == target_poly.faces.len()
        && base_poly
            .faces
            .iter()
            .zip(target_poly.faces.iter())
            .all(|(bf, tf)| bf.verts == tf.verts)
}

/// Build a `ResolvedMorphTarget` for a polygon cage morph target by pairing polygon vertices
/// directly through the base's triangulation (`base_tri_verts`), preserving the base's exact
/// quad diagonal choices and set of kept triangles.
pub fn resolve_poly_cage_morph(
    name: &str,
    base_pm: &PartMesh,
    base_poly: &PolyMesh,
    base_tri_verts: &[[usize; 3]],
    target_poly: &PolyMesh,
    base_shade: Option<crate::shade::ShadeMode>,
) -> Result<ResolvedMorphTarget, String> {
    if target_poly.verts.len() != base_poly.verts.len()
        || target_poly.faces.len() != base_poly.faces.len()
    {
        return Err(format!(
            "morph {name:?} on part {:?}: target cage has {} vertices and {} faces, expected {} vertices and {} faces (morph targets must keep the same vertices and face layout; build the target from the same faces in the same order with only vertex positions changed, or deform a copy of the base part)",
            base_pm.name,
            target_poly.verts.len(),
            target_poly.faces.len(),
            base_poly.verts.len(),
            base_poly.faces.len()
        ));
    }
    for (fi, (bf, tf)) in base_poly
        .faces
        .iter()
        .zip(target_poly.faces.iter())
        .enumerate()
    {
        if bf.verts != tf.verts {
            return Err(format!(
                "morph {name:?} on part {:?}: target cage face {fi} does not match the base face's vertices or winding (morph targets must keep the same vertices and face layout; build the target from the same faces in the same order with only vertex positions changed, or deform a copy of the base part)",
                base_pm.name
            ));
        }
    }
    if base_tri_verts.len() != base_pm.triangles.len() {
        return Err(format!(
            "morph {name:?} on part {:?}: base cage triangle map has {} entries, expected {}",
            base_pm.name,
            base_tri_verts.len(),
            base_pm.triangles.len()
        ));
    }

    let mut target_tris: Vec<Triangle> = Vec::with_capacity(base_tri_verts.len());
    for (ti, &[v0, v1, v2]) in base_tri_verts.iter().enumerate() {
        let base_t = &base_pm.triangles[ti];
        let p0 = target_poly.verts[v0];
        let p1 = target_poly.verts[v1];
        let p2 = target_poly.verts[v2];
        let cross = p1.sub(p0).cross(p2.sub(p0));
        let len = cross.length();
        let n = if len > 1e-15 {
            cross.scale(1.0 / len)
        } else {
            base_t.normal
        };
        target_tris.push(Triangle {
            v: [p0, p1, p2],
            normal: n,
            v_normals: [n, n, n],
            color_idx: base_t.color_idx,
            vertex_colors: base_t.vertex_colors,
            uv: base_t.uv,
            texture_idx: base_t.texture_idx,
            chip_role: base_t.chip_role,
        });
    }

    match base_shade {
        Some(crate::shade::ShadeMode::Weighted { crease, .. }) => {
            crate::shade::apply_weighted_normals(&mut target_tris, crease);
        }
        Some(crate::shade::ShadeMode::Flat) => {}
        _ => {
            if base_pm.is_smooth {
                compute_smooth_normals(&mut target_tris, base_pm.crease_deg);
            }
        }
    }

    let mut tri_pos_deltas = Vec::with_capacity(base_pm.triangles.len());
    let mut tri_norm_deltas = Vec::with_capacity(base_pm.triangles.len());
    let mut max_disp = 0.0_f64;

    for (base_t, tgt_t) in base_pm.triangles.iter().zip(target_tris.iter()) {
        let mut dp = [Vec3::ZERO; 3];
        let mut dn = [Vec3::ZERO; 3];
        for k in 0..3 {
            let d = tgt_t.v[k].sub(base_t.v[k]);
            max_disp = max_disp.max(d.length());
            dp[k] = d;
            let bn = if base_pm.is_smooth {
                base_t.v_normals[k]
            } else {
                base_t.normal
            };
            let tn = if base_pm.is_smooth {
                tgt_t.v_normals[k]
            } else {
                tgt_t.normal
            };
            dn[k] = tn.sub(bn);
        }
        tri_pos_deltas.push(dp);
        tri_norm_deltas.push(dn);
    }

    Ok(ResolvedMorphTarget {
        name: name.to_string(),
        tri_pos_deltas: Arc::new(tri_pos_deltas),
        tri_norm_deltas: Arc::new(tri_norm_deltas),
        max_displacement_m: max_disp,
    })
}

/// Fast, low-memory `ResolvedMorphTarget` builder for `MorphSource::CageVerts`: pairs
/// `target_verts` directly through `base_tri_verts` without building a full `Triangle` array.
pub fn resolve_cage_verts_morph(
    name: &str,
    base_pm: &PartMesh,
    base_tri_verts: &[[usize; 3]],
    target_verts: &[Vec3],
    base_shade: Option<crate::shade::ShadeMode>,
) -> Result<ResolvedMorphTarget, String> {
    let n_tris = base_pm.triangles.len();
    if base_tri_verts.len() != n_tris {
        return Err(format!(
            "morph {name:?} on part {:?}: base cage triangle map has {} entries, expected {n_tris}",
            base_pm.name,
            base_tri_verts.len()
        ));
    }
    let nv = target_verts.len();
    for &[v0, v1, v2] in base_tri_verts {
        if v0 >= nv || v1 >= nv || v2 >= nv {
            return Err(format!(
                "morph {name:?} on part {:?}: target vertex count {nv} does not cover base cage",
                base_pm.name
            ));
        }
    }

    // 1. Face normals (and per-vertex angle-weighted smooth normals when smooth).
    //    Skip normal recomputation for vertices with zero moved incident triangles (local keys
    //    move only a small fraction of the mesh, keeping normal deltas exact zero elsewhere).
    let mut face_normals = Vec::with_capacity(n_tris);
    let mut tri_pos_deltas = Vec::with_capacity(n_tris);
    let mut vert_needs_norm = vec![false; nv];
    let mut max_disp = 0.0_f64;

    for (ti, &[v0, v1, v2]) in base_tri_verts.iter().enumerate() {
        let base_t = &base_pm.triangles[ti];
        let p0 = target_verts[v0];
        let p1 = target_verts[v1];
        let p2 = target_verts[v2];
        let d0 = p0.sub(base_t.v[0]);
        let d1 = p1.sub(base_t.v[1]);
        let d2 = p2.sub(base_t.v[2]);
        let moved = d0.length_sq() > 0.0 || d1.length_sq() > 0.0 || d2.length_sq() > 0.0;
        let n = if moved {
            vert_needs_norm[v0] = true;
            vert_needs_norm[v1] = true;
            vert_needs_norm[v2] = true;
            max_disp = max_disp.max(d0.length()).max(d1.length()).max(d2.length());
            let cross = p1.sub(p0).cross(p2.sub(p0));
            let len = cross.length();
            if len > 1e-15 {
                cross.scale(1.0 / len)
            } else {
                base_t.normal
            }
        } else {
            base_t.normal
        };
        face_normals.push(n);
        tri_pos_deltas.push([d0, d1, d2]);
    }

    let is_flat = matches!(base_shade, Some(crate::shade::ShadeMode::Flat)) || !base_pm.is_smooth;
    let mut tri_norm_deltas = Vec::with_capacity(n_tris);

    if is_flat {
        for (ti, base_t) in base_pm.triangles.iter().enumerate() {
            let tn = face_normals[ti];
            let bn = base_t.normal;
            let dn = tn.sub(bn);
            tri_norm_deltas.push([dn, dn, dn]);
        }
    } else {
        let crease = match base_shade {
            Some(crate::shade::ShadeMode::Weighted { crease, .. }) => crease,
            _ => base_pm.crease_deg,
        };
        let cos_thresh = crease.clamp(0.0, 180.0).to_radians().cos();
        // Compact adjacency by vertex index, populated only for vertices with >= 1 moved incident tri.
        let mut incident: Vec<Vec<(usize, f64)>> = vec![Vec::new(); nv];
        for (ti, &[v0, v1, v2]) in base_tri_verts.iter().enumerate() {
            let vs = [v0, v1, v2];
            if !vert_needs_norm[v0] && !vert_needs_norm[v1] && !vert_needs_norm[v2] {
                continue;
            }
            let ps = [target_verts[v0], target_verts[v1], target_verts[v2]];
            for ci in 0..3 {
                if !vert_needs_norm[vs[ci]] {
                    continue;
                }
                let e1 = ps[(ci + 1) % 3].sub(ps[ci]).normalize();
                let e2 = ps[(ci + 2) % 3].sub(ps[ci]).normalize();
                let ang = e1.dot(e2).clamp(-1.0, 1.0).acos().max(1e-4);
                incident[vs[ci]].push((ti, ang));
            }
        }
        for (ti, &[v0, v1, v2]) in base_tri_verts.iter().enumerate() {
            let base_t = &base_pm.triangles[ti];
            let fn_i = face_normals[ti];
            let vs = [v0, v1, v2];
            let mut dn = [Vec3::ZERO; 3];
            for ci in 0..3 {
                if !vert_needs_norm[vs[ci]] {
                    continue;
                }
                let mut acc = Vec3::ZERO;
                for &(oti, w) in &incident[vs[ci]] {
                    if oti == ti || fn_i.dot(face_normals[oti]) > cos_thresh {
                        acc = acc.add(face_normals[oti].scale(w));
                    }
                }
                let l = acc.length();
                let tn = if l > 1e-12 { acc.scale(1.0 / l) } else { fn_i };
                dn[ci] = tn.sub(base_t.v_normals[ci]);
            }
            tri_norm_deltas.push(dn);
        }
    }

    Ok(ResolvedMorphTarget {
        name: name.to_string(),
        tri_pos_deltas: Arc::new(tri_pos_deltas),
        tri_norm_deltas: Arc::new(tri_norm_deltas),
        max_displacement_m: max_disp,
    })
}

/// Fast `ResolvedMorphTarget` builder for `MorphSource::TriVerts` (world-space per-triangle
/// target vertex positions 1-to-1 with `base_pm.triangles`).
pub fn resolve_tri_verts_morph(
    name: &str,
    base_pm: &PartMesh,
    target_tris: &[[Vec3; 3]],
    base_shade: Option<crate::shade::ShadeMode>,
) -> Result<ResolvedMorphTarget, String> {
    let n_tris = base_pm.triangles.len();
    if target_tris.len() != n_tris {
        return Err(format!(
            "morph {name:?} on part {:?}: target triangle count {} != base triangle count {n_tris}",
            base_pm.name,
            target_tris.len()
        ));
    }

    let mut face_normals = Vec::with_capacity(n_tris);
    let mut tri_pos_deltas = Vec::with_capacity(n_tris);
    let mut tri_moved = vec![false; n_tris];
    let mut max_disp = 0.0_f64;

    for (ti, &[p0, p1, p2]) in target_tris.iter().enumerate() {
        let base_t = &base_pm.triangles[ti];
        let d0 = p0.sub(base_t.v[0]);
        let d1 = p1.sub(base_t.v[1]);
        let d2 = p2.sub(base_t.v[2]);
        let moved = d0.length_sq() > 0.0 || d1.length_sq() > 0.0 || d2.length_sq() > 0.0;
        let n = if moved {
            tri_moved[ti] = true;
            max_disp = max_disp.max(d0.length()).max(d1.length()).max(d2.length());
            let cross = p1.sub(p0).cross(p2.sub(p0));
            let len = cross.length();
            if len > 1e-15 {
                cross.scale(1.0 / len)
            } else {
                base_t.normal
            }
        } else {
            base_t.normal
        };
        face_normals.push(n);
        tri_pos_deltas.push([d0, d1, d2]);
    }

    let is_flat = matches!(base_shade, Some(crate::shade::ShadeMode::Flat)) || !base_pm.is_smooth;
    let mut tri_norm_deltas = Vec::with_capacity(n_tris);

    if is_flat || max_disp == 0.0 {
        for (ti, base_t) in base_pm.triangles.iter().enumerate() {
            if !tri_moved[ti] {
                tri_norm_deltas.push([Vec3::ZERO; 3]);
            } else {
                let dn = face_normals[ti].sub(base_t.normal);
                tri_norm_deltas.push([dn, dn, dn]);
            }
        }
    } else {
        // Weld base vertices by quantized position (1e-5 m) to compute smooth normals on moved verts.
        let mut vert_map: std::collections::HashMap<(i64, i64, i64), usize> =
            std::collections::HashMap::with_capacity(n_tris);
        let mut tri_vidx: Vec<[usize; 3]> = Vec::with_capacity(n_tris);
        let mut nv = 0usize;
        for base_t in &base_pm.triangles {
            let mut idx = [0usize; 3];
            for ci in 0..3 {
                let p = base_t.v[ci];
                let q = (
                    (p.x * 1e5).round() as i64,
                    (p.y * 1e5).round() as i64,
                    (p.z * 1e5).round() as i64,
                );
                idx[ci] = *vert_map.entry(q).or_insert_with(|| {
                    let id = nv;
                    nv += 1;
                    id
                });
            }
            tri_vidx.push(idx);
        }
        let mut vert_needs_norm = vec![false; nv];
        for (ti, &[v0, v1, v2]) in tri_vidx.iter().enumerate() {
            if tri_moved[ti] {
                vert_needs_norm[v0] = true;
                vert_needs_norm[v1] = true;
                vert_needs_norm[v2] = true;
            }
        }
        let crease = match base_shade {
            Some(crate::shade::ShadeMode::Weighted { crease, .. }) => crease,
            _ => base_pm.crease_deg,
        };
        let cos_thresh = crease.clamp(0.0, 180.0).to_radians().cos();
        let mut incident: Vec<Vec<(usize, f64)>> = vec![Vec::new(); nv];
        for (ti, &[v0, v1, v2]) in tri_vidx.iter().enumerate() {
            if !vert_needs_norm[v0] && !vert_needs_norm[v1] && !vert_needs_norm[v2] {
                continue;
            }
            let vs = [v0, v1, v2];
            let ps = target_tris[ti];
            for ci in 0..3 {
                if !vert_needs_norm[vs[ci]] {
                    continue;
                }
                let e1 = ps[(ci + 1) % 3].sub(ps[ci]).normalize();
                let e2 = ps[(ci + 2) % 3].sub(ps[ci]).normalize();
                let ang = e1.dot(e2).clamp(-1.0, 1.0).acos().max(1e-4);
                incident[vs[ci]].push((ti, ang));
            }
        }
        for (ti, &[v0, v1, v2]) in tri_vidx.iter().enumerate() {
            let base_t = &base_pm.triangles[ti];
            let fn_i = face_normals[ti];
            let vs = [v0, v1, v2];
            let mut dn = [Vec3::ZERO; 3];
            for ci in 0..3 {
                if !vert_needs_norm[vs[ci]] {
                    continue;
                }
                let mut acc = Vec3::ZERO;
                for &(oti, w) in &incident[vs[ci]] {
                    if oti == ti || fn_i.dot(face_normals[oti]) > cos_thresh {
                        acc = acc.add(face_normals[oti].scale(w));
                    }
                }
                let l = acc.length();
                let tn = if l > 1e-12 { acc.scale(1.0 / l) } else { fn_i };
                dn[ci] = tn.sub(base_t.v_normals[ci]);
            }
            tri_norm_deltas.push(dn);
        }
    }

    Ok(ResolvedMorphTarget {
        name: name.to_string(),
        tri_pos_deltas: Arc::new(tri_pos_deltas),
        tri_norm_deltas: Arc::new(tri_norm_deltas),
        max_displacement_m: max_disp,
    })
}

/// Return a cloned `SceneMesh` with morph weights applied (keys: `"target"` or `"part.target"` -> weight).
pub fn evaluate_scene_morphs(scene: &SceneMesh, weights: &BTreeMap<String, f64>) -> SceneMesh {
    let mut out = scene.clone();
    if weights.is_empty() {
        return out;
    }
    let mut bounds_min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut bounds_max = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);

    for pm in &mut out.meshes {
        if !pm.morph_targets.is_empty() {
            let mut active: Vec<(usize, f64)> = Vec::new();
            for (mi, mt) in pm.morph_targets.iter().enumerate() {
                let scoped = format!("{}.{}", pm.name, mt.name);
                let w = weights
                    .get(&scoped)
                    .or_else(|| weights.get(&mt.name))
                    .copied()
                    .unwrap_or(0.0);
                if w.abs() > 1e-9 {
                    active.push((mi, w));
                }
            }
            if !active.is_empty() {
                let n_tris = pm.triangles.len();
                for ti in 0..n_tris {
                    let mut v = pm.triangles[ti].v;
                    for &(mi, w) in &active {
                        let dp = pm.morph_targets[mi].tri_pos_deltas[ti];
                        for k in 0..3 {
                            v[k] = v[k].add(dp[k].scale(w));
                        }
                    }
                    pm.triangles[ti].v = v;
                    let cross = v[1].sub(v[0]).cross(v[2].sub(v[0]));
                    if cross.length() > 1e-12 {
                        let n = cross.normalize();
                        pm.triangles[ti].normal = n;
                        pm.triangles[ti].v_normals = [n, n, n];
                    }
                }
                if pm.is_smooth {
                    compute_smooth_normals(&mut pm.triangles, pm.crease_deg);
                }
                let mut p_min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
                let mut p_max = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
                for tri in &pm.triangles {
                    for &pt in &tri.v {
                        p_min.x = p_min.x.min(pt.x);
                        p_min.y = p_min.y.min(pt.y);
                        p_min.z = p_min.z.min(pt.z);
                        p_max.x = p_max.x.max(pt.x);
                        p_max.y = p_max.y.max(pt.y);
                        p_max.z = p_max.z.max(pt.z);
                    }
                }
                pm.bounds = crate::math::Aabb {
                    min: p_min,
                    max: p_max,
                };
            }
        }
        if !pm.triangles.is_empty() {
            bounds_min.x = bounds_min.x.min(pm.bounds.min.x);
            bounds_min.y = bounds_min.y.min(pm.bounds.min.y);
            bounds_min.z = bounds_min.z.min(pm.bounds.min.z);
            bounds_max.x = bounds_max.x.max(pm.bounds.max.x);
            bounds_max.y = bounds_max.y.max(pm.bounds.max.y);
            bounds_max.z = bounds_max.z.max(pm.bounds.max.z);
        }
    }
    if bounds_min.x.is_finite() {
        out.bounds = crate::math::Aabb {
            min: bounds_min,
            max: bounds_max,
        };
    }
    out
}

/// Render the diagnostic `morphs` tile showing rest pose + each morph target at weight 1.0.
pub fn render_morphs_tile(scene: &SceneMesh, size: u32, left_view: bool) -> RenderedImage {
    let names = scene_morph_target_names(scene);
    let mut poses: Vec<(String, SceneMesh)> = Vec::with_capacity(1 + names.len());
    poses.push(("rest (0.0)".to_string(), scene.clone()));
    for name in &names {
        let mut w = BTreeMap::new();
        w.insert(name.clone(), 1.0);
        poses.push((format!("{name} (1.0)"), evaluate_scene_morphs(scene, &w)));
    }
    // Use one shared bounding frame across rest + all morph poses so deformation reads clearly
    let mut union_aabb = scene.bounds;
    for (_, s) in &poses[1..] {
        union_aabb = crate::math::Aabb {
            min: Vec3::new(
                union_aabb.min.x.min(s.bounds.min.x),
                union_aabb.min.y.min(s.bounds.min.y),
                union_aabb.min.z.min(s.bounds.min.z),
            ),
            max: Vec3::new(
                union_aabb.max.x.max(s.bounds.max.x),
                union_aabb.max.y.max(s.bounds.max.y),
                union_aabb.max.z.max(s.bounds.max.z),
            ),
        };
    }
    let mut frame_scene = scene.clone();
    frame_scene.bounds = union_aabb;
    let shared_frame = SceneFrame::from_scene(&frame_scene, 30.0, 1.12);

    let count = poses.len().min(4);
    let (cols, rows) = if count <= 2 { (2_u32, 1_u32) } else { (2_u32, 2_u32) };
    let cell_w = size / cols;
    let cell_h = size / rows;
    let cell_sq = cell_w.min(cell_h);

    let bg = [226_u8, 229, 234];
    let mut out = RenderedImage {
        width: size,
        height: size,
        rgb: vec![0_u8; (size as usize) * (size as usize) * 3],
    };
    for px in out.rgb.chunks_exact_mut(3) {
        px.copy_from_slice(&bg);
    }

    let label_scale = if size >= 1024 { 2 } else { 1 };
    let header_h = if rows == 1 { 26 * label_scale } else { 0 };

    for (idx, (lbl, pose_scene)) in poses.iter().take(count).enumerate() {
        let c = (idx as u32) % cols;
        let r = (idx as u32) / cols;
        let sub = if left_view {
            render_ortho_left_tile(pose_scene, shared_frame, cell_sq, None)
        } else {
            render_front_left_tile(pose_scene, shared_frame, cell_sq, None)
        };
        let ox = (c * cell_w) as usize + ((cell_w - cell_sq) / 2) as usize;
        let oy = (r * cell_h) as usize + ((cell_h - cell_sq) / 2).max(header_h as u32 / 2) as usize;
        blit_tile(&mut out.rgb, size as usize, &sub, ox, oy);
        draw_rect_border(
            &mut out.rgb,
            size as usize,
            size as usize,
            ox,
            oy,
            cell_sq as usize,
            cell_sq as usize,
            [180, 185, 194],
        );
        draw_tile_label_scaled(
            &mut out.rgb,
            size as usize,
            size as usize,
            ox,
            oy,
            lbl,
            1,
        );
    }

    if rows == 1 {
        draw_rect_fill(
            &mut out.rgb,
            size as usize,
            size as usize,
            0,
            0,
            size as usize,
            header_h,
            [236, 239, 244],
        );
    }
    let title = if left_view {
        format!("morphs: left ({})", names.len())
    } else {
        format!("morphs ({})", names.len())
    };
    draw_tile_label_scaled(
        &mut out.rgb,
        size as usize,
        size as usize,
        0,
        0,
        &title,
        label_scale,
    );

    out
}
