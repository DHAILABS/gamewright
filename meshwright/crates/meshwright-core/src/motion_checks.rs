//! Slice 33: checks for motion and skinning, on every skeleton (standard rigs or hand-made).
//!
//! Measured on frames sampled along each clip (`MOTION_SAMPLES` a clip):
//! - `foot_slides`: a foot vertex that stays on the ground moves more than `FOOT_SLIDE_M` against
//!   the ground (the ground's own speed is the median speed of every foot vertex on it, so an
//!   in-place walk's treadmill is not a slide);
//! - `foot_sinks`: a foot goes more than `FOOT_SINK_M` below the ground;
//! - `limb_through_body`: a hand or foot goes into the core of the torso;
//! - `joint_bends_backward`: a knee or elbow folds the other way from its rest bend.
//!
//! And on skinned parts:
//! - `skin_unweighted`: vertices no bone holds;
//! - `skin_stretches`: a part whose edges stretch past `STRETCH_LIMIT` (or squash under
//!   `SQUASH_LIMIT`) somewhere in a clip;
//! - `skin_crosses_gap`: a vertex weighted to a bone it cannot see while another bone it can see
//!   is nearer (weight carried across a gap in the mesh: an arm taking the ribs).
//!
//! Feet are found by shape: a bone near the ground whose parent comes down to it from well above.
//! Hands by name (`hand`). The torso is every bone that is an ancestor of two or more hands and
//! feet. Limbs are a foot's or hand's parent and grandparent.

use std::collections::HashMap;

use crate::anim::{compute_skeleton_world_poses_moved, evaluate_clip_moves, evaluate_clip_pose, Clip, Quat};
use crate::checks::ReportIssue;
use crate::math::{round4, Vec3};
use crate::rig::{Skeleton, SkinBinding, SkinMatrix};
use crate::scene::SceneMesh;

pub const MOTION_SAMPLES: usize = 48;
pub const FOOT_SLIDE_M: f64 = 0.025;
pub const FOOT_SINK_M: f64 = 0.01;
pub const FOOT_DOWN_M: f64 = 0.012;
pub const BACKWARD_MIN_DEG: f64 = 4.0;
pub const STRETCH_LIMIT: f64 = 1.6;
pub const SQUASH_LIMIT: f64 = 0.3;
/// Single-edge stretch factor above which a clip warns even if only a few edges tear (chosen from
/// measurements: normal elbows/knees/armpits/groins stay <= 2.4x on subdivided humanoids and
/// <= 3.6x on coarse blobs, closed-mouth wolf jaw <= 4.3x, while mis-weighted seams tear at 4.8x–10x).
pub const PEAK_STRETCH_LIMIT: f64 = 4.5;
/// Share of a part's edges past the limits before it is reported: deep folds (a thigh raised into
/// a belly, a squat) squash a few percent of edges in any linear-blend skin; a tear does more.
pub const STRETCH_SHARE: f64 = 0.05;
const STRETCH_SAMPLES: usize = 8;

/// Collect every keyframe time of `clip` together with `n` evenly spaced samples, sorted and
/// deduplicated within 1e-6 s, so no key pose is missed by the stretch check.
fn key_and_sample_times(clip: &Clip, n: usize) -> Vec<f64> {
    let mut ts = sample_times(clip, n);
    for &(t, _) in &clip.keys {
        ts.push(t);
    }
    ts.sort_by(|a, b| a.total_cmp(b));
    let mut out: Vec<f64> = Vec::with_capacity(ts.len());
    for t in ts {
        if out.last().is_none_or(|&prev| (t - prev).abs() > 1e-6) {
            out.push(t);
        }
    }
    out
}

