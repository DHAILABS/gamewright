//! Distance-driven alternating foot contacts for an upright biped.
//! X/Z in model space, +Y up. The phase advances TAU per full stride.
use super::*;
use glam::Vec2;
use std::f32::consts::{FRAC_PI_2, PI};

#[derive(Clone, Copy, Debug)]
pub struct WalkCycle {
    pub phase: f32,
    pub direction: Vec2,
    pub cycle: f32,
    pub clearance: f32,
    pub weight: f32,
}

impl WalkCycle {
    /// Offset from the bind ankle. During contact the ankle retreats exactly
    /// one metre for a metre of forward travel at full weight. The cubic
    /// return matches the contact velocity at both ends of the swing.
    fn step(self, side: f32) -> Vec3 {
        let (s, c) = self.phase.sin_cos();
        let a = (s * side).atan2(c.abs());
        let t = (a + FRAC_PI_2) / PI;
        let (distance, height) = if c * side > 0. {
            let progress = t * t * (3. - 2. * t) - t * (1. - t) * (1. - 2. * t);
            ((progress - 0.5) * 0.5 * self.cycle, self.clearance * c * c)
        } else {
            (a * self.cycle / (2. * PI), 0.)
        };
        let xz = self.direction.clamp_length_max(1.) * distance;
        Vec3::new(xz.x, height, xz.y) * self.weight
    }
}

impl Skin {
    /// Align both legs with terrain and return a pelvis offset for the
    /// instance. Unreachable, missing or unsafe ground returns None and
    /// leaves the palette untouched so the caller can retain the source pose.
    pub fn walk_cycle(
        &self,
        pose: &mut [Mat4],
        stance: Stance<'_>,
        walk: WalkCycle,
        mut floor: impl FnMut(Vec2) -> Option<f32>,
    ) -> Result<Option<f32>, String> {
        if !walk.phase.is_finite()
            || !walk.direction.is_finite()
            || !walk.cycle.is_finite()
            || walk.cycle <= 0.
            || !walk.clearance.is_finite()
            || walk.clearance < 0.
            || !(0.0..=1.).contains(&walk.weight)
            || !stance.max_step.is_finite()
            || stance.max_step <= 0.
            || !stance.probe.is_finite()
            || stance.probe < 0.
        {
            return Err("invalid walk cycle".into());
        }
        let mut targets = [Vec3::ZERO; 2];
        let mut normals = [Quat::IDENTITY; 2];
        let mut levels = [0.; 2];
        let mut shift = f32::INFINITY;
        for (i, leg) in stance.legs.iter().enumerate() {
            let [upper, lower, foot] = leg.joints;
            let hip = self.joint_position(pose, upper)?;
            let knee = self.joint_position(pose, lower)?;
            let ankle = self.joint_position(pose, foot)?;
            let reach = hip.distance(knee) + knee.distance(ankle);
            let side = if i == 0 { 1. } else { -1. };
            let step = walk.step(side);
            let bind = self.bind_position(foot)?;
            let mut goal = bind + step;
            let p = Vec2::new(goal.x, goal.z);
            let Some(h) = floor(p).filter(|x| x.abs() <= stance.max_step) else {
                return Ok(None);
            };
            levels[i] = h;
            goal.y += h;
            // At constant velocity these two world-space contact points
            // are fixed throughout the swing. Interpolate the ground under
            // them and preserve clearance over intervening obstacles.
            if step.y > 0. {
                let a = (walk.phase.sin() * side).atan2(walk.phase.cos().abs());
                let t = (a + FRAC_PI_2) / PI;
                let start = Vec2::new(bind.x, bind.z);
                let delta = walk.direction.clamp_length_max(1.) * walk.cycle * walk.weight;
                let before = start - delta * (0.25 + 0.5 * t);
                let after = before + delta;
                if let (Some(a), Some(b)) = (floor(before), floor(after))
                    && a.abs() <= stance.max_step
                    && b.abs() <= stance.max_step
                    && (b - a).abs() <= stance.max_step
                {
                    let predicted = a + (b - a) * t * t * (3. - 2. * t);
                    goal.y = bind.y + (predicted + step.y).max(h);
                }
            }
            let lateral = (goal - hip).with_y(0.).length_squared();
            if lateral >= reach * reach {
                return Ok(None);
            }
            // Even the straighter knee must stay within reach at heel strike.
            let limit = goal.y - hip.y + (reach * reach - lateral).sqrt();
            shift = shift.min(limit).min(goal.y - bind.y);
            targets[i] = goal;
            normals[i] = stance.tilt(p, h, &mut floor);
        }
        if (levels[0] - levels[1]).abs() > stance.max_step
            || shift < levels[0].min(levels[1]) - stance.max_step
        {
            return Ok(None);
        }
        let mut out = pose.to_vec();
        for (i, leg) in stance.legs.iter().enumerate() {
            let target = targets[i] - Vec3::Y * shift;
            let reached = self.reach(&mut out, leg.joints, target, leg.pole, 1.)?;
            if reached.distance(target) > 0.002 {
                return Ok(None);
            }
            self.orient(&mut out, leg.joints[2], normals[i], 1.)?;
        }
        pose.copy_from_slice(&out);
        Ok(Some(shift))
    }
}

#[test]
fn contact_velocity_and_phase_wrap() {
    let base = WalkCycle {
        phase: 0.,
        direction: Vec2::new(0.6, 0.8),
        cycle: 1.82,
        clearance: 0.13,
        weight: 1.,
    };
    for side in [-1., 1.] {
        for i in 0..720 {
            let phase = i as f32 * PI / 180.;
            let p = |phase| (WalkCycle { phase, ..base }).step(side);
            let delta = p(phase + 0.001) - p(phase);
            let v = delta / 0.001;
            if phase.cos() * side <= -0.002 {
                let expected = base.direction * (-base.cycle / (2. * PI));
                assert!(Vec2::new(v.x, v.z).distance(expected) < 0.0015);
                assert_eq!(v.y, 0.);
            }
            assert!(p(phase).distance(p(phase + 2. * PI)) < 0.00001);
            assert!(v.length() < 1.);
        }
    }
}
