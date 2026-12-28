//! Parent-local retargeting, blend trees and a position-based full body solve.
pub mod humanoid;
use glam::{Quat, Vec3};
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bone {
    pub offset: Vec3,
    pub spin: Quat,
}
pub type Pose = Vec<Bone>;
impl Bone {
    fn valid(self) -> bool {
        self.offset.is_finite() && self.spin.is_normalized()
    }
    pub fn mix(self, other: Self, w: f32) -> Self {
        Self {
            offset: self.offset.lerp(other.offset, w),
            spin: self.spin.slerp(other.spin, w).normalize(),
        }
    }
}
/// One entry per destination joint. Unmapped joints retain their rest pose.
pub fn retarget(
    rest: &[Bone],
    sample: &[Bone],
    dest: &[Bone],
    map: &[Option<usize>],
    stride: f32,
) -> Option<Pose> {
    if map.len() != dest.len()
        || rest.len() != sample.len()
        || !stride.is_finite()
        || stride <= 0.
        || !rest.iter().chain(sample).chain(dest).all(|x| x.valid())
    {
        return None;
    }
    dest.iter()
        .zip(map)
        .enumerate()
        .map(|(i, (&d, m))| {
            let Some(j) = *m else { return Some(d) };
            let a = *rest.get(j)?;
            let change = d.spin * a.spin.inverse();
            let scale = if i == 0 {
                stride
            } else {
                d.offset.length() / a.offset.length().max(1e-6)
            };
            let out = Bone {
                offset: d.offset + change * (sample[j].offset - a.offset) * scale,
                spin: (change * sample[j].spin).normalize(),
            };
            out.valid().then_some(out)
        })
        .collect()
}
/// A postorder graph can reuse an intermediate blend in multiple branches.
pub enum Node {
    Clip(usize),
    Mix {
        a: usize,
        b: usize,
        parameter: usize,
    },
}
pub fn blend(nodes: &[Node], poses: &[Pose], params: &[f32]) -> Option<Pose> {
    let mut out: Vec<Pose> = vec![];
    for n in nodes {
        let p = match *n {
            Node::Clip(i) => poses.get(i)?.clone(),
            Node::Mix { a, b, parameter } => {
                let w = params.get(parameter)?.clamp(0., 1.);
                let (a, b) = (out.get(a)?, out.get(b)?);
                if !w.is_finite() || a.len() != b.len() {
                    return None;
                }
                a.iter().zip(b).map(|(x, y)| x.mix(*y, w)).collect()
            }
        };
        if p.is_empty() || !p.iter().all(|x| x.valid()) {
            return None;
        }
        out.push(p)
    }
    out.pop()
}
/// A tree of distance constraints. Pin feet, pelvis, hands or props in world
/// space. Recover from a physics pose by increasing animation weight over time.
pub fn solve(
    parents: &[usize],
    bind: &[Vec3],
    physics: &[Vec3],
    animation: &[Vec3],
    weight: f32,
    pins: &[(usize, Vec3)],
) -> Option<Vec<Vec3>> {
    let n = parents.len();
    if n == 0
        || parents[0] != 0
        || [bind, physics, animation]
            .iter()
            .any(|p| p.len() != n || p.iter().any(|v| !v.is_finite()))
        || !weight.is_finite()
    {
        return None;
    }
    let mut points: Vec<_> = physics
        .iter()
        .zip(animation)
        .map(|(a, b)| a.lerp(*b, weight.clamp(0., 1.)))
        .collect();
    let mut free = vec![1.; n];
    for &(i, p) in pins {
        if i >= n || !p.is_finite() || free[i] == 0. {
            return None;
        }
        free[i] = 0.;
        points[i] = p
    }
    let mut constraints = vec![];
    for i in 1..n {
        let j = parents[i];
        if j >= i {
            return None;
        }
        let d = bind[i] - bind[j];
        let len = d.length();
        if len <= 1e-6 || !len.is_finite() {
            return None;
        }
        constraints.push((i, j, len, d / len))
    }
    for _ in 0..24 {
        for &(i, j, len, axis) in &constraints {
            let w = free[i] + free[j];
            if w == 0. {
                continue;
            }
            let d = points[i] - points[j];
            let shift = (d - d.try_normalize().unwrap_or(axis) * len) / w;
            points[i] -= shift * free[i];
            points[j] += shift * free[j]
        }
    }
    points.iter().all(|p| p.is_finite()).then_some(points)
}
#[test]
fn retarget_and_recover_with_feet_fixed() {
    let a = Bone {
        offset: Vec3::ZERO,
        spin: Quat::IDENTITY,
    };
    let b = Bone {
        offset: Vec3::X,
        spin: Quat::from_rotation_z(1.),
    };
    let r = retarget(&[a], &[b], &[a], &[Some(0)], 2.).unwrap();
    let p = blend(
        &[
            Node::Clip(0),
            Node::Clip(1),
            Node::Mix {
                a: 0,
                b: 1,
                parameter: 0,
            },
        ],
        &[vec![a], r],
        &[0.5],
    )
    .unwrap();
    assert_eq!(p[0].offset, b.offset);
    let bind = [Vec3::Y, Vec3::X, -Vec3::X, Vec3::Y * 2.];
    for i in 0..=20 {
        let p = solve(
            &[0, 0, 0, 0],
            &bind,
            &[Vec3::ZERO; 4],
            &bind,
            i as f32 / 20.,
            &[(1, Vec3::X), (2, -Vec3::X)],
        )
        .unwrap();
        assert_eq!(p[1], Vec3::X);
        assert!((p[0].distance(p[3]) - 1.).abs() < 0.002);
    }
}
