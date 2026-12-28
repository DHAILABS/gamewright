//! Local-pose trees with optional subtree masks and unwrapped translation.
use super::*;
type Pose = Vec<(Vec3, Quat, Vec3)>;
pub enum Tree<'a> {
    Sample {
        clip: &'a Clip,
        seconds: f32,
        mode: Playback,
    },
    Blend {
        base: &'a Tree<'a>,
        layer: &'a Tree<'a>,
        weight: f32,
        subtree: Option<&'a str>,
        additive: bool,
    },
}
pub struct Frame {
    pub palette: Vec<Mat4>,
    /// Translation relative to rest in the chosen root's parent frame.
    pub travel: Vec3,
}
impl Tree<'_> {
    pub fn sample(&self, rig: &Skin, root: Option<&str>) -> Result<Frame, String> {
        let root = root.map(|s| rig.unique(s)).transpose()?;
        let mut budget = 256;
        let (clip, pose, travel) = self.evaluate(rig, root, &mut budget)?;
        let palette = clip.transforms(&pose);
        if !travel.is_finite() || palette.iter().any(|m| !m.is_finite()) {
            return Err("invalid blended transform".into());
        }
        Ok(Frame { palette, travel })
    }
    fn evaluate(
        &self,
        rig: &Skin,
        root: Option<usize>,
        budget: &mut u32,
    ) -> Result<(&Clip, Pose, Vec3), String> {
        *budget = budget.checked_sub(1).ok_or("blend tree too large")?;
        match *self {
            Self::Sample {
                clip,
                seconds,
                mode,
            } => {
                if !seconds.is_finite() || seconds < 0. || clip.palette.len() != rig.joints.len() {
                    return Err("invalid clip sample or rig".into());
                }
                let (time, loops) = if mode == Playback::Loop && clip.duration > 0. {
                    (
                        seconds.rem_euclid(clip.duration),
                        (seconds / clip.duration).floor(),
                    )
                } else {
                    (seconds.min(clip.duration), 0.)
                };
                let mut pose = clip.at(time);
                let mut delta = Vec3::ZERO;
                if let Some(i) = root {
                    let node = clip.palette[i].0;
                    delta = pose[node].0 - clip.rest[node].0;
                    if loops > 0. {
                        delta += loops * (clip.at(clip.duration)[node].0 - clip.at(0.)[node].0)
                    }
                    pose[node].0 = clip.rest[node].0;
                }
                Ok((clip, pose, delta))
            }
            Self::Blend {
                base,
                layer,
                weight: w,
                subtree,
                additive,
            } => {
                if !(0. ..=1.).contains(&w) {
                    return Err("invalid layer weight".into());
                }
                let (a, mut pose, mut travel) = base.evaluate(rig, root, budget)?;
                let (b, other, motion) = layer.evaluate(rig, root, budget)?;
                if a.nodes != b.nodes || a.palette != b.palette || a.rest != b.rest {
                    return Err("incompatible rigs".into());
                }
                let start = subtree
                    .map(|name| rig.unique(name).map(|i| a.palette[i].0))
                    .transpose()?;
                let mut mask = vec![start.is_none(); pose.len()];
                for &(i, parent) in &a.nodes {
                    mask[i] =
                        start.is_none() || start == Some(i) || parent.is_some_and(|p| mask[p]);
                    if !mask[i] {
                        continue;
                    }
                    let (t, r, s) = &mut pose[i];
                    let (x, q, y) = other[i];
                    if additive {
                        let (u, v, z) = a.rest[i];
                        *t += (x - u) * w;
                        *r = (*r * Quat::IDENTITY.slerp((v.inverse() * q).normalize(), w))
                            .normalize();
                        *s += (y - z) * w;
                    } else {
                        *t = t.lerp(x, w);
                        *r = r.normalize().slerp(q.normalize(), w);
                        *s = s.lerp(y, w);
                    }
                }
                if root.is_some_and(|i| mask[a.palette[i].0]) {
                    travel = if additive {
                        travel + motion * w
                    } else {
                        travel.lerp(motion, w)
                    };
                }
                Ok((a, pose, travel))
            }
        }
    }
}
impl Skin {
    /// Model transform for an external prop after layers, fitting and IK.
    pub fn socket(&self, palette: &[Mat4], joint: &str, offset: Mat4) -> Result<Mat4, String> {
        let i = self.unique(joint)?;
        if palette.len() != self.joints.len() {
            return Err("palette size mismatch".into());
        }
        let m = palette[i] * self.joints[i].bind * offset;
        if !m.is_finite() {
            return Err("invalid socket".into());
        }
        Ok(m)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn masked_layer_tracks_prop_without_double_motion() {
        let mut rig = Skin::default();
        for (name, parent, pivot) in [("root", None, Vec3::ZERO), ("hand", Some(0), Vec3::Y)] {
            rig.joints.push(Joint {
                name: name.into(),
                parent,
                pivot,
                bind: Mat4::from_translation(pivot),
            });
        }
        let clip = Clip {
            duration: 1.,
            nodes: vec![(0, None), (1, Some(0))],
            rest: vec![
                (Vec3::ZERO, Quat::IDENTITY, Vec3::ONE),
                (Vec3::Y, Quat::IDENTITY, Vec3::ONE),
            ],
            tracks: vec![Track {
                node: 0,
                times: vec![0., 1.],
                values: Values::Translation(vec![Vec3::ZERO, Vec3::X]),
                linear: true,
            }],
            palette: vec![(0, Mat4::IDENTITY), (1, Mat4::from_translation(-Vec3::Y))],
        };
        let mut lift = clip.clone();
        lift.tracks.push(Track {
            node: 1,
            times: vec![0., 1.],
            values: Values::Translation(vec![Vec3::Y, Vec3::Y * 3.]),
            linear: true,
        });
        let run = Tree::Sample {
            clip: &clip,
            seconds: 2.25,
            mode: Playback::Loop,
        };
        let reach = Tree::Sample {
            clip: &lift,
            seconds: 1.1,
            mode: Playback::Once,
        };
        for additive in [false, true] {
            let upper = Tree::Blend {
                base: &run,
                layer: &reach,
                weight: 0.5,
                subtree: Some("hand"),
                additive,
            };
            let frame = upper.sample(&rig, Some("root")).unwrap();
            assert_eq!(frame.travel, 2.25 * Vec3::X);
            assert_eq!(
                rig.socket(&frame.palette, "hand", Mat4::IDENTITY)
                    .unwrap()
                    .transform_point3(Vec3::ZERO),
                Vec3::Y * 2.
            );
            assert!(upper.sample(&rig, Some("unknown")).is_err());
        }
    }
}
