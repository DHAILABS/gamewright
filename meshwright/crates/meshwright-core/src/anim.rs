use std::collections::{BTreeMap, HashMap};
use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

use crate::checks::{find_contact_clusters_parts, ContactPart, ReportIssue};
use crate::math::{clean_zero, clean_zero_f32, round4, Aabb, Direction, Mat3, Vec3};
use crate::rig::{deform_scene_mesh, Skeleton, SkinMatrix};
use crate::scene::{validate_finite, validate_name, validate_positive_finite, PartMesh, SceneMesh};

pub const CLIP_BELOW_GROUND_TOLERANCE_M: f64 = 0.01;
pub const CLIP_FOOT_SLIDE_TOLERANCE_M: f64 = 0.02;
pub const CLIP_LOOP_ANGLE_TOLERANCE_DEG: f64 = 1e-3;
pub const CLIP_LOOP_MOVE_TOLERANCE_M: f64 = 1e-4;
pub const CLIP_GROUND_SAMPLES: usize = 48;
pub const CLIP_FLOATING_SAMPLES: usize = 8;

/// Unit quaternion `[x, y, z, w]` in double precision for animation math and SLERP.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quat {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub w: f64,
}

impl Quat {
    pub const IDENTITY: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        w: 1.0,
    };

    #[inline]
    pub fn new(x: f64, y: f64, z: f64, w: f64) -> Self {
        Self {
            x: clean_zero(x),
            y: clean_zero(y),
            z: clean_zero(z),
            w: clean_zero(w),
        }
    }

    pub fn from_axis_angle_deg(axis: Vec3, degrees: f64) -> Self {
        let a = axis.normalize();
        let half = degrees.to_radians() * 0.5;
        let s = half.sin();
        let c = half.cos();
        Self::new(a.x * s, a.y * s, a.z * s, c).normalize()
    }

    /// Convert a proper 3x3 rotation matrix (det = +1) to a unit quaternion via Shepperd's method.
    pub fn from_mat3(mat: Mat3) -> Self {
        let m = mat.m;
        let trace = m[0][0] + m[1][1] + m[2][2];
        let q = if trace > 0.0 {
            let s = (trace + 1.0).sqrt() * 2.0;
            Self::new(
                (m[2][1] - m[1][2]) / s,
                (m[0][2] - m[2][0]) / s,
                (m[1][0] - m[0][1]) / s,
                0.25 * s,
            )
        } else if m[0][0] > m[1][1] && m[0][0] > m[2][2] {
            let s = (1.0 + m[0][0] - m[1][1] - m[2][2]).sqrt() * 2.0;
            Self::new(
                0.25 * s,
                (m[0][1] + m[1][0]) / s,
                (m[0][2] + m[2][0]) / s,
                (m[2][1] - m[1][2]) / s,
            )
        } else if m[1][1] > m[2][2] {
            let s = (1.0 + m[1][1] - m[0][0] - m[2][2]).sqrt() * 2.0;
            Self::new(
                (m[0][1] + m[1][0]) / s,
                0.25 * s,
                (m[1][2] + m[2][1]) / s,
                (m[0][2] - m[2][0]) / s,
            )
        } else {
            let s = (1.0 + m[2][2] - m[0][0] - m[1][1]).sqrt() * 2.0;
            Self::new(
                (m[0][2] + m[2][0]) / s,
                (m[1][2] + m[2][1]) / s,
                0.25 * s,
                (m[1][0] - m[0][1]) / s,
            )
        };
        q.normalize()
    }

    pub fn to_mat3(self) -> Mat3 {
        let (x, y, z, w) = (self.x, self.y, self.z, self.w);
        let xx = x * x;
        let yy = y * y;
        let zz = z * z;
        let xy = x * y;
        let xz = x * z;
        let yz = y * z;
        let wx = w * x;
        let wy = w * y;
        let wz = w * z;
        Mat3 {
            m: [
                [
                    clean_zero(1.0 - 2.0 * (yy + zz)),
                    clean_zero(2.0 * (xy - wz)),
                    clean_zero(2.0 * (xz + wy)),
                ],
                [
                    clean_zero(2.0 * (xy + wz)),
                    clean_zero(1.0 - 2.0 * (xx + zz)),
                    clean_zero(2.0 * (yz - wx)),
                ],
                [
                    clean_zero(2.0 * (xz - wy)),
                    clean_zero(2.0 * (yz + wx)),
                    clean_zero(1.0 - 2.0 * (xx + yy)),
                ],
            ],
        }
    }

    #[inline]
    pub fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z + self.w * other.w
    }

    #[inline]
    pub fn normalize(self) -> Self {
        let len = self.dot(self).sqrt();
        if len > 1e-15 {
            Self::new(self.x / len, self.y / len, self.z / len, self.w / len)
        } else {
            Self::IDENTITY
        }
    }

    #[inline]
    pub fn conjugate(self) -> Self {
        Self::new(-self.x, -self.y, -self.z, self.w)
    }

    #[inline]
    pub fn negate(self) -> Self {
        Self::new(-self.x, -self.y, -self.z, -self.w)
    }

    /// Hamilton product: `(a * b).rotate_vec(v) == a.rotate_vec(b.rotate_vec(v))`.
    #[inline]
    pub fn mul(self, rhs: Self) -> Self {
        Self::new(
            self.w * rhs.x + self.x * rhs.w + self.y * rhs.z - self.z * rhs.y,
            self.w * rhs.y - self.x * rhs.z + self.y * rhs.w + self.z * rhs.x,
            self.w * rhs.z + self.x * rhs.y - self.y * rhs.x + self.z * rhs.w,
            self.w * rhs.w - self.x * rhs.x - self.y * rhs.y - self.z * rhs.z,
        )
    }

    #[inline]
    pub fn rotate_vec(self, v: Vec3) -> Vec3 {
        let qv = Vec3::new(self.x, self.y, self.z);
        let t = qv.cross(v).scale(2.0);
        v.add(t.scale(self.w)).add(qv.cross(t))
    }

    /// Shortest-arc spherical linear interpolation between unit quaternions.
    pub fn slerp(self, other: Self, t: f64) -> Self {
        let t = t.clamp(0.0, 1.0);
        let mut d = self.dot(other);
        let mut target = other;
        if d < 0.0 {
            d = -d;
            target = other.negate();
        }
        if d > 0.999_995 {
            return Self::new(
                self.x + (target.x - self.x) * t,
                self.y + (target.y - self.y) * t,
                self.z + (target.z - self.z) * t,
                self.w + (target.w - self.w) * t,
            )
            .normalize();
        }
        let theta_0 = d.min(1.0).acos();
        let sin_theta_0 = theta_0.sin();
        let theta = theta_0 * t;
        let s0 = (theta_0 - theta).sin() / sin_theta_0;
        let s1 = theta.sin() / sin_theta_0;
        Self::new(
            self.x * s0 + target.x * s1,
            self.y * s0 + target.y * s1,
            self.z * s0 + target.z * s1,
            self.w * s0 + target.w * s1,
        )
        .normalize()
    }

    /// Shortest angular distance between two rotations, in degrees [0, 180].
    pub fn angle_deg_to(self, other: Self) -> f64 {
        let d = self.dot(other).abs().min(1.0);
        (2.0 * d.acos()).to_degrees()
    }

    #[inline]
    pub fn to_f32_xyzw(self) -> [f32; 4] {
        [
            clean_zero_f32(self.x as f32),
            clean_zero_f32(self.y as f32),
            clean_zero_f32(self.z as f32),
            clean_zero_f32(self.w as f32),
        ]
    }
}

/// Documented anatomical eye-gaze limits (Slice 74 Item 2): 30° yaw, 20° up, 25° down.
pub const EYE_GAZE_LIMIT_YAW_DEG: f64 = 30.0;
pub const EYE_GAZE_LIMIT_PITCH_UP_DEG: f64 = 20.0;
pub const EYE_GAZE_LIMIT_PITCH_DOWN_DEG: f64 = 25.0;
/// Upper-lid downward follow fraction (~1/3 of closure at full downward gaze so no white sclera
/// opens above the iris when looking down).
pub const UPPER_LID_FOLLOW_RATIO: f64 = 1.0 / 3.0;

