//! A figure looks at a point and goes on looking while both move. The eyes are there first, the
//! head comes after and the neck and the back give a part of it, over whatever clip plays.
//! `Constraint::Gaze` turns one joint once; this remembers how far the look has come.
use super::*;

/// How far (yaw, pitch) and how fast a body looks. Radians, pitch down, and shares per second.
#[derive(Clone, Copy, Debug)]
pub struct Range {
    pub head: [f32; 2],
    pub eyes: [f32; 2],
    pub head_pace: f32,
    pub eye_pace: f32,
}
impl Default for Range {
    fn default() -> Self {
        Self { head: [1.2, 0.65], eyes: [0.5, 0.35], head_pace: 5., eye_pace: 16. }
    }
}
pub struct Gaze {
    /// From the back to the head: the joint and its share of the turn. They face +Z at rest.
    turn: Vec<(String, f32)>,
    eyes: Vec<String>,
    lids: Vec<String>,
    pub range: Range,
    /// How far the head and the eyes have come: yaw and pitch.
    head: [f32; 2],
    eye: [f32; 2],
}
/// The lids go this much of the way with the eyes.
const LID: f32 = 0.6;
fn angles(v: Vec3) -> [f32; 2] {
    [v.x.atan2(v.z), (-v.y).atan2(v.x.hypot(v.z))]
}
fn wrap(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}
fn turned(rig: &Skin, pose: &mut [Mat4], name: &str, by: Quat) -> Result<(), String> {
    let now = pose[rig.unique(name)?].to_scale_rotation_translation().1.normalize();
    rig.orient(pose, name, (by * now).normalize(), 1.)
}
impl Gaze {
    /// `turn`: the joints that turn with their shares, the head last. `eyes` and `lids` may be none.
    pub fn new(rig: &Skin, turn: &[(&str, f32)], eyes: &[&str], lids: &[&str], range: Range) -> Result<Self, String> {
        for name in turn.iter().map(|t| t.0).chain(eyes.iter().copied()).chain(lids.iter().copied()) {
            rig.unique(name)?;
        }
        if turn.is_empty() {
            return Err("nothing to turn".into());
        }
        let own = |names: &[&str]| names.iter().map(|n| n.to_string()).collect();
        Ok(Self {
            turn: turn.iter().map(|(n, k)| (n.to_string(), *k)).collect(),
            eyes: own(eyes), lids: own(lids), range, head: [0.; 2], eye: [0.; 2],
        })
    }
    /// Where the look comes from: between the eyes, or the head's joint.
    pub fn origin(&self, rig: &Skin, pose: &[Mat4]) -> Result<Vec3, String> {
        let from = if self.eyes.is_empty() { std::slice::from_ref(&self.turn[self.turn.len() - 1].0) } else { &self.eyes };
        let sum = from.iter().try_fold(Vec3::ZERO, |sum, n| Ok::<_, String>(sum + rig.joint_position(pose, n)?))?;
        Ok(sum / from.len() as f32)
    }
    /// Turn `pose` toward `at` (model space) by `weight` of the way, `dt` seconds after the last
    /// time. With nothing to look at the head comes back to where the clip has it.
    pub fn look(&mut self, rig: &Skin, pose: &mut [Mat4], at: Option<Vec3>, weight: f32, dt: f32) -> Result<(), String> {
        let head = pose[rig.unique(&self.turn[self.turn.len() - 1].0)?].to_scale_rotation_translation().1.normalize();
        let have = angles(head * Vec3::Z);
        let origin = self.origin(rig, pose)?;
        let weight = weight.clamp(0., 1.);
        let way = at.filter(|at| at.is_finite() && at.distance_squared(origin) > 1e-6).map_or([0.; 2], |at| {
            let want = angles(at - origin);
            [wrap(want[0] - have[0]) * weight, (want[1] - have[1]) * weight]
        });
        let step = |pace: f32| if dt.is_finite() && dt > 0. { 1. - (-dt * pace).exp() } else { 0. };
        for i in 0..2 {
            let far = self.range.head[i];
            self.head[i] += (way[i].clamp(-far, far) - self.head[i]) * step(self.range.head_pace);
            // The eyes have what the head has not come to yet.
            let far = self.range.eyes[i];
            self.eye[i] += ((way[i] - self.head[i]).clamp(-far, far) - self.eye[i]) * step(self.range.eye_pace);
        }
        let side = Quat::from_rotation_y(have[0]) * Vec3::X;
        for (name, share) in &self.turn {
            let by = Quat::from_rotation_y(self.head[0] * share) * Quat::from_axis_angle(side, self.head[1] * share);
            turned(rig, pose, name, by)?;
        }
        if self.eyes.is_empty() {
            return Ok(());
        }
        let head = pose[rig.unique(&self.turn[self.turn.len() - 1].0)?].to_scale_rotation_translation().1.normalize();
        let pitch = Quat::from_axis_angle(head * Vec3::X, self.eye[1]);
        for name in &self.eyes {
            turned(rig, pose, name, Quat::from_axis_angle(head * Vec3::Y, self.eye[0]) * pitch)?;
        }
        for name in &self.lids {
            turned(rig, pose, name, Quat::from_axis_angle(head * Vec3::X, self.eye[1] * LID))?;
        }
        Ok(())
    }
}