/// Find the pair of bones pulling the two endpoints of a stretched edge apart: the bone whose
/// weight rises most on endpoint `a` and the bone whose weight rises most on endpoint `b`.
fn edge_pulling_bone_pair(
    skel: &Skeleton,
    ja: &[u16; 4],
    wa: &[f32; 4],
    jb: &[u16; 4],
    wb: &[f32; 4],
) -> Vec<String> {
    let mut diff: HashMap<usize, f64> = HashMap::new();
    for q in 0..4 {
        if wa[q] > 0.0 {
            *diff.entry(ja[q] as usize).or_insert(0.0) += wa[q] as f64;
        }
        if wb[q] > 0.0 {
            *diff.entry(jb[q] as usize).or_insert(0.0) -= wb[q] as f64;
        }
    }
    let mut pos_best: Option<(usize, f64)> = None;
    let mut neg_best: Option<(usize, f64)> = None;
    for (b, d) in diff {
        if d > 0.0 && pos_best.is_none_or(|(pb, pd)| d > pd + 1e-12 || ((d - pd).abs() <= 1e-12 && b < pb)) {
            pos_best = Some((b, d));
        }
        if d < 0.0 && neg_best.is_none_or(|(nb, nd)| -d > nd + 1e-12 || ((-d - nd).abs() <= 1e-12 && b < nb)) {
            neg_best = Some((b, -d));
        }
    }
    let mut names: Vec<String> = Vec::new();
    if let Some((b, _)) = pos_best {
        if let Some(bone) = skel.bones.get(b) {
            names.push(bone.name.clone());
        }
    }
    if let Some((b, _)) = neg_best {
        if let Some(bone) = skel.bones.get(b) {
            if !names.contains(&bone.name) {
                names.push(bone.name.clone());
            }
        }
    }
    names.sort();
    names
}

fn defect(code: &str, msg: String, clip: Option<&str>, bone: Option<&str>, time: Option<f64>) -> ReportIssue {
    let mut i = ReportIssue::new(code, msg);
    i.clip = clip.map(|s| s.to_string());
    if let Some(b) = bone {
        i.bones = Some(vec![b.to_string()]);
    }
    i.time_s = time.map(round4);
    i.issue_class = Some("defect".to_string());
    i
}

/// The limbs and torso of one skeleton.
#[derive(Debug, Clone, Default)]
pub struct Anatomy {
    /// Lowest foot bones (the ground contact), with their subtree.
    pub feet: Vec<usize>,
    /// Every foot-like bone (for knee checks), lowest included.
    pub foot_like: Vec<usize>,
    pub hands: Vec<usize>,
    pub torso: Vec<usize>,
}

fn ancestors(skel: &Skeleton, mut i: usize) -> Vec<usize> {
    let mut out = Vec::new();
    while let Some(p) = skel.parent_indices[i] {
        out.push(p);
        i = p;
    }
    out
}

fn is_hand_name(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l.contains("hand") && !l.contains("handle")
}

pub fn anatomy(skel: &Skeleton) -> Anatomy {
    let n = skel.bones.len();
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for b in &skel.bones {
        lo = lo.min(b.head.y).min(b.tail.y);
        hi = hi.max(b.head.y).max(b.tail.y);
    }
    let h = (hi - lo.min(0.0)).max(1e-6);
    let mut cand = vec![false; n];
    for i in 0..n {
        let b = &skel.bones[i];
        let Some(p) = skel.parent_indices[i] else { continue };
        if skel.parent_indices[p].is_none() {
            continue;
        }
        if is_hand_name(&b.name) {
            continue;
        }
        if b.head.y <= 0.2 * h && skel.bones[p].head.y - b.head.y >= 0.1 * h {
            cand[i] = true;
        }
    }
    let foot_like: Vec<usize> = (0..n).filter(|&i| cand[i]).collect();
    let feet: Vec<usize> = foot_like
        .iter()
        .copied()
        .filter(|&i| !(0..n).any(|j| cand[j] && ancestors(skel, j).contains(&i)))
        .collect();
    let hands: Vec<usize> = (0..n)
        .filter(|&i| {
            is_hand_name(&skel.bones[i].name)
                && skel.parent_indices[i].is_some_and(|p| skel.parent_indices[p].is_some())
                && !skel.parent_indices[i].is_some_and(|p| is_hand_name(&skel.bones[p].name))
        })
        .collect();
    let ends: Vec<usize> = feet.iter().chain(hands.iter()).copied().collect();
    let mut count = vec![0usize; n];
    for &e in &ends {
        for a in ancestors(skel, e) {
            count[a] += 1;
        }
    }
    let limb_bones: Vec<usize> = ends
        .iter()
        .flat_map(|&e| {
            let mut v = vec![e];
            if let Some(p) = skel.parent_indices[e] {
                v.push(p);
                if let Some(g) = skel.parent_indices[p] {
                    v.push(g);
                }
            }
            v
        })
        .collect();
    let torso: Vec<usize> = (0..n).filter(|&i| count[i] >= 2 && !limb_bones.contains(&i)).collect();
    Anatomy { feet, foot_like, hands, torso }
}