/// Compute the upper-eyelid follow weight (`blinkLeft` / `blinkRight` in `0.0..=0.45`) for an eye
/// bone's local rotation `q` (optionally clamped by `clamp_deg`). Returns `0.0` for straight or
/// upward gaze; scales linearly with downward pitch (~0.33 at ~20° down, ~0.42 at 25° down).
pub fn eye_down_lid_follow_weight(q: Quat, clamp_deg: Option<(f64, f64, f64)>) -> f64 {
    let qc = match clamp_deg {
        Some(c) => clamp_gaze_rotation(q, c),
        None => q,
    };
    let d = qc.rotate_vec(Vec3::new(0.0, 0.0, 1.0)).normalize();
    let pitch_up_deg = d.y.clamp(-1.0, 1.0).asin().to_degrees();
    let down_deg = (-pitch_up_deg).max(0.0);
    if down_deg <= 0.1 {
        return 0.0;
    }
    let scale_down = clamp_deg
        .map(|c| c.2.clamp(12.0, EYE_GAZE_LIMIT_PITCH_DOWN_DEG))
        .unwrap_or(EYE_GAZE_LIMIT_PITCH_DOWN_DEG);
    // At full safe downward pitch, upper lid follows down by ~1/3 (~0.33..0.42) so zero white
    // sclera gap appears above the iris.
    let w_rel = UPPER_LID_FOLLOW_RATIO * (down_deg / scale_down).clamp(0.0, 1.0);
    let w_abs = (down_deg / EYE_GAZE_LIMIT_PITCH_DOWN_DEG) * 0.40;
    w_rel.max(w_abs).clamp(0.0, 0.45)
}

/// Clamp a bone's local gaze rotation to `(yaw_max_deg, pitch_up_deg, pitch_down_deg)` around
/// rest forward `+Z` (`+Y` yaw left, `-X` pitch up, `+X` pitch down). Rotations already inside
/// the safe gaze cone pass through verbatim.
pub fn clamp_gaze_rotation(q: Quat, clamp_deg: (f64, f64, f64)) -> Quat {
    let (yaw_max, pitch_up_max, pitch_down_max) = clamp_deg;
    let d = q.rotate_vec(Vec3::new(0.0, 0.0, 1.0)).normalize();
    let yaw_deg = d.x.atan2(d.z).to_degrees();
    let pitch_up_deg = d.y.clamp(-1.0, 1.0).asin().to_degrees();
    let yaw_c = yaw_deg.clamp(-yaw_max, yaw_max);
    let pitch_c = pitch_up_deg.clamp(-pitch_down_max, pitch_up_max);
    if (yaw_c - yaw_deg).abs() <= 1e-6 && (pitch_c - pitch_up_deg).abs() <= 1e-6 {
        return q;
    }
    let q_yaw = Quat::from_axis_angle_deg(Vec3::new(0.0, 1.0, 0.0), yaw_c);
    let q_pitch = Quat::from_axis_angle_deg(Vec3::new(1.0, 0.0, 0.0), -pitch_c);
    q_yaw.mul(q_pitch).normalize()
}

/// An immutable keyframe pose mapping bone names to rotations and optional root translation offset.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pose {
    /// Deterministic map from bone name (or `"root"`) to local rotation quaternion.
    pub rotations: BTreeMap<String, Quat>,
    /// Deterministic map from bone name (or `"root"`) to translation offset (allowed on root only).
    pub moves: BTreeMap<String, Vec3>,
}

impl Pose {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn from_turns_and_moves(
        turns: Vec<(String, Vec<(Direction, f64)>)>,
        moves: Vec<(String, Vec3)>,
    ) -> Result<Self, String> {
        let mut rotations = BTreeMap::new();
        for (bone, list) in turns {
            validate_name("bone", &bone)?;
            let mut q = Quat::IDENTITY;
            for (dir, deg) in list {
                validate_finite("degrees", deg)?;
                // Applied in order: later turns left-multiply earlier turns (matching Part.turn).
                let step = Quat::from_axis_angle_deg(dir.unit_vec(), deg);
                q = step.mul(q).normalize();
            }
            rotations.insert(bone, q);
        }
        let mut move_map = BTreeMap::new();
        for (bone, delta) in moves {
            validate_name("bone", &bone)?;
            if !delta.x.is_finite() || !delta.y.is_finite() || !delta.z.is_finite() {
                return Err(format!(
                    "pose[{bone:?}]: move offset ({}, {}, {}) must have finite coordinates",
                    delta.x, delta.y, delta.z
                ));
            }
            move_map.insert(bone, delta);
        }
        Ok(Self {
            rotations,
            moves: move_map,
        })
    }

    /// Combine two poses; bones in `overlay` replace/override bones in `self`.
    pub fn merge(&self, overlay: &Pose) -> Pose {
        let mut next = self.clone();
        for (k, &q) in &overlay.rotations {
            next.rotations.insert(k.clone(), q);
        }
        for (k, &m) in &overlay.moves {
            next.moves.insert(k.clone(), m);
        }
        next
    }

    pub fn rotation_for_bone(&self, skel: &Skeleton, bone_idx: usize) -> Quat {
        let bone = &skel.bones[bone_idx];
        let raw = if let Some(&q) = self.rotations.get(&bone.name) {
            q
        } else if bone_idx == skel.root_index {
            self.rotations.get("root").copied().unwrap_or(Quat::IDENTITY)
        } else {
            Quat::IDENTITY
        };
        if let Some(clamp) = bone.gaze_clamp {
            clamp_gaze_rotation(raw, clamp)
        } else {
            raw
        }
    }

    pub fn root_move(&self, skel: &Skeleton) -> Vec3 {
        let root_name = &skel.bones[skel.root_index].name;
        if let Some(&m) = self.moves.get(root_name) {
            return m;
        }
        if let Some(&m) = self.moves.get("root") {
            return m;
        }
        Vec3::ZERO
    }

    /// Slice 28: the move of any bone (its head's offset in its parent's turned frame; world axes
    /// for a bone without a parent). The root also answers to `"root"`.
    pub fn move_for_bone(&self, skel: &Skeleton, bone_idx: usize) -> Vec3 {
        if bone_idx == skel.root_index {
            return self.root_move(skel);
        }
        self.moves
            .get(&skel.bones[bone_idx].name)
            .copied()
            .unwrap_or(Vec3::ZERO)
    }

    /// Per-bone moves for every bone of `skel`, in bone order.
    pub fn moves_for(&self, skel: &Skeleton) -> Vec<Vec3> {
        (0..skel.bones.len())
            .map(|i| self.move_for_bone(skel, i))
            .collect()
    }
}

/// Leg definition for `mw.walk(...)`.
#[derive(Debug, Clone, PartialEq)]
pub struct Leg {
    pub upper: String,
    pub lower: String,
    pub foot: String,
    pub ground: f64,
}

impl Leg {
    pub fn new(upper: String, lower: String, foot: String, ground: f64) -> Result<Self, String> {
        validate_name("upper", &upper)?;
        validate_name("lower", &lower)?;
        validate_name("foot", &foot)?;
        validate_finite("ground", ground)?;
        if upper == lower || lower == foot || upper == foot {
            return Err(format!(
                "leg: upper ({upper:?}), lower ({lower:?}), and foot ({foot:?}) must be distinct bones"
            ));
        }
        Ok(Self {
            upper,
            lower,
            foot,
            ground,
        })
    }
}

/// Metadata attached to clips generated by `mw.walk(...)` so `clip_foot_slide` can check planted feet.
#[derive(Debug, Clone, PartialEq)]
pub struct WalkLegMeta {
    pub upper: String,
    pub lower: String,
    pub foot: String,
    pub land: f64,
    pub ground: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WalkMeta {
    pub skeleton_name: String,
    pub legs: Vec<WalkLegMeta>,
    pub down: f64,
    pub stride: f64,
    pub seconds: f64,
}

/// An immutable keyframed animation clip (bones and/or morph targets).
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    pub name: String,
    pub seconds: f64,
    pub keys: Vec<(f64, Pose)>,
    /// Optional morph target weight tracks: target name (or `"part.target"`) -> sorted `[(time_s, weight)]`.
    pub morphs: BTreeMap<String, Vec<(f64, f64)>>,
    pub loop_clip: bool,
    pub walk_meta: Option<WalkMeta>,
    /// Slice 33: lift each key's root at build time so the posed body is not below the ground
    /// (`rig_ground.rs`; the standard rigs' `die`, `lie` and `sit`).
    pub ground_fit: bool,
    /// Kneeling side and start/end seconds of the planted hold.
    pub kneel_hold: Option<(String, f64, f64)>,
    /// Sparse finger layer. Grips also carry a handle line per hand (wrist-relative offset and unit axis).
    pub hand_layer: Option<BTreeMap<String, (Vec3, Vec3)>>,
    /// Slice 74 (F4): sparse additive face layer (exports only morph weights & touched face bones).
    pub face_layer: bool,
    /// Slice 70: per-clip metadata exported to glTF `animations[i].extras` and `report.json`
    /// (`speed_mps`, `events`, `grips`, `seat_point`).
    pub extras: BTreeMap<String, serde_json::Value>,
}

