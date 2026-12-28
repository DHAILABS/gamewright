//! Slice 33: automatic weights (at most four, normalised, deterministic, rigid pieces on one bone,
//! an arm beside the ribs takes nothing from the ribs, a heel goes with the foot), the ground fit of
//! resting clips, and the anatomy the motion checks find.

use crate::anim::{Clip, Pose, Quat};
use crate::auto_skin::{auto_skin_triangles, components, edges, weld};
use crate::math::Vec3;
use crate::motion_checks::anatomy;
use crate::rig::{Bone, Skeleton};
use crate::scene::{ChipRole, Triangle};

fn tri(a: Vec3, b: Vec3, c: Vec3) -> Triangle {
    let n = b.sub(a).cross(c.sub(a)).normalize();
    Triangle {
        v: [a, b, c],
        normal: n,
        v_normals: [n; 3],
        color_idx: 0,
        vertex_colors: None,
        uv: [[0.0; 2]; 3],
        texture_idx: None,
        chip_role: ChipRole::None,
    }
}

/// A closed tube from a to b (radius r), with `rings` rings of `sides` vertices and flat caps.
fn tube(a: Vec3, b: Vec3, r: f64, sides: usize, rings: usize) -> Vec<Triangle> {
    let d = b.sub(a).normalize();
    let helper = if d.y.abs() < 0.9 { Vec3::new(0.0, 1.0, 0.0) } else { Vec3::new(1.0, 0.0, 0.0) };
    let u = d.cross(helper).normalize();
    let v = d.cross(u).normalize();
    let ring = |k: usize| -> Vec<Vec3> {
        let c = a.add(b.sub(a).scale(k as f64 / rings as f64));
        (0..sides)
            .map(|i| {
                let t = std::f64::consts::TAU * i as f64 / sides as f64;
                c.add(u.scale(r * t.cos())).add(v.scale(r * t.sin()))
            })
            .collect()
    };
    let rs: Vec<Vec<Vec3>> = (0..=rings).map(ring).collect();
    let mut out = Vec::new();
    for k in 0..rings {
        for i in 0..sides {
            let j = (i + 1) % sides;
            out.push(tri(rs[k][i], rs[k][j], rs[k + 1][j]));
            out.push(tri(rs[k][i], rs[k + 1][j], rs[k + 1][i]));
        }
    }
    for i in 0..sides {
        let j = (i + 1) % sides;
        out.push(tri(a, rs[0][j], rs[0][i]));
        out.push(tri(b, rs[rings][i], rs[rings][j]));
    }
    out
}

fn bone(n: &str, h: (f64, f64, f64), t: (f64, f64, f64), p: Option<&str>) -> Bone {
    Bone::new(n.into(), Vec3::new(h.0, h.1, h.2), Vec3::new(t.0, t.1, t.2), p.map(Into::into)).unwrap()
}

/// A spine (two bones) with a left arm (upper, lower) held down beside the ribs.
fn torso_and_arm() -> Skeleton {
    Skeleton::new(
        "t".into(),
        vec![
            bone("Hips", (0.0, 0.9, 0.0), (0.0, 1.1, 0.0), None),
            bone("Chest", (0.0, 1.1, 0.0), (0.0, 1.45, 0.0), Some("Hips")),
            bone("LeftUpperArm", (0.2, 1.42, 0.0), (0.2, 1.15, 0.0), Some("Chest")),
            bone("LeftLowerArm", (0.2, 1.15, 0.0), (0.2, 0.9, 0.0), Some("LeftUpperArm")),
        ],
        None,
    )
    .unwrap()
}

fn all(s: &Skeleton) -> Vec<usize> {
    (0..s.bones.len()).collect()
}

#[test]
fn weights_are_at_most_four_normalised_and_deterministic() {
    let s = torso_and_arm();
    let mut tris = tube(Vec3::new(0.0, 0.88, 0.0), Vec3::new(0.0, 1.47, 0.0), 0.15, 16, 12);
    tris.extend(tube(Vec3::new(0.2, 1.44, 0.0), Vec3::new(0.2, 0.88, 0.0), 0.04, 10, 10));
    let (j1, w1) = auto_skin_triangles(&s, &all(&s), &tris);
    let (j2, w2) = auto_skin_triangles(&s, &all(&s), &tris);
    assert_eq!(j1, j2);
    assert_eq!(w1, w2);
    for (tj, tw) in j1.iter().zip(w1.iter()) {
        for k in 0..3 {
            let sum: f32 = tw[k].iter().sum();
            assert!((sum - 1.0).abs() < 1e-5, "weights sum {sum}");
            assert!(tw[k].iter().all(|w| *w >= 0.0));
            assert!(tj[k].iter().all(|j| (*j as usize) < s.bones.len()));
        }
    }
}