fn subtree(skel: &Skeleton, root: usize) -> Vec<usize> {
    (0..skel.bones.len()).filter(|&j| j == root || ancestors(skel, j).contains(&root)).collect()
}

fn clip_touches(clip: &Clip, skel: &Skeleton) -> bool {
    clip.keys.iter().any(|(_, p)| {
        p.rotations.keys().chain(p.moves.keys()).any(|n| skel.resolve_pose_bone_index(n).is_some())
    })
}

fn sample_times(clip: &Clip, n: usize) -> Vec<f64> {
    (0..n)
        .map(|s| {
            let f = if clip.loop_clip { s as f64 / n as f64 } else { s as f64 / (n - 1) as f64 };
            clip.seconds * f
        })
        .collect()
}

struct Frame {
    pos: Vec<Vec3>,
    rot: Vec<Quat>,
    mats: Vec<SkinMatrix>,
}

fn frame(clip: &Clip, skel: &Skeleton, t: f64) -> Frame {
    let (rots, _) = evaluate_clip_pose(clip, skel, t);
    let moves = evaluate_clip_moves(clip, skel, t);
    let (pos, rot, mats) = compute_skeleton_world_poses_moved(skel, &rots, &moves);
    Frame { pos, rot, mats }
}

/// Rest vertices (deduplicated) of skeleton `si` with their joints and weights, from every skinned
/// mesh that is not a card part.
struct Skinned {
    pts: Vec<Vec3>,
    joints: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
}

fn skinned_vertices(scene: &SceneMesh, si: usize) -> Skinned {
    let mut map: HashMap<(i64, i64, i64, u16), usize> = HashMap::new();
    let mut s = Skinned { pts: Vec::new(), joints: Vec::new(), weights: Vec::new() };
    for pm in &scene.meshes {
        let Some(sd) = pm.skin_data.as_ref() else { continue };
        if sd.skeleton_index != si || crate::cards::mesh_sheet(pm).is_some() {
            continue;
        }
        for (ti, t) in pm.triangles.iter().enumerate() {
            for k in 0..3 {
                let p = t.v[k];
                let j = sd.tri_joints[ti][k];
                let key = ((p.x * 1e4).round() as i64, (p.y * 1e4).round() as i64, (p.z * 1e4).round() as i64, j[0]);
                if map.contains_key(&key) {
                    continue;
                }
                map.insert(key, s.pts.len());
                s.pts.push(p);
                s.joints.push(j);
                s.weights.push(sd.tri_weights[ti][k]);
            }
        }
    }
    s
}

fn dominant(j: &[u16; 4], w: &[f32; 4]) -> usize {
    let mut best = (0usize, -1.0f32);
    for k in 0..4 {
        if w[k] > best.1 {
            best = (j[k] as usize, w[k]);
        }
    }
    best.0
}

fn skin_point(p: Vec3, j: &[u16; 4], w: &[f32; 4], mats: &[SkinMatrix]) -> Vec3 {
    let mut acc = Vec3::ZERO;
    for k in 0..4 {
        if w[k] > 0.0 {
            if let Some(m) = mats.get(j[k] as usize) {
                acc = acc.add(m.transform_point(p).scale(w[k] as f64));
            }
        }
    }
    acc
}

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