impl Clip {
    pub fn new(
        name: String,
        seconds: f64,
        raw_keys: Vec<(f64, Pose)>,
        loop_clip: bool,
    ) -> Result<Self, String> {
        Self::new_with_morphs(name, seconds, raw_keys, BTreeMap::new(), loop_clip)
    }

    pub fn new_with_morphs(
        name: String,
        seconds: f64,
        raw_keys: Vec<(f64, Pose)>,
        raw_morphs: BTreeMap<String, Vec<(f64, f64)>>,
        loop_clip: bool,
    ) -> Result<Self, String> {
        validate_name("name", &name)?;
        validate_positive_finite("seconds", seconds)?;
        if raw_keys.is_empty() && raw_morphs.is_empty() {
            return Err(format!(
                "clip {name:?}: keys or morphs must contain at least one keyframe"
            ));
        }
        let mut sorted: Vec<(f64, Pose)> = Vec::with_capacity(raw_keys.len() + 1);
        for (t, pose) in raw_keys {
            validate_finite("time", t)?;
            if t < -1e-9 || t > seconds + 1e-9 {
                return Err(format!(
                    "clip {name:?}: key time {t} is outside [0, {seconds}]"
                ));
            }
            let clamped = t.clamp(0.0, seconds);
            sorted.push((clean_zero(clamped), pose));
        }
        sorted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

        for win in sorted.windows(2) {
            if (win[1].0 - win[0].0).abs() <= 1e-9 {
                return Err(format!(
                    "clip {name:?}: duplicate keyframe at time {} s",
                    win[0].0
                ));
            }
        }

        // If looping and the user omitted the closing key at `seconds`, close the loop automatically.
        if loop_clip && !sorted.is_empty() {
            let has_end = sorted
                .last()
                .is_some_and(|(t, _)| (seconds - *t).abs() <= 1e-6);
            if !has_end {
                let first_pose = sorted[0].1.clone();
                sorted.push((seconds, first_pose));
            }
        }

        // Validate and sort morph tracks
        let mut morphs: BTreeMap<String, Vec<(f64, f64)>> = BTreeMap::new();
        for (mname, raw_pts) in raw_morphs {
            if mname.trim().is_empty() {
                return Err(format!("clip {name:?}: morph target name cannot be empty"));
            }
            if raw_pts.is_empty() {
                return Err(format!(
                    "clip {name:?}: morph track {mname:?} must have at least one (time, weight) pair"
                ));
            }
            let mut track: Vec<(f64, f64)> = Vec::with_capacity(raw_pts.len() + 1);
            for (t, w) in raw_pts {
                validate_finite("time", t)?;
                validate_finite("weight", w)?;
                if t < -1e-9 || t > seconds + 1e-9 {
                    return Err(format!(
                        "clip {name:?}: morph {mname:?} time {t} is outside [0, {seconds}]"
                    ));
                }
                track.push((clean_zero(t.clamp(0.0, seconds)), clean_zero(w)));
            }
            track.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            for win in track.windows(2) {
                if (win[1].0 - win[0].0).abs() <= 1e-9 {
                    return Err(format!(
                        "clip {name:?}: duplicate morph {mname:?} key at time {} s",
                        win[0].0
                    ));
                }
            }
            if loop_clip {
                let has_end = track
                    .last()
                    .is_some_and(|(t, _)| (seconds - *t).abs() <= 1e-6);
                if !has_end {
                    let w0 = track[0].1;
                    track.push((seconds, w0));
                }
            }
            morphs.insert(mname, track);
        }

        Ok(Self {
            name,
            seconds,
            keys: sorted,
            morphs,
            loop_clip,
            walk_meta: None,
            ground_fit: false,
            kneel_hold: None,
            hand_layer: None,
            face_layer: false,
            extras: BTreeMap::new(),
        })
    }

    pub fn with_walk_meta(mut self, meta: WalkMeta) -> Self {
        self.walk_meta = Some(meta);
        self
    }

    /// Return a new Clip with updated keys while preserving `walk_meta` and `morphs` if present.
    pub fn with_keys(&self, raw_keys: Vec<(f64, Pose)>) -> Result<Self, String> {
        let mut next = Self::new_with_morphs(
            self.name.clone(),
            self.seconds,
            raw_keys,
            self.morphs.clone(),
            self.loop_clip,
        )?;
        next.walk_meta = self.walk_meta.clone();
        next.ground_fit = self.ground_fit;
        next.kneel_hold = self.kneel_hold.clone();
        next.hand_layer = self.hand_layer.clone();
        next.face_layer = self.face_layer;
        next.extras = self.extras.clone();
        Ok(next)
    }

    /// Evaluate morph target weights at `time` in seconds.
    pub fn evaluate_morph_weights(&self, time: f64) -> BTreeMap<String, f64> {
        let mut out = BTreeMap::new();
        for (k, track) in &self.morphs {
            out.insert(k.clone(), crate::morph::sample_morph_track(track, time));
        }
        out
    }

    /// Validate that every bone referenced in every key exists in the asset's skeletons
    /// and that move offsets appear only on root bones.
    pub fn validate_against_skeletons(&self, skeletons: &[Skeleton]) -> Result<(), String> {
        if self.keys.is_empty() {
            return Ok(());
        }
        if skeletons.is_empty() {
            return Err(format!(
                "clip {:?}: asset has clips but no Skeleton; pass an mw.skeleton(...) to mw.asset(...)",
                self.name
            ));
        }
        let all_bones: Vec<&str> = skeletons
            .iter()
            .flat_map(|s| s.bones.iter().map(|b| b.name.as_str()))
            .collect();

        for (t, pose) in &self.keys {
            for bname in pose.rotations.keys() {
                let found = skeletons
                    .iter()
                    .any(|s| s.resolve_pose_bone_index(bname).is_some());
                if !found {
                    return Err(format!(
                        "clip {:?} at t={}s: unknown bone {bname:?} (available bones: [{}])",
                        self.name,
                        round4(*t),
                        all_bones.join(", ")
                    ));
                }
            }
            // Slice 28: a move may go on any bone (exported as that bone's translation keys).
            for bname in pose.moves.keys() {
                let matched_any = skeletons
                    .iter()
                    .any(|s| s.resolve_pose_bone_index(bname).is_some());
                if !matched_any {
                    return Err(format!(
                        "clip {:?} at t={}s: unknown bone {bname:?} in move offset (available bones: [{}])",
                        self.name,
                        round4(*t),
                        all_bones.join(", ")
                    ));
                }
            }
        }
        Ok(())
    }
}

/// Evaluate local bone rotations and root move offset for `skel` at `time` in `clip`.
pub fn evaluate_clip_pose(clip: &Clip, skel: &Skeleton, time: f64) -> (Vec<Quat>, Vec3) {
    let n_bones = skel.bones.len();
    if clip.keys.is_empty() {
        return (vec![Quat::IDENTITY; n_bones], Vec3::ZERO);
    }

    let t = time.clamp(0.0, clip.seconds);
    let keys = &clip.keys;

    if keys.len() == 1 || t <= keys[0].0 {
        let p = &keys[0].1;
        let rots = (0..n_bones)
            .map(|i| p.rotation_for_bone(skel, i))
            .collect();
        return (rots, p.root_move(skel));
    }

    let last = keys.len() - 1;
    if t >= keys[last].0 {
        let p = &keys[last].1;
        let rots = (0..n_bones)
            .map(|i| p.rotation_for_bone(skel, i))
            .collect();
        return (rots, p.root_move(skel));
    }

    // Binary search for bracketing segment keys[idx].0 <= t <= keys[idx+1].0.
    let mut lo = 0_usize;
    let mut hi = last;
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if keys[mid].0 <= t {
            lo = mid;
        } else {
            hi = mid;
        }
    }

    let (t0, ref p0) = keys[lo];
    let (t1, ref p1) = keys[lo + 1];
    let dt = t1 - t0;
    let u = if dt > 1e-12 {
        ((t - t0) / dt).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let mut rots = Vec::with_capacity(n_bones);
    for i in 0..n_bones {
        let q0 = p0.rotation_for_bone(skel, i);
        let q1 = p1.rotation_for_bone(skel, i);
        rots.push(q0.slerp(q1, u));
    }
    let m0 = p0.root_move(skel);
    let m1 = p1.root_move(skel);
    let root_move = m0.add(m1.sub(m0).scale(u));

    (rots, root_move)
}

