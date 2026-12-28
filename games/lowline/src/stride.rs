//! Boot contacts are world-space constraints. A foot stays on its last mark until
//! toe-off, even as the torso advances, leans or turns. One cycle is two steps.
use super::{Mat4, Quat, Vec3, ease, vec3};

pub const PACE: f32 = 1.43;
const RELEASE: f32 = 0.60;
const ANKLE_HEIGHT: f32 = 0.079;
const HEEL: f32 = -0.087;
const TOE: f32 = 0.234;

pub fn angle_delta(to: f32, from: f32) -> f32 {
    (to - from).sin().atan2((to - from).cos())
}

#[derive(Clone, Copy)]
struct Boot {
    mark: Vec3,
    yaw: f32,
    pitch: f32,
    lift: f32,
    push: f32,
    impact: f32,
}

fn neutral(pos: Vec3, yaw: f32, side: f32, speed: f32) -> Vec3 {
    pos + Quat::from_rotation_y(yaw) * vec3(side * (0.118 - 0.037 * speed), 0., 0.021)
}

impl Boot {
    fn new(side: f32) -> Self {
        Self {
            mark: neutral(Vec3::ZERO, 0., side, 0.),
            yaw: side * 0.075,
            pitch: 0.,
            lift: 0.,
            push: 0.,
            impact: 0.,
        }
    }

    fn target(self) -> (Vec3, Quat) {
        // Roll about the end of the rigid sole that is carrying weight.
        let pivot = vec3(0., -ANKLE_HEIGHT, if self.pitch < 0. { HEEL } else { TOE });
        let turn = Quat::from_rotation_y(self.yaw);
        let roll = Quat::from_rotation_x(self.pitch);
        let ankle =
            self.mark + Vec3::Y * (ANKLE_HEIGHT + self.lift) + turn * (pivot - roll * pivot);
        (ankle, turn * roll)
    }
}

pub struct Stride {
    pub phase: f32,
    pub facing: f32,
    boots: [Boot; 2],
}

impl Default for Stride {
    fn default() -> Self {
        Self {
            phase: 0.13,
            facing: 0.,
            boots: [Boot::new(1.), Boot::new(-1.)],
        }
    }
}

impl Stride {
    /// Returns the center and orientation of the new tread on heel strike.
    pub fn tick(&mut self, pos: Vec3, velocity: Vec3) -> Option<(Vec3, f32)> {
        let speed = (velocity.length() / PACE).min(1.);
        let resting = self.boots.iter().enumerate().all(|(i, foot)| {
            foot.mark
                .distance(neutral(pos, self.facing, 1. - i as f32 * 2., 0.))
                < 0.048
                && foot.lift < 0.001
                && foot.pitch.abs() < 0.02
        });
        if speed < 0.01 && resting {
            // Start the next stride at toe-off. Resuming part-way through a
            // swing otherwise forces a very short first step after a pause.
            self.phase = if self.phase < 0.5 { 0.13 } else { 0.63 };
            for foot in &mut self.boots {
                foot.pitch = 0.;
                foot.lift = 0.;
                foot.push = 0.;
                foot.impact = 0.;
            }
            return None;
        }
        let hz = 0.82 + 0.205 * speed;
        let dt = hz / 60.;
        let previous = self.phase;
        self.phase = (self.phase + dt).fract();
        let mut contact = None;
        for (i, foot) in self.boots.iter_mut().enumerate() {
            let side = 1. - 2. * i as f32;
            let phase = (self.phase + i as f32 * 0.5).fract();
            // Finish the final fraction of the swing on the tick crossing zero.
            let strike = phase < (previous + i as f32 * 0.5).fract();
            if phase >= RELEASE || strike {
                let p = if strike { phase + 1. } else { phase };
                let u = (p - RELEASE) / (1. - RELEASE);
                let last = ease(u - dt / (1. - RELEASE));
                let weight = ((ease(u) - last) / (1. - last).max(1e-6)).clamp(0., 1.);
                let landing =
                    neutral(pos, self.facing, side, speed) + velocity * ((1. - p + 0.229) / hz);
                foot.mark = foot.mark.lerp(landing, weight);
                foot.yaw += angle_delta(self.facing + side * 0.075, foot.yaw) * weight;
                let reach = foot.mark.distance(landing);
                let effort = speed.max(foot.push).max((reach * 3.).min(1.));
                // Carry the heel velocity through release, then draw the
                // shin through under the hip before reaching for the road.
                let follow = 1.78 * u * (1. - (u * 5.).min(1.)).powi(2);
                foot.pitch = (0.72 * (1. - ease((u - 0.055) / 0.60)) + follow) * foot.push
                    - 0.235 * speed * ease((u - 0.60) / 0.35);
                foot.lift = effort * (0.045 * ease(u / 0.48) * (1. - ease((u - 0.52) / 0.48)));
                if phase >= RELEASE {
                    continue;
                }
                foot.impact = speed;
                let tread = foot.mark + Quat::from_rotation_y(foot.yaw) * Vec3::Z * 0.074;
                contact = Some((tread, foot.yaw));
            }
            let behind = (pos - foot.mark).dot(Quat::from_rotation_y(foot.yaw) * Vec3::Z);
            foot.push = speed.max((behind * 2.1).clamp(0., 1.));
            let heel_down = 1. - ease(phase / 0.106);
            let heel_up = ((phase - 0.32) / (RELEASE - 0.32)).clamp(0., 1.);
            foot.pitch = -0.235 * foot.impact * heel_down + 0.72 * foot.push * heel_up * heel_up;
            foot.lift = 0.;
        }
        contact
    }

