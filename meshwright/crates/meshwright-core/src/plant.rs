//! Slice 9c: `pose.plant(...)`, planted feet for single poses.
//!
//! `mw.walk` solves its legs with two-bone IK inside; `plant` exposes the same solve for one pose:
//! the root moves (a crouch, a lunge, a landing) and each named foot stays at its rest place (or at
//! a stated move from it), flat as at rest. The leg is the foot bone's parent (the lower leg) and
//! grandparent (the upper leg); the knee bends in the leg's rest plane, towards the side it bends
//! at rest (forward for a straight leg).

use crate::anim::{compute_skeleton_world_poses_moved, Pose, Quat};
use crate::math::{Mat3, Vec3};
use crate::rig::Skeleton;

/// How far a foot may be out of reach (metres) before `plant` refuses.
pub const PLANT_REACH_TOLERANCE_M: f64 = 0.001;

fn transpose(m: Mat3) -> Mat3 {
    m.transpose()
}

/// Return `pose` with its root moved by `root` (when given) and the leg chains of `feet` solved so
/// each foot bone's head sits at its rest head plus the stated move, with the foot level.
pub fn plant_pose(
    skel: &Skeleton,
    pose: &Pose,
    feet: &[(String, Vec3)],
    root: Option<Vec3>,
) -> Result<Pose, String> {
    if feet.is_empty() {
        return Err("plant: feet must name at least one foot bone".to_string());
    }
    let mut out = pose.clone();
    let root_name = skel.root_bone().name.clone();
    if let Some(r) = root {
        if !(r.x.is_finite() && r.y.is_finite() && r.z.is_finite()) {
            return Err("plant: root must have finite coordinates".to_string());
        }
        out.moves.remove("root");
        out.moves.insert(root_name.clone(), r);
    }
    let n = skel.bones.len();
    let local: Vec<Quat> = (0..n).map(|i| out.rotation_for_bone(skel, i)).collect();
    // Slice 28: a move on any bone shifts its head in its parent's turned frame.
    let moves = out.moves_for(skel);
    let (wp, wr, _) = compute_skeleton_world_poses_moved(skel, &local, &moves);

    for (foot, offset) in feet {
        let f_idx = skel.bone_index(foot).ok_or_else(|| {
            format!(
                "plant: foot bone {foot:?} not found in skeleton {:?}; bones: {}",
                skel.name,
                skel.bones.iter().map(|b| b.name.as_str()).collect::<Vec<_>>().join(", ")
            )
        })?;
        let l_idx = skel.parent_indices[f_idx]
            .ok_or_else(|| format!("plant: foot bone {foot:?} has no parent (the lower leg)"))?;
        let u_idx = skel.parent_indices[l_idx].ok_or_else(|| {
            format!(
                "plant: foot bone {foot:?}'s lower leg {:?} has no parent (the upper leg)",
                skel.bones[l_idx].name
            )
        })?;
        let Some(p_idx) = skel.parent_indices[u_idx] else {
            return Err(format!(
                "plant: the upper leg {:?} is the root bone; plant needs a body bone above the legs",
                skel.bones[u_idx].name
            ));
        };
        let h_u = skel.bones[u_idx].head;
        let h_l = skel.bones[l_idx].head;
        let h_f = skel.bones[f_idx].head;
        // The leg as the pose holds it: a move on the lower leg or the foot lengthens or bends
        // the segment above it (moves are in the parent's turned frame).
        let v_u = h_l.sub(h_u).add(moves[l_idx]);
        let v_l = h_f.sub(h_l).add(moves[f_idx]);
        let l1 = v_u.length();
        let l2 = v_l.length();
        if l1 <= 1e-6 || l2 <= 1e-6 {
            return Err(format!("plant: leg of {foot:?} has a zero-length upper or lower bone"));
        }
        let w_rest = v_u.add(v_l);
        let c_rest = v_u.cross(v_l);
        let rest_plane_n = if c_rest.length() > 1e-6 * l1 * l2 {
            c_rest.normalize()
        } else {
            let nn = Vec3::new(0.0, 0.0, 1.0).cross(w_rest);
            if nn.length() > 1e-6 {
                nn.normalize()
            } else {
                Vec3::new(1.0, 0.0, 0.0)
            }
        };
        let knee_hint = {
            let h = w_rest.cross(rest_plane_n);
            if h.length() > 1e-9 {
                h.normalize()
            } else {
                Vec3::new(0.0, 0.0, 1.0)
            }
        };
        let u_rest = {
            let e1 = v_u.scale(1.0 / l1);
            Mat3::from_columns(e1, rest_plane_n.cross(e1).normalize(), rest_plane_n)
        };
        let l_rest = {
            let e1 = v_l.scale(1.0 / l2);
            Mat3::from_columns(e1, rest_plane_n.cross(e1).normalize(), rest_plane_n)
        };

        let parent_rot = wr[p_idx];
        // The upper leg's head does not depend on its own turn, so forward kinematics gives it
        // (with every move above it, its own included).
        let hip = wp[u_idx];
        let target = h_f.add(*offset);
        let d_vec = target.sub(hip);
        let dist = d_vec.length();
        let max_reach = l1 + l2;
        let min_reach = (l1 - l2).abs();
        if dist > max_reach + PLANT_REACH_TOLERANCE_M {
            return Err(format!(
                "plant: {foot:?} cannot reach its place: the hip is {:.4} m from it and the leg is {:.4} m long; lower the root by about {:.4} m or move the foot closer",
                dist,
                max_reach,
                dist - max_reach
            ));
        }
        if dist < min_reach - PLANT_REACH_TOLERANCE_M {
            return Err(format!(
                "plant: {foot:?} is too close to the hip ({dist:.4} m; the folded leg needs {min_reach:.4} m); raise the root"
            ));
        }
        let d = dist.clamp(min_reach + 1e-9, max_reach - 1e-9);
        let d_hat = if dist > 1e-9 { d_vec.scale(1.0 / dist) } else { Vec3::new(0.0, -1.0, 0.0) };
        let cos_a = ((l1 * l1 + d * d - l2 * l2) / (2.0 * l1 * d)).clamp(-1.0, 1.0);
        let sin_a = (1.0 - cos_a * cos_a).max(0.0).sqrt();
        // The knee bends towards its rest side, carried by the body bone above the leg.
        let hint_w = parent_rot.rotate_vec(knee_hint);
        let plane_w = parent_rot.rotate_vec(rest_plane_n);
        let k_perp = hint_w.sub(d_hat.scale(hint_w.dot(d_hat)));
        let k_hat = if k_perp.length() > 1e-9 {
            k_perp.normalize()
        } else {
            d_hat.cross(plane_w).normalize()
        };
        let knee = hip.add(d_hat.scale(l1 * cos_a)).add(k_hat.scale(l1 * sin_a));
        let ankle = hip.add(d_hat.scale(d));
        let n_solved = {
            let nn = k_hat.cross(d_hat);
            if nn.length() > 1e-9 {
                nn.normalize()
            } else {
                plane_w
            }
        };
        let u1 = knee.sub(hip).normalize();
        let q_u_world = Quat::from_mat3(
            Mat3::from_columns(u1, n_solved.cross(u1).normalize(), n_solved).mul_mat(transpose(u_rest)),
        );
        let l1v = ankle.sub(knee).normalize();
        let q_l_world = Quat::from_mat3(
            Mat3::from_columns(l1v, n_solved.cross(l1v).normalize(), n_solved).mul_mat(transpose(l_rest)),
        );
        let q_u_local = parent_rot.conjugate().mul(q_u_world).normalize();
        let q_l_local = q_u_world.conjugate().mul(q_l_world).normalize();
        let q_f_local = q_l_world.conjugate().normalize();
        out.rotations.insert(skel.bones[u_idx].name.clone(), q_u_local);
        out.rotations.insert(skel.bones[l_idx].name.clone(), q_l_local);
        out.rotations.insert(skel.bones[f_idx].name.clone(), q_f_local);
    }
    Ok(out)
}