/// Slice 28: evaluate every bone's move (translation offset) for `skel` at `time` in `clip`,
/// interpolated linearly between keys like the root move.
pub fn evaluate_clip_moves(clip: &Clip, skel: &Skeleton, time: f64) -> Vec<Vec3> {
    let n_bones = skel.bones.len();
    if clip.keys.is_empty() {
        return vec![Vec3::ZERO; n_bones];
    }
    let t = time.clamp(0.0, clip.seconds);
    let keys = &clip.keys;
    let last = keys.len() - 1;
    if keys.len() == 1 || t <= keys[0].0 {
        return keys[0].1.moves_for(skel);
    }
    if t >= keys[last].0 {
        return keys[last].1.moves_for(skel);
    }
    let mut lo = 0_usize;
    let mut hi = last;
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if keys[mid].0 <= t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let (t0, ref p0) = keys[lo];
    let (t1, ref p1) = keys[lo + 1];
    let dt = t1 - t0;
    let u = if dt > 1e-12 {
        ((t - t0) / dt).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (0..n_bones)
        .map(|i| {
            let m0 = p0.move_for_bone(skel, i);
            let m1 = p1.move_for_bone(skel, i);
            m0.add(m1.sub(m0).scale(u))
        })
        .collect()
}

/// Forward kinematics for a skeleton given local bone rotations and root offset.
/// Returns `(world_head_positions, world_rotations, skin_matrices)`.
pub fn compute_skeleton_world_poses(
    skel: &Skeleton,
    local_rots: &[Quat],
    root_move: Vec3,
) -> (Vec<Vec3>, Vec<Quat>, Vec<SkinMatrix>) {
    let mut moves = vec![Vec3::ZERO; skel.bones.len()];
    if skel.root_index < moves.len() {
        moves[skel.root_index] = root_move;
    }
    compute_skeleton_world_poses_moved(skel, local_rots, &moves)
}

/// Slice 28: forward kinematics with a move on any bone. A bone's move offsets its head in its
/// parent's turned frame (world axes for a bone without a parent), like a glTF node translation.
pub fn compute_skeleton_world_poses_moved(
    skel: &Skeleton,
    local_rots: &[Quat],
    moves: &[Vec3],
) -> (Vec<Vec3>, Vec<Quat>, Vec<SkinMatrix>) {
    let n = skel.bones.len();
    let mut world_pos = vec![Vec3::ZERO; n];
    let mut world_rot = vec![Quat::IDENTITY; n];
    let mut skin_mats = vec![SkinMatrix::IDENTITY; n];

    for i in 0..n {
        let bone = &skel.bones[i];
        let offset = moves.get(i).copied().unwrap_or(Vec3::ZERO);
        match skel.parent_indices[i] {
            None => {
                world_pos[i] = bone.head.add(offset);
                world_rot[i] = local_rots[i].normalize();
            }
            Some(p) => {
                let local_t = bone.head.sub(skel.bones[p].head).add(offset);
                world_pos[i] = world_pos[p].add(world_rot[p].rotate_vec(local_t));
                world_rot[i] = world_rot[p].mul(local_rots[i]).normalize();
            }
        }
        let rot_m = world_rot[i].to_mat3();
        let trans = world_pos[i].sub(rot_m.mul_vec(bone.head));
        skin_mats[i] = SkinMatrix {
            linear: rot_m,
            translation: trans,
        };
    }

    (world_pos, world_rot, skin_mats)
}

/// Build a deformed `SceneMesh` representing the asset posed at `time` in `clip`.
pub fn pose_scene_at_clip_time(rest: &SceneMesh, clip: &Clip, time: f64) -> SceneMesh {
    let mut mw = if !clip.morphs.is_empty() {
        clip.evaluate_morph_weights(time)
    } else {
        BTreeMap::new()
    };
    // Slice 74 Item 2: couple upper-lid follow (`blinkLeft` / `blinkRight`) whenever `LeftEye`
    // or `RightEye` pitches downward so looking down does not expose white sclera above the iris.
    if !rest.skeletons.is_empty() && !clip.keys.is_empty() {
        let base_blink = mw.get("blink").copied().unwrap_or(0.0);
        for skel in &rest.skeletons {
            let (local_rots, _) = evaluate_clip_pose(clip, skel, time);
            for (bname, mname) in [("LeftEye", "blinkLeft"), ("RightEye", "blinkRight")] {
                if let Some(bi) = skel.bone_index(bname) {
                    let fw = eye_down_lid_follow_weight(local_rots[bi], skel.bones[bi].gaze_clamp);
                    if fw > 1e-4 {
                        let cur = mw.get(mname).copied().unwrap_or(0.0).max(base_blink);
                        if fw > cur {
                            mw.insert(mname.to_string(), fw);
                        }
                    }
                }
            }
        }
    }
    let morphed = if !mw.is_empty() {
        Some(crate::morph::evaluate_scene_morphs(rest, &mw))
    } else {
        None
    };
    if rest.skeletons.is_empty() || clip.keys.is_empty() {
        return morphed.unwrap_or_else(|| rest.clone());
    }
    let base = morphed.as_ref().unwrap_or(rest);
    let mut skin_mats_by_skel = Vec::with_capacity(base.skeletons.len());
    for skel in &base.skeletons {
        let (local_rots, _) = evaluate_clip_pose(clip, skel, time);
        let moves = evaluate_clip_moves(clip, skel, time);
        let (_, _, mats) = compute_skeleton_world_poses_moved(skel, &local_rots, &moves);
        skin_mats_by_skel.push(mats);
    }
    deform_scene_mesh(base, &skin_mats_by_skel)
}

/// Sample a bone's world head position at `time` in `clip` (useful for tests & Godot comparison).
pub fn sample_bone_world_position(
    skel: &Skeleton,
    clip: &Clip,
    bone_name: &str,
    time: f64,
) -> Option<Vec3> {
    let idx = skel.bone_index(bone_name)?;
    let (local_rots, _) = evaluate_clip_pose(clip, skel, time);
    let moves = evaluate_clip_moves(clip, skel, time);
    let (world_pos, _, _) = compute_skeleton_world_poses_moved(skel, &local_rots, &moves);
    Some(world_pos[idx])
}

/// Build an in-place looping walk clip using analytic two-bone IK in each leg's rest plane.
#[allow(clippy::too_many_arguments)]
pub fn build_walk_clip(
    skeleton: &Skeleton,
    legs: &[Leg],
    seconds: f64,
    stride: f64,
    lift: f64,
    lands: &HashMap<String, f64>,
    down: f64,
    body_bob: f64,
    body_roll: f64,
    name: String,
) -> Result<Clip, String> {
    validate_name("name", &name)?;
    validate_positive_finite("seconds", seconds)?;
    validate_positive_finite("stride", stride)?;
    validate_finite("lift", lift)?;
    if lift < 0.0 {
        return Err(format!("lift: invalid value {lift}; must be >= 0"));
    }
    validate_finite("down", down)?;
    if !(0.0 < down && down < 1.0) {
        return Err(format!(
            "down: invalid value {down}; must be strictly between 0 and 1"
        ));
    }
    validate_finite("body_bob", body_bob)?;
    if body_bob < 0.0 {
        return Err(format!("body_bob: invalid value {body_bob}; must be >= 0"));
    }
    validate_finite("body_roll", body_roll)?;

    if legs.is_empty() {
        return Err("legs: must contain at least one Leg".to_string());
    }

    struct ResolvedLeg {
        upper_idx: usize,
        lower_idx: usize,
        foot_idx: usize,
        parent_idx: Option<usize>,
        land: f64,
        ground: f64,
        h_u: Vec3,
        h_f: Vec3,
        l1: f64,
        l2: f64,
        rest_plane_n: Vec3,
        rest_knee_hint: Vec3,
        u_rest_basis: Mat3,
        l_rest_basis: Mat3,
    }

    let mut resolved_legs = Vec::with_capacity(legs.len());
    let mut upper_names_seen = Vec::with_capacity(legs.len());

    for leg in legs {
        let Some(u_idx) = skeleton.bone_index(&leg.upper) else {
            return Err(format!(
                "walk: leg upper bone {:?} not found in skeleton {:?}",
                leg.upper, skeleton.name
            ));
        };
        let Some(l_idx) = skeleton.bone_index(&leg.lower) else {
            return Err(format!(
                "walk: leg lower bone {:?} not found in skeleton {:?}",
                leg.lower, skeleton.name
            ));
        };
        let Some(f_idx) = skeleton.bone_index(&leg.foot) else {
            return Err(format!(
                "walk: leg foot bone {:?} not found in skeleton {:?}",
                leg.foot, skeleton.name
            ));
        };
        if skeleton.parent_indices[l_idx] != Some(u_idx) {
            return Err(format!(
                "walk: leg lower bone {:?} must have parent {:?}",
                leg.lower, leg.upper
            ));
        }
        if skeleton.parent_indices[f_idx] != Some(l_idx) {
            return Err(format!(
                "walk: leg foot bone {:?} must have parent {:?}",
                leg.foot, leg.lower
            ));
        }
        let Some(&raw_land) = lands.get(&leg.upper) else {
            return Err(format!(
                "lands: missing landing phase fraction for leg {:?}",
                leg.upper
            ));
        };
        validate_finite(&format!("lands[{:?}]", leg.upper), raw_land)?;
        let land = raw_land.rem_euclid(1.0);
        upper_names_seen.push(leg.upper.clone());

        let h_u = skeleton.bones[u_idx].head;
        let h_l = skeleton.bones[l_idx].head;
        let h_f = skeleton.bones[f_idx].head;
        let v_u = h_l.sub(h_u);
        let v_l = h_f.sub(h_l);
        let l1 = v_u.length();
        let l2 = v_l.length();
        if l1 <= 1e-6 || l2 <= 1e-6 {
            return Err(format!(
                "walk: leg ({:?}, {:?}, {:?}) has zero-length upper or lower bone span",
                leg.upper, leg.lower, leg.foot
            ));
        }

        let w_rest = v_u.add(v_l);
        let c_rest = v_u.cross(v_l);
        let rest_plane_n = if c_rest.length() > 1e-6 * l1 * l2 {
            c_rest.normalize()
        } else {
            // Straight leg at rest: default sagittal plane with forward (+Z) knee bend.
            let front = Vec3::new(0.0, 0.0, 1.0);
            let n = front.cross(w_rest);
            if n.length() > 1e-6 {
                n.normalize()
            } else {
                Vec3::new(1.0, 0.0, 0.0)
            }
        };
        let rest_knee_hint = {
            let h = w_rest.cross(rest_plane_n);
            if h.length() > 1e-9 {
                h.normalize()
            } else {
                Vec3::new(0.0, 0.0, 1.0)
            }
        };

        // Orthonormal rest bases for upper and lower bones: e1 along bone, e3 = plane normal.
        let u1 = v_u.scale(1.0 / l1);
        let u3 = rest_plane_n;
        let u2 = u3.cross(u1).normalize();
        let u_rest_basis = Mat3::from_columns(u1, u2, u3);

        let l1_vec = v_l.scale(1.0 / l2);
        let l3 = rest_plane_n;
        let l2_vec = l3.cross(l1_vec).normalize();
        let l_rest_basis = Mat3::from_columns(l1_vec, l2_vec, l3);

        resolved_legs.push(ResolvedLeg {
            upper_idx: u_idx,
            lower_idx: l_idx,
            foot_idx: f_idx,
            parent_idx: skeleton.parent_indices[u_idx],
            land,
            ground: leg.ground,
            h_u,
            h_f,
            l1,
            l2,
            rest_plane_n,
            rest_knee_hint,
            u_rest_basis,
            l_rest_basis,
        });
    }

    for key in lands.keys() {
        if !upper_names_seen.iter().any(|u| u == key) {
            return Err(format!(
                "lands: unknown leg upper bone {key:?}; expected one of [{}]",
                upper_names_seen.join(", ")
            ));
        }
    }

    let land_0 = resolved_legs[0].land;
    let roll_sign = if resolved_legs[0].h_u.x >= 0.0 {
        -1.0
    } else {
        1.0
    };
    let root_name = skeleton.root_bone().name.clone();

    let steps = (seconds * 24.0).round().max(1.0) as usize;
    let mut keys: Vec<(f64, Pose)> = Vec::with_capacity(steps + 1);

    for step in 0..steps {
        let phase = (step as f64) / (steps as f64);
        let t = seconds * phase;

        // Body bob: drops by up to body_bob at double-support (legs spread) and rises to 0 at mid-stance.
        let dy = -0.5 * body_bob * (1.0 + (4.0 * PI * (phase - land_0)).cos());
        let root_move = Vec3::new(0.0, clean_zero(dy), 0.0);

        // Body roll about front (+Z), gentle lateral weight transfer toward the supporting side.
        let roll_deg = roll_sign * body_roll * (2.0 * PI * (phase - land_0)).sin();
        let q_root = Quat::from_axis_angle_deg(Direction::Front.unit_vec(), roll_deg);

        // Compute world poses of non-leg bones (root + spine chain) first so hip position is exact.
        let mut local_rots = vec![Quat::IDENTITY; skeleton.bones.len()];
        local_rots[skeleton.root_index] = q_root;
        let (base_world_pos, base_world_rot, _) =
            compute_skeleton_world_poses(skeleton, &local_rots, root_move);

        let mut pose = Pose::empty();
        if body_bob > 0.0 {
            pose.moves.insert(root_name.clone(), root_move);
        }
        if body_roll.abs() > 0.0 {
            pose.rotations.insert(root_name.clone(), q_root);
        }

        for rleg in &resolved_legs {
            let (parent_world_pos, parent_world_rot, p_hip) = match rleg.parent_idx {
                Some(p) => {
                    let wp = base_world_pos[p];
                    let wr = base_world_rot[p];
                    let local_hip = rleg.h_u.sub(skeleton.bones[p].head);
                    (wp, wr, wp.add(wr.rotate_vec(local_hip)))
                }
                None => (rleg.h_u, Quat::IDENTITY, rleg.h_u),
            };
            let _ = parent_world_pos;

            // Foot trajectory in walker's frame (moving forward at stride / seconds).
            let cycle_u = (phase - rleg.land).rem_euclid(1.0);
            let (z_off, y_off) = if cycle_u <= down {
                let u_down = cycle_u / down;
                ((0.5 - u_down) * down * stride, 0.0)
            } else {
                let u_up = (cycle_u - down) / (1.0 - down);
                let s = 0.5 - 0.5 * (PI * u_up).cos();
                ((-0.5 + s) * down * stride, lift * (PI * u_up).sin())
            };

            let p_target = Vec3::new(rleg.h_f.x, rleg.h_f.y + y_off, rleg.h_f.z + z_off);
            let d_vec = p_target.sub(p_hip);
            let raw_dist = d_vec.length();

            let min_reach = (rleg.l1 - rleg.l2).abs() + 1e-5;
            let max_reach = (rleg.l1 + rleg.l2) - 1e-5;
            let d_clamped = raw_dist.clamp(min_reach, max_reach);
            let d_hat = if raw_dist > 1e-9 {
                d_vec.scale(1.0 / raw_dist)
            } else {
                Vec3::new(0.0, -1.0, 0.0)
            };

            // Law of cosines for angle at hip.
            let cos_alpha = ((rleg.l1 * rleg.l1 + d_clamped * d_clamped - rleg.l2 * rleg.l2)
                / (2.0 * rleg.l1 * d_clamped))
                .clamp(-1.0, 1.0);
            let sin_alpha = (1.0 - cos_alpha * cos_alpha).max(0.0).sqrt();

            // Project rest knee-side hint perpendicular to d_hat so knee bends in the leg's rest plane.
            let k_perp = rleg
                .rest_knee_hint
                .sub(d_hat.scale(rleg.rest_knee_hint.dot(d_hat)));
            let k_hat = if k_perp.length() > 1e-9 {
                k_perp.normalize()
            } else {
                d_hat.cross(rleg.rest_plane_n).normalize()
            };

            let p_knee = p_hip
                .add(d_hat.scale(rleg.l1 * cos_alpha))
                .add(k_hat.scale(rleg.l1 * sin_alpha));
            let p_ankle_solved = p_hip.add(d_hat.scale(d_clamped));

            let n_solved = {
                let n = k_hat.cross(d_hat);
                if n.length() > 1e-9 {
                    n.normalize()
                } else {
                    rleg.rest_plane_n
                }
            };

            // Solved world rotation for upper bone (zero twist).
            let u1_p = p_knee.sub(p_hip).normalize();
            let u3_p = n_solved;
            let u2_p = u3_p.cross(u1_p).normalize();
            let u_world_mat =
                Mat3::from_columns(u1_p, u2_p, u3_p).mul_mat(transpose_mat3(rleg.u_rest_basis));
            let q_u_world = Quat::from_mat3(u_world_mat);

            // Solved world rotation for lower bone (zero twist).
            let l1_p = p_ankle_solved.sub(p_knee).normalize();
            let l3_p = n_solved;
            let l2_p = l3_p.cross(l1_p).normalize();
            let l_world_mat =
                Mat3::from_columns(l1_p, l2_p, l3_p).mul_mat(transpose_mat3(rleg.l_rest_basis));
            let q_l_world = Quat::from_mat3(l_world_mat);

            // Keep foot level with world ground.
            let q_f_world = Quat::IDENTITY;

            // Convert world rotations into parent-local bone rotations.
            let q_u_local = parent_world_rot.conjugate().mul(q_u_world).normalize();
            let q_l_local = q_u_world.conjugate().mul(q_l_world).normalize();
            let q_f_local = q_l_world.conjugate().mul(q_f_world).normalize();

            pose.rotations
                .insert(skeleton.bones[rleg.upper_idx].name.clone(), q_u_local);
            pose.rotations
                .insert(skeleton.bones[rleg.lower_idx].name.clone(), q_l_local);
            pose.rotations
                .insert(skeleton.bones[rleg.foot_idx].name.clone(), q_f_local);
        }

        keys.push((clean_zero(t), pose));
    }

    // Exact closing key at t = seconds matching t = 0.0.
    let first_pose = keys[0].1.clone();
    keys.push((seconds, first_pose));

    let walk_meta = WalkMeta {
        skeleton_name: skeleton.name.clone(),
        legs: resolved_legs
            .iter()
            .map(|r| WalkLegMeta {
                upper: skeleton.bones[r.upper_idx].name.clone(),
                lower: skeleton.bones[r.lower_idx].name.clone(),
                foot: skeleton.bones[r.foot_idx].name.clone(),
                land: r.land,
                ground: r.ground,
            })
            .collect(),
        down,
        stride,
        seconds,
    };

    Ok(Clip {
        name,
        seconds,
        keys,
        morphs: BTreeMap::new(),
        loop_clip: true,
        walk_meta: Some(walk_meta),
        ground_fit: false,
        kneel_hold: None,
        hand_layer: None,
        face_layer: false,
        extras: BTreeMap::new(),
    })
}

fn transpose_mat3(m: Mat3) -> Mat3 {
    let a = m.m;
    Mat3 {
        m: [
            [a[0][0], a[1][0], a[2][0]],
            [a[0][1], a[1][1], a[2][1]],
            [a[0][2], a[1][2], a[2][2]],
        ],
    }
}

/// Per-clip summary reported in `report.json["clips"]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipReport {
    pub name: String,
    pub seconds: f64,
    pub keys: usize,
    #[serde(rename = "loop")]
    pub loop_clip: bool,
    pub below_ground_m: f64,
    pub foot_slide_m: Option<f64>,
    pub loop_diff_deg: f64,
    pub loop_diff_m: f64,
    pub floating_clusters: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed_mps: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub events: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grips: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seat_point: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub displacement_m: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub active_morphs: Option<Vec<String>>,
}

