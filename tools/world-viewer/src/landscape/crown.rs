//! The outermost vertices of a skin, joint by joint: the few that say how far a posed body
//! reaches, whatever the body and however it is posed, without skinning it again.
use glam::{Affine3A, Mat4, Vec3};
use gw_assets::skin::Skin;

/// A kept vertex in the bind pose, with the joints that move it and how much each does.
struct Point {
    at: Vec3,
    joints: [usize; 4],
    count: usize,
    weights: [f32; 4],
}

/// The kept vertices.
pub struct Crown(Vec<Point>);

impl Crown {
    /// Each joint keeps, of the vertices it moves the most, the outermost along the axes, the
    /// edges and the corners of a cube. A spread wing's tip can reach a few centimetres past
    /// what is kept.
    pub fn of(skin: &Skin) -> Self {
        Self::among(skin, |_| true)
    }

    /// As `of`, of the vertices whose strongest joint `keep` takes, by its number.
    pub fn among(skin: &Skin, keep: impl Fn(usize) -> bool) -> Self {
        let directions: Vec<Vec3> = (0..27)
            .filter(|&i| i != 13)
            .map(|i| Vec3::new((i % 3) as f32 - 1., (i / 3 % 3) as f32 - 1., (i / 9) as f32 - 1.).normalize())
            .collect();
        let mut far: Vec<[(f32, usize); 26]> = vec![[(f32::NEG_INFINITY, usize::MAX); 26]; skin.joint_names().len()];
        for (at, v) in skin.vertices.iter().enumerate() {
            let p = Vec3::from_slice(&v[0]);
            let Some((joint, weight)) = v[2].iter().zip(&v[3]).max_by(|a, b| a.1.total_cmp(b.1)) else { continue };
            let Some(far) = far.get_mut(*joint as usize).filter(|_| *weight > 0. && p.is_finite() && keep(*joint as usize)) else { continue };
            for (kept, way) in far.iter_mut().zip(&directions) {
                let reach = p.dot(*way);
                if reach > kept.0 {
                    *kept = (reach, at);
                }
            }
        }
        let mut kept: Vec<usize> = far.into_iter().flatten().map(|k| k.1).filter(|&at| at != usize::MAX).collect();
        kept.sort_unstable();
        kept.dedup();
        Self(kept.into_iter().map(|at| {
            let v = &skin.vertices[at];
            let mut point = Point { at: Vec3::from_slice(&v[0]), joints: [0; 4], weights: [0.; 4], count: 0 };
            for (&joint, &weight) in v[2].iter().zip(&v[3]) {
                if weight > 0. {
                    point.joints[point.count] = joint as usize;
                    point.weights[point.count] = weight;
                    point.count += 1;
                }
            }
            point
        }).collect())
    }

    /// Where those points are when the body is drawn in `palette` at `place`, each moved by all
    /// its joints as the drawing moves it: a vertex between two joints is not where either alone
    /// would take it (a folded wing).
    pub fn posed(&self, palette: &[Mat4], place: &Affine3A) -> Vec<Vec3> {
        let mut points = Vec::with_capacity(self.0.len());
        self.posed_into(palette, place, &mut points);
        points
    }

    pub fn posed_into(&self, palette: &[Mat4], place: &Affine3A, points: &mut Vec<Vec3>) {
        points.clear();
        points.extend(self.0.iter()
            .filter_map(|point| {
                let (mut sum, mut all) = (Vec3::ZERO, 0.);
                for (&joint, &weight) in point.joints[..point.count].iter().zip(&point.weights) {
                    if let Some(bone) = palette.get(joint) {
                        sum += bone.transform_point3(point.at) * weight;
                        all += weight;
                    }
                }
                (all > 0.).then(|| place.transform_point3(sum / all))
            }));
    }
}
