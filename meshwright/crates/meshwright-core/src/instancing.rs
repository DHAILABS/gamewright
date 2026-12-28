//! Slice 19: Mesh instancing — deduplicates identical parts (same script part repeated,
//! `repeat`/`around`/`along`, library copies) into one shared glTF mesh referenced by multiple
//! positioned/rotated nodes, with exact rigid-transform verification and `meshes_saved` reporting.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::anim::Quat;
use crate::math::{Mat3, RigidTransform, Vec3};
use crate::scene::{PartMesh, SceneMesh};
use crate::style::StyleKind;

static NEXT_SOURCE_ID: AtomicU64 = AtomicU64::new(1);

/// Allocate a fresh deterministic-per-part provenance ID when creating a new primitive.
pub fn next_part_source_id() -> u64 {
    let id = NEXT_SOURCE_ID.fetch_add(1, Ordering::Relaxed);
    crate::locate::note_part_made(id);
    id
}

/// One group of scene parts that share a single glTF mesh.
#[derive(Debug, Clone)]
pub struct InstanceGroup {
    /// Representative `PartMesh` index in `scene.meshes` whose canonical local geometry is exported.
    pub rep_mesh_idx: usize,
    /// All `PartMesh` indices sharing this glTF mesh (starts with `rep_mesh_idx`).
    pub members: Vec<usize>,
    /// True when `members.len() >= 2` (mesh is stored in canonical local space and each node carries
    /// its own rigid transform). Single-member groups keep world-baked geometry unchanged byte-for-byte.
    pub is_instanced: bool,
}

/// Per-instance rigid transform (applied on the glTF node relative to parent origin).
#[derive(Debug, Clone, Copy)]
pub struct InstanceNodeTransform {
    pub translation: Vec3,
    pub rotation: Quat,
}

/// Complete mesh-instancing plan computed for a `SceneMesh` during glTF export.
#[derive(Debug, Clone)]
pub struct InstancingPlan {
    pub groups: Vec<InstanceGroup>,
    /// Maps each `PartMesh` index in `scene.meshes` to its index in `groups`.
    pub mesh_to_group: Vec<usize>,
    pub total_mesh_nodes: usize,
    pub unique_meshes: usize,
    pub meshes_saved: usize,
}

/// Summary serialized into `report.json` under `"instancing"`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstancingReport {
    pub unique_meshes: usize,
    pub total_nodes: usize,
    pub meshes_saved: usize,
}

impl InstancingPlan {
    pub fn to_report(&self) -> InstancingReport {
        InstancingReport {
            unique_meshes: self.unique_meshes,
            total_nodes: self.total_mesh_nodes,
            meshes_saved: self.meshes_saved,
        }
    }

    /// Return the canonical local-space rigid inverse transform for `group_idx` if instanced.
    pub fn canonical_inv_transform(&self, scene: &SceneMesh, group_idx: usize) -> Option<RigidTransform> {
        let g = &self.groups[group_idx];
        if !g.is_instanced {
            return None;
        }
        Some(scene.meshes[g.rep_mesh_idx].part_transform.inverse())
    }

    /// Return the glTF node `(translation, rotation)` for `mesh_idx` relative to `parent_origin`
    /// when `mesh_idx` belongs to an instanced group.
    pub fn node_transform(
        &self,
        scene: &SceneMesh,
        mesh_idx: usize,
        parent_origin: Vec3,
    ) -> Option<InstanceNodeTransform> {
        let g_idx = self.mesh_to_group[mesh_idx];
        if !self.groups[g_idx].is_instanced {
            return None;
        }
        let t = scene.meshes[mesh_idx].part_transform;
        Some(InstanceNodeTransform {
            translation: t.translation.sub(parent_origin),
            rotation: Quat::from_mat3(t.rot),
        })
    }
}