struct DedupSkinnedPart {
    skeleton_index: usize,
    verts: Vec<(Vec3, [u16; 4], [f32; 4])>,
    tri_corners: Vec<[u32; 3]>,
}

fn build_dedup_skinned_part(pm: &PartMesh, need_corners: bool) -> Option<DedupSkinnedPart> {
    let sd = pm.skin_data.as_ref()?;
    if pm.triangles.is_empty() {
        return None;
    }
    type Key = (u64, u64, u64, [u16; 4], [u32; 4]);
    let mut map: HashMap<Key, u32> = HashMap::with_capacity(pm.triangles.len());
    let mut verts: Vec<(Vec3, [u16; 4], [f32; 4])> = Vec::with_capacity(pm.triangles.len());
    let mut tri_corners = if need_corners {
        Vec::with_capacity(pm.triangles.len())
    } else {
        Vec::new()
    };
    for (ti, tri) in pm.triangles.iter().enumerate() {
        let mut c = [0u32; 3];
        for vi in 0..3 {
            let p = tri.v[vi];
            let js = sd.tri_joints[ti][vi];
            let ws = sd.tri_weights[ti][vi];
            let key: Key = (
                p.x.to_bits(),
                p.y.to_bits(),
                p.z.to_bits(),
                js,
                [ws[0].to_bits(), ws[1].to_bits(), ws[2].to_bits(), ws[3].to_bits()],
            );
            let idx = *map.entry(key).or_insert_with(|| {
                let id = verts.len() as u32;
                verts.push((p, js, ws));
                id
            });
            c[vi] = idx;
        }
        if need_corners {
            tri_corners.push(c);
        }
    }
    Some(DedupSkinnedPart {
        skeleton_index: sd.skeleton_index,
        verts,
        tri_corners,
    })
}