    /// Rebuild the leg chains against the planted feet using the bind lengths.
    /// The cook verifies these indices against Meshwright's named pivots.
    pub fn solve(&self, pose: &mut [Mat4], rest: &[f32]) {
        let bind = |i: usize| Vec3::from_slice(&rest[i * 3..]);
        let hips = pose[2];
        let mut lower = 0.0f32;
        let legs = [(26, 1., self.boots[0]), (49, -1., self.boots[1])].map(|(i, side, boot)| {
            let (ankle, turn) = boot.target();
            let hip = hips.transform_point3(bind(i));
            let thigh = bind(i + 1) - bind(i);
            let shin = bind(i + 2) - bind(i + 1);
            let length = thigh.length() + shin.length() - 0.003;
            let span = (ankle - hip).with_y(0.).length_squared();
            lower = lower.max(hip.y - ankle.y - (length * length - span).max(0.).sqrt());
            (i, side, ankle, turn, hip, thigh, shin)
        });
        // Preserve a slight bend at full extension without stretching the bones.
        let drop = Vec3::Y * lower.min(0.095);
        for m in &mut pose[1..=56] {
            m.w_axis -= drop.extend(0.);
        }
        for (i, side, ankle, turn, hip, thigh, shin) in legs {
            let hip = hip - drop;
            let goal = ankle - hip;
            let axis = goal.normalize();
            let length = goal.length().min(thigh.length() + shin.length());
            let pole = Quat::from_rotation_y(self.facing + side * 0.09) * Vec3::Z;
            let bend = (pole - axis * pole.dot(axis)).normalize_or_zero();
            let along =
                (thigh.length_squared() - shin.length_squared() + length * length) / (2. * length);
            let knee =
                hip + axis * along + bend * (thigh.length_squared() - along * along).max(0.).sqrt();
            let align = |a: Vec3, b: Vec3| {
                let yaw = Quat::from_rotation_y(self.facing);
                Quat::from_rotation_arc(yaw * a.normalize(), b.normalize()) * yaw
            };
            let placed = |j, at, rotation| {
                Mat4::from_rotation_translation(rotation, at) * Mat4::from_translation(-bind(j))
            };
            pose[i + 1] = placed(i, hip, align(thigh, knee - hip));
            pose[i + 2] = placed(i + 1, knee, align(shin, ankle - knee));
            pose[i + 3] = placed(i + 2, ankle, turn);
            pose[i + 4] = pose[i + 3];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roll_keeps_support_point_fixed() {
        let mut stride = Stride::default();
        let mut pos = Vec3::ZERO;
        let mut hits = 0;
        let mut support_ticks = 0;
        for _ in 0..240 {
            let velocity = Quat::from_rotation_y(stride.facing) * Vec3::Z * PACE;
            pos += velocity / 60.;
            stride.facing += 0.002;
            let last = stride.boots;
            hits += stride.tick(pos, velocity).is_some() as usize;
            for (side, before) in last.iter().enumerate() {
                let phase = (stride.phase + 0.5 * side as f32).fract();
                let boot = stride.boots[side];
                if (0.025..RELEASE).contains(&phase) {
                    let (ankle, turn) = boot.target();
                    let z = if boot.pitch < 0. { HEEL } else { TOE };
                    let ground = ankle + turn * vec3(0., -ANKLE_HEIGHT, z);
                    let expected = before.mark + Quat::from_rotation_y(before.yaw) * Vec3::Z * z;
                    assert!(ground.distance(expected) < 1e-5);
                    support_ticks += 1;
                }
            }
        }
        assert_eq!(hits, 8);
        assert!(support_ticks > 255);
    }
}