#[test]
fn an_arm_beside_the_ribs_takes_nothing_from_them() {
    // The arm (radius 4 cm) hangs 1 cm off the torso (radius 15 cm): two pieces, so heat never
    // crosses the gap; the arm's vertices are on arm bones and the torso's on spine bones.
    let s = torso_and_arm();
    let mut tris = tube(Vec3::new(0.0, 0.88, 0.0), Vec3::new(0.0, 1.47, 0.0), 0.15, 16, 12);
    let n_torso = tris.len();
    tris.extend(tube(Vec3::new(0.2, 1.44, 0.0), Vec3::new(0.2, 0.88, 0.0), 0.04, 10, 10));
    let (j, w) = auto_skin_triangles(&s, &all(&s), &tris);
    let arm = [2u16, 3u16];
    for (ti, (tj, tw)) in j.iter().zip(w.iter()).enumerate() {
        for k in 0..3 {
            for q in 0..4 {
                if tw[k][q] <= 0.0 {
                    continue;
                }
                let on_arm = arm.contains(&tj[k][q]);
                if ti < n_torso {
                    assert!(!on_arm || tw[k][q] < 0.02, "torso vertex on an arm bone ({})", tw[k][q]);
                } else {
                    assert!(on_arm, "arm vertex on bone {}", tj[k][q]);
                }
            }
        }
    }
}

#[test]
fn a_rigid_piece_goes_on_one_bone() {
    // A small ball near the elbow, apart from everything: one piece, nearly all its heat on one
    // bone, so it is weighted wholly to that bone.
    let s = torso_and_arm();
    let ball = tube(Vec3::new(0.35, 1.2, 0.0), Vec3::new(0.35, 1.26, 0.0), 0.03, 8, 3);
    let (j, w) = auto_skin_triangles(&s, &all(&s), &ball);
    let first = j[0][0][0];
    for (tj, tw) in j.iter().zip(w.iter()) {
        for k in 0..3 {
            assert_eq!(tj[k][0], first);
            assert!((tw[k][0] - 1.0).abs() < 1e-6);
        }
    }
}

#[test]
fn a_heel_below_the_ankle_goes_with_the_foot() {
    let s = Skeleton::new(
        "leg".into(),
        vec![
            bone("Shin", (0.0, 0.5, 0.0), (0.0, 0.1, 0.0), None),
            bone("Foot", (0.0, 0.1, 0.0), (0.0, 0.02, 0.15), Some("Shin")),
        ],
        None,
    )
    .unwrap();
    let mut tris = tube(Vec3::new(0.0, 0.52, 0.0), Vec3::new(0.0, 0.06, 0.0), 0.04, 10, 12);
    tris.extend(tube(Vec3::new(0.0, 0.03, -0.05), Vec3::new(0.0, 0.03, 0.18), 0.03, 10, 10));
    let (j, w) = auto_skin_triangles(&s, &[0, 1], &tris);
    // The sole under the ankle: points well below the ankle (y < 0.02) are mostly the foot's.
    let mut seen = 0;
    for (ti, t) in tris.iter().enumerate() {
        for k in 0..3 {
            if t.v[k].y < 0.02 && t.v[k].z.abs() < 0.03 {
                let foot: f32 = (0..4).filter(|&q| j[ti][k][q] == 1).map(|q| w[ti][k][q]).sum();
                assert!(foot > 0.6, "heel point {:?} only {foot} on the foot", t.v[k]);
                seen += 1;
            }
        }
    }
    assert!(seen > 0);
}

#[test]
fn welding_and_pieces() {
    let mut tris = tube(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), 0.1, 8, 4);
    tris.extend(tube(Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 1.0, 0.0), 0.1, 8, 4));
    let w = weld(&tris);
    let (_, n) = components(w.verts.len(), &edges(&w));
    assert_eq!(n, 2);
}