fn active_morphs_for_part(
    pm: &PartMesh,
    weights: Option<&BTreeMap<String, f64>>,
    out: &mut Vec<(usize, f64)>,
) {
    out.clear();
    let Some(weights) = weights else {
        return;
    };
    if weights.is_empty() || pm.morph_targets.is_empty() {
        return;
    }
    for (mi, mt) in pm.morph_targets.iter().enumerate() {
        let scoped = format!("{}.{}", pm.name, mt.name);
        let w = weights
            .get(&scoped)
            .or_else(|| weights.get(&mt.name))
            .copied()
            .unwrap_or(0.0);
        if w.abs() > 1e-9 {
            out.push((mi, w));
        }
    }
}

#[inline]
fn skin_point_y(p: Vec3, js: &[u16; 4], ws: &[f32; 4], mats: &[SkinMatrix]) -> f64 {
    let mut y = 0.0;
    for slot in 0..4 {
        let w = ws[slot] as f64;
        if w > 0.0 {
            let m = &mats[js[slot] as usize];
            let ty = m.linear.m[1][0] * p.x
                + m.linear.m[1][1] * p.y
                + m.linear.m[1][2] * p.z
                + m.translation.y;
            y += ty * w;
        }
    }
    y
}

#[inline]
pub(crate) fn skin_point_xyz(p: Vec3, js: &[u16; 4], ws: &[f32; 4], mats: &[SkinMatrix]) -> Vec3 {
    let mut acc = Vec3::ZERO;
    for slot in 0..4 {
        let w = ws[slot] as f64;
        if w > 0.0 {
            let m = &mats[js[slot] as usize];
            acc = acc.add(m.transform_point(p).scale(w));
        }
    }
    acc
}

fn evaluate_skin_mats(
    rest_scene: &SceneMesh,
    clip: &Clip,
    t: f64,
    out: &mut Vec<Vec<SkinMatrix>>,
) {
    out.clear();
    if rest_scene.skeletons.is_empty() || clip.keys.is_empty() {
        return;
    }
    for skel in &rest_scene.skeletons {
        let (local_rots, _) = evaluate_clip_pose(clip, skel, t);
        let moves = evaluate_clip_moves(clip, skel, t);
        let (_, _, mats) = compute_skeleton_world_poses_moved(skel, &local_rots, &moves);
        out.push(mats);
    }
}