/// Run every motion check on `scene`'s clips, appending warnings.
pub fn run_motion_checks(scene: &SceneMesh, warnings: &mut Vec<ReportIssue>) {
    if scene.clips.is_empty() || scene.skeletons.is_empty() {
        return;
    }
    for (si, skel) in scene.skeletons.iter().enumerate() {
        let an = anatomy(skel);
        let sk = skinned_vertices(scene, si);
        // Foot vertex groups: vertices whose dominant bone lies in the foot's subtree.
        let foot_groups: Vec<(usize, Vec<usize>)> = an
            .feet
            .iter()
            .map(|&f| {
                let sub = subtree(skel, f);
                let idx: Vec<usize> = (0..sk.pts.len()).filter(|&v| sub.contains(&dominant(&sk.joints[v], &sk.weights[v]))).collect();
                (f, idx)
            })
            .collect();
        // Torso cores: radius from the bone's own vertices.
        let mut cores: Vec<(usize, f64)> = Vec::new();
        for &b in &an.torso {
            let ds: Vec<f64> = (0..sk.pts.len())
                .filter(|&v| dominant(&sk.joints[v], &sk.weights[v]) == b)
                .map(|v| crate::auto_skin::segment_closest(sk.pts[v], skel.bones[b].head, skel.bones[b].tail).0)
                .collect();
            if ds.len() < 8 {
                continue;
            }
            let r = 0.6 * median(ds);
            if r >= 0.01 {
                cores.push((b, r));
            }
        }
        // Limb ends for the torso test: hands and feet, with their own vertices' centre.
        let ends: Vec<(usize, Vec<usize>)> = an
            .hands
            .iter()
            .chain(an.feet.iter())
            .map(|&e| {
                let sub = subtree(skel, e);
                let idx: Vec<usize> = (0..sk.pts.len()).filter(|&v| sub.contains(&dominant(&sk.joints[v], &sk.weights[v]))).collect();
                (e, idx)
            })
            .collect();
        // Limb chains for the bend test.
        let chains: Vec<(usize, usize, usize, Vec3)> = an
            .foot_like
            .iter()
            .chain(an.hands.iter())
            .filter_map(|&e| {
                let l = skel.parent_indices[e]?;
                let u = skel.parent_indices[l]?;
                let hip = skel.bones[u].head;
                let knee = skel.bones[l].head;
                let ankle = skel.bones[e].head;
                let a = knee.sub(hip);
                let b = ankle.sub(knee);
                let n = a.cross(b);
                if a.length() < 1e-6 || b.length() < 1e-6 {
                    return None;
                }
                if n.length() < (2.0f64).to_radians().sin() * a.length() * b.length() {
                    return None;
                }
                Some((u, l, e, n.normalize()))
            })
            .collect();

        for clip in &scene.clips {
            if !clip_touches(clip, skel) {
                continue;
            }
            let times = sample_times(clip, MOTION_SAMPLES);
            let frames: Vec<Frame> = times.iter().map(|&t| frame(clip, skel, t)).collect();

            // foot_sinks and foot_slides.
            let mut posed_feet: Vec<Vec<Vec<Vec3>>> = Vec::new();
            for (_, idx) in &foot_groups {
                let per: Vec<Vec<Vec3>> = frames
                    .iter()
                    .map(|fr| idx.iter().map(|&v| skin_point(sk.pts[v], &sk.joints[v], &sk.weights[v], &fr.mats)).collect())
                    .collect();
                posed_feet.push(per);
            }
            for (gi, (f, idx)) in foot_groups.iter().enumerate() {
                let mut worst = (0.0f64, 0.0f64);
                for (fi, fr) in frames.iter().enumerate() {
                    let low = if idx.is_empty() {
                        let b = &skel.bones[*f];
                        let tail = fr.pos[*f].add(fr.rot[*f].rotate_vec(b.tail.sub(b.head)));
                        fr.pos[*f].y.min(tail.y) - b.head.y.min(b.tail.y).min(0.0)
                    } else {
                        posed_feet[gi][fi].iter().map(|p| p.y).fold(f64::INFINITY, f64::min)
                    };
                    if -low > worst.0 + 1e-12 {
                        worst = (-low, times[fi]);
                    }
                }
                if worst.0 > FOOT_SINK_M + 1e-9 {
                    let name = &skel.bones[*f].name;
                    warnings.push(defect(
                        "foot_sinks",
                        format!(
                            "In clip {:?} at t = {} s, foot {name:?} is {} m below the ground (limit {FOOT_SINK_M} m). Plant it: pose.plant(feet=[{name:?}, ...]), or lift the root less in that key.",
                            clip.name, round4(worst.1), round4(worst.0)
                        ),
                        Some(&clip.name),
                        Some(name),
                        Some(worst.1),
                    ));
                }
            }
            // The ground's speed: median of every on-ground foot vertex's speed between samples.
            let nf = frames.len();
            let pairs: Vec<(usize, usize)> = if clip.loop_clip {
                (0..nf).map(|i| (i, (i + 1) % nf)).collect()
            } else {
                (0..nf - 1).map(|i| (i, i + 1)).collect()
            };
            let dt = if clip.loop_clip { clip.seconds / nf as f64 } else { clip.seconds / (nf - 1) as f64 };
            let mut vx = Vec::new();
            let mut vz = Vec::new();
            for per in &posed_feet {
                for &(a, b) in &pairs {
                    for v in 0..per[a].len() {
                        let (p, q) = (per[a][v], per[b][v]);
                        if p.y <= FOOT_DOWN_M && q.y <= FOOT_DOWN_M {
                            vx.push((q.x - p.x) / dt);
                            vz.push((q.z - p.z) / dt);
                        }
                    }
                }
            }
            let (gx, gz) = if vx.len() >= 4 { (median(vx), median(vz)) } else { (0.0, 0.0) };
            for (gi, (f, _)) in foot_groups.iter().enumerate() {
                let per = &posed_feet[gi];
                let mut worst = (0.0f64, 0.0f64);
                for v in 0..per.first().map(|x| x.len()).unwrap_or(0) {
                    // Runs of consecutive on-ground samples (wrapping for loops).
                    let down: Vec<bool> = (0..nf).map(|i| per[i][v].y <= FOOT_DOWN_M).collect();
                    if down.iter().all(|d| !*d) {
                        continue;
                    }
                    let start_at = if clip.loop_clip && down.iter().all(|d| *d) {
                        0
                    } else if clip.loop_clip {
                        (0..nf).find(|&i| !down[i]).unwrap_or(0)
                    } else {
                        0
                    };
                    let order: Vec<usize> = if clip.loop_clip { (0..nf).map(|k| (start_at + k) % nf).collect() } else { (0..nf).collect() };
                    let mut run_start: Option<(usize, usize)> = None; // (sample, step count)
                    for (step, &i) in order.iter().enumerate() {
                        if !down[i] {
                            run_start = None;
                            continue;
                        }
                        match run_start {
                            None => run_start = Some((i, step)),
                            Some((s, s_step)) => {
                                let el = (step - s_step) as f64 * dt;
                                let p0 = per[s][v];
                                let p = per[i][v];
                                let dx = p.x - p0.x - gx * el;
                                let dz = p.z - p0.z - gz * el;
                                let d = (dx * dx + dz * dz).sqrt();
                                if d > worst.0 + 1e-12 {
                                    worst = (d, times[i]);
                                }
                            }
                        }
                    }
                }
                if worst.0 > FOOT_SLIDE_M + 1e-9 {
                    let name = &skel.bones[*f].name;
                    warnings.push(defect(
                        "foot_slides",
                        format!(
                            "In clip {:?} by t = {} s, foot {name:?} slides {} m while on the ground (limit {FOOT_SLIDE_M} m). Plant it with pose.plant(feet=[...]) in the keys around that time, or match the stride to the clip's speed.",
                            clip.name, round4(worst.1), round4(worst.0)
                        ),
                        Some(&clip.name),
                        Some(name),
                        Some(worst.1),
                    ));
                }
            }

            // limb_through_body.
            for (e, idx) in &ends {
                let mut worst: Option<(f64, f64, usize)> = None;
                for (fi, fr) in frames.iter().enumerate() {
                    let c = if idx.is_empty() {
                        let b = &skel.bones[*e];
                        fr.pos[*e].add(fr.rot[*e].rotate_vec(b.tail.sub(b.head).scale(0.5)))
                    } else {
                        let mut acc = Vec3::ZERO;
                        for &v in idx {
                            acc = acc.add(skin_point(sk.pts[v], &sk.joints[v], &sk.weights[v], &fr.mats));
                        }
                        acc.scale(1.0 / idx.len() as f64)
                    };
                    for &(b, r) in &cores {
                        let bb = &skel.bones[b];
                        let tail = fr.pos[b].add(fr.rot[b].rotate_vec(bb.tail.sub(bb.head)));
                        let (d, _) = crate::auto_skin::segment_closest(c, fr.pos[b], tail);
                        // At rest the limb may sit near the body; only count going deeper.
                        let rest_c = if idx.is_empty() {
                            skel.bones[*e].head.add(skel.bones[*e].tail).scale(0.5)
                        } else {
                            idx.iter().fold(Vec3::ZERO, |a, &v| a.add(sk.pts[v])).scale(1.0 / idx.len() as f64)
                        };
                        let (d_rest, _) = crate::auto_skin::segment_closest(rest_c, bb.head, bb.tail);
                        if d < r && d < d_rest - 1e-6 {
                            let depth = r - d;
                            if worst.is_none_or(|w| depth > w.0 + 1e-12) {
                                worst = Some((depth, times[fi], b));
                            }
                        }
                    }
                }
                if let Some((depth, t, b)) = worst {
                    let name = &skel.bones[*e].name;
                    warnings.push(defect(
                        "limb_through_body",
                        format!(
                            "In clip {:?} at t = {} s, {name:?} goes {} m into the body round bone {:?}. Swing the arm or leg wider (turn its upper bone out) in the keys around that time.",
                            clip.name, round4(t), round4(depth), skel.bones[b].name
                        ),
                        Some(&clip.name),
                        Some(name),
                        Some(t),
                    ));
                }
            }

            // joint_bends_backward.
            for &(u, l, e, n0) in &chains {
                let l1 = skel.bones[l].head.sub(skel.bones[u].head).length();
                let l2 = skel.bones[e].head.sub(skel.bones[l].head).length();
                let mut worst: Option<(f64, f64)> = None;
                for (fi, fr) in frames.iter().enumerate() {
                    let a = fr.pos[l].sub(fr.pos[u]);
                    let b = fr.pos[e].sub(fr.pos[l]);
                    let n = a.cross(b);
                    let expect = fr.rot[u].rotate_vec(n0);
                    let el = expect.length().max(1e-12);
                    // Only the bend about the rest hinge counts (a sideways lean is not backward).
                    let s = (-n.dot(expect) / el / (l1 * l2).max(1e-12)).clamp(-1.0, 1.0);
                    let deg = s.asin().to_degrees();
                    if deg > BACKWARD_MIN_DEG && worst.is_none_or(|w| deg > w.0 + 1e-9) {
                        worst = Some((deg, times[fi]));
                    }
                }
                if let Some((deg, t)) = worst {
                    let joint = &skel.bones[l].name;
                    warnings.push(defect(
                        "joint_bends_backward",
                        format!(
                            "In clip {:?} at t = {} s, the joint at the head of {joint:?} folds {} degrees the wrong way (against its rest bend). Turn {joint:?} the other way in that key, or plant the foot so the leg is solved.",
                            clip.name, round4(t), round4(deg)
                        ),
                        Some(&clip.name),
                        Some(joint),
                        Some(t),
                    ));
                }
            }
        }
    }
}

