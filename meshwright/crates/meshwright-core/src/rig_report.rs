//! Rigging and animation summary for `report.json` (`report["rig"]`).
//!
//! Reports for every part whether it is skinned (with the largest vertex weight per bone),
//! carried rigidly by one bone (`on_bone`), or static; and for every clip which bones move
//! and by how much (largest rotation angle in degrees, plus root translation when present).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::anim::Quat;
use crate::math::round4;
use crate::rig::SkinBinding;
use crate::scene::SceneMesh;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkeletonSummary {
    pub name: String,
    pub root: String,
    pub bones: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RigPartReport {
    pub part: String,
    /// `"skinned"`, `"on_bone"`, or `"static"`.
    pub binding: String,
    /// Bone name when `binding == "on_bone"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bone: Option<String>,
    /// Map of `bone_name -> max_weight` when `binding == "skinned"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bones: Option<BTreeMap<String, f64>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RigClipBoneMotion {
    pub bone: String,
    pub max_angle_deg: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_move_m: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RigClipReport {
    pub clip: String,
    pub moving_bones: Vec<RigClipBoneMotion>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RigReport {
    pub skeletons: Vec<SkeletonSummary>,
    pub parts: Vec<RigPartReport>,
    pub clips: Vec<RigClipReport>,
}

/// Build the `rig` section of `report.json` when the asset has at least one skeleton.
pub fn build_rig_report(scene: &SceneMesh) -> Option<RigReport> {
    if scene.skeletons.is_empty() {
        return None;
    }

    let skeletons: Vec<SkeletonSummary> = scene
        .skeletons
        .iter()
        .map(|sk| SkeletonSummary {
            name: sk.name.clone(),
            root: sk.root_bone().name.clone(),
            bones: sk.bones.iter().map(|b| b.name.clone()).collect(),
        })
        .collect();

    let mut parts = Vec::with_capacity(scene.meshes.len());
    for pm in &scene.meshes {
        match &pm.skin_data {
            None => {
                parts.push(RigPartReport {
                    part: pm.name.clone(),
                    binding: "static".to_string(),
                    bone: None,
                    bones: None,
                });
            }
            Some(sd) => {
                let skel = &scene.skeletons[sd.skeleton_index];
                match &sd.binding {
                    SkinBinding::OnBone(bname) => {
                        parts.push(RigPartReport {
                            part: pm.name.clone(),
                            binding: "on_bone".to_string(),
                            bone: Some(bname.clone()),
                            bones: None,
                        });
                    }
                    SkinBinding::Chain { .. } | SkinBinding::BlobField(_) | SkinBinding::Auto { .. } => {
                        let mut max_w = vec![0.0_f64; skel.bones.len()];
                        for (tj, tw) in sd.tri_joints.iter().zip(sd.tri_weights.iter()) {
                            for vi in 0..3 {
                                for slot in 0..4 {
                                    let w = tw[vi][slot] as f64;
                                    if w > 0.0 {
                                        let bidx = tj[vi][slot] as usize;
                                        if bidx < max_w.len() && w > max_w[bidx] {
                                            max_w[bidx] = w;
                                        }
                                    }
                                }
                            }
                        }
                        let mut bone_weights = BTreeMap::new();
                        for (bidx, &w) in max_w.iter().enumerate() {
                            if w > 1e-6 {
                                bone_weights.insert(skel.bones[bidx].name.clone(), round4(w));
                            }
                        }
                        parts.push(RigPartReport {
                            part: pm.name.clone(),
                            binding: if matches!(sd.binding, SkinBinding::Auto { .. }) {
                                "auto".to_string()
                            } else {
                                "skinned".to_string()
                            },
                            bone: None,
                            bones: Some(bone_weights),
                        });
                    }
                }
            }
        }
    }

    let mut clips = Vec::with_capacity(scene.clips.len());
    for clip in &scene.clips {
        let mut moving_bones = Vec::new();
        for skel in &scene.skeletons {
            for (bidx, bone) in skel.bones.iter().enumerate() {
                let mut max_angle = 0.0_f64;
                let mut max_move = 0.0_f64;
                for (_, pose) in &clip.keys {
                    let q = pose.rotation_for_bone(skel, bidx);
                    let ang = q.angle_deg_to(Quat::IDENTITY);
                    if ang > max_angle {
                        max_angle = ang;
                    }
                    // Slice 28: any bone may carry a move.
                    let mv = pose.move_for_bone(skel, bidx).length();
                    if mv > max_move {
                        max_move = mv;
                    }
                }
                if max_angle > 1e-4 || max_move > 1e-5 {
                    moving_bones.push(RigClipBoneMotion {
                        bone: bone.name.clone(),
                        max_angle_deg: round4(max_angle),
                        max_move_m: if max_move > 1e-5 {
                            Some(round4(max_move))
                        } else {
                            None
                        },
                    });
                }
            }
        }
        clips.push(RigClipReport {
            clip: clip.name.clone(),
            moving_bones,
        });
    }

    Some(RigReport {
        skeletons,
        parts,
        clips,
    })
}
