//! Motion matching over sampled clips. Positions and velocities are actor-local.
use glam::{Vec2, Vec3};

#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub clip: u16,
    pub frame: u32,
    pub mode: u8,
    pub speed: Vec2,
    /// Horizontal offset at the prediction horizon in metres.
    pub future: Vec2,
    pub feet: [Vec3; 2],
    pub contacts: [bool; 2],
}
impl Sample {
    fn valid(&self) -> bool {
        self.speed.is_finite() && self.future.is_finite() && self.feet.iter().all(|x| x.is_finite())
    }
}
pub struct Library(Vec<Sample>);
impl Library {
    pub fn new(samples: Vec<Sample>) -> Result<Self, &'static str> {
        if samples.is_empty() || !samples.iter().all(Sample::valid) {
            return Err("empty or invalid motion database");
        }
        Ok(Self(samples))
    }
    /// Prefer a natural continuation on near ties. Mode is a hard filter so a
    /// matching velocity alone cannot turn a swim into a walk.
    pub fn nearest(&self, query: &Sample) -> Option<&Sample> {
        if !query.valid() {
            return None;
        }
        let score = |s: &Sample| {
            let mut d = (s.speed - query.speed).length_squared() * 0.4
                + (s.future - query.future).length_squared() * 2.;
            for i in 0..2 {
                d += (s.feet[i] - query.feet[i]).length_squared() * 4.;
                if s.contacts[i] != query.contacts[i] {
                    d += 0.6;
                }
            }
            if s.clip != query.clip {
                d += 0.09
            } else if s.frame != query.frame {
                d += 0.01
            }
            d
        };
        self.0
            .iter()
            .filter(|s| s.mode == query.mode)
            .min_by(|a, b| score(a).total_cmp(&score(b)))
    }
}
/// Contact locks are in support space. Translate them with moving supports.
/// Clear after teleports or a support change.
#[derive(Default, Clone, Copy, Debug)]
pub struct Plant(Option<Vec3>);
impl Plant {
    pub fn clear(&mut self) {
        self.0 = None
    }
    pub fn place(&mut self, target: Vec3, support: Vec3, contact: bool, reach: f32) -> Vec3 {
        if !contact
            || !target.is_finite()
            || !support.is_finite()
            || !reach.is_finite()
            || reach <= 0.
        {
            self.clear();
            return target;
        }
        let p = self.0.get_or_insert(target - support);
        if (*p + support).distance_squared(target) > reach * reach {
            *p = target - support
        }
        *p + support
    }
}
/// Two-link limb with an explicit preferred bend direction. Returns the joint
/// and the reachable endpoint even if the goal lies outside the limb's reach.
pub fn bend(root: Vec3, goal: Vec3, pole: Vec3, lengths: [f32; 2]) -> Option<[Vec3; 2]> {
    let [a, b] = lengths;
    if !root.is_finite()
        || !goal.is_finite()
        || !pole.is_finite()
        || !a.is_finite()
        || !b.is_finite()
        || a <= 0.
        || b <= 0.
    {
        return None;
    }
    let delta = goal - root;
    let dir = delta.try_normalize().unwrap_or(-Vec3::Y);
    let side = (pole - dir * dir.dot(pole))
        .try_normalize()
        .unwrap_or_else(|| dir.any_orthonormal_vector());
    let dist = delta.length().clamp((a - b).abs(), a + b);
    let along = if dist == 0. {
        0.
    } else {
        (dist * dist + a * a - b * b) / (2. * dist)
    };
    let joint = root + dir * along + side * (a * a - along * along).max(0.).sqrt();
    let end = root + dir * dist;
    (joint.is_finite() && end.is_finite()).then_some([joint, end])
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_support_and_lengths() {
        let mut foot = Plant::default();
        let p = foot.place(Vec3::X, Vec3::ZERO, true, 1.);
        assert_eq!(
            foot.place(Vec3::X * 1.3, Vec3::X * 0.2, true, 1.),
            p + Vec3::X * 0.2
        );
        assert_eq!(foot.place(Vec3::Y, Vec3::ZERO, false, 1.), Vec3::Y);
        for goal in [Vec3::ZERO, Vec3::X, Vec3::Y * 8.] {
            let [k, t] = bend(Vec3::ZERO, goal, Vec3::Y, [0.6, 0.55]).unwrap();
            assert!((k.length() - 0.6).abs() < 0.001 && (t.distance(k) - 0.55).abs() < 0.001);
        }
    }
    #[test]
    fn chooses_pose_for_turn_without_crossing_modes() {
        let a = Sample {
            clip: 1,
            frame: 0,
            mode: 1,
            speed: Vec2::Y,
            future: Vec2::X,
            feet: [Vec3::ZERO; 2],
            contacts: [true, false],
        };
        let b = Sample {
            clip: 2,
            future: Vec2::Y,
            ..a
        };
        let db = Library::new(vec![
            a,
            b,
            Sample {
                mode: 2,
                clip: 3,
                ..b
            },
        ])
        .unwrap();
        assert_eq!(
            db.nearest(&Sample {
                future: Vec2::Y,
                ..a
            })
            .unwrap()
            .clip,
            2
        );
        assert!(db.nearest(&Sample { mode: 4, ..a }).is_none());
    }
}
