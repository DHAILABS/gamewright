//! Slice 33: clips that rest on the ground (`die`, `lie`, `sit`): at build time, every key of a
//! clip marked `ground_fit` is moved up or down by its root so the lowest point of the posed body
//! (every skinned mesh of the clip's skeleton) is `GROUND_FIT_CLEARANCE_M` above `y = 0`. In these
//! clips something always touches the ground (the feet, the seat or the back), so the body ends
//! *on* the ground, not in it and not above it, whatever its thickness.

use crate::anim::{compute_skeleton_world_poses_moved, Clip, Pose};
use crate::math::Vec3;
use crate::rig::Skeleton;
use crate::scene::PartMesh;

/// Clearance left under the lowest point after lifting (m).
pub const GROUND_FIT_CLEARANCE_M: f64 = 0.002;

fn key_min_y(skel: &Skeleton, si: usize, pose: &Pose, meshes: &[PartMesh]) -> Option<f64> {
    let rots: Vec<_> = (0..skel.bones.len()).map(|i| pose.rotation_for_bone(skel, i)).collect();
    let moves = pose.moves_for(skel);
    let (_, _, mats) = compute_skeleton_world_poses_moved(skel, &rots, &moves);
    let mut lo: Option<f64> = None;
    for pm in meshes {
        let Some(sd) = pm.skin_data.as_ref() else { continue };
        if sd.skeleton_index != si {
            continue;
        }
        for (ti, t) in pm.triangles.iter().enumerate() {
            for k in 0..3 {
                let j = sd.tri_joints[ti][k];
                let w = sd.tri_weights[ti][k];
                let mut acc = Vec3::ZERO;
                for q in 0..4 {
                    if w[q] > 0.0 {
                        if let Some(m) = mats.get(j[q] as usize) {
                            acc = acc.add(m.transform_point(t.v[k]).scale(w[q] as f64));
                        }
                    }
                }
                lo = Some(lo.map_or(acc.y, |l: f64| l.min(acc.y)));
            }
        }
    }
    lo
}

/// The asset's clips with every `ground_fit` clip's keys lifted onto the ground.
pub fn fit_clips(clips: &[Clip], meshes: &[PartMesh], skeletons: &[Skeleton]) -> Vec<Clip> {
    clips
        .iter()
        .map(|clip| {
            if !clip.ground_fit {
                return clip.clone();
            }
            let mut out = clip.clone();
            for (si, skel) in skeletons.iter().enumerate() {
                let touches = clip.keys.iter().any(|(_, p)| {
                    p.rotations.keys().chain(p.moves.keys()).any(|n| skel.resolve_pose_bone_index(n).is_some())
                });
                if !touches {
                    continue;
                }
                let root = skel.bones[skel.root_index].name.clone();
                for (_, pose) in out.keys.iter_mut() {
                    let Some(lo) = key_min_y(skel, si, pose, meshes) else { continue };
                    let lift = GROUND_FIT_CLEARANCE_M - lo;                    if lift.abs() > 1e-5 {
                        let m = pose.root_move(skel);
                        pose.moves.remove("root");
                        pose.moves.insert(root.clone(), Vec3::new(m.x, m.y + lift, m.z));
                    }
                }
            }
            out
        })
        .collect()
}
