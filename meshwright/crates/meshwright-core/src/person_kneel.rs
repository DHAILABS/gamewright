//! Floor contact of a person in a one-knee hold, in metres until reporting.
use super::*;
use crate::anim::{
    compute_skeleton_world_poses_moved, evaluate_clip_moves, evaluate_clip_pose, skin_point_xyz,
    Pose,
};
use crate::scene::SceneMesh;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KneelCheck {
    pub clip: String,
    pub side: String,
    pub hold_s: [f64; 2],
    pub dip_mm: f64,
    pub slide_mm: f64,
    pub knee_gap_mm: f64,
    pub toes_gap_mm: f64,
    pub front_foot_gap_mm: f64,
}

// Classify in bind space. In the hold the shin is almost horizontal,
// so height alone in the posed frame cannot distinguish knee from foot.
struct Supports {
    sign: f64,
    mid: f64,
    knee: f64,
    ankle: Vec3,
    ball: Vec3,
    front_shin: f64,
}

impl Supports {
    fn new(sk: &Skeleton, side: &str) -> Option<Self> {
        let other = if side == "Left" { "Right" } else { "Left" };
        let head = |s: &str, n: &str| sk.bone_index(&format!("{s}{n}")).map(|i| sk.bones[i].head);
        let ankle = head(side, "Foot")?;
        let front = head(other, "Foot")?;
        Some(Self {
            sign: (ankle.x - front.x).signum(),
            mid: (ankle.x + front.x) * 0.5,
            knee: head(side, "LowerLeg")?.y,
            ankle,
            ball: head(side, "Toes")?,
            front_shin: 0.5 * (front.y + head(other, "LowerLeg")?.y),
        })
    }

    fn patch(&self, v: Vec3) -> Option<usize> {
        if (v.x - self.mid) * self.sign < 0. {
            return (v.y < self.front_shin).then_some(2);
        }
        let shin = self.knee - self.ankle.y;
        if (v.y - self.knee).abs() < 0.42 * shin {
            Some(0)
        } else if v.y < self.ankle.y + 0.5 * shin
            && v.z > self.ankle.z + 0.6 * (self.ball.z - self.ankle.z)
        {
            Some(1)
        } else {
            None
        }
    }
}

/// Return the lowest knee, rear forefoot, front foot and whole-body
/// heights for a candidate key. Include heel and calf in the last bound.
pub fn kneel_support(body: &Part, sk: &Skeleton, pose: &Pose, side: &str) -> Option<[f64; 4]> {
    let Primitive::Cage(ref cage) = body.primitive else {
        return None;
    };
    let sd = cage.cage_skin.as_ref()?;
    let patches = Supports::new(sk, side)?;
    let rots: Vec<_> = (0..sk.bones.len())
        .map(|i| pose.rotation_for_bone(sk, i))
        .collect();
    let (_, _, mats) = compute_skeleton_world_poses_moved(sk, &rots, &pose.moves_for(sk));
    let mut low = [f64::INFINITY; 4];
    let mut seen = vec![false; cage.poly.verts.len()];
    for (ti, ids) in cage.tri_verts.iter().enumerate() {
        for (k, &id) in ids.iter().enumerate() {
            if std::mem::replace(&mut seen[id], true) {
                continue;
            }
            let v = cage.triangles[ti].v[k];
            let y = skin_point_xyz(v, &sd.tri_joints[ti][k], &sd.tri_weights[ti][k], &mats).y;
            low[3] = low[3].min(y);
            if let Some(i) = patches.patch(v) {
                low[i] = low[i].min(y);
            }
        }
    }
    low.iter().all(|x| x.is_finite()).then_some(low)
}

pub(crate) fn check(scene: &SceneMesh, meta: &mut PersonReport) {
    for clip in &scene.clips {
        let Some((side, start, end)) = &clip.kneel_hold else {
            continue;
        };
        let Some(pm) = scene
            .meshes
            .iter()
            .find(|m| !m.tri_point_ids.is_empty() && m.skin_data.is_some())
        else {
            continue;
        };
        let Some(sd) = &pm.skin_data else { continue };
        let sk = &scene.skeletons[sd.skeleton_index];
        let Some(patches) = Supports::new(sk, side) else {
            continue;
        };
        let mut points = Vec::new();
        let mut seen = vec![false; meta.surface_points];
        for (ti, ids) in pm.tri_point_ids.iter().enumerate() {
            for (k, &id) in ids.iter().enumerate() {
                let Some(flag) = seen.get_mut(id as usize) else {
                    continue;
                };
                if std::mem::replace(flag, true) {
                    continue;
                }
                let v = pm.triangles[ti].v[k];
                points.push((
                    v,
                    sd.tri_joints[ti][k],
                    sd.tri_weights[ti][k],
                    patches.patch(v),
                ));
            }
        }
        let mut initial = Vec::new();
        let mut dip: f64 = 0.;
        let mut slide: f64 = 0.;
        let mut gaps = [0.0_f64; 3];
        for frame in 0..=8 {
            let t = start + (end - start) * frame as f64 / 8.;
            let (rots, _) = evaluate_clip_pose(clip, sk, t);
            let (_, _, mats) =
                compute_skeleton_world_poses_moved(sk, &rots, &evaluate_clip_moves(clip, sk, t));
            let mut low = [f64::INFINITY; 3];
            for (idx, (v, j, w, patch)) in points.iter().enumerate() {
                let p = skin_point_xyz(*v, j, w, &mats);
                dip = dip.max(-p.y);
                if frame == 0 {
                    initial.push(p);
                }
                if let Some(i) = patch {
                    low[*i] = low[*i].min(p.y);
                    let p0 = initial[idx];
                    if p0.y <= 0.003 {
                        slide = slide.max((p.x - p0.x).hypot(p.z - p0.z));
                    }
                }
            }
            for i in 0..3 {
                gaps[i] = gaps[i].max(low[i]);
            }
        }
        if gaps.iter().all(|x| x.is_finite()) {
            let mm = |x| round4(1000. * x);
            meta.kneel_checks.push(KneelCheck {
                clip: clip.name.clone(),
                side: side.to_lowercase(),
                hold_s: [*start, *end],
                dip_mm: mm(dip),
                slide_mm: mm(slide),
                knee_gap_mm: mm(gaps[0]),
                toes_gap_mm: mm(gaps[1]),
                front_foot_gap_mm: mm(gaps[2]),
            });
        }
    }
}
