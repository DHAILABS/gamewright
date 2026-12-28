use super::battle::*;
use glam::{Affine3A as A, Quat, Vec3, vec3};
use gw_scene::stance::{contact, reach};
use std::f32::consts::PI;
pub const TIP: f32 = 1.01;
pub struct Pose {
    pub chest: A,
    pub head: A,
    pub staff: A,
    pub legs: [[Vec3; 3]; 2],
    pub arms: [[Vec3; 3]; 2],
    pub soles: [A; 2],
    pub charge: f32,
    pub fall: f32,
    pub front: Vec3,
}
impl Pose {
    pub fn tip(&self) -> Vec3 {
        self.staff.transform_point3(Vec3::Y * TIP)
    }
    pub fn palm(&self) -> Vec3 {
        self.arms[1][2]
    }
    pub fn heart(&self) -> Vec3 {
        self.chest.transform_point3(Vec3::Y * 0.4)
    }
    pub fn source(&self, kind: Spell) -> Vec3 {
        if matches!(kind, Spell::Beam | Spell::Mend | Spell::Ward) {
            self.palm()
        } else {
            self.tip()
        }
    }
    pub fn sample(b: &Battle, i: usize) -> Self {
        let u = &b.units[i];
        let t = b.tick as f32;
        let f = u.face;
        let side_axis = Vec3::Y.cross(f);
        let yaw = Quat::from_rotation_y(f.x.atan2(f.z));
        let walk = ((t - (i * 7 % 28) as f32) / 52.).clamp(0., 6.);
        let n = walk.floor();
        let k = walk - n;
        let moving = if n < 6. { (PI * k).sin() } else { 0. };
        let base = home(i);
        let sols = [-1., 1.].map(|sign| {
            let raised = if (n as u32).is_multiple_of(2) {
                sign < 0.
            } else {
                sign > 0.
            };
            let step = if raised { n - 1. + 2. * smooth(k) } else { n };
            let dist = (6. - step.clamp(0., 6.)) * 0.46;
            let p = base + vec3(-sign * side(i) * 0.225, 0., side(i) * (dist - sign * 0.17));
            A::from_translation(Vec3::Y * if raised { moving * 0.153 } else { 0. })
                * contact(
                    p,
                    Vec3::NEG_Z * side(i) + Vec3::X * (-sign * side(i) * 0.23),
                    0.075,
                    floor,
                )
                .unwrap()
        });
        let age = u.hit.map_or(999., |tick| t - tick as f32);
        let hit = smooth(age / 13.) * (1. - smooth((age - 13.) / 75.));
        let fall = if u.hp == 0 { smooth(age / 79.) } else { 0. };
        let breath = (t * 0.025 + i as f32).sin();
        let mut charge = 0.;
        let mut thrust = 0.;
        let mut palm = 0.;
        let mut lift = 0.;
        // Keep only the cancelled pose for the recoil blend. Its order was
        // removed from gameplay and can no longer produce a release marker.
        if let Some(o) = u.order.or(u.interrupted.map(|(o, _)| o)) {
            let (sample, weight) = u.interrupted.map_or((t, 1.), |(_, stop)| {
                (stop as f32, 1. - smooth((t - stop as f32) / 23.))
            });
            let dt = sample - o.when as f32;
            let end = if o.spell == Spell::Beam {
                HOLD as f32
            } else {
                20.
            };
            charge = weight * smooth((dt + WIND as f32) / 78.) * (1. - smooth((dt + 30.) / 30.));
            thrust = weight * smooth((dt + 28.) / 28.) * (1. - smooth((dt - end) / 52.));
            palm = if matches!(o.spell, Spell::Beam | Spell::Mend | Spell::Ward) {
                thrust
            } else {
                0.
            };
            if o.spell == Spell::Wave {
                lift = charge;
            }
        }
        let ankles = sols.map(|a| a.transform_point3(Vec3::Y * 0.10));
        let centre = (ankles[0] + ankles[1]) * 0.5;
        let mut hips = centre
            + Vec3::Y
                * (0.81 + 0.013 * breath
                    - 0.088 * charge
                    - 0.13 * hit
                    - 0.5 * fall
                    - 0.065 * moving)
            + side_axis * ((PI * walk).sin() * 0.055)
            - f * (0.11 * hit + 0.092 * fall);
        // Lower the pelvis when a planted ankle is downhill. Leave a small
        // bend in the knee instead of stretching the shin to meet the boot.
        for (ankle, sign) in ankles.into_iter().zip([-1., 1.]) {
            let hip = hips + side_axis * sign * 0.124;
            let lateral = (ankle - hip).with_y(0.).length_squared();
            let height = (0.922_f32.powi(2) - lateral).max(0.).sqrt();
            hips.y = hips.y.min(ankle.y + height);
        }
        let torso = yaw
            * Quat::from_rotation_y(0.15 + 0.47 * charge - 0.63 * thrust + 0.75 * palm)
            * Quat::from_rotation_x(
                0.05 + 0.14 * thrust - 0.32 * hit + 0.91 * fall - 0.18 * charge + 0.05 * moving,
            );
        let chest = A::from_rotation_translation(torso, hips);
        let head = A::from_rotation_translation(
            yaw * Quat::from_rotation_x(0.07 * breath - 0.15 * charge + 1.25 * fall - 0.37 * hit),
            chest.transform_point3(vec3(0., 0.69, 0.02)),
        );
        let mut legs = [[Vec3::ZERO; 3]; 2];
        let mut arms = legs;
        for (j, sign) in [-1., 1.].into_iter().enumerate() {
            let hip = hips + side_axis * sign * 0.124;
            let leg = reach(
                hip,
                ankles[j],
                hip + f + side_axis * 0.21 * sign,
                [0.46, 0.47],
            )
            .unwrap();
            legs[j] = [hip, leg.bend, leg.end];
            let shoulder = chest.transform_point3(vec3(sign * 0.245, 0.486, 0.));
            let local = if j == 0 {
                vec3(
                    -0.18 - 0.09 * charge,
                    -0.29 + 0.54 * charge + 0.34 * (thrust - palm) + 0.25 * lift + 0.02 * breath,
                    0.27 - 0.35 * charge + 0.34 * (thrust - palm),
                )
            } else {
                vec3(
                    0.11 + 0.17 * charge,
                    -0.43 + 0.54 * charge + 0.48 * palm + 0.22 * thrust,
                    0.17 + 0.29 * charge + 0.47 * palm + 0.18 * (thrust - palm),
                )
            };
            let arm = reach(
                shoulder,
                shoulder + yaw * local,
                shoulder + side_axis * sign * 0.5 - Vec3::Y - f * 0.65,
                [0.342, 0.34],
            )
            .unwrap();
            arms[j] = [shoulder, arm.bend, arm.end];
        }
        let staff = A::from_rotation_translation(
            yaw * Quat::from_rotation_x(
                0.12 - 0.42 * charge + 1.36 * (thrust - palm) + 0.83 * fall + 0.05 * breath,
            ) * Quat::from_rotation_z(0.11 + 0.18 * charge),
            arms[0][2],
        );
        Self {
            chest,
            head,
            staff,
            legs,
            arms,
            soles: sols,
            charge,
            fall,
            front: f,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limb_lengths() {
        let mut b = Battle::new();
        let mut error = 0f32;
        for _ in 0..HZ * SECONDS {
            b.step();
            for i in 0..COUNT {
                let pose = Pose::sample(&b, i);
                for ([a, k, c], sole) in pose.legs.into_iter().zip(pose.soles) {
                    assert!(c.distance(sole.transform_point3(Vec3::Y * 0.10)) < 0.0001);
                    error = error
                        .max((a.distance(k) - 0.46).abs())
                        .max((k.distance(c) - 0.47).abs());
                }
            }
        }
        assert!(error < 0.0001, "largest leg length error {error} m");
    }
    #[test]
    fn planted_through_cast() {
        let mut b = Battle::new();
        while b.tick < 370 {
            b.step();
        }
        let a = Pose::sample(&b, 0);
        while b.tick < 528 {
            b.step();
        }
        let c = Pose::sample(&b, 0);
        assert_eq!(a.soles, c.soles);
        assert!(c.tip().distance(a.tip()) > 0.9);
        assert!((c.tip().distance(c.arms[0][2]) - TIP).abs() < 1e-4);
        assert!(c.tip().z < c.heart().z - 1.);
    }
}