/// Build an `InstancingPlan` identifying identical rigid-transformed parts in `scene` that can
/// share a single glTF mesh cleanly without altering a single world vertex position.
///
/// Guarantees backward compatibility:
/// - Single-occurrence parts keep `is_instanced = false` (byte-for-byte identical to prior glTF).
/// - Parts with `scene.masks`, `scene.unique_uv`, skinning, per-part joints, `bake_source`,
///   `decals`, `cover`, `deposits`, or reflected transforms are never merged.
/// - Only parts sharing provenance (same script part `source_id`, `repeat`/`around`/`along`,
///   or identical library-part provenance tag) AND exact verified rigid vertex equivalence merge.
pub fn build_instancing_plan(scene: &SceneMesh, is_flat_textured_world_uv: bool) -> InstancingPlan {
    let n = scene.meshes.len();
    if !scene.instancing
        || scene.unique_uv
        || !scene.masks.is_empty()
        || scene.style == StyleKind::Toon
    {
        return uninstanced_plan(scene);
    }

    // Collect parts that have a direct per-part joint so we don't move their pivot away from joint.pivot
    let mut part_has_own_joint = vec![false; n];
    mark_part_joints(&scene.root_children, &mut part_has_own_joint);

    let mut groups: Vec<InstanceGroup> = Vec::new();
    let mut mesh_to_group: Vec<usize> = vec![0; n];
    // Key: (provenance_key, copy_signature, tri_count, is_mirrored_copy, is_smooth)
    type BucketKey = (u64, u64, usize, bool, bool);
    let mut buckets: HashMap<BucketKey, Vec<usize>> = HashMap::new();

    let is_baked_style = matches!(scene.style, StyleKind::Realistic | StyleKind::Painted);
    for (mi, pm) in scene.meshes.iter().enumerate() {
        let eligible = is_part_instance_eligible(
            pm,
            part_has_own_joint[mi],
            is_flat_textured_world_uv,
            is_baked_style,
        );
        if eligible {
            let prov = effective_provenance_key(pm);
            if prov != 0 {
                let key: BucketKey = (
                    prov,
                    pm.copy_signature,
                    pm.triangles.len(),
                    pm.is_mirrored_copy,
                    pm.is_smooth,
                );
                let bucket = buckets.entry(key).or_default();
                let mut matched_group: Option<usize> = None;
                for &g_idx in bucket.iter() {
                    let rep = &scene.meshes[groups[g_idx].rep_mesh_idx];
                    if verify_rigid_instance_match(rep, pm) {
                        matched_group = Some(g_idx);
                        break;
                    }
                }
                if let Some(g_idx) = matched_group {
                    groups[g_idx].members.push(mi);
                    groups[g_idx].is_instanced = true;
                    mesh_to_group[mi] = g_idx;
                    continue;
                } else {
                    let g_idx = groups.len();
                    groups.push(InstanceGroup {
                        rep_mesh_idx: mi,
                        members: vec![mi],
                        is_instanced: false,
                    });
                    mesh_to_group[mi] = g_idx;
                    bucket.push(g_idx);
                    continue;
                }
            }
        }

        let g_idx = groups.len();
        groups.push(InstanceGroup {
            rep_mesh_idx: mi,
            members: vec![mi],
            is_instanced: false,
        });
        mesh_to_group[mi] = g_idx;
    }

    let mut total_mesh_nodes = 0_usize;
    let mut unique_meshes = 0_usize;
    for g in &groups {
        let rep = &scene.meshes[g.rep_mesh_idx];
        if rep.triangles.is_empty() || rep.skin_data.is_some() {
            continue;
        }
        unique_meshes += 1;
        total_mesh_nodes += g.members.len();
    }
    let meshes_saved = total_mesh_nodes.saturating_sub(unique_meshes);

    InstancingPlan {
        groups,
        mesh_to_group,
        total_mesh_nodes,
        unique_meshes,
        meshes_saved,
    }
}

fn uninstanced_plan(scene: &SceneMesh) -> InstancingPlan {
    let n = scene.meshes.len();
    let groups: Vec<InstanceGroup> = (0..n)
        .map(|i| InstanceGroup {
            rep_mesh_idx: i,
            members: vec![i],
            is_instanced: false,
        })
        .collect();
    let mesh_to_group: Vec<usize> = (0..n).collect();
    let total_mesh_nodes = scene
        .meshes
        .iter()
        .filter(|m| !m.triangles.is_empty() && m.skin_data.is_none())
        .count();
    InstancingPlan {
        groups,
        mesh_to_group,
        total_mesh_nodes,
        unique_meshes: total_mesh_nodes,
        meshes_saved: 0,
    }
}

