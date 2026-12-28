//! Animation controls in model space. Shape and fit the rig before applying constraints.
use super::{
    blend::{Frame, Tree},
    *,
};
use glam::Vec2;
use std::collections::BTreeMap;

/// A rectangular 2D blend space sampled at a common unwrapped cycle phase.
/// Corners are lower left, lower right, upper left, upper right.
pub struct Space<'a>(pub [&'a Clip; 4]);
impl Space<'_> {
    pub fn sample(
        &self,
        rig: &Skin,
        phase: f32,
        axis: Vec2,
        root: Option<&str>,
    ) -> Result<Frame, String> {
        if !axis.is_finite() || !phase.is_finite() || phase < 0. {
            return Err("invalid blend coordinate".into());
        }
        let axis = axis.clamp(Vec2::ZERO, Vec2::ONE);
        let clips = self.0.map(|clip| Tree::Sample {
            clip,
            seconds: phase * clip.duration(),
            mode: Playback::Loop,
        });
        let lower = Tree::Blend {
            base: &clips[0],
            layer: &clips[1],
            weight: axis.x,
            subtree: None,
            additive: false,
        };
        let upper = Tree::Blend {
            base: &clips[2],
            layer: &clips[3],
            weight: axis.x,
            subtree: None,
            additive: false,
        };
        Tree::Blend {
            base: &lower,
            layer: &upper,
            weight: axis.y,
            subtree: None,
            additive: false,
        }
        .sample(rig, root)
    }
}
/// Named transitions, including automatic exits from one-shots.
pub struct Graph<K, E> {
    player: Player<K>,
    edges: BTreeMap<(K, Option<E>), (K, f32)>,
}
impl<K: Ord + Copy, E: Ord + Copy> Graph<K, E> {
    pub fn new(player: Player<K>) -> Self {
        Self {
            player,
            edges: BTreeMap::new(),
        }
    }
    pub fn player(&self) -> &Player<K> {
        &self.player
    }
    pub fn connect(&mut self, from: K, event: Option<E>, to: K, fade: f32) -> Result<(), String> {
        if !self.player.contains(from)
            || !self.player.contains(to)
            || !fade.is_finite()
            || fade < 0.
            || self.edges.contains_key(&(from, event))
        {
            return Err("invalid or duplicate transition".into());
        }
        self.edges.insert((from, event), (to, fade));
        Ok(())
    }
    fn transition(&mut self, event: Option<E>) -> bool {
        self.edges
            .get(&(self.player.state(), event))
            .is_some_and(|&(to, t)| self.player.play(to, t).is_ok())
    }
    pub fn send(&mut self, event: E) -> bool {
        self.transition(Some(event))
    }
    pub fn advance(&mut self, dt: f32) -> bool {
        if !dt.is_finite() || dt < 0. {
            return false;
        }
        self.player.advance(dt);
        self.player.finished() && self.transition(None)
    }
}