/// Run all Slice 6 clip checks:
/// - `clip_loop` (error): looping clip whose end pose differs from start pose
/// - `clip_below_ground` (warning): in 48 samples, geometry dips > 1 cm below y = 0
/// - `clip_foot_slide` (warning): for walk clips, planted foot moves > 2 cm during down phase
/// - `floating_when_moved` (warning): at 8 samples, contact clusters exceed rest clusters
pub fn run_clip_checks(
    rest_scene: &SceneMesh,
    rest_cluster_count: usize,
) -> (Vec<ClipReport>, Vec<ReportIssue>, Vec<ReportIssue>) {
    let mut reports = Vec::with_capacity(rest_scene.clips.len());
    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    if rest_scene.clips.is_empty() {
        return (reports, errors, warnings);
    }

    let need_floating = rest_scene.meshes.len() > 1;
    let dedup_parts: Vec<Option<DedupSkinnedPart>> = rest_scene
        .meshes
        .iter()
        .map(|pm| build_dedup_skinned_part(pm, need_floating))
        .collect();

    // Lightweight position-only buffers reused across all floating_when_moved samples (zero
    // SceneMesh / morph-target clones and no normal recomputation).
    let mut posed_tris: Vec<Vec<[Vec3; 3]>> = if need_floating {
        rest_scene
            .meshes
            .iter()
            .map(|pm| pm.triangles.iter().map(|t| t.v).collect())
            .collect()
    } else {
        Vec::new()
    };
    let mut posed_bounds: Vec<Aabb> = if need_floating {
        rest_scene.meshes.iter().map(|pm| pm.bounds).collect()
    } else {
        Vec::new()
    };
    let mut part_dirty: Vec<bool> = vec![false; if need_floating { rest_scene.meshes.len() } else { 0 }];
    let mut skinned_verts: Vec<Vec3> = Vec::new();
    let mut active_morphs: Vec<(usize, f64)> = Vec::new();
    let mut skin_mats_by_skel: Vec<Vec<SkinMatrix>> = Vec::with_capacity(rest_scene.skeletons.len());

    for clip in &rest_scene.clips {
        // 1. clip_loop check (error if looping clip end != start)
        let mut loop_diff_deg = 0.0_f64;
        let mut loop_diff_m = 0.0_f64;
        let mut diff_bones: Vec<String> = Vec::new();

        if clip.loop_clip {
            for skel in &rest_scene.skeletons {
                if clip.keys.is_empty() {
                    break;
                }
                let (rots_start, _) = evaluate_clip_pose(clip, skel, 0.0);
                let (rots_end, _) = evaluate_clip_pose(clip, skel, clip.seconds);
                let moves_start = evaluate_clip_moves(clip, skel, 0.0);
                let moves_end = evaluate_clip_moves(clip, skel, clip.seconds);
                for (i, bone) in skel.bones.iter().enumerate() {
                    let deg = rots_start[i].angle_deg_to(rots_end[i]);
                    if deg > loop_diff_deg {
                        loop_diff_deg = deg;
                    }
                    let mut differs = deg > CLIP_LOOP_ANGLE_TOLERANCE_DEG;
                    {
                        let dm = moves_end[i].sub(moves_start[i]).length();
                        if dm > loop_diff_m {
                            loop_diff_m = dm;
                        }
                        if dm > CLIP_LOOP_MOVE_TOLERANCE_M {
                            differs = true;
                        }
                    }
                    if differs {
                        diff_bones.push(bone.name.clone());
                    }
                }
            }
            if !diff_bones.is_empty() {
                let mut issue = ReportIssue::new(
                    "clip_loop",
                    format!(
                        "Looping clip {:?} has different start and end poses on bone(s): {} (max angle diff {} deg, root move diff {} m).",
                        clip.name,
                        diff_bones.join(", "),
                        round4(loop_diff_deg),
                        round4(loop_diff_m),
                    ),
                );
                issue.clip = Some(clip.name.clone());
                issue.bones = Some(diff_bones);
                errors.push(issue);
            }
            for (mname, track) in &clip.morphs {
                let w0 = crate::morph::sample_morph_track(track, 0.0);
                let w1 = crate::morph::sample_morph_track(track, clip.seconds);
                if (w1 - w0).abs() > 1e-4 {
                    let mut issue = ReportIssue::new(
                        "clip_loop",
                        format!(
                            "Looping clip {:?} morph {:?} ends at weight {} != start weight {}.",
                            clip.name,
                            mname,
                            round4(w1),
                            round4(w0),
                        ),
                    );
                    issue.clip = Some(clip.name.clone());
                    errors.push(issue);
                }
            }
        }

        // 2. clip_below_ground check across 48 samples (in-place deduplicated Y evaluation)
        let mut worst_min_y = 0.0_f64;
        let mut worst_below_t = 0.0_f64;
        let mut worst_below_part: Option<String> = None;
        let mut prev_ground_mats: Option<Vec<Vec<SkinMatrix>>> = None;
        let mut prev_ground_result: Option<(f64, Option<usize>)> = None;
        let has_clip_morphs = !clip.morphs.is_empty();
        for s in 0..CLIP_GROUND_SAMPLES {
            let frac = if clip.loop_clip {
                (s as f64) / (CLIP_GROUND_SAMPLES as f64)
            } else {
                (s as f64) / ((CLIP_GROUND_SAMPLES - 1) as f64)
            };
            let t = clip.seconds * frac;
            evaluate_skin_mats(rest_scene, clip, t, &mut skin_mats_by_skel);
            let (sample_min_y, sample_min_part) = if !has_clip_morphs
                && prev_ground_mats
                    .as_deref()
                    .is_some_and(|pm| pm == skin_mats_by_skel.as_slice())
            {
                prev_ground_result.unwrap()
            } else {
                let mw = if has_clip_morphs {
                    Some(clip.evaluate_morph_weights(t))
                } else {
                    None
                };
                let mut best_y = f64::INFINITY;
                let mut best_part: Option<usize> = None;
                let has_skin_mats = !skin_mats_by_skel.is_empty();
                for (pi, pm) in rest_scene.meshes.iter().enumerate() {
                    if pm.triangles.is_empty() {
                        continue;
                    }
                    active_morphs_for_part(pm, mw.as_ref(), &mut active_morphs);
                    let part_min_y = if active_morphs.is_empty() {
                        if has_skin_mats {
                            if let Some(ref dp) = dedup_parts[pi] {
                                let mats = &skin_mats_by_skel[dp.skeleton_index];
                                let mut my = f64::INFINITY;
                                for &(p, js, ws) in &dp.verts {
                                    let y = skin_point_y(p, &js, &ws, mats);
                                    if y < my {
                                        my = y;
                                    }
                                }
                                my
                            } else {
                                pm.bounds.min.y
                            }
                        } else {
                            pm.bounds.min.y
                        }
                    } else {
                        let sd = if has_skin_mats { pm.skin_data.as_ref() } else { None };
                        let mats = sd.map(|s| &skin_mats_by_skel[s.skeleton_index]);
                        let mut my = f64::INFINITY;
                        for (ti, tri) in pm.triangles.iter().enumerate() {
                            for vi in 0..3 {
                                let mut p = tri.v[vi];
                                for &(mi, w) in &active_morphs {
                                    p = p.add(pm.morph_targets[mi].tri_pos_deltas[ti][vi].scale(w));
                                }
                                let y = if let (Some(s), Some(ms)) = (sd, mats) {
                                    skin_point_y(p, &s.tri_joints[ti][vi], &s.tri_weights[ti][vi], ms)
                                } else {
                                    p.y
                                };
                                if y < my {
                                    my = y;
                                }
                            }
                        }
                        my
                    };
                    if best_part.is_none() || part_min_y.total_cmp(&best_y).is_lt() {
                        best_y = part_min_y;
                        best_part = Some(pi);
                    }
                }
                let res = if best_part.is_some() {
                    (best_y, best_part)
                } else {
                    (rest_scene.bounds.min.y, None)
                };
                if !has_clip_morphs {
                    prev_ground_mats = Some(skin_mats_by_skel.clone());
                    prev_ground_result = Some(res);
                }
                res
            };
            if sample_min_y < worst_min_y {
                worst_min_y = sample_min_y;
                worst_below_t = t;
                worst_below_part = sample_min_part.map(|pi| rest_scene.meshes[pi].name.clone());
            }
        }
        let below_ground_m = (-worst_min_y).max(0.0);
        if below_ground_m > CLIP_BELOW_GROUND_TOLERANCE_M + 1e-9 {
            let mut issue = ReportIssue::new(
                "clip_below_ground",
                format!(
                    "Clip {:?} dips {} m below ground (lowest y = {} m at t = {} s{}; limit 0.01 m).",
                    clip.name,
                    round4(below_ground_m),
                    round4(worst_min_y),
                    round4(worst_below_t),
                    worst_below_part
                        .as_ref()
                        .map(|p| format!(", lowest part '{p}'"))
                        .unwrap_or_default(),
                ),
            );
            issue.part = worst_below_part.clone();
            issue.clip = Some(clip.name.clone());
            issue.lowest_y_m = Some(round4(worst_min_y));
            issue.time_s = Some(round4(worst_below_t));
            warnings.push(issue);
        }

        // 3. clip_foot_slide check for walk clips
        let foot_slide_m = if let Some(ref wm) = clip.walk_meta {
            let mut worst_slide = 0.0_f64;
            let mut worst_leg = String::new();
            if let Some(skel) = rest_scene
                .skeletons
                .iter()
                .find(|s| s.name == wm.skeleton_name)
                .or_else(|| rest_scene.skeletons.first())
            {
                let v_fwd = wm.stride / wm.seconds;
                const DOWN_SAMPLES: usize = 24;
                for leg in &wm.legs {
                    let Some(f_idx) = skel.bone_index(&leg.foot) else {
                        continue;
                    };
                    let f_bone = &skel.bones[f_idx];
                    // Ground contact point under the foot bone in rest pose.
                    let rest_ground_pt = Vec3::new(
                        0.5 * (f_bone.head.x + f_bone.tail.x),
                        leg.ground,
                        0.5 * (f_bone.head.z + f_bone.tail.z),
                    );
                    let mut p0_world: Option<Vec3> = None;
                    for k in 0..=DOWN_SAMPLES {
                        let u = (k as f64) / (DOWN_SAMPLES as f64);
                        let dt = u * wm.down * wm.seconds;
                        let phase = (leg.land + u * wm.down).rem_euclid(1.0);
                        let t = phase * clip.seconds;
                        let (local_rots, _) = evaluate_clip_pose(clip, skel, t);
                        let moves = evaluate_clip_moves(clip, skel, t);
                        let (_, _, mats) =
                            compute_skeleton_world_poses_moved(skel, &local_rots, &moves);
                        let p_local = mats[f_idx].transform_point(rest_ground_pt);
                        // Add walker's forward ground travel along +Z.
                        let p_ground = p_local.add(Vec3::new(0.0, 0.0, v_fwd * dt));
                        match p0_world {
                            None => p0_world = Some(p_ground),
                            Some(p0) => {
                                let slide = p_ground.sub(p0).length();
                                if slide > worst_slide {
                                    worst_slide = slide;
                                    worst_leg = leg.foot.clone();
                                }
                            }
                        }
                    }
                }
            }
            if worst_slide > CLIP_FOOT_SLIDE_TOLERANCE_M + 1e-9 {
                let mut issue = ReportIssue::new(
                    "clip_foot_slide",
                    format!(
                        "Walk clip {:?} foot {:?} slides {} m during its planted down phase (limit 0.02 m).",
                        clip.name,
                        worst_leg,
                        round4(worst_slide),
                    ),
                );
                issue.clip = Some(clip.name.clone());
                issue.distance_m = Some(round4(worst_slide));
                warnings.push(issue);
            }
            Some(round4(worst_slide))
        } else {
            None
        };

        // 4. floating_when_moved check across 8 clip samples (skipped on <= 1-part scenes)
        let mut max_clusters = rest_cluster_count;
        let mut worst_floating: Option<(f64, Vec<crate::checks::ClusterInfo>)> = None;
        if need_floating {
            let mut prev_float_mats: Option<Vec<Vec<SkinMatrix>>> = None;
            for s in 0..CLIP_FLOATING_SAMPLES {
                let frac = if clip.loop_clip {
                    (s as f64) / (CLIP_FLOATING_SAMPLES as f64)
                } else {
                    (s as f64) / ((CLIP_FLOATING_SAMPLES - 1) as f64)
                };
                let t = clip.seconds * frac;
                evaluate_skin_mats(rest_scene, clip, t, &mut skin_mats_by_skel);
                if !has_clip_morphs
                    && prev_float_mats
                        .as_deref()
                        .is_some_and(|pm| pm == skin_mats_by_skel.as_slice())
                {
                    continue;
                }
                let mw = if has_clip_morphs {
                    Some(clip.evaluate_morph_weights(t))
                } else {
                    None
                };
                let has_skin_mats = !skin_mats_by_skel.is_empty();
                let mut scene_min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
                let mut scene_max = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);

                for (pi, pm) in rest_scene.meshes.iter().enumerate() {
                    if pm.triangles.is_empty() {
                        continue;
                    }
                    active_morphs_for_part(pm, mw.as_ref(), &mut active_morphs);
                    if active_morphs.is_empty() {
                        if has_skin_mats {
                            if let Some(ref dp) = dedup_parts[pi] {
                                let mats = &skin_mats_by_skel[dp.skeleton_index];
                                skinned_verts.clear();
                                skinned_verts.reserve(dp.verts.len());
                                let mut min_p = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
                                let mut max_p = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
                                for &(p, js, ws) in &dp.verts {
                                    let q = skin_point_xyz(p, &js, &ws, mats);
                                    min_p.x = min_p.x.min(q.x);
                                    min_p.y = min_p.y.min(q.y);
                                    min_p.z = min_p.z.min(q.z);
                                    max_p.x = max_p.x.max(q.x);
                                    max_p.y = max_p.y.max(q.y);
                                    max_p.z = max_p.z.max(q.z);
                                    skinned_verts.push(q);
                                }
                                let dst = &mut posed_tris[pi];
                                for (ti, c) in dp.tri_corners.iter().enumerate() {
                                    dst[ti] = [
                                        skinned_verts[c[0] as usize],
                                        skinned_verts[c[1] as usize],
                                        skinned_verts[c[2] as usize],
                                    ];
                                }
                                posed_bounds[pi] = Aabb { min: min_p, max: max_p };
                                part_dirty[pi] = true;
                            } else if part_dirty[pi] {
                                for (ti, tri) in pm.triangles.iter().enumerate() {
                                    posed_tris[pi][ti] = tri.v;
                                }
                                posed_bounds[pi] = pm.bounds;
                                part_dirty[pi] = false;
                            }
                        } else if part_dirty[pi] {
                            for (ti, tri) in pm.triangles.iter().enumerate() {
                                posed_tris[pi][ti] = tri.v;
                            }
                            posed_bounds[pi] = pm.bounds;
                            part_dirty[pi] = false;
                        }
                    } else {
                        let sd = if has_skin_mats { pm.skin_data.as_ref() } else { None };
                        let mats = sd.map(|s| &skin_mats_by_skel[s.skeleton_index]);
                        let mut min_p = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
                        let mut max_p = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
                        let dst = &mut posed_tris[pi];
                        for (ti, tri) in pm.triangles.iter().enumerate() {
                            let mut dv = [Vec3::ZERO; 3];
                            for vi in 0..3 {
                                let mut p = tri.v[vi];
                                for &(mi, w) in &active_morphs {
                                    p = p.add(pm.morph_targets[mi].tri_pos_deltas[ti][vi].scale(w));
                                }
                                let q = if let (Some(s), Some(ms)) = (sd, mats) {
                                    skin_point_xyz(p, &s.tri_joints[ti][vi], &s.tri_weights[ti][vi], ms)
                                } else {
                                    p
                                };
                                min_p.x = min_p.x.min(q.x);
                                min_p.y = min_p.y.min(q.y);
                                min_p.z = min_p.z.min(q.z);
                                max_p.x = max_p.x.max(q.x);
                                max_p.y = max_p.y.max(q.y);
                                max_p.z = max_p.z.max(q.z);
                                dv[vi] = q;
                            }
                            dst[ti] = dv;
                        }
                        posed_bounds[pi] = Aabb { min: min_p, max: max_p };
                        part_dirty[pi] = true;
                    }
                    let b = posed_bounds[pi];
                    scene_min.x = scene_min.x.min(b.min.x);
                    scene_min.y = scene_min.y.min(b.min.y);
                    scene_min.z = scene_min.z.min(b.min.z);
                    scene_max.x = scene_max.x.max(b.max.x);
                    scene_max.y = scene_max.y.max(b.max.y);
                    scene_max.z = scene_max.z.max(b.max.z);
                }
                let scene_bounds = if scene_min.x.is_finite() {
                    Aabb { min: scene_min, max: scene_max }
                } else {
                    rest_scene.bounds
                };
                let contact_parts: Vec<ContactPart<'_>> = rest_scene
                    .meshes
                    .iter()
                    .enumerate()
                    .map(|(pi, pm)| ContactPart {
                        name: &pm.name,
                        bounds: posed_bounds[pi],
                        tris: &posed_tris[pi],
                    })
                    .collect();
                let clusters = find_contact_clusters_parts(scene_bounds, &contact_parts);
                if clusters.len() > max_clusters {
                    max_clusters = clusters.len();
                    worst_floating = Some((t, clusters));
                }
                if !has_clip_morphs {
                    prev_float_mats = Some(skin_mats_by_skel.clone());
                }
            }
        }
        if let Some((t, clusters)) = worst_floating {
            let summary: Vec<String> = clusters
                .iter()
                .map(|c| {
                    format!(
                        "[{}] (nearest cluster {} m away)",
                        c.parts.join(", "),
                        c.nearest_cluster_distance_m
                    )
                })
                .collect();
            let mut issue = ReportIssue::new(
                "floating_when_moved",
                format!(
                    "In clip {:?} at t = {} s, parts separate into {} clusters (up from {} at rest): {}.",
                    clip.name,
                    round4(t),
                    clusters.len(),
                    rest_cluster_count,
                    summary.join("; ")
                ),
            );
            issue.clip = Some(clip.name.clone());
            issue.time_s = Some(round4(t));
            issue.clusters = Some(clusters);
            warnings.push(issue);
        }

        let active_morphs = if clip.morphs.is_empty() {
            None
        } else {
            let mut names: Vec<String> = clip
                .morphs
                .keys()
                .map(|k| k.rsplit('.').next().unwrap_or(k).to_string())
                .collect();
            names.sort();
            names.dedup();
            Some(names)
        };
        reports.push(ClipReport {
            name: clip.name.clone(),
            seconds: round4(clip.seconds),
            keys: clip.keys.len(),
            loop_clip: clip.loop_clip,
            below_ground_m: round4(below_ground_m),
            foot_slide_m,
            loop_diff_deg: round4(loop_diff_deg),
            loop_diff_m: round4(loop_diff_m),
            floating_clusters: max_clusters,
            speed_mps: clip.extras.get("speed_mps").and_then(|v| v.as_f64()).map(round4),
            events: clip.extras.get("events").cloned(),
            grips: clip.extras.get("grips").cloned(),
            seat_point: clip.extras.get("seat_point").cloned(),
            displacement_m: clip.extras.get("displacement_m").cloned(),
            active_morphs,
        });
    }

    (reports, errors, warnings)
}
