//! Meshwright humanoid adapter. Source positions in bind space, 56 slots
//! with Root at zero. Optional slots 56..86 drive a cape, plait and purse.
use super::*;
use crate::gait::rig::humanoid::performance::Face;
use glam::{Mat4, vec3};

#[derive(Deserialize)]
pub struct Rig {
    pub pivots: Vec<Vec3>,
    pub parents: Vec<usize>,
    pub targets: Vec<String>,
    pub count: usize,
    pub height: f32,
}
impl Rig {
    pub fn valid(&self) -> bool {
        matches!(self.pivots.len(), 56 | 86)
            && self.pivots.iter().all(|v| v.is_finite())
            && self.parents.len() == 56
            && self.parents[0] == 0
            && self.parents.iter().enumerate().skip(1).all(|(i, p)| *p < i)
            && self.count <= 4092
            && self.targets.len() <= 128
            && (0.5..=4.).contains(&self.height)
    }
    pub fn expression(&self, pose: &Pose, targets: &[Vec3]) -> Option<Vec<Vec3>> {
        let mut offsets = vec![Vec3::ZERO; self.count];
        let weights: Vec<_> = self
            .targets
            .iter()
            .map(|name| match name.as_str() {
                "happy" => pose.emotion.x.max(0.),
                "angry" => (-pose.emotion.x).max(0.),
                "sad" => pose.emotion.y.max(0.),
                "surprised" => pose.emotion.z.max(0.),
                "blink" => pose.blink,
                "aa" => pose.mouth.jaw * (1. - pose.mouth.seal) * 0.47,
                "ee" => pose.mouth.spread * (1. - pose.mouth.seal) * 0.67,
                "ou" => pose.mouth.round * (1. - pose.mouth.seal) * 0.69,
                "oh" => pose.mouth.round * (1. - pose.mouth.seal) * 0.18,
                _ => 0.,
            })
            .collect();
        blend_shapes(targets, &weights, &mut offsets).then_some(offsets)
    }
}
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Performer {
    feet: Stepper,
    cape: Drape,
    plait: Drape,
    pack: Drape,
    gaze: Vec3,
    pub sit: f32,
}
#[derive(Clone, Copy, Default)]
pub struct Intent {
    pub time: f32,
    pub dt: f32,
    pub phase: f32,
    pub root: Root,
    pub support: (u64, Root),
    pub seated: bool,
    pub look: Option<Vec3>,
    /// Wrist targets in world space, left then right.
    pub hands: [Option<Vec3>; 2],
    pub grip: [f32; 2],
    pub mouth: Mouth,
    pub emotion: Vec3,
    pub wind: Vec3,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Pose {
    pub bones: Vec<Mat4>,
    pub emotion: Vec3,
    pub mouth: Mouth,
    pub blink: f32,
    pub soles: [Vec3; 2],
    pub contacts: [bool; 2],
    pub wrists: [Vec3; 2],
    pub penetration: f32,
}
fn bind(a: Vec3, b: Vec3, r: Quat) -> Mat4 {
    Mat4::from_rotation_translation(r, b - r * a)
}
fn rot(parent: Mat4, pivot: Vec3, q: Quat) -> Mat4 {
    parent * bind(pivot, pivot, q)
}
/// A two-handed grasp on the side planes of a box aligned with the carrier.
/// The arm solve may move the proposed centre to keep both wrists reachable.
pub struct BoxGrip {
    pub center: Vec3,
    pub size: Vec3,
}
impl BoxGrip {
    pub fn socket(&self, left: bool) -> Vec3 {
        vec3(
            (self.size.x * 0.5 + 0.016) * if left { 1. } else { -1. },
            0.,
            -(self.size.z * 0.30).min(0.18),
        )
    }
    fn fit(&mut self, rig: &Rig, root: Root, chest: Mat4) -> Option<[Vec3; 2]> {
        if !self.center.is_finite() || !self.size.is_finite() || self.size.min_element() <= 0. {
            return None;
        }
        let p = &rig.pivots;
        let mut center = root.local(self.center);
        let limits = [8, 31].map(|j| {
            (
                chest.transform_point3(p[j]) - self.socket(j == 8),
                p[j].distance(p[j + 1]) + p[j + 1].distance(p[j + 2]) - 0.002,
            )
        });
        if limits[0].0.distance(limits[1].0) > limits[0].1 + limits[1].1 {
            return None;
        }
        // Alternating projections onto both reach balls, with a lower bound
        // to keep the near face clear of the torso.
        for _ in 0..8 {
            let old = center;
            for (shoulder, r) in limits {
                center = shoulder + (center - shoulder).clamp_length_max(r);
            }
            center.z = center.z.max(self.size.z * 0.5 + 0.126);
            if center.distance_squared(old) < 1e-10 {
                break;
            }
        }
        if limits.iter().any(|(p, r)| center.distance(*p) > r + 0.002) {
            return None;
        }
        self.center = root.world(center);
        Some([true, false].map(|left| root.world(center + self.socket(left))))
    }
}
impl Performer {
    pub fn reset(&mut self) {
        *self = Self::default()
    }
    pub fn sample(
        &mut self,
        rig: &Rig,
        input: Intent,
        ground: impl FnMut(Vec3) -> Option<f32>,
    ) -> Option<Pose> {
        self.solve(rig, input, ground, None, None)
    }
    /// Apply one matched 60 Hz sample. Contacts are already resolved in
    /// support space. Re-evaluate limb lengths against the target bind pose.
    pub fn matched(
        &mut self,
        rig: &Rig,
        input: Intent,
        track: &locomotion::Performance,
        reaction: Vec3,
    ) -> Option<Pose> {
        if !reaction.is_finite() || !track.hands.iter().all(|p| p.is_finite()) {
            return None;
        }
        self.solve(rig, input, |_| None, Some((track, reaction)), None)
    }
    pub fn carry(
        &mut self,
        rig: &Rig,
        input: Intent,
        track: &locomotion::Performance,
        grasp: &mut BoxGrip,
    ) -> Option<Pose> {
        self.solve(rig, input, |_| None, Some((track, Vec3::ZERO)), Some(grasp))
    }
    fn solve(
        &mut self,
        rig: &Rig,
        input: Intent,
        ground: impl FnMut(Vec3) -> Option<f32>,
        matched: Option<(&locomotion::Performance, Vec3)>,
        mut grasp: Option<&mut BoxGrip>,
    ) -> Option<Pose> {
        let Intent {
            time,
            dt,
            phase,
            root,
            support,
            seated,
            look,
            hands,
            grip,
            mouth,
            emotion,
            wind,
        } = input;
        if !rig.valid()
            || ![time, dt, phase, grip[0], grip[1]]
                .iter()
                .all(|n| n.is_finite())
            || !mouth.valid()
            || !emotion.is_finite()
            || !wind.is_finite()
            || hands
                .iter()
                .flatten()
                .chain(look.iter())
                .any(|v| !v.is_finite())
        {
            return None;
        }
        let p = &rig.pivots;
        let scale = rig.height / 1.8;
        let stride = if let Some((track, react)) = matched {
            let swing = ((track.feet[0].at - track.feet[1].at).dot(root.rotation() * Vec3::Z)
                * 0.74)
                .clamp(-0.56, 0.56);
            let flight = if !track.planted[0] && !track.planted[1] {
                0.025
            } else {
                0.
            };
            Stride {
                feet: track.feet,
                grounded: track.planted,
                swing,
                lean: react + Vec3::Z * (track.velocity.length().min(5.) * 0.034),
                lift: 0.014 * swing.abs() - flight,
            }
        } else {
            self.feet.step(root, support, p[26].y, dt, ground)?
        };
        let pitch = matched.map_or([0.; 2], |(t, _)| t.pitch);
        let mut b = vec![Mat4::IDENTITY; p.len()];
        let t = time + phase * 3.471;
        let breathing = (t * 2.9).sin();
        self.sit += ((if seated { 1. } else { 0. }) - self.sit) * (1. - (-dt * 7.).exp());
        let mut local = [Vec3::ZERO; 2];
        let mut drop = 0.008 * scale;
        for (i, j) in [26, 49].into_iter().enumerate() {
            let ankle = j + 2;
            let leg = p[j].distance(p[j + 1]) + p[j + 1].distance(p[ankle]);
            local[i] = root.local(stride.feet[i].at)
                + Vec3::Y * p[ankle].y
                + Vec3::Z * (self.sit * leg * 0.43);
            if matched.is_some() && !stride.grounded[i] {
                local[i].y = local[i].y.max(p[ankle].y + pitch[i].sin().max(0.) * 0.125);
            }
            let horizontal = (p[j] - local[i]).with_y(0.).length_squared();
            let limit = (leg.powi(2) - horizontal).max(0.).sqrt();
            drop = drop.max(p[j].y - local[i].y - limit + 0.007);
        }
        drop = drop.max((p[1].y - 0.515) * self.sit);
        let mut hips = vec3(stride.swing * 0.045 * scale, -drop - stride.lift, 0.);
        let capture = matched.and_then(|(m, _)| m.posture);
        let twist = if let Some(sample) = capture {
            hips.y += sample.lift * scale;
            Quat::from_scaled_axis(sample.hip * vec3(0.34, 0.94, 0.74))
        } else {
            Quat::from_rotation_y(stride.swing * 0.21)
        };
        if matched.is_some() {
            for (i, j) in [26, 49].into_iter().enumerate() {
                let hip = p[1] + hips + twist * (p[j] - p[1]);
                let leg = p[j].distance(p[j + 1]) + p[j + 1].distance(p[j + 2]);
                let reach = (leg * leg - (hip - local[i]).with_y(0.).length_squared())
                    .max(0.)
                    .sqrt();
                hips.y -= (hip.y - local[i].y - reach + 0.001).max(0.);
            }
        }
        b[1] = bind(p[1], p[1] + hips, twist);
        for (i, j) in [26, 49].into_iter().enumerate() {
            let origin = b[1].transform_point3(p[j]);
            let leg = reach(
                [p[j], p[j + 1], p[j + 2]],
                origin,
                local[i],
                Vec3::Z + Vec3::X * 0.17 * p[j].x.signum(),
            )?;
            b[j] = bind(p[j], origin, leg.rotations[0]);
            b[j + 1] = bind(p[j + 1], leg.joint, leg.rotations[1]);
            b[j + 2] = bind(
                p[j + 2],
                leg.tip,
                Quat::from_rotation_y(root.yaw - stride.feet[i].yaw)
                    * Quat::from_rotation_x(pitch[i]),
            );
            b[j + 3] = b[j + 2];
        }
        let tilt = Quat::from_rotation_x(stride.lean.z + self.sit * 0.12 + 0.028 * breathing)
            * Quat::from_rotation_z(-stride.lean.x);
        if let Some(sample) = capture {
            let adjust = twist.inverse()
                * Quat::from_scaled_axis(sample.chest * 0.84)
                * Quat::from_rotation_x(0.018 * breathing);
            let half = Quat::IDENTITY.slerp(adjust, 0.5);
            let hit = matched.unwrap().1;
            b[2] = rot(
                b[1],
                p[2],
                half * Quat::from_rotation_x(hit.z) * Quat::from_rotation_z(-hit.x),
            );
            b[3] = rot(b[2], p[3], half);
        } else {
            b[2] = rot(b[1], p[2], tilt);
            b[3] = rot(b[2], p[3], Quat::from_rotation_y(-stride.swing * 0.44));
        }
        b[4] = rot(b[3], p[4], Quat::from_rotation_x(-breathing * 0.02));
        let point = b[4].transform_point3(p[6]);
        let idle = vec3(0.35 * (t * 0.91).sin(), 0.058 * (t * 1.28).sin(), 1.);
        let desired = look.map(|w| root.local(w) - point).unwrap_or(idle);
        self.gaze = self.gaze.lerp(
            desired.try_normalize().unwrap_or(Vec3::Z),
            1. - (-dt * 11.).exp(),
        );
        let face = Face::track(
            self.gaze.try_normalize().unwrap_or(Vec3::Z),
            time,
            mouth,
            phase,
        )?;
        b[5] = rot(b[4], p[5], Quat::IDENTITY.slerp(face.head, 0.38));
        b[6] = rot(b[5], p[6], Quat::IDENTITY.slerp(face.head, 0.62));
        for j in [53, 54] {
            b[j] = rot(b[6], p[j], face.eyes[j - 53]);
        }
        b[55] = rot(
            b[6],
            p[55],
            Quat::from_rotation_x(0.085 * mouth.jaw * (1. - mouth.seal)),
        );
        let hands = if let Some(item) = grasp.as_deref_mut() {
            item.fit(rig, root, b[4])?.map(Some)
        } else {
            hands
        };
        let mut wrists = [Vec3::ZERO; 2];
        for (i, j) in [8, 31].into_iter().enumerate() {
            b[j - 1] = b[4];
            let side = p[j].x.signum();
            let arm_top = b[4].transform_point3(p[j]);
            let length = p[j].distance(p[j + 1]) + p[j + 1].distance(p[j + 2]);
            let swing = -stride.swing * side;
            let rest = arm_top
                + vec3(
                    0.14 * side,
                    -0.91 + 0.09 * swing.abs() + self.sit * 0.32,
                    0.17 + 0.62 * swing + 0.041 * (t * 1.89).sin() + self.sit * 0.43,
                ) * length;
            let rest = if let Some((motion, _)) = matched {
                let hand = motion.hands[i];
                let offset = hand - vec3(side * 0.183, 1.32, 0.);
                arm_top + (offset * length / 0.534).clamp_length_max(length * 0.985)
            } else {
                rest
            };
            let goal = hands[i].map(|w| root.local(w)).unwrap_or(rest);
            let arm = reach(
                [p[j], p[j + 1], p[j + 2]],
                arm_top,
                goal,
                vec3(side * 0.47, -0.75, -1.),
            )?;
            wrists[i] = root.world(arm.tip);
            b[j] = bind(p[j], arm_top, arm.rotations[0]);
            b[j + 1] = bind(p[j + 1], arm.joint, arm.rotations[1]);
            let aim = if hands[i].is_some() {
                Vec3::Z
            } else {
                (arm.tip - arm.joint).normalize()
            };
            let palm = (p[j + 9] - p[j + 2]).try_normalize()?;
            b[j + 2] = bind(p[j + 2], arm.tip, Quat::from_rotation_arc(palm, aim));
            for k in j + 3..j + 18 {
                if let Some(item) = grasp.as_deref() {
                    // Project each phalanx onto the side plane without
                    // stretching it. Spread fingers along the vertical axis.
                    let parent = rig.parents[k];
                    let anchor = b[parent].transform_point3(p[parent]);
                    let bone = p[k] - p[parent];
                    let length = bone.length();
                    if length < 1e-6 {
                        b[k] = b[parent];
                        continue;
                    }
                    let finger = (k - j - 3) / 3;
                    let depth = (anchor.x - root.local(item.center).x) * side - item.size.x * 0.5;
                    let x = (0.006 - depth).clamp(-length * 0.94, length * 0.94) * side;
                    let y = if finger == 0 {
                        0.76
                    } else {
                        (2.45 - finger as f32) * 0.22
                    };
                    let tangent = vec3(0., y, 1.).normalize() * (length * length - x * x).sqrt();
                    let delta = Vec3::X * x + tangent;
                    let target = anchor + delta;
                    b[k] = bind(
                        p[k],
                        target,
                        Quat::from_rotation_arc(bone / length, delta / length),
                    );
                    continue;
                }
                let thumb = k < j + 6;
                let finger = (k - j - 3) / 3;
                let knuckle = (k - j - 3) % 3;
                let curl = grip[i].clamp(0., 1.)
                    * if thumb {
                        -0.47
                    } else {
                        [0.78, 1.12, 0.61][knuckle] * (0.87 + 0.072 * finger as f32)
                    };
                let parent = b[rig.parents[k]];
                b[k] = rot(parent, p[k], Quat::from_rotation_z(-side * (0.09 + curl)));
            }
        }
        let soles = [0, 1].map(|i| {
            let j = [28, 51][i];
            root.world(b[j].transform_point3(p[j]) - Vec3::Y * p[j].y)
        });
        let mut penetration: f32 = 0.;
        if p.len() == 86 {
            let mut body = [Capsule {
                a: Vec3::ZERO,
                b: Vec3::ZERO,
                radius: 0.,
            }; 3];
            for (c, (a, d, r)) in
                body.iter_mut()
                    .zip([(1, 4, 0.146), (26, 27, 0.096), (49, 50, 0.096)])
            {
                c.a = root.world(b[a].transform_point3(p[a]));
                c.b = root.world(b[d].transform_point3(p[d]));
                c.radius = r * scale;
            }
            for (solver, start, end, cols, parent) in [
                (&mut self.cape, 56, 81, 5, 4),
                (&mut self.plait, 81, 85, 1, 6),
                (&mut self.pack, 85, 86, 1, 1),
            ] {
                let mut rest = vec![];
                if start == 85 {
                    rest.push(
                        root.world(b[parent].transform_point3(p[start] + Vec3::Y * 0.127 * scale)),
                    );
                }
                rest.extend(
                    p[start..end]
                        .iter()
                        .map(|&x| root.world(b[parent].transform_point3(x))),
                );
                if !solver.advance(&rest, cols, dt, wind, &body) {
                    return None;
                }
                for (i, &point) in
                    (start..end).zip(solver.points.iter().rev().take(end - start).rev())
                {
                    // Transport fabric normals with the hanging strands.
                    let n = if i + cols < end {
                        i + cols
                    } else {
                        i.saturating_sub(cols)
                    };
                    let rotation = if n >= start && n < end {
                        let d = end - start;
                        let neighbour = solver.points[solver.points.len() - d + n - start];
                        match (
                            (p[n] - p[i]).try_normalize(),
                            root.rotation().inverse() * (neighbour - point),
                        ) {
                            (Some(a), b) if b.length_squared() > 1e-9 => {
                                Quat::from_rotation_arc(a, b.normalize())
                            }
                            _ => Quat::IDENTITY,
                        }
                    } else {
                        Quat::IDENTITY
                    };
                    b[i] = bind(p[i], root.local(point), rotation);
                }
                for &v in &solver.points[cols..] {
                    for &c in &body {
                        penetration = penetration.max(c.depth(v))
                    }
                }
            }
        }
        Some(Pose {
            bones: b,
            emotion,
            mouth,
            blink: face.blink,
            contacts: stride.grounded,
            soles,
            wrists,
            penetration,
        })
    }
}