fn mark_part_joints(nodes: &[crate::scene::MeshNode], out: &mut [bool]) {
    for node in nodes {
        match node {
            crate::scene::MeshNode::Part {
                mesh_index, joint, ..
            } => {
                if joint.is_some() && *mesh_index < out.len() {
                    out[*mesh_index] = true;
                }
            }
            crate::scene::MeshNode::Group { children, .. } => mark_part_joints(children, out),
            crate::scene::MeshNode::Socket { .. } => {}
        }
    }
}

fn effective_provenance_key(pm: &PartMesh) -> u64 {
    if pm.library_tag != 0 {
        pm.library_tag ^ 0xA5A5_5A5A_1234_5678
    } else if pm.source_id != 0 {
        pm.source_id
    } else {
        0
    }
}

fn is_part_instance_eligible(
    pm: &PartMesh,
    has_own_joint: bool,
    is_flat_textured_world_uv: bool,
    is_baked_style: bool,
) -> bool {
    if pm.triangles.is_empty()
        || pm.skin_data.is_some()
        || has_own_joint
        || pm.copy_signature == 0
        || pm.bake_source.is_some()
        || !pm.decals.is_empty()
        || pm.cover_shell_meta.is_some()
        || !pm.tri_cover_blend.is_empty()
        || pm.part_transform.is_reflected()
        || pm.materials.iter().any(|m| !m.deposits.is_empty())
    {
        return false;
    }
    // In baked styles (`realistic`, `painted`), per-texel soft covers (lichen/moss/snow/dust),
    // ground stains, and natural stone 3D world-space weathering depend on world position, so
    // copies at different positions have distinct baked textures and must never share one mesh.
    if is_baked_style
        && (!pm.soft_covers.is_empty()
            || !pm.stains.is_empty()
            || pm.materials.iter().any(|m| m.base.is_natural_stone()))
    {
        return false;
    }
    // Preserve world-space Slice 7 procedural texture alignment on flat-textured parts
    if is_flat_textured_world_uv && !pm.textures.is_empty() {
        return false;
    }
    // Parts with per-vertex world-dependent colors (gradient/chip/cover) must match exactly;
    // verified below in `verify_rigid_instance_match`.
    true
}

/// Mathematically verify that `cand`'s triangles, colors, materials, and morph targets match
/// `rep` under the rigid transform `T_cand * T_rep^-1` to within `1e-4 m`.
fn verify_rigid_instance_match(rep: &PartMesh, cand: &PartMesh) -> bool {
    if rep.triangles.len() != cand.triangles.len()
        || rep.colors != cand.colors
        || rep.materials != cand.materials
        || rep.tri_material != cand.tri_material
        || rep.textures != cand.textures
        || rep.glow != cand.glow
        || rep.outline != cand.outline
        || rep.morph_targets.len() != cand.morph_targets.len()
    {
        return false;
    }
    for (ma, mb) in rep.morph_targets.iter().zip(cand.morph_targets.iter()) {
        if ma.name != mb.name {
            return false;
        }
    }

    let inv_rep = rep.part_transform.inverse();
    let rel = RigidTransform {
        rot: cand.part_transform.rot.mul_mat(inv_rep.rot),
        translation: cand.part_transform.transform_point(inv_rep.translation),
    };

    const POS_TOL_SQ: f64 = 1e-8; // 0.1 mm squared
    for (ta, tb) in rep.triangles.iter().zip(cand.triangles.iter()) {
        if ta.color_idx != tb.color_idx
            || ta.texture_idx != tb.texture_idx
            || ta.vertex_colors != tb.vertex_colors
        {
            return false;
        }
        for k in 0..3 {
            let mapped = rel.transform_point(ta.v[k]);
            if mapped.sub(tb.v[k]).length_sq() > POS_TOL_SQ {
                return false;
            }
        }
    }

    // Verify morph deltas also match under `rel.rot`
    for (ma, mb) in rep.morph_targets.iter().zip(cand.morph_targets.iter()) {
        for (da, db) in ma.tri_pos_deltas.iter().zip(mb.tri_pos_deltas.iter()) {
            for k in 0..3 {
                let mapped_d = rel.rot.mul_vec(da[k]);
                if mapped_d.sub(db[k]).length_sq() > POS_TOL_SQ {
                    return false;
                }
            }
        }
    }

    true
}

/// Transform a triangle's positions & normals into canonical local space using `inv`.
pub fn transform_vec3_dir(rot: Mat3, v: Vec3) -> Vec3 {
    rot.mul_vec(v)
}