/// The pose a clip shows a fraction `u` of the way from `p0` to `p1` (as `evaluate_clip_pose`
/// interpolates keys: rotations slerped per bone, the root move lerped), as a `Pose` keyed by the
/// skeleton's bone names.
pub fn pose_between(skel: &Skeleton, p0: &Pose, p1: &Pose, u: f64) -> Pose {
    let mut out = Pose::empty();
    for i in 0..skel.bones.len() {
        let q0 = p0.rotation_for_bone(skel, i);
        let q1 = p1.rotation_for_bone(skel, i);
        let q = q0.slerp(q1, u);
        if q != Quat::IDENTITY {
            out.rotations.insert(skel.bones[i].name.clone(), q);
        }
    }
    // Moves on every bone (slice 28), lerped as clips lerp them.
    for i in 0..skel.bones.len() {
        let m0 = p0.move_for_bone(skel, i);
        let m1 = p1.move_for_bone(skel, i);
        let m = m0.add(m1.sub(m0).scale(u));
        if m != Vec3::ZERO {
            out.moves.insert(skel.bones[i].name.clone(), m);
        }
    }
    // Bones of other skeletons keyed in the same poses (`mw.asset(..., rigs=[...])`), by name.
    let own = |n: &str| n == "root" || skel.bone_index(n).is_some();
    let names: std::collections::BTreeSet<&String> = p0.rotations.keys().chain(p1.rotations.keys()).filter(|n| !own(n)).collect();
    for n in names {
        let q0 = p0.rotations.get(n).copied().unwrap_or(Quat::IDENTITY);
        let q1 = p1.rotations.get(n).copied().unwrap_or(Quat::IDENTITY);
        out.rotations.insert(n.clone(), q0.slerp(q1, u));
    }
    let names: std::collections::BTreeSet<&String> = p0.moves.keys().chain(p1.moves.keys()).filter(|n| !own(n)).collect();
    for n in names {
        let m0 = p0.moves.get(n).copied().unwrap_or(Vec3::ZERO);
        let m1 = p1.moves.get(n).copied().unwrap_or(Vec3::ZERO);
        out.moves.insert(n.clone(), m0.add(m1.sub(m0).scale(u)));
    }
    out
}

