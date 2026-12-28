//! Biped ground adaptation for a sampled pose. The height query accepts
//! model-space X/Z and returns support relative to the nominal sole plane.
use super::*;
use glam::Vec2;

#[derive(Clone, Copy)]
pub struct Leg<'a> {
    pub joints: [&'a str; 3],
    pub pole: Vec3,
}

#[derive(Clone, Copy)]
pub struct Stance<'a> {
    pub legs: [Leg<'a>; 2],
    /// Ignore cliffs, unsupported feet and obstacles taller than this step.
    pub max_step: f32,
    /// Half-width for local slope sampling. Zero keeps soles horizontal.
    pub probe: f32,
}

impl Stance<'_> {
    pub(super) fn tilt(&self, p: Vec2, h: f32, mut floor: impl FnMut(Vec2) -> Option<f32>) -> Quat {
        if self.probe <= 0. {
            return Quat::IDENTITY;
        }
        let mut grade = |axis: Vec2| {
            let a = floor(p + axis * self.probe)?;
            let b = floor(p - axis * self.probe)?;
            let d = (a - b) / (2. * self.probe);
            // A discontinuity under the shoe is a stair edge, not a slope.
            (d.abs() <= 0.75 && (a + b - 2. * h).abs() <= 0.015).then_some(d)
        };
        match (grade(Vec2::X), grade(Vec2::Y)) {
            (Some(dx), Some(dz)) => {
                Quat::from_rotation_arc(Vec3::Y, Vec3::new(-dx, 1., -dz).normalize())
            }
            _ => Quat::IDENTITY,
        }
    }
}

impl Skin {
    /// Return the vertical instance adjustment, in model units. Keep the
    /// original palette on failure. A flat surface preserves authored motion.
    pub fn plant(
        &self,
        pose: &mut [Mat4],
        stance: Stance<'_>,
        weight: f32,
        mut floor: impl FnMut(Vec2) -> Option<f32>,
    ) -> Result<f32, String> {
        if !(0.0..=1.).contains(&weight)
            || !stance.max_step.is_finite()
            || stance.max_step <= 0.
            || !stance.probe.is_finite()
            || stance.probe < 0.
        {
            return Err("invalid stance".into());
        }
        if weight == 0. {
            return Ok(0.);
        }
        let mut offsets = [0.; 2];
        let mut points = [Vec3::ZERO; 2];
        let mut tilt = [Quat::IDENTITY; 2];
        for (i, leg) in stance.legs.iter().enumerate() {
            let point = self.joint_position(pose, leg.joints[2])?;
            let at = Vec2::new(point.x, point.z);
            let Some(h) = floor(at).filter(|h| h.abs() <= stance.max_step) else {
                return Ok(0.);
            };
            offsets[i] = h;
            points[i] = point;
            tilt[i] = stance.tilt(at, h, &mut floor);
        }
        let shift = offsets[0].min(offsets[1]);
        if (offsets[0] - offsets[1]).abs() > stance.max_step {
            return Ok(0.);
        }
        if offsets[0] == offsets[1] && tilt == [Quat::IDENTITY; 2] {
            return Ok(shift * weight);
        }
        let mut adapted = pose.to_vec();
        for (i, leg) in stance.legs.iter().enumerate() {
            let delta = (offsets[i] - shift) * weight;
            if delta > 0.00001 {
                let target = points[i] + Vec3::Y * delta;
                let reached = self.reach(&mut adapted, leg.joints, target, leg.pole, 1.)?;
                if reached.distance(target) > 0.002 {
                    return Ok(0.);
                }
            }
            let tip = self.unique(leg.joints[2])?;
            let (_, rotation, _) = pose[tip].to_scale_rotation_translation();
            self.orient(
                &mut adapted,
                leg.joints[2],
                Quat::IDENTITY.slerp(tilt[i], weight) * rotation.normalize(),
                1.,
            )?;
        }
        pose.copy_from_slice(&adapted);
        Ok(shift * weight)
    }
}

#[test]
fn stair_blend_preserves_bones_and_bad_second_leg_rolls_back() {
    let mut rig = Skin::default();
    let legs = [
        Leg {
            joints: ["a", "b", "c"],
            pole: Vec3::Z,
        },
        Leg {
            joints: ["d", "e", "f"],
            pole: Vec3::Z,
        },
    ];
    for (i, leg) in legs.iter().enumerate() {
        for (n, name) in leg.joints.iter().enumerate() {
            let pivot = Vec3::new(i as f32 - 0.5, 1. - 0.5 * n as f32, 0.);
            rig.joints.push(Joint {
                name: name.to_string(),
                pivot,
                bind: Mat4::from_translation(pivot),
                parent: if n == 0 { None } else { Some(i * 3 + n - 1) },
            });
        }
    }
    let stance = Stance {
        legs,
        max_step: 0.3,
        probe: 0.04,
    };
    let bind = rig.matrices(|_| Quat::IDENTITY);
    let floor = |p: Vec2| Some(if p.x < 0. { 0.15 } else { -0.1 });
    for blend in [0., 0.25, 0.5, 0.75, 1.] {
        let mut pose = bind.clone();
        let shift = rig.plant(&mut pose, stance, blend, floor).unwrap();
        assert!((shift + 0.1 * blend).abs() < 0.0001);
        let point = |name| rig.joint_position(&pose, name).unwrap();
        assert!((point("c").y + shift - 0.15 * blend).abs() < 0.0001);
        assert!((point("a").distance(point("b")) - 0.5).abs() < 0.0001);
        assert!((point("c").distance(point("b")) - 0.5).abs() < 0.0001);
    }
    let mut pose = bind.clone();
    let mut bad = stance;
    bad.legs[1].joints[0] = "missing";
    assert!(
        rig.plant(&mut pose, bad, 1., |p| Some(-floor(p).unwrap()))
            .is_err()
    );
    assert_eq!(pose, bind);
    assert_eq!(
        rig.plant(&mut pose, stance, 1., |p| Some(p.x.signum() * 0.25))
            .unwrap(),
        0.
    );
    let walk = WalkCycle {
        phase: 0.3,
        direction: Vec2::Y,
        cycle: 1.6,
        clearance: 0.14,
        weight: 1.,
    };
    for height in [None, Some(f32::NAN), Some(1.)] {
        let missing = |p: Vec2| if p.x < 0. { Some(0.) } else { height };
        assert!(
            rig.walk_cycle(&mut pose, stance, walk, missing)
                .unwrap()
                .is_none()
        );
        assert_eq!(pose, bind);
    }
    assert!(rig.walk_cycle(&mut pose, bad, walk, |_| Some(0.)).is_err());
    let unreachable = WalkCycle {
        cycle: 18.,
        phase: std::f32::consts::FRAC_PI_2,
        ..walk
    };
    assert!(
        rig.walk_cycle(&mut pose, stance, unreachable, |_| Some(0.))
            .unwrap()
            .is_none()
    );
    assert_eq!(pose, bind);
}