pub enum Constraint<'a> {
    Reach {
        chain: [&'a str; 3],
        target: Vec3,
        pole: Vec3,
        weight: f32,
    },
    Gaze {
        joint: &'a str,
        forward: Vec3,
        target: Vec3,
        weight: f32,
        max_angle: f32,
    },
}
impl Skin {
    /// Apply an ordered list atomically. Later targets see earlier solutions.
    pub fn solve(&self, palette: &mut [Mat4], goals: &[Constraint<'_>]) -> Result<(), String> {
        let mut tmp = palette.to_vec();
        for goal in goals {
            match *goal {
                Constraint::Reach {
                    chain,
                    target,
                    pole,
                    weight,
                } => {
                    self.reach(&mut tmp, chain, target, pole, weight)?;
                }
                Constraint::Gaze {
                    joint,
                    forward,
                    target,
                    weight,
                    max_angle,
                } => {
                    if !(0.0..=std::f32::consts::PI).contains(&max_angle)
                        || !(0.0..=1.).contains(&weight)
                    {
                        return Err("invalid gaze".into());
                    }
                    let aim = (target - self.joint_position(&tmp, joint)?)
                        .try_normalize()
                        .ok_or("invalid target")?;
                    let m = tmp[self.unique(joint)?];
                    if !m.is_finite() || m.determinant() <= 0. {
                        return Err("invalid gaze matrix".into());
                    }
                    let current = m.to_scale_rotation_translation().1.normalize();
                    let facing = (current * forward)
                        .try_normalize()
                        .ok_or("invalid forward")?;
                    let angle = facing.angle_between(aim);
                    let turn = Quat::from_rotation_arc(facing, aim);
                    self.orient(
                        &mut tmp,
                        joint,
                        (turn * current).normalize(),
                        weight * (max_angle / angle.max(1e-6)).min(1.),
                    )?;
                }
            }
        }
        palette.copy_from_slice(&tmp);
        Ok(())
    }
    /// Multiply the vertex colours of an installed part once per unique index,
    /// including hidden triangles. Changes survive subsequent morph updates.
    pub fn dye(&mut self, mesh: &str, tint: Vec3) -> Result<(), String> {
        if !tint.is_finite() || tint.min_element() < 0. || tint.max_element() > 16. {
            return Err("invalid dye".into());
        }
        let range = self.mesh(mesh).ok_or("unknown part")?;
        let mut selected = std::collections::BTreeSet::new();
        for tri in range {
            let start = tri as usize * 3;
            let indices = self
                .indices
                .get(start..start + 3)
                .ok_or("missing triangle")?;
            selected.extend(
                self.hidden
                    .get(&tri)
                    .map_or(indices, |a| a.as_slice())
                    .iter()
                    .copied(),
            );
        }
        if selected.iter().any(|&i| i as usize >= self.vertices.len()) {
            return Err("invalid vertex".into());
        }
        self.at_rest(|skin| {
            for i in selected {
                let v = &mut skin.vertices[i as usize][1];
                for k in 0..3 {
                    v[k] *= tint[k];
                }
            }
            Ok(())
        })
    }
}

/// Caller maps phoneme labels to the model's viseme shape keys.
/// Adjacent intervals overlap through linear attack and release shoulders.
pub struct Phoneme<'a> {
    pub label: &'a str,
    pub start: f32,
    pub end: f32,
}
pub struct Speech<'a> {
    pub mapping: &'a [(&'a str, &'a str)],
    pub sounds: &'a [Phoneme<'a>],
    pub blend: f32,
    /// Shape name, interval and closed-open cycle length in seconds.
    pub blink: Option<(&'a str, f32, f32)>,
}
impl Speech<'_> {
    pub fn sample(&self, skin: &Skin, base: &[f32], time: f32) -> Result<Vec<f32>, String> {
        let mut weights = skin.expression(base, time, &[])?;
        if !self.blend.is_finite() || self.blend <= 0. || time < 0. {
            return Err("invalid speech timing".into());
        }
        let mut mouth = BTreeMap::<usize, f32>::new();
        for sound in self.sounds {
            if !(sound.start >= 0. && sound.end.is_finite() && sound.end > sound.start) {
                return Err("bad phoneme interval".into());
            }
            let shape = self
                .mapping
                .iter()
                .find(|(key, _)| *key == sound.label)
                .ok_or("unknown phoneme")?
                .1;
            let index = skin.morph(shape).ok_or("unknown mouth shape")?;
            let gain =
                (0.5 + (time - sound.start).min(sound.end - time) / self.blend).clamp(0., 1.);
            let value = mouth.entry(index).or_default();
            *value = value.max(gain);
        }
        let total = mouth.values().sum::<f32>().max(1.);
        for (i, value) in mouth {
            weights[i] = weights[i].max(value / total);
        }
        if let Some((name, interval, length)) = self.blink {
            if !(interval.is_finite() && length > 0. && length < interval) {
                return Err("invalid blink cycle".into());
            }
            let i = skin.morph(name).ok_or("unknown lid shape")?;
            let phase = (interval - time.rem_euclid(interval)) / length;
            weights[i] = weights[i].max((1. - (2. * phase - 1.).abs()).max(0.));
        }
        Ok(weights)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dye_blink_and_crossfade() {
        let mut skin = Skin::default();
        skin.append(&shaped_square(serde_json::Value::Null), |_, _| [1.; 3])
            .unwrap();
        let name = skin.meshes[0].0.clone();
        skin.reshape(&[0.5]);
        skin.dye(&name, Vec3::new(0.1, 0.3, 1.)).unwrap();
        skin.reshape(&[]);
        assert!(skin.vertices.iter().all(|v| v[1][0] == 0.1));
        let speech = Speech {
            mapping: &[("AA", "wide"), ("OO", "tall")],
            sounds: &[
                Phoneme {
                    label: "AA",
                    start: 0.,
                    end: 1.,
                },
                Phoneme {
                    label: "OO",
                    start: 1.,
                    end: 2.,
                },
            ],
            blend: 0.2,
            blink: Some(("wide", 3., 0.25)),
        };
        assert_eq!(speech.sample(&skin, &[], 1.).unwrap(), vec![0.5, 0.5]);
        assert_eq!(speech.sample(&skin, &[], 2.875).unwrap(), vec![1., 0.]);
    }
}