/// How far each named bone's head is from its rest place in `pose`.
pub fn bone_offsets(skel: &Skeleton, pose: &Pose, names: &[String]) -> Result<Vec<Vec3>, String> {
    let heads = pose_bone_heads(skel, pose);
    names
        .iter()
        .map(|n| {
            let i = skel
                .bone_index(n)
                .ok_or_else(|| format!("plant: bone {n:?} not found in skeleton {:?}", skel.name))?;
            Ok(heads[i].sub(skel.bones[i].head))
        })
        .collect()
}

/// World head position of every bone for `pose` (the clip evaluation of a single key).
pub fn pose_bone_heads(skel: &Skeleton, pose: &Pose) -> Vec<Vec3> {
    let local: Vec<Quat> = (0..skel.bones.len()).map(|i| pose.rotation_for_bone(skel, i)).collect();
    compute_skeleton_world_poses_moved(skel, &local, &pose.moves_for(skel)).0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Direction;
    use crate::rig::Bone;

    fn biped() -> Skeleton {
        let b = |n: &str, h: (f64, f64, f64), t: (f64, f64, f64), p: Option<&str>| {
            Bone::new(n.into(), Vec3::new(h.0, h.1, h.2), Vec3::new(t.0, t.1, t.2), p.map(|s| s.to_string())).unwrap()
        };
        let mut bones = vec![
            b("pelvis", (0.0, 0.94, 0.0), (0.0, 1.04, 0.0), None),
            b("spine", (0.0, 1.04, 0.0), (0.0, 1.3, 0.0), Some("pelvis")),
        ];
        for (s, x) in [("l", 1.0), ("r", -1.0)] {
            bones.push(b(&format!("thigh_{s}"), (x * 0.095, 0.92, 0.0), (x * 0.085, 0.5, 0.035), Some("pelvis")));
            bones.push(b(&format!("shin_{s}"), (x * 0.085, 0.5, 0.035), (x * 0.08, 0.075, 0.0), Some(&format!("thigh_{s}"))));
            bones.push(b(&format!("foot_{s}"), (x * 0.08, 0.075, 0.0), (x * 0.085, 0.03, 0.16), Some(&format!("shin_{s}"))));
        }
        Skeleton::new("rig".into(), bones, None).unwrap()
    }

    fn feet() -> Vec<(String, Vec3)> {
        vec![("foot_l".into(), Vec3::ZERO), ("foot_r".into(), Vec3::ZERO)]
    }

    fn assert_feet_planted(skel: &Skeleton, pose: &Pose) {
        let heads = pose_bone_heads(skel, pose);
        let local: Vec<Quat> = (0..skel.bones.len()).map(|i| pose.rotation_for_bone(skel, i)).collect();
        let (_, wr, _) = compute_skeleton_world_poses_moved(skel, &local, &pose.moves_for(skel));
        for f in ["foot_l", "foot_r"] {
            let i = skel.bone_index(f).unwrap();
            let bone = &skel.bones[i];
            let d = heads[i].sub(bone.head).length();
            assert!(d < 0.001, "{f} head moved {d} m");
            // The toe end stays too: the foot is level as at rest.
            let tail = heads[i].add(wr[i].rotate_vec(bone.tail.sub(bone.head)));
            let dt = tail.sub(bone.tail).length();
            assert!(dt < 0.001, "{f} tail moved {dt} m");
        }
    }

    #[test]
    fn plant_keeps_feet_over_a_crouch_and_a_lunge() {
        let skel = biped();
        // Crouch: the root drops 0.2 m and leans the spine.
        let crouch = Pose::from_turns_and_moves(vec![("spine".into(), vec![(Direction::Right, -20.0)])], vec![]).unwrap();
        let planted = plant_pose(&skel, &crouch, &feet(), Some(Vec3::new(0.0, -0.2, 0.0))).unwrap();
        assert_feet_planted(&skel, &planted);
        // The knees bend forward (the knee joint ends ahead of the hip).
        let heads = pose_bone_heads(&skel, &planted);
        let knee = heads[skel.bone_index("shin_l").unwrap()];
        assert!(knee.z > 0.05, "knee z {}", knee.z);
        // Lunge: the body goes forward and down, the pelvis rolls, the feet stay.
        let lunge = Pose::from_turns_and_moves(vec![("pelvis".into(), vec![(Direction::Up, 15.0)])], vec![]).unwrap();
        let planted = plant_pose(&skel, &lunge, &feet(), Some(Vec3::new(0.0, -0.12, 0.18))).unwrap();
        assert_feet_planted(&skel, &planted);
        // A foot moved forward by a stated amount lands there.
        let step = vec![("foot_l".into(), Vec3::new(0.0, 0.0, 0.3)), ("foot_r".into(), Vec3::ZERO)];
        let planted = plant_pose(&skel, &Pose::empty(), &step, Some(Vec3::new(0.0, -0.15, 0.12))).unwrap();
        let heads = pose_bone_heads(&skel, &planted);
        let fl = skel.bone_index("foot_l").unwrap();
        assert!(heads[fl].sub(skel.bones[fl].head.add(Vec3::new(0.0, 0.0, 0.3))).length() < 0.001);
    }

    #[test]
    fn plant_works_with_moves_on_any_bone() {
        let skel = biped();
        // Slice 28 moves: the spine, a thigh (the hip shifts) and a shin (the knee joint shifts,
        // lengthening the thigh) all move; the feet must still land and lie level.
        let pose = Pose::from_turns_and_moves(
            vec![("spine".into(), vec![(Direction::Right, -15.0)]), ("shin_r".into(), vec![(Direction::Right, -5.0)])],
            vec![
                ("spine".into(), Vec3::new(0.0, -0.02, 0.01)),
                ("thigh_l".into(), Vec3::new(0.012, 0.0, 0.0)),
                ("shin_r".into(), Vec3::new(0.0, -0.01, 0.005)),
                ("foot_l".into(), Vec3::new(0.0, 0.004, 0.0)),
            ],
        )
        .unwrap();
        let planted = plant_pose(&skel, &pose, &feet(), Some(Vec3::new(0.0, -0.16, 0.05))).unwrap();
        assert_feet_planted(&skel, &planted);
        // The moves are kept, not replaced.
        assert_eq!(planted.moves.get("thigh_l"), pose.moves.get("thigh_l"));
        // In-between poses lerp every bone's move, and carry bones of another skeleton by name.
        let mut other = Pose::empty();
        other.rotations.insert("stout_spine".into(), Quat::from_axis_angle_deg(Vec3::new(1.0, 0.0, 0.0), 20.0));
        other.moves.insert("stout_pelvis".into(), Vec3::new(0.0, -0.1, 0.0));
        let mid = pose_between(&skel, &planted, &other, 0.5);
        let m = mid.moves.get("thigh_l").copied().unwrap();
        assert!((m.x - 0.006).abs() < 1e-12);
        assert!((mid.moves.get("stout_pelvis").unwrap().y + 0.05).abs() < 1e-12);
        assert!(mid.rotations.contains_key("stout_spine"));
    }

    #[test]
    fn plant_refuses_a_foot_out_of_reach_and_unknown_bones() {
        let skel = biped();
        let err = plant_pose(&skel, &Pose::empty(), &feet(), Some(Vec3::new(0.0, 0.3, 0.0))).unwrap_err();
        assert!(err.contains("cannot reach"), "{err}");
        let err = plant_pose(&skel, &Pose::empty(), &[("paw".into(), Vec3::ZERO)], None).unwrap_err();
        assert!(err.contains("not found"), "{err}");
    }
}