/// Skinning checks: unweighted vertices, stretch in clips, weight across gaps.
pub fn run_skin_checks(scene: &SceneMesh, warnings: &mut Vec<ReportIssue>) {
    for pm in &scene.meshes {
        let Some(sd) = pm.skin_data.as_ref() else { continue };
        if matches!(sd.binding, SkinBinding::OnBone(_)) || crate::cards::mesh_sheet(pm).is_some() {
            continue;
        }
        let Some(skel) = scene.skeletons.get(sd.skeleton_index) else { continue };
        let nb = skel.bones.len();
        // skin_unweighted
        let mut loose = 0usize;
        let mut at = Vec3::ZERO;
        for ti in 0..pm.triangles.len() {
            for k in 0..3 {
                let w = sd.tri_weights[ti][k];
                let j = sd.tri_joints[ti][k];
                let s: f32 = (0..4).filter(|&q| (j[q] as usize) < nb).map(|q| w[q]).sum();
                if s < 0.5 {
                    if loose == 0 {
                        at = pm.triangles[ti].v[k];
                    }
                    loose += 1;
                }
            }
        }
        if loose > 0 {
            let mut i = defect(
                "skin_unweighted",
                format!(
                    "Part {:?} has {loose} vertex corners no bone holds (first near ({}, {}, {})); bind it again with rig.bind(...) or name the bones in .skin(...).",
                    pm.name, round4(at.x), round4(at.y), round4(at.z)
                ),
                None,
                None,
                None,
            );
            i.part = Some(pm.name.clone());
            warnings.push(i);
        }
        let w = crate::auto_skin::weld(&pm.triangles);
        let nv = w.verts.len();
        let mut vj = vec![[0u16; 4]; nv];
        let mut vw = vec![[0.0f32; 4]; nv];
        for (ti, c) in w.corner.iter().enumerate() {
            for k in 0..3 {
                vj[c[k]] = sd.tri_joints[ti][k];
                vw[c[k]] = sd.tri_weights[ti][k];
            }
        }
        // skin_stretches
        let es: Vec<(usize, usize)> = crate::auto_skin::edges(&w)
            .into_iter()
            .filter(|&(a, b)| w.verts[a].sub(w.verts[b]).length_sq() > 0.001 * 0.001)
            .collect();
        if !es.is_empty() {
            let rest_lens: Vec<f64> = es
                .iter()
                .map(|&(a, b)| w.verts[a].sub(w.verts[b]).length())
                .collect();
            let inv_rest_sq: Vec<f64> = rest_lens.iter().map(|&l| 1.0 / (l * l)).collect();
            let stretch_lim_sq = STRETCH_LIMIT * STRETCH_LIMIT;
            let squash_lim_sq = SQUASH_LIMIT * SQUASH_LIMIT;
            let peak_lim_sq = PEAK_STRETCH_LIMIT * PEAK_STRETCH_LIMIT;
            let mut posed = vec![Vec3::ZERO; nv];
            for clip in &scene.clips {
                if !clip_touches(clip, skel) {
                    continue;
                }
                let mut worst_share: Option<(f64, f64, f64)> = None; // share, time, ratio
                let mut worst_peak: Option<(f64, f64, usize, usize)> = None; // ratio, time, a, b
                let mut prev_mats: Option<Vec<crate::rig::SkinMatrix>> = None;
                for t in key_and_sample_times(clip, STRETCH_SAMPLES) {
                    let fr = frame(clip, skel, t);
                    if prev_mats.as_deref() == Some(fr.mats.as_slice()) {
                        continue;
                    }
                    for v in 0..nv {
                        posed[v] = skin_point(w.verts[v], &vj[v], &vw[v], &fr.mats);
                    }
                    let mut bad = 0usize;
                    let mut max_r2 = 1.0f64;
                    let mut min_r2 = 1.0f64;
                    for (ei, &(a, b)) in es.iter().enumerate() {
                        let d2 = posed[a].sub(posed[b]).length_sq();
                        let r2 = d2 * inv_rest_sq[ei];
                        if r2 > stretch_lim_sq - 1e-9 || r2 < squash_lim_sq + 1e-9 {
                            let r = d2.sqrt() / rest_lens[ei];
                            if r > STRETCH_LIMIT || r < SQUASH_LIMIT {
                                bad += 1;
                            }
                            if r2 > peak_lim_sq - 1e-9
                                && r > PEAK_STRETCH_LIMIT
                                && worst_peak.is_none_or(|x| r > x.0 + 1e-12)
                            {
                                worst_peak = Some((r, t, a, b));
                            }
                        }
                        if r2 > max_r2 {
                            max_r2 = r2;
                        } else if r2 < min_r2 {
                            min_r2 = r2;
                        }
                    }
                    let share = bad as f64 / es.len() as f64;
                    if share > STRETCH_SHARE && worst_share.is_none_or(|x| share > x.0 + 1e-12) {
                        let max_r = max_r2.sqrt();
                        let min_r = min_r2.sqrt();
                        let ext = if (max_r - 1.0).abs() >= (min_r - 1.0).abs() {
                            max_r
                        } else {
                            min_r
                        };
                        worst_share = Some((share, t, ext));
                    }
                    prev_mats = Some(fr.mats);
                }
                if let Some((ratio, t, a, b)) = worst_peak {
                    let mid = w.verts[a].add(w.verts[b]).scale(0.5);
                    let pair = edge_pulling_bone_pair(skel, &vj[a], &vw[a], &vj[b], &vw[b]);
                    let bones_str = if pair.len() == 2 {
                        format!("{:?} / {:?}", pair[0], pair[1])
                    } else if pair.len() == 1 {
                        format!("{:?}", pair[0])
                    } else {
                        "unknown bones".to_string()
                    };
                    let mut i = defect(
                        "skin_stretches",
                        format!(
                            "In clip {:?} at t = {} s, an edge on part {:?} near ({}, {}, {}) stretches to {}x its rest length (limit {PEAK_STRETCH_LIMIT}x) between bones {bones_str}. Check the skin weights or joint placement there, or bend that joint less.",
                            clip.name,
                            round4(t),
                            pm.name,
                            round4(mid.x),
                            round4(mid.y),
                            round4(mid.z),
                            round4(ratio),
                        ),
                        Some(&clip.name),
                        None,
                        Some(t),
                    );
                    i.part = Some(pm.name.clone());
                    if !pair.is_empty() {
                        i.bones = Some(pair);
                    }
                    i.point_m = Some([round4(mid.x), round4(mid.y), round4(mid.z)]);
                    i.stretch = Some(round4(ratio));
                    warnings.push(i);
                } else if let Some((share, t, ext)) = worst_share {
                    let mut i = defect(
                        "skin_stretches",
                        format!(
                            "In clip {:?} at t = {} s, {}% of part {:?}'s edges stretch past {STRETCH_LIMIT}x or squash under {SQUASH_LIMIT}x (worst {}x). Bend that joint less, or give the part more geometry round the joint.",
                            clip.name, round4(t), round4(share * 100.0), pm.name, round4(ext)
                        ),
                        Some(&clip.name),
                        None,
                        Some(t),
                    );
                    i.part = Some(pm.name.clone());
                    i.stretch = Some(round4(ext));
                    warnings.push(i);
                }
            }
        }
        // skin_crosses_gap: only for bindings that do not follow the surface (chain, blob field),
        // and not on fur, hair or feather cards (or their tufts), which are loose pieces by design
        // and take their weights from the skin they grow on.
        if matches!(sd.binding, SkinBinding::Auto { .. })
            || nv > 20000
            || crate::cards::is_card_mesh(pm)
            || crate::cards::is_tuft_mesh(pm)
        {
            continue;
        }
        let bones: Vec<usize> = sd
            .binding
            .smooth_bones()
            .iter()
            .filter_map(|n| skel.bone_index(n))
            .collect();
        if bones.len() < 2 {
            continue;
        }
        let tris: Vec<[Vec3; 3]> = w.corner.iter().map(|c| [w.verts[c[0]], w.verts[c[1]], w.verts[c[2]]]).collect();
        let grid = crate::auto_skin::TriGrid::new(&tris);
        let mut incident: Vec<Vec<u32>> = vec![Vec::new(); nv];
        for (ti, c) in w.corner.iter().enumerate() {
            for &v in c {
                incident[v].push(ti as u32);
            }
        }
        let mut stamp = vec![0u32; tris.len()];
        let mut tick = 0u32;
        let mut bad = 0usize;
        let mut example: Option<(Vec3, String)> = None;
        for v in 0..nv {
            let p = w.verts[v];
            let inc = &incident[v];
            for q in 0..4 {
                if vw[v][q] < 0.3 {
                    continue;
                }
                let bj = vj[v][q] as usize;
                let Some(b) = skel.bones.get(bj) else { continue };
                let (dj, cj) = crate::auto_skin::segment_closest(p, b.head, b.tail);
                if !grid.segment_blocked_skip(p, cj, inc, &mut stamp, &mut tick) {
                    continue;
                }
                // Another bone of the binding, nearer and in sight?
                let other = bones.iter().any(|&k| {
                    if k == bj {
                        return false;
                    }
                    let (dk, ck) = crate::auto_skin::segment_closest(p, skel.bones[k].head, skel.bones[k].tail);
                    dk < dj && !grid.segment_blocked_skip(p, ck, inc, &mut stamp, &mut tick)
                });
                if other {
                    bad += 1;
                    if example.is_none() {
                        example = Some((p, b.name.clone()));
                    }
                    break;
                }
            }
        }
        if bad as f64 > 0.01 * nv as f64 {
            if let Some((p, bname)) = example {
                let mut i = defect(
                    "skin_crosses_gap",
                    format!(
                        "Part {:?}: {bad} vertices take weight from a bone across a gap in the mesh (first near ({}, {}, {}), bone {bname:?}). Bind it with rig.bind(...) (weights follow the surface), or split the part.",
                        pm.name, round4(p.x), round4(p.y), round4(p.z)
                    ),
                    None,
                    Some(&bname),
                    None,
                );
                i.part = Some(pm.name.clone());
                i.issue_class = Some("advice".to_string());
                warnings.push(i);
            }
        }
    }
}