fn biped() -> Skeleton {
    let mut b = vec![
        bone("Root", (0.0, 0.0, 0.0), (0.0, 0.0, 0.1), None),
        bone("Hips", (0.0, 0.95, 0.0), (0.0, 1.05, 0.0), Some("Root")),
        bone("Chest", (0.0, 1.05, 0.0), (0.0, 1.45, 0.0), Some("Hips")),
    ];
    for (s, x) in [("Left", 1.0), ("Right", -1.0)] {
        b.push(bone(&format!("{s}UpperLeg"), (0.09 * x, 0.92, 0.0), (0.09 * x, 0.5, 0.02), Some("Hips")));
        b.push(bone(&format!("{s}LowerLeg"), (0.09 * x, 0.5, 0.02), (0.09 * x, 0.08, -0.02), Some(&format!("{s}UpperLeg"))));
        b.push(bone(&format!("{s}Foot"), (0.09 * x, 0.08, -0.02), (0.09 * x, 0.02, 0.12), Some(&format!("{s}LowerLeg"))));
        b.push(bone(&format!("{s}UpperArm"), (0.2 * x, 1.42, 0.0), (0.2 * x, 1.15, -0.02), Some("Chest")));
        b.push(bone(&format!("{s}LowerArm"), (0.2 * x, 1.15, -0.02), (0.2 * x, 0.9, 0.0), Some(&format!("{s}UpperArm"))));
        b.push(bone(&format!("{s}Hand"), (0.2 * x, 0.9, 0.0), (0.2 * x, 0.8, 0.0), Some(&format!("{s}LowerArm"))));
    }
    Skeleton::new("b".into(), b, None).unwrap()
}

#[test]
fn anatomy_finds_feet_hands_and_torso() {
    let s = biped();
    let an = anatomy(&s);
    let names = |v: &[usize]| v.iter().map(|&i| s.bones[i].name.clone()).collect::<Vec<_>>();
    let feet = names(&an.feet);
    assert!(feet.contains(&"LeftFoot".to_string()) && feet.contains(&"RightFoot".to_string()), "{feet:?}");
    let hands = names(&an.hands);
    assert!(hands.contains(&"LeftHand".to_string()) && hands.contains(&"RightHand".to_string()), "{hands:?}");
    let torso = names(&an.torso);
    assert!(torso.contains(&"Hips".to_string()), "{torso:?}");
    assert!(!torso.iter().any(|n| n.contains("Leg") || n.contains("Arm")), "{torso:?}");
}

#[test]
fn ground_fit_moves_each_key_onto_the_ground() {
    use crate::math::{Anchor, Color};
    use crate::rig::compute_part_skin_data;
    use crate::rig::SkinBinding;
    use crate::scene::Part;
    // A box on one bone, its bottom 0.1 m up; a key that lowers the root 0.3 m and one that raises
    // it 0.4 m: after the fit every key's lowest point is at the clearance.
    let s = Skeleton::new("s".into(), vec![bone("Root", (0.0, 0.0, 0.0), (0.0, 0.5, 0.0), None)], None).unwrap();
    let part = Part::new_box(0.2, 0.5, 0.2, Color::parse("#808080").unwrap(), None, Some("m".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.1, 0.0));
    let mut pm = part.build_mesh("m".into(), "m".into());
    pm.skin_data = Some(compute_part_skin_data(&s, 0, &SkinBinding::OnBone("Root".into()), &pm.triangles).unwrap());
    let mut down = Pose::default();
    down.moves.insert("Root".into(), Vec3::new(0.0, -0.3, 0.0));
    let mut up = Pose::default();
    up.moves.insert("Root".into(), Vec3::new(0.0, 0.4, 0.0));
    up.rotations.insert("Root".into(), Quat::IDENTITY);
    let mut clip = Clip::new("sit".into(), 1.0, vec![(0.0, down), (1.0, up)], false).unwrap();
    clip.ground_fit = true;
    let fitted = crate::rig_ground::fit_clips(&[clip.clone()], &[pm], &[s.clone()]);
    for (_, pose) in &fitted[0].keys {
        let y = pose.root_move(&s).y;
        assert!((y - (crate::rig_ground::GROUND_FIT_CLEARANCE_M - 0.1)).abs() < 1e-6, "root at {y}");
    }
    // A clip not marked is left as it was.
    clip.ground_fit = false;
    let same = crate::rig_ground::fit_clips(&[clip.clone()], &[], &[s]);
    assert_eq!(same[0], clip);
}
